//! Independent lattice-surgery schedule validator (`ADR-0015`, `V4-S08.P131.T04`).
//!
//! Checks every emitted cycle independently for:
//! - In-bounds coordinates and bijective logical-to-physical patch maps
//! - Strict vertex-disjointness of concurrent routing corridors and active moves
//! - 4-neighbor connectivity of every routing corridor
//! - Legal `X`/`Z`/`Y` boundary docking per `CodeFamily`
//! - Magic-state factory adjacency and non-contention
//! - Exact causal ordering matching the source `PbcProgram`.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};

use crate::error::FtqcError;
use crate::lattice_surgery::floorplan::{CodeFamily, GridCoord, LatticeFloorplan, PatchKind};
use crate::lattice_surgery::pbc::PauliAxis;
use crate::lattice_surgery::vdp_router::LatticeSurgerySchedule;
use crate::magic_state::MagicStateFactoryPreset;

fn is_connected_4(tiles: &[GridCoord], rows: usize, cols: usize) -> bool {
    if tiles.is_empty() {
        return true;
    }
    let set: BTreeSet<GridCoord> = tiles.iter().copied().collect();
    let mut visited = BTreeSet::new();
    let mut q = VecDeque::new();
    let start = tiles[0];
    visited.insert(start);
    q.push_back(start);
    while let Some(u) = q.pop_front() {
        for (_, v) in u.neighbors(rows, cols) {
            if set.contains(&v) && visited.insert(v) {
                q.push_back(v);
            }
        }
    }
    visited.len() == set.len()
}

