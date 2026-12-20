//! Reference deterministic [`GreedyZonedMapper`], conflict-splitting AOD batch builder,
//! and [`LayeredShuttlingPlanner`] (`ADR-0013`, `V4-S06.P120.T03`–`T04`).

use std::collections::{BTreeMap, BTreeSet};

use crate::ir::circuit::Circuit;
use crate::ir::operation::Operation;
use crate::ir::wire::QubitId;
use crate::routing::layout_map::LogicalQubitId;
use crate::routing::modular::slice_circuit_with_pair_capacity;
use crate::routing::zoned::aod_validator::{validate_aod_batch, validate_shuttling_plan};
use crate::routing::zoned::traits::{
    AodMoveBatch, AtomMove, AtomPlacement, AtomShuttlingPlanner, ReconfigurableMapper,
    ShuttlingPlan, ShuttlingStage, ShuttlingStageKind, ZoneStageAssignment, ZonedRoutingError,
};
use crate::target::operation::PhysicalQubitId;
use crate::target::zoned::{AodConstraints, ZonedArchitecture};
use crate::target::Target;

/// Packs `moves` into the fewest greedy non-crossing parallel [`AodMoveBatch`]es that each
/// pass [`validate_aod_batch`] under `aod`.
///
/// Always terminates because every single-atom move is trivially conflict-free on its own.
pub fn split_into_non_crossing_batches(
    mut moves: Vec<AtomMove>,
    aod: &AodConstraints,
    base_step_index: usize,
    duration_ns: Option<f64>,
) -> Result<Vec<AodMoveBatch>, ZonedRoutingError> {
    if moves.is_empty() {
        return Ok(Vec::new());
    }
    moves.sort_by_key(|m| m.atom.0);

    let mut batches: Vec<AodMoveBatch> = Vec::new();
    let empty_pos = BTreeMap::new();

    for m in moves {
        let mut placed = false;
        for batch in &mut batches {
            batch.moves.push(m.clone());
            // Recompute speed-safe batch duration if speed is declared and explicit duration absent.
            let ok = validate_aod_batch(batch, aod, &empty_pos).is_ok();
            if ok {
                placed = true;
                break;
            }
            batch.moves.pop();
        }
        if !placed {
            let single = AodMoveBatch {
                step_index: base_step_index + batches.len(),
                moves: vec![m],
                duration_ns,
            };
            // Verify single move satisfies speed/coord constraints (fail closed if invalid).
            validate_aod_batch(&single, aod, &empty_pos).map_err(|errs| {
                ZonedRoutingError::ValidationFailed {
                    details: errs
                        .iter()
                        .map(|e| e.to_string())
                        .collect::<Vec<_>>()
                        .join("; "),
                }
            })?;
            batches.push(single);
        }
    }

    Ok(batches)
}

/// Computes an optional batch duration obeying the Explicit Unknown Principle:
/// - Returns `Some(d)` if `zoned.shuttle_transfer_duration_ns` is explicitly `Some(d)`.
/// - Else returns `Some(max_dist / max_speed * 1000.0)` if `aod.max_shuttling_speed_um_per_us`
///   is explicitly `Some(max_speed)`.
/// - Else returns `None` (never fabricates physical speed or timing!).
fn resolve_batch_duration_ns(zoned: &ZonedArchitecture, batch_max_dist_um: f64) -> Option<f64> {
    if let Some(d) = zoned.shuttle_transfer_duration_ns {
        return Some(d);
    }
    if let Some(speed) = zoned
        .aod
        .as_ref()
        .and_then(|a| a.max_shuttling_speed_um_per_us)
    {
        if speed > 0.0 && speed.is_finite() {
            return Some((batch_max_dist_um / speed) * 1_000.0);
        }
    }
    None
}

/// Deterministic reference [`ReconfigurableMapper`] placing logical qubits in `Storage`,
/// staging active 2Q pairs onto adjacent `Entangling` zone sites, and collecting measured
/// qubits for `Readout`.
#[derive(Clone, Debug, Default)]
pub struct GreedyZonedMapper;

