//! `FGP-rOEE` (Fine-Grained Partitioning — relaxed Overall Extreme Exchange) lookahead
//! multi-core circuit partitioner (`ADR-0013`, `V4-S06.P118.T01`).
//!
//! Combines exponentially decayed future-slice lookahead interaction graphs with balanced
//! k-way pair-exchange passes (`rOEE`) while strictly respecting per-core `compute_qubits`
//! capacities and co-locating every two-qubit gate within each slice.
//!
//! All data structures use `Vec` / `BTreeMap` / `BTreeSet` with deterministic tie-breaking.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ir::circuit::Circuit;
use crate::ir::wire::QubitId;
use crate::routing::modular::hqa::{
    assign_slice, build_initial_assignment, CoreDistances, HqaConfig, HqaCostModel,
};
use crate::routing::modular::slicer::{
    slice_circuit_with_pair_capacity, CircuitSlice, InterCoreTransfer, ModularPartitionPlan,
    SliceAssignment,
};
use crate::routing::modular::ModularRoutingError;
use crate::target::model::Target;
use crate::target::modular::{CoreId, InterCoreLinkKind};

/// Configuration for [`FgpRoeePartitioner`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FgpRoeeConfig {
    /// Migration cost model (`HopCount` or `LatencyAware`).
    pub cost_model: HqaCostModel,
    /// Number of future slices included in lookahead edge weights (`0` disables lookahead).
    pub lookahead_window: usize,
    /// Exponential decay factor `sigma` per future slice (`0.0 <= decay <= 1.0`).
    pub lookahead_decay: f64,
    /// Relative weight applied to lookahead interaction attraction.
    pub lookahead_weight: f64,
    /// Maximum number of `rOEE` balanced pair-exchange iterations per slice (`>= 1`).
    pub max_oee_iterations: usize,
}

impl Default for FgpRoeeConfig {
    fn default() -> Self {
        Self {
            cost_model: HqaCostModel::HopCount,
            lookahead_window: 8,
            lookahead_decay: 0.65,
            lookahead_weight: 0.6,
            max_oee_iterations: 32,
        }
    }
}

impl FgpRoeeConfig {
    /// Creates a default hop-count [`FgpRoeeConfig`].
    pub fn hop_count() -> Self {
        Self::default()
    }

    /// Creates a latency-aware [`FgpRoeeConfig`] requiring explicit `latency_ns` on every link.
    pub fn latency_aware() -> Self {
        Self {
            cost_model: HqaCostModel::LatencyAware,
            ..Self::default()
        }
    }

    /// Validates configuration parameters fail-closed.
    pub fn validate(&self) -> Result<(), ModularRoutingError> {
        if !self.lookahead_decay.is_finite() || !(0.0..=1.0).contains(&self.lookahead_decay) {
            return Err(ModularRoutingError::InvalidConfig {
                reason: format!(
                    "FGP-rOEE lookahead_decay {} must be finite and in [0.0, 1.0]",
                    self.lookahead_decay
                ),
            });
        }
        if !self.lookahead_weight.is_finite() || self.lookahead_weight < 0.0 {
            return Err(ModularRoutingError::InvalidConfig {
                reason: format!(
                    "FGP-rOEE lookahead_weight {} must be finite and >= 0.0",
                    self.lookahead_weight
                ),
            });
        }
        if self.max_oee_iterations == 0 {
            return Err(ModularRoutingError::InvalidConfig {
                reason: "FGP-rOEE max_oee_iterations must be >= 1".to_string(),
            });
        }
        Ok(())
    }

    fn as_hqa_config(&self) -> HqaConfig {
        HqaConfig {
            cost_model: self.cost_model,
            lookahead_window: self.lookahead_window,
            lookahead_decay: self.lookahead_decay,
            lookahead_weight: self.lookahead_weight,
            congestion_penalty: 0.0,
        }
    }
}