/// Validates `schedule` against `floorplan` fail-closed.
pub fn validate_lattice_surgery_schedule(
    schedule: &LatticeSurgerySchedule,
    floorplan: &LatticeFloorplan,
) -> Result<(), FtqcError> {
    floorplan.validate()?;
    let factory_set: BTreeSet<GridCoord> = floorplan.factory_coords.iter().copied().collect();

    let mut data_specs = floorplan.data_patches.clone();
    let mut op_cycle: BTreeMap<usize, usize> = BTreeMap::new();

    for (expected_idx, cyc) in schedule.cycles.iter().enumerate() {
        if cyc.cycle != expected_idx {
            return Err(FtqcError::LatticeSurgeryError(format!(
                "non-contiguous cycle index {} (expected {expected_idx})",
                cyc.cycle
            )));
        }

        let occupied_data: BTreeSet<GridCoord> = data_specs.values().map(|s| s.coord).collect();
        let mut used_routing: BTreeSet<GridCoord> = BTreeSet::new();
        let mut used_factories: BTreeSet<GridCoord> = BTreeSet::new();
        let mut active_op_qubits: BTreeSet<usize> = BTreeSet::new();

        for sop in &cyc.ops {
            if sop.pbc_index >= schedule.pbc.ops.len() {
                return Err(FtqcError::LatticeSurgeryError(format!(
                    "pbc_index {} out of bounds",
                    sop.pbc_index
                )));
            }
            if op_cycle.insert(sop.pbc_index, cyc.cycle).is_some() {
                return Err(FtqcError::LatticeSurgeryError(format!(
                    "duplicate scheduled pbc_index {}",
                    sop.pbc_index
                )));
            }
            let src_op = &schedule.pbc.ops[sop.pbc_index];

            // 1. Bounds, non-data collision, and strict VDP vertex-disjointness.
            let mut op_tiles = BTreeSet::new();
            for &t in &sop.routing_tiles {
                if t.row >= floorplan.rows || t.col >= floorplan.cols {
                    return Err(FtqcError::LatticeSurgeryError(format!(
                        "routing tile {t:?} out of bounds in cycle {}",
                        cyc.cycle
                    )));
                }
                if occupied_data.contains(&t) {
                    return Err(FtqcError::LatticeSurgeryError(format!(
                        "routing path passes through occupied data patch at {t:?} in cycle {}",
                        cyc.cycle
                    )));
                }
                if floorplan.tiles.get(&t) != Some(&PatchKind::RoutingAncilla) {
                    return Err(FtqcError::LatticeSurgeryError(format!(
                        "routing tile {t:?} is not a RoutingAncilla tile in cycle {}",
                        cyc.cycle
                    )));
                }
                if !op_tiles.insert(t) {
                    return Err(FtqcError::LatticeSurgeryError(format!(
                        "duplicate tile {t:?} inside op {} routing set",
                        sop.pbc_index
                    )));
                }
                if !used_routing.insert(t) {
                    return Err(FtqcError::LatticeSurgeryError(format!(
                        "VDP vertex collision at routing tile {t:?} in cycle {}",
                        cyc.cycle
                    )));
                }
            }

            // 2. Connected 4-neighbor Steiner corridor.
            if !is_connected_4(&sop.routing_tiles, floorplan.rows, floorplan.cols) {
                return Err(FtqcError::LatticeSurgeryError(format!(
                    "disconnected routing corridor for op {} in cycle {}",
                    sop.pbc_index, cyc.cycle
                )));
            }

            // 3. Legal X/Z/Y boundary docking on every involved data patch.
            for &(q, axis) in &src_op.pauli().support() {
                active_op_qubits.insert(q);
                let spec = data_specs.get(&q).ok_or_else(|| {
                    FtqcError::LatticeSurgeryError(format!("missing data patch for q{q}"))
                })?;
                let mut touched_x = false;
                let mut touched_z = false;
                let mut touched_any = false;
                for (dir, nb) in spec.coord.neighbors(floorplan.rows, floorplan.cols) {
                    if op_tiles.contains(&nb) {
                        touched_any = true;
                        if spec.exposes_x(dir) {
                            touched_x = true;
                        }
                        if spec.exposes_z(dir) {
                            touched_z = true;
                        }
                    }
                }
                let ok = match axis {
                    PauliAxis::I => true,
                    PauliAxis::X => touched_x,
                    PauliAxis::Z => touched_z,
                    PauliAxis::Y => {
                        if spec.code_family == CodeFamily::Color {
                            touched_any
                        } else {
                            touched_x && touched_z
                        }
                    }
                };
                if !ok {
                    return Err(FtqcError::LatticeSurgeryError(format!(
                        "illegal Pauli-{:?} boundary docking on q{q} at {:?} in cycle {} (touched_x={touched_x}, touched_z={touched_z})",
                        axis, spec.coord, cyc.cycle
                    )));
                }
            }

            // 4. Magic-state factory endpoint check & non-contention.
            if src_op.requires_factory() {
                let fc = sop.factory_coord.ok_or_else(|| {
                    FtqcError::LatticeSurgeryError(format!(
                        "MagicRotation op {} missing factory_coord in cycle {}",
                        sop.pbc_index, cyc.cycle
                    ))
                })?;
                if !factory_set.contains(&fc) {
                    return Err(FtqcError::LatticeSurgeryError(format!(
                        "invalid factory coordinate {fc:?} for op {}",
                        sop.pbc_index
                    )));
                }
                if !used_factories.insert(fc) {
                    return Err(FtqcError::LatticeSurgeryError(format!(
                        "factory contention at {fc:?} in cycle {}",
                        cyc.cycle
                    )));
                }
                let adj = fc
                    .neighbors(floorplan.rows, floorplan.cols)
                    .iter()
                    .any(|&(_, nb)| op_tiles.contains(&nb));
                if !adj {
                    return Err(FtqcError::LatticeSurgeryError(format!(
                        "op {} routing corridor does not touch factory {fc:?}",
                        sop.pbc_index
                    )));
                }
            }
        }

        // 5. Validate patch moves (continuous 4-neighbor, disjoint from routing & other data).
        if !cyc.moves.is_empty() && !schedule.allow_patch_moves {
            return Err(FtqcError::LatticeSurgeryError(format!(
                "patch move present in cycle {} when allow_patch_moves=false",
                cyc.cycle
            )));
        }
        for mv in &cyc.moves {
            if mv.cycle != cyc.cycle {
                return Err(FtqcError::LatticeSurgeryError(format!(
                    "patch move cycle mismatch ({} vs {})",
                    mv.cycle, cyc.cycle
                )));
            }
            if active_op_qubits.contains(&mv.logical_qubit) {
                return Err(FtqcError::LatticeSurgeryError(format!(
                    "patch q{} moved during active surgery in cycle {}",
                    mv.logical_qubit, cyc.cycle
                )));
            }
            if mv.from.manhattan(mv.to) != 1 {
                return Err(FtqcError::LatticeSurgeryError(format!(
                    "discontinuous patch move for q{}: {:?} -> {:?} (manhattan != 1)",
                    mv.logical_qubit, mv.from, mv.to
                )));
            }
            if mv.to.row >= floorplan.rows || mv.to.col >= floorplan.cols {
                return Err(FtqcError::LatticeSurgeryError(format!(
                    "patch move destination {:?} out of bounds",
                    mv.to
                )));
            }
            if used_routing.contains(&mv.from) || used_routing.contains(&mv.to) {
                return Err(FtqcError::LatticeSurgeryError(format!(
                    "patch move {:?}->{:?} collides with routing corridor in cycle {}",
                    mv.from, mv.to, cyc.cycle
                )));
            }
            let spec = data_specs.get(&mv.logical_qubit).copied().ok_or_else(|| {
                FtqcError::LatticeSurgeryError(format!(
                    "unknown qubit q{} in move",
                    mv.logical_qubit
                ))
            })?;
            if spec.coord != mv.from {
                return Err(FtqcError::LatticeSurgeryError(format!(
                    "patch move origin mismatch for q{}: expected {:?}, got {:?}",
                    mv.logical_qubit, spec.coord, mv.from
                )));
            }
            if data_specs.values().any(|s| s.coord == mv.to) {
                return Err(FtqcError::LatticeSurgeryError(format!(
                    "patch move collides with existing data patch at {:?}",
                    mv.to
                )));
            }
            data_specs.insert(mv.logical_qubit, spec.moved_to(mv.to));
        }
    }

    // 6. Completeness and exact causal ordering for all non-commuting PBC pairs.
    if op_cycle.len() != schedule.pbc.ops.len() {
        return Err(FtqcError::LatticeSurgeryError(format!(
            "schedule covers {}/{} PBC ops",
            op_cycle.len(),
            schedule.pbc.ops.len()
        )));
    }
    for i in 0..schedule.pbc.ops.len() {
        let ci = op_cycle[&i];
        for j in (i + 1)..schedule.pbc.ops.len() {
            if !schedule.pbc.ops[i].commutes_with(&schedule.pbc.ops[j]) {
                let cj = op_cycle[&j];
                if ci >= cj {
                    return Err(FtqcError::LatticeSurgeryError(format!(
                        "causality violation: non-commuting PBC ops {i} (cycle {ci}) and {j} (cycle {cj})"
                    )));
                }
            }
        }
    }

    // 7. Final layout matches trajectory end.
    let expected_final: BTreeMap<usize, GridCoord> =
        data_specs.iter().map(|(&q, s)| (q, s.coord)).collect();
    if expected_final != schedule.final_layout {
        return Err(FtqcError::LatticeSurgeryError(
            "final_layout does not match replayed patch move trajectory".to_string(),
        ));
    }
    Ok(())
}