/// Alias for [`GreedyZonedMapper`] matching `ADR-0013` / Stage `V4-S06` naming.
pub type ZonedNeutralAtomMapper = GreedyZonedMapper;

impl ReconfigurableMapper for GreedyZonedMapper {
    fn map_to_zones(
        &self,
        circuit: &Circuit,
        target: &Target,
    ) -> Result<Vec<ZoneStageAssignment>, ZonedRoutingError> {
        let Some(zoned) = target.zoned_architecture() else {
            return Err(ZonedRoutingError::NotZonedTarget {
                target: target.name().to_string(),
            });
        };
        if circuit.contains_control_flow() {
            return Err(ZonedRoutingError::UnsupportedControlFlow);
        }

        let storage_sites: Vec<PhysicalQubitId> = zoned.storage_sites().into_iter().collect();
        if circuit.num_qubits() > storage_sites.len() {
            return Err(ZonedRoutingError::InsufficientZoneCapacity {
                zone_kind: "storage".to_string(),
                required: circuit.num_qubits(),
                available: storage_sites.len(),
            });
        }

        let entangling_sites: Vec<PhysicalQubitId> = zoned.entangling_sites().into_iter().collect();
        let max_pairs = entangling_sites.len() / 2;

        let raw_slices = slice_circuit_with_pair_capacity(circuit, None)
            .map_err(|e| ZonedRoutingError::DagError(e.to_string()))?;
        let has_2q = raw_slices.iter().any(|s| !s.two_qubit_gates.is_empty());
        if has_2q && max_pairs == 0 {
            return Err(ZonedRoutingError::InsufficientZoneCapacity {
                zone_kind: "entangling".to_string(),
                required: 2,
                available: entangling_sites.len(),
            });
        }

        let slices = slice_circuit_with_pair_capacity(circuit, Some(max_pairs.max(1)))
            .map_err(|e| ZonedRoutingError::DagError(e.to_string()))?;

        let mut stages = Vec::with_capacity(slices.len());
        for slice in slices {
            let mut entangling_pairs = Vec::with_capacity(slice.two_qubit_gates.len());
            for (k, &(_, q0, q1)) in slice.two_qubit_gates.iter().enumerate() {
                let s0 = entangling_sites[k * 2];
                let s1 = entangling_sites[k * 2 + 1];
                entangling_pairs.push((q0, q1, s0, s1));
            }

            let mut measured = BTreeSet::new();
            for &op_id in &slice.operations {
                if let Some(Operation::Measure { qubit, .. }) = circuit.graph.get_operation(op_id) {
                    measured.insert(*qubit);
                }
            }

            stages.push(ZoneStageAssignment {
                slice_index: slice.index,
                entangling_pairs,
                measured_qubits: measured.into_iter().collect(),
            });
        }

        Ok(stages)
    }
}

/// Deterministic reference [`AtomShuttlingPlanner`] producing validated non-crossing AOD
/// [`ShuttlingPlan`]s across `Storage -> Entangling -> Storage -> Readout`.
#[derive(Clone, Debug, Default)]
pub struct LayeredShuttlingPlanner {
    mapper: GreedyZonedMapper,
}

impl LayeredShuttlingPlanner {
    /// Creates a new [`LayeredShuttlingPlanner`].
    pub fn new() -> Self {
        Self::default()
    }
}