/// `FGP-rOEE` lookahead multi-core partitioner (`ADR-0013`).
#[derive(Debug, Default)]
pub struct FgpRoeePartitioner;

impl FgpRoeePartitioner {
    /// Partitions `circuit` across the cores of `target` using exponentially decayed lookahead
    /// interaction graphs refined by deterministic `rOEE` balanced pair-exchange passes.
    pub fn partition(
        circuit: &Circuit,
        target: &Target,
        config: &FgpRoeeConfig,
    ) -> Result<ModularPartitionPlan, ModularRoutingError> {
        config.validate()?;
        let Some(modular) = target.modular_topology() else {
            return Err(ModularRoutingError::NotModularTarget {
                target: target.name().to_string(),
            });
        };
        modular.validate(target.num_qubits())?;

        if circuit.contains_control_flow() {
            return Err(ModularRoutingError::UnsupportedControlFlow);
        }

        let dists = CoreDistances::build(modular, config.cost_model)?;
        let num_logical = circuit.num_qubits();
        let total_cap = dists.total_compute_capacity();
        if num_logical > total_cap {
            return Err(ModularRoutingError::InsufficientCoreCapacity {
                logical_qubits: num_logical,
                total_compute_capacity: total_cap,
                detail: "logical circuit width exceeds sum of compute_qubits".to_string(),
            });
        }

        let initial_slices = slice_circuit_with_pair_capacity(circuit, None)?;
        let has_2q = initial_slices.iter().any(|s| !s.two_qubit_gates.is_empty());
        if has_2q && dists.max_core_capacity() < 2 {
            return Err(ModularRoutingError::InsufficientCoreCapacity {
                logical_qubits: num_logical,
                total_compute_capacity: total_cap,
                detail: "at least one core must have >= 2 compute qubits for two-qubit gates"
                    .to_string(),
            });
        }

        let max_pairs = dists.total_pair_capacity().max(1);
        let slices_ir = slice_circuit_with_pair_capacity(circuit, Some(max_pairs))?;

        let core_capacities: BTreeMap<CoreId, usize> = dists
            .core_ids
            .iter()
            .enumerate()
            .map(|(i, &cid)| (cid, dists.capacities[i]))
            .collect();

        if num_logical == 0 || slices_ir.is_empty() {
            let initial_assignment: BTreeMap<QubitId, CoreId> = (0..num_logical)
                .map(|q| {
                    let mut rem = q;
                    let mut chosen = dists.core_ids[0];
                    for (ci, &cap) in dists.capacities.iter().enumerate() {
                        if rem < cap {
                            chosen = dists.core_ids[ci];
                            break;
                        }
                        rem -= cap;
                    }
                    (QubitId(q), chosen)
                })
                .collect();
            return Ok(ModularPartitionPlan {
                initial_assignment,
                slices_ir,
                slices: Vec::new(),
                inter_core_communications: Vec::new(),
                total_epr_pairs: 0,
                total_latency_ns: Some(0.0),
                cost_model: config.cost_model,
                core_capacities,
            });
        }

        let hqa_cfg = config.as_hqa_config();
        let mut prev_owner = build_initial_assignment(num_logical, &slices_ir, &dists, &hqa_cfg);

        // On slice 0, refine the lookahead initial placement freely with rOEE (zero migration cost).
        if dists.num_cores() > 1 {
            let future_w = build_future_weights(num_logical, 0, &slices_ir, config);
            let locked = vec![false; num_logical];
            roee_refine_swaps(&mut prev_owner, None, &future_w, &locked, &dists, config);
        }

        let mut slice_assignments: Vec<SliceAssignment> = Vec::with_capacity(slices_ir.len());
        let mut all_transfers: Vec<InterCoreTransfer> = Vec::new();
        let mut total_epr_pairs = 0usize;
        let mut total_latency_opt: Option<f64> = Some(0.0);

        for t in 0..slices_ir.len() {
            let is_first = t == 0;
            let mut next_owner =
                assign_slice(t, &slices_ir, &prev_owner, &dists, &hqa_cfg, is_first)?;

            // Refine with balanced rOEE swaps among qubits NOT locked inside slice-t 2Q gates,
            // accepting swaps only when future lookahead savings strictly outweigh any extra
            // immediate migration cost.
            if dists.num_cores() > 1 {
                let mut locked = vec![false; num_logical];
                for &(_, q0, q1) in &slices_ir[t].two_qubit_gates {
                    locked[q0.0] = true;
                    locked[q1.0] = true;
                }
                let future_w = build_future_weights(num_logical, t, &slices_ir, config);
                let prev_ref = if is_first {
                    None
                } else {
                    Some(prev_owner.as_slice())
                };
                roee_refine_swaps(
                    &mut next_owner,
                    prev_ref,
                    &future_w,
                    &locked,
                    &dists,
                    config,
                );
            }

            // Verify capacity & co-location invariants.
            let mut used = vec![0_usize; dists.num_cores()];
            for &c in &next_owner {
                used[c] += 1;
                if used[c] > dists.capacities[c] {
                    return Err(ModularRoutingError::InsufficientCoreCapacity {
                        logical_qubits: num_logical,
                        total_compute_capacity: dists.total_compute_capacity(),
                        detail: format!(
                            "FGP-rOEE internal error: core {} exceeded capacity {} in slice {t}",
                            dists.core_ids[c], dists.capacities[c]
                        ),
                    });
                }
            }
            for &(_, q0, q1) in &slices_ir[t].two_qubit_gates {
                if next_owner[q0.0] != next_owner[q1.0] {
                    return Err(ModularRoutingError::InvalidConfig {
                        reason: format!(
                            "FGP-rOEE internal error: 2Q gate ({q0}, {q1}) not co-located in slice {t}"
                        ),
                    });
                }
            }

            let mut transitions = Vec::new();
            if !is_first {
                for (q, &new_c) in next_owner.iter().enumerate() {
                    let old_c = prev_owner[q];
                    if old_c != new_c {
                        let hops = dists.hops[old_c][new_c];
                        let lat = dists.latency_ns[old_c][new_c];
                        let tr = InterCoreTransfer {
                            slice_index: t,
                            qubit: QubitId(q),
                            from_core: dists.core_ids[old_c],
                            to_core: dists.core_ids[new_c],
                            kind: InterCoreLinkKind::Teledata,
                            hops,
                            latency_ns: lat,
                        };
                        total_epr_pairs += hops;
                        total_latency_opt = match (total_latency_opt, lat) {
                            (Some(acc), Some(l)) => Some(acc + l),
                            _ => None,
                        };
                        transitions.push(tr.clone());
                        all_transfers.push(tr);
                    }
                }
            }

            let assignment_map: BTreeMap<QubitId, CoreId> = next_owner
                .iter()
                .enumerate()
                .map(|(q, &c)| (QubitId(q), dists.core_ids[c]))
                .collect();

            slice_assignments.push(SliceAssignment {
                slice_index: t,
                assignment: assignment_map,
                transitions,
            });
            prev_owner = next_owner;
        }

        let initial_assignment = slice_assignments[0].assignment.clone();

        Ok(ModularPartitionPlan {
            initial_assignment,
            slices_ir,
            slices: slice_assignments,
            inter_core_communications: all_transfers,
            total_epr_pairs,
            total_latency_ns: total_latency_opt,
            cost_model: config.cost_model,
            core_capacities,
        })
    }
}