/// Multi-factory magic-state contention report for a routed lattice-surgery schedule.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FactoryContentionReport {
    /// Total distilled `|T⟩` rotations scheduled in `schedule`.
    pub total_t_rotations: usize,
    /// Logical cycles produced by the VDP lattice-surgery router.
    pub vdp_logical_cycles: usize,
    /// Evaluated rotated surface-code distance (`>= 3`, odd).
    pub code_distance: usize,
    /// Selected distillation factory preset.
    pub factory_preset: MagicStateFactoryPreset,
    /// Number of parallel distillation factories provisioned.
    pub num_factories: usize,
    /// Additional stall cycles waiting on magic-state distillation.
    pub magic_state_stall_cycles: usize,
    /// Total effective surface-code cycles (`vdp_logical_cycles + magic_state_stall_cycles`).
    pub effective_total_code_cycles: usize,
    /// Minimum parallel factories required to eliminate all magic-state stalls
    /// (or minimize stalls when `vdp_logical_cycles < factory.distillation_cycles()`).
    pub min_factories_for_zero_stall: usize,
}

/// Analyzes magic-state factory supply vs. VDP schedule demand for `num_factories` parallel
/// instances of `factory_preset`.
pub fn analyze_schedule_factory_contention(
    schedule: &LatticeSurgerySchedule,
    code_distance: usize,
    factory_preset: MagicStateFactoryPreset,
    num_factories: usize,
) -> Result<FactoryContentionReport, FtqcError> {
    if code_distance < 3 || code_distance & 1 == 0 {
        return Err(FtqcError::InvalidFactorySpec(format!(
            "code_distance must be odd and >= 3 (got {code_distance})"
        )));
    }
    let model = factory_preset.model();
    let total_t_rotations = schedule.t_rotations;
    let vdp_logical_cycles = schedule.logical_cycles;

    if total_t_rotations == 0 {
        return Ok(FactoryContentionReport {
            total_t_rotations: 0,
            vdp_logical_cycles,
            code_distance,
            factory_preset,
            num_factories,
            magic_state_stall_cycles: 0,
            effective_total_code_cycles: vdp_logical_cycles,
            min_factories_for_zero_stall: 0,
        });
    }
    if num_factories == 0 {
        return Err(FtqcError::InvalidFactorySpec(
            "num_factories must be >= 1 when total_t_rotations > 0".to_string(),
        ));
    }

    let rounds_needed = total_t_rotations.div_ceil(model.output_t_states_per_round());
    let dist_cycles = model.distillation_cycles();
    let min_factories_for_zero_stall = if vdp_logical_cycles < dist_cycles {
        rounds_needed
    } else {
        rounds_needed.div_ceil(vdp_logical_cycles / dist_cycles)
    };

    let rounds_per_factory = rounds_needed.div_ceil(num_factories);
    let total_dist_cycles = rounds_per_factory.saturating_mul(dist_cycles);
    let magic_state_stall_cycles = total_dist_cycles.saturating_sub(vdp_logical_cycles);
    let effective_total_code_cycles = vdp_logical_cycles.saturating_add(magic_state_stall_cycles);

    Ok(FactoryContentionReport {
        total_t_rotations,
        vdp_logical_cycles,
        code_distance,
        factory_preset,
        num_factories,
        magic_state_stall_cycles,
        effective_total_code_cycles,
        min_factories_for_zero_stall,
    })
}