impl AtomShuttlingPlanner for LayeredShuttlingPlanner {
    fn plan_shuttling(
        &self,
        circuit: &Circuit,
        target: &Target,
    ) -> Result<ShuttlingPlan, ZonedRoutingError> {
        let Some(zoned) = target.zoned_architecture() else {
            return Err(ZonedRoutingError::NotZonedTarget {
                target: target.name().to_string(),
            });
        };
        let Some(aod) = zoned.aod.as_ref() else {
            return Err(ZonedRoutingError::MissingAodConstraints {
                target: target.name().to_string(),
            });
        };

        let assignments = self.mapper.map_to_zones(circuit, target)?;
        let storage_sites: Vec<PhysicalQubitId> = zoned.storage_sites().into_iter().collect();
        let readout_sites: Vec<PhysicalQubitId> = zoned.readout_sites().into_iter().collect();

        // Assign each logical qubit a unique home Storage site.
        let mut home_site: AtomPlacement = BTreeMap::new();
        for (q_idx, &sq) in storage_sites.iter().enumerate().take(circuit.num_qubits()) {
            let lq = QubitId(q_idx);
            if !zoned.site_coordinates.contains_key(&sq) {
                return Err(ZonedRoutingError::MissingSiteCoordinate { site: sq });
            }
            home_site.insert(lq, sq);
        }

        let initial_placement = home_site.clone();
        let mut current_placement = home_site.clone();
        let mut stages: Vec<ShuttlingStage> = Vec::new();
        let mut next_step_index = 0usize;
        let mut all_measured: BTreeSet<LogicalQubitId> = BTreeSet::new();

        for sa in assignments {
            all_measured.extend(sa.measured_qubits.iter().copied());
            if sa.entangling_pairs.is_empty() {
                continue;
            }

            // 1. Storage -> Entangling moves.
            let mut to_ent_moves = Vec::with_capacity(sa.entangling_pairs.len() * 2);
            for &(q0, q1, s0, s1) in &sa.entangling_pairs {
                for (q, dst) in [(q0, s0), (q1, s1)] {
                    let src = current_placement[&q];
                    let start = *zoned
                        .site_coordinates
                        .get(&src)
                        .ok_or(ZonedRoutingError::MissingSiteCoordinate { site: src })?;
                    let end = *zoned
                        .site_coordinates
                        .get(&dst)
                        .ok_or(ZonedRoutingError::MissingSiteCoordinate { site: dst })?;
                    let from_zone = zoned.zone_of(src).ok_or(ZonedRoutingError::InvalidConfig {
                        reason: format!("site {src} has no owning zone"),
                    })?;
                    let to_zone = zoned.zone_of(dst).ok_or(ZonedRoutingError::InvalidConfig {
                        reason: format!("site {dst} has no owning zone"),
                    })?;
                    to_ent_moves.push(AtomMove {
                        atom: q,
                        from_site: src,
                        to_site: dst,
                        start,
                        end,
                        from_zone,
                        to_zone,
                    });
                }
            }

            let dur_hint = zoned.shuttle_transfer_duration_ns;
            let mut to_ent_batches =
                split_into_non_crossing_batches(to_ent_moves, aod, next_step_index, dur_hint)?;
            for b in &mut to_ent_batches {
                if b.duration_ns.is_none() {
                    b.duration_ns = resolve_batch_duration_ns(zoned, b.max_distance_um());
                }
            }
            next_step_index += to_ent_batches.len();
            for &(q0, q1, s0, s1) in &sa.entangling_pairs {
                current_placement.insert(q0, s0);
                current_placement.insert(q1, s1);
            }
            stages.push(ShuttlingStage {
                stage_index: stages.len(),
                kind: ShuttlingStageKind::StorageToEntangling,
                slice_index: Some(sa.slice_index),
                batches: to_ent_batches,
                entangling_pairs: Vec::new(),
                placement_after: current_placement.clone(),
            });

            // 2. Entangling stage (zero moves).
            stages.push(ShuttlingStage {
                stage_index: stages.len(),
                kind: ShuttlingStageKind::Entangling,
                slice_index: Some(sa.slice_index),
                batches: Vec::new(),
                entangling_pairs: sa.entangling_pairs.clone(),
                placement_after: current_placement.clone(),
            });

            // 3. Entangling -> Storage return moves.
            let mut to_sto_moves = Vec::with_capacity(sa.entangling_pairs.len() * 2);
            for &(q0, q1, s0, s1) in &sa.entangling_pairs {
                for (q, src) in [(q0, s0), (q1, s1)] {
                    let dst = home_site[&q];
                    let start = *zoned
                        .site_coordinates
                        .get(&src)
                        .ok_or(ZonedRoutingError::MissingSiteCoordinate { site: src })?;
                    let end = *zoned
                        .site_coordinates
                        .get(&dst)
                        .ok_or(ZonedRoutingError::MissingSiteCoordinate { site: dst })?;
                    let from_zone = zoned.zone_of(src).ok_or(ZonedRoutingError::InvalidConfig {
                        reason: format!("site {src} has no owning zone"),
                    })?;
                    let to_zone = zoned.zone_of(dst).ok_or(ZonedRoutingError::InvalidConfig {
                        reason: format!("site {dst} has no owning zone"),
                    })?;
                    to_sto_moves.push(AtomMove {
                        atom: q,
                        from_site: src,
                        to_site: dst,
                        start,
                        end,
                        from_zone,
                        to_zone,
                    });
                }
            }

            let mut to_sto_batches =
                split_into_non_crossing_batches(to_sto_moves, aod, next_step_index, dur_hint)?;
            for b in &mut to_sto_batches {
                if b.duration_ns.is_none() {
                    b.duration_ns = resolve_batch_duration_ns(zoned, b.max_distance_um());
                }
            }
            next_step_index += to_sto_batches.len();
            for &(q0, q1, _, _) in &sa.entangling_pairs {
                current_placement.insert(q0, home_site[&q0]);
                current_placement.insert(q1, home_site[&q1]);
            }
            stages.push(ShuttlingStage {
                stage_index: stages.len(),
                kind: ShuttlingStageKind::EntanglingToStorage,
                slice_index: Some(sa.slice_index),
                batches: to_sto_batches,
                entangling_pairs: Vec::new(),
                placement_after: current_placement.clone(),
            });
        }

        // 4. Optional Readout moves (in waves capped by readout_sites.len()).
        if !all_measured.is_empty() {
            if readout_sites.is_empty() {
                return Err(ZonedRoutingError::InsufficientZoneCapacity {
                    zone_kind: "readout".to_string(),
                    required: all_measured.len(),
                    available: 0,
                });
            }
            let measured_vec: Vec<LogicalQubitId> = all_measured.into_iter().collect();
            let chunks: Vec<&[LogicalQubitId]> = measured_vec.chunks(readout_sites.len()).collect();
            let num_chunks = chunks.len();
            for (chunk_idx, chunk) in chunks.into_iter().enumerate() {
                let mut ro_moves = Vec::with_capacity(chunk.len());
                for (idx, &q) in chunk.iter().enumerate() {
                    let src = current_placement[&q];
                    let dst = readout_sites[idx];
                    let start = *zoned
                        .site_coordinates
                        .get(&src)
                        .ok_or(ZonedRoutingError::MissingSiteCoordinate { site: src })?;
                    let end = *zoned
                        .site_coordinates
                        .get(&dst)
                        .ok_or(ZonedRoutingError::MissingSiteCoordinate { site: dst })?;
                    let from_zone = zoned.zone_of(src).ok_or(ZonedRoutingError::InvalidConfig {
                        reason: format!("site {src} has no owning zone"),
                    })?;
                    let to_zone = zoned.zone_of(dst).ok_or(ZonedRoutingError::InvalidConfig {
                        reason: format!("site {dst} has no owning zone"),
                    })?;
                    ro_moves.push(AtomMove {
                        atom: q,
                        from_site: src,
                        to_site: dst,
                        start,
                        end,
                        from_zone,
                        to_zone,
                    });
                }
                let mut ro_batches = split_into_non_crossing_batches(
                    ro_moves,
                    aod,
                    next_step_index,
                    zoned.shuttle_transfer_duration_ns,
                )?;
                for b in &mut ro_batches {
                    if b.duration_ns.is_none() {
                        b.duration_ns = resolve_batch_duration_ns(zoned, b.max_distance_um());
                    }
                }
                next_step_index += ro_batches.len();
                for (idx, &q) in chunk.iter().enumerate() {
                    current_placement.insert(q, readout_sites[idx]);
                }
                stages.push(ShuttlingStage {
                    stage_index: stages.len(),
                    kind: ShuttlingStageKind::StorageToReadout,
                    slice_index: None,
                    batches: ro_batches,
                    entangling_pairs: Vec::new(),
                    placement_after: current_placement.clone(),
                });

                // Return measured wave to Storage before bringing the next wave into Readout.
                if chunk_idx + 1 < num_chunks {
                    let mut ret_moves = Vec::with_capacity(chunk.len());
                    for (idx, &q) in chunk.iter().enumerate() {
                        let src = readout_sites[idx];
                        let dst = home_site[&q];
                        let start = *zoned
                            .site_coordinates
                            .get(&src)
                            .ok_or(ZonedRoutingError::MissingSiteCoordinate { site: src })?;
                        let end = *zoned
                            .site_coordinates
                            .get(&dst)
                            .ok_or(ZonedRoutingError::MissingSiteCoordinate { site: dst })?;
                        let from_zone =
                            zoned.zone_of(src).ok_or(ZonedRoutingError::InvalidConfig {
                                reason: format!("site {src} has no owning zone"),
                            })?;
                        let to_zone =
                            zoned.zone_of(dst).ok_or(ZonedRoutingError::InvalidConfig {
                                reason: format!("site {dst} has no owning zone"),
                            })?;
                        ret_moves.push(AtomMove {
                            atom: q,
                            from_site: src,
                            to_site: dst,
                            start,
                            end,
                            from_zone,
                            to_zone,
                        });
                    }
                    let mut ret_batches = split_into_non_crossing_batches(
                        ret_moves,
                        aod,
                        next_step_index,
                        zoned.shuttle_transfer_duration_ns,
                    )?;
                    for b in &mut ret_batches {
                        if b.duration_ns.is_none() {
                            b.duration_ns = resolve_batch_duration_ns(zoned, b.max_distance_um());
                        }
                    }
                    next_step_index += ret_batches.len();
                    for &q in chunk {
                        current_placement.insert(q, home_site[&q]);
                    }
                    stages.push(ShuttlingStage {
                        stage_index: stages.len(),
                        kind: ShuttlingStageKind::Reconfigure,
                        slice_index: None,
                        batches: ret_batches,
                        entangling_pairs: Vec::new(),
                        placement_after: current_placement.clone(),
                    });
                }
            }
        }

        // Compute aggregate ledger metrics.
        let mut total_moves = 0usize;
        let mut total_batches = 0usize;
        let mut total_distance_um = 0.0_f64;
        let mut total_duration_ns: Option<f64> = Some(0.0);
        let mut max_parallel_moves = 0usize;

        for stage in &stages {
            for batch in &stage.batches {
                total_batches += 1;
                total_moves += batch.moves.len();
                total_distance_um += batch.total_distance_um();
                if batch.moves.len() > max_parallel_moves {
                    max_parallel_moves = batch.moves.len();
                }
                total_duration_ns = match (total_duration_ns, batch.duration_ns) {
                    (Some(acc), Some(d)) => Some(acc + d),
                    _ => None,
                };
            }
        }

        let plan = ShuttlingPlan {
            target_name: target.name().to_string(),
            initial_placement,
            final_placement: current_placement,
            stages,
            total_moves,
            total_batches,
            total_distance_um,
            total_duration_ns,
            max_parallel_moves,
        };

        // Fail-closed self-validation before returning any plan.
        validate_shuttling_plan(&plan, target).map_err(|errs| {
            ZonedRoutingError::ValidationFailed {
                details: errs
                    .iter()
                    .map(|e| e.to_string())
                    .collect::<Vec<_>>()
                    .join("; "),
            }
        })?;

        Ok(plan)
    }
}