/// Builds deterministic exponentially decayed lookahead interaction adjacency weights
/// over `slices[slice_idx + 1 ..= slice_idx + lookahead_window]` (or starting at `slice_idx`
/// when `slice_idx == 0`).
fn build_future_weights(
    num_logical: usize,
    slice_idx: usize,
    slices: &[CircuitSlice],
    config: &FgpRoeeConfig,
) -> Vec<Vec<(usize, f64)>> {
    let mut maps: Vec<BTreeMap<usize, f64>> = vec![BTreeMap::new(); num_logical];
    if config.lookahead_window == 0 {
        return vec![Vec::new(); num_logical];
    }
    let start = if slice_idx == 0 { 0 } else { slice_idx + 1 };
    let end = (slice_idx + 1 + config.lookahead_window).min(slices.len());
    for (offset, slice) in slices[start..end].iter().enumerate() {
        let exponent = if slice_idx == 0 { offset } else { offset + 1 };
        let w = config.lookahead_decay.powi(exponent as i32);
        for &(_, q0, q1) in &slice.two_qubit_gates {
            let u = q0.0;
            let v = q1.0;
            *maps[u].entry(v).or_insert(0.0) += w;
            *maps[v].entry(u).or_insert(0.0) += w;
        }
    }
    maps.into_iter().map(|m| m.into_iter().collect()).collect()
}

/// Deterministic balanced k-way `rOEE` pair-exchange refinement.
///
/// Only swaps pairs `(u, v)` of unlocked qubits residing in different cores, preserving
/// exact per-core compute counts. Accepts the strictly best positive-gain swap per iteration
/// with ascending `(u, v)` deterministic tie-breaking.
fn roee_refine_swaps(
    owner: &mut [usize],
    prev_owner: Option<&[usize]>,
    future_w: &[Vec<(usize, f64)>],
    locked: &[bool],
    dists: &CoreDistances,
    config: &FgpRoeeConfig,
) {
    let n = owner.len();
    let unit_scale = dists.unit_scale;
    let eps = 1e-9;

    for _iter in 0..config.max_oee_iterations {
        let mut best_gain = eps;
        let mut best_pair: Option<(usize, usize)> = None;

        for u in 0..n {
            if locked[u] {
                continue;
            }
            let cu = owner[u];
            for v in (u + 1)..n {
                if locked[v] {
                    continue;
                }
                let cv = owner[v];
                if cu == cv {
                    continue;
                }

                // Compute weighted future-cut change from swapping u (cu->cv) and v (cv->cu).
                let mut lookahead_before = 0.0_f64;
                let mut lookahead_after = 0.0_f64;

                for &(w_nbr, w) in &future_w[u] {
                    if w_nbr == v {
                        // Direct edge (u, v) stays between cu and cv symmetrically.
                        continue;
                    }
                    let cn = owner[w_nbr];
                    lookahead_before += w * (dists.cost_i64[cu][cn] as f64 / unit_scale);
                    lookahead_after += w * (dists.cost_i64[cv][cn] as f64 / unit_scale);
                }
                for &(w_nbr, w) in &future_w[v] {
                    if w_nbr == u {
                        continue;
                    }
                    let cn = owner[w_nbr];
                    lookahead_before += w * (dists.cost_i64[cv][cn] as f64 / unit_scale);
                    lookahead_after += w * (dists.cost_i64[cu][cn] as f64 / unit_scale);
                }

                let lookahead_gain = config.lookahead_weight * (lookahead_before - lookahead_after);

                let mig_delta = if let Some(prev) = prev_owner {
                    let before = (dists.cost_i64[prev[u]][cu] as f64
                        + dists.cost_i64[prev[v]][cv] as f64)
                        / unit_scale;
                    let after = (dists.cost_i64[prev[u]][cv] as f64
                        + dists.cost_i64[prev[v]][cu] as f64)
                        / unit_scale;
                    after - before
                } else {
                    0.0
                };

                let total_gain = lookahead_gain - mig_delta;
                if total_gain > best_gain + eps {
                    best_gain = total_gain;
                    best_pair = Some((u, v));
                }
            }
        }

        let Some((u, v)) = best_pair else {
            break;
        };
        owner.swap(u, v);
    }
}
