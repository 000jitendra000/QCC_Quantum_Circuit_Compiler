//! Hungarian Qubit Assignment (`HQA`) and Latency-Aware multi-core partitioner (`ADR-0013`).
//!
//! Assigns logical qubits to physical cores across consecutive circuit slices using QCC's
//! deterministic pure-safe-Rust exact fixed-point Kuhn–Munkres solver ([`solve_hungarian`]).
//!
//! # Guarantees
//! - Every slice assigns all logical qubits `0..num_qubits` to valid cores.
//! - Every core strictly satisfies `assigned(core) <= compute_qubits.len()` in every slice.
//! - Every two-qubit gate within a slice executes with both operands co-located on the same core.
//! - `HqaCostModel::LatencyAware` fails closed if any inter-core link lacks `latency_ns`
//!   (Explicit Unknown Principle — missing latency is never coerced to `0.0`).

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, VecDeque};

use serde::{Deserialize, Serialize};

use crate::ir::circuit::Circuit;
use crate::ir::wire::QubitId;
use crate::routing::layout_map::LogicalQubitId;
use crate::routing::modular::hungarian::solve_hungarian;
use crate::routing::modular::slicer::{
    slice_circuit_with_pair_capacity, CircuitSlice, InterCoreTransfer, ModularPartitionPlan,
    SliceAssignment,
};
use crate::routing::modular::ModularRoutingError;
use crate::target::model::Target;
use crate::target::modular::{CoreId, InterCoreLinkKind, ModularTopology};

/// Cost model driving [`HqaPartitioner`] inter-core migration decisions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum HqaCostModel {
    /// Uniform inter-core hop count (works on uncalibrated modular presets).
    #[default]
    HopCount,
    /// Shortest-path link latency in nanoseconds (`latency_ns`).
    ///
    /// Fails closed with [`ModularRoutingError::MissingLinkLatency`] if any link in
    /// [`ModularTopology`] omits `latency_ns`.
    LatencyAware,
}

/// Configuration for [`HqaPartitioner`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HqaConfig {
    /// Migration cost metric (`HopCount` or `LatencyAware`).
    pub cost_model: HqaCostModel,
    /// Number of future slices considered for lookahead qubit attraction (`0` disables lookahead).
    pub lookahead_window: usize,
    /// Exponential decay factor per future slice distance (`0.0 <= decay <= 1.0`).
    pub lookahead_decay: f64,
    /// Relative scaling factor on lookahead attraction relative to immediate migration cost.
    pub lookahead_weight: f64,
    /// Optional per-extra-slot congestion penalty in cost units (nanoseconds in `LatencyAware`
    /// mode, scaled hops in `HopCount` mode).
    pub congestion_penalty: f64,
}

impl Default for HqaConfig {
    fn default() -> Self {
        Self {
            cost_model: HqaCostModel::HopCount,
            lookahead_window: 4,
            lookahead_decay: 0.5,
            lookahead_weight: 0.25,
            congestion_penalty: 0.0,
        }
    }
}

impl HqaConfig {
    /// Creates a default hop-count [`HqaConfig`].
    pub fn hop_count() -> Self {
        Self::default()
    }

    /// Creates a latency-aware [`HqaConfig`] requiring explicit `latency_ns` on every link.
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
                    "lookahead_decay {} must be finite and in [0.0, 1.0]",
                    self.lookahead_decay
                ),
            });
        }
        if !self.lookahead_weight.is_finite() || self.lookahead_weight < 0.0 {
            return Err(ModularRoutingError::InvalidConfig {
                reason: format!(
                    "lookahead_weight {} must be finite and >= 0.0",
                    self.lookahead_weight
                ),
            });
        }
        if !self.congestion_penalty.is_finite() || self.congestion_penalty < 0.0 {
            return Err(ModularRoutingError::InvalidConfig {
                reason: format!(
                    "congestion_penalty {} must be finite and >= 0.0",
                    self.congestion_penalty
                ),
            });
        }
        Ok(())
    }
}

/// Precomputed all-pairs distances over the modular core graph.
pub(crate) struct CoreDistances {
    pub(crate) core_ids: Vec<CoreId>,
    pub(crate) capacities: Vec<usize>,
    /// Fixed-point `i64` migration cost used inside the exact Hungarian solver.
    pub(crate) cost_i64: Vec<Vec<i64>>,
    /// Hop count along the selected shortest path (`cost_model`-dependent).
    pub(crate) hops: Vec<Vec<usize>>,
    /// Total latency in nanoseconds along the selected shortest path (`None` if unknown).
    pub(crate) latency_ns: Vec<Vec<Option<f64>>>,
    /// Unit scale factor converting 1 logical cost unit (1 hop or 1 ns) to `i64` fixed-point.
    pub(crate) unit_scale: f64,
}

impl CoreDistances {
    pub(crate) fn build(
        modular: &ModularTopology,
        cost_model: HqaCostModel,
    ) -> Result<Self, ModularRoutingError> {
        let core_ids: Vec<CoreId> = modular.cores.keys().copied().collect();
        let m = core_ids.len();
        let mut core_index = BTreeMap::new();
        let mut capacities = Vec::with_capacity(m);
        for (idx, &cid) in core_ids.iter().enumerate() {
            core_index.insert(cid, idx);
            capacities.push(modular.cores[&cid].compute_qubits.len());
        }

        // Strict Explicit Unknown guard for LatencyAware mode.
        if cost_model == HqaCostModel::LatencyAware {
            for link in modular.links.values() {
                if link.latency_ns.is_none() {
                    return Err(ModularRoutingError::MissingLinkLatency { link_id: link.id });
                }
            }
        }

        // Build deterministic adjacency list: (neighbor_idx, latency_ns_opt, capacity).
        let mut adj: Vec<Vec<(usize, Option<f64>)>> = vec![Vec::new(); m];
        for link in modular.links.values() {
            let a = core_index[&link.core_a];
            let b = core_index[&link.core_b];
            adj[a].push((b, link.latency_ns));
            adj[b].push((a, link.latency_ns));
        }

        let unit_scale = 1_000.0_f64;
        let mut cost_i64 = vec![vec![0_i64; m]; m];
        let mut hops = vec![vec![0_usize; m]; m];
        let mut latency_ns: Vec<Vec<Option<f64>>> = vec![vec![None; m]; m];

        for src in 0..m {
            match cost_model {
                HqaCostModel::HopCount => {
                    let mut dist: Vec<Option<usize>> = vec![None; m];
                    let mut lat_acc: Vec<Option<f64>> = vec![None; m];
                    dist[src] = Some(0);
                    lat_acc[src] = Some(0.0);
                    let mut q = VecDeque::new();
                    q.push_back(src);
                    while let Some(u) = q.pop_front() {
                        let d = dist[u].unwrap();
                        let l_u = lat_acc[u];
                        for &(v, edge_lat) in &adj[u] {
                            if dist[v].is_none() {
                                dist[v] = Some(d + 1);
                                lat_acc[v] = match (l_u, edge_lat) {
                                    (Some(a), Some(b)) => Some(a + b),
                                    _ => None,
                                };
                                q.push_back(v);
                            }
                        }
                    }
                    for dst in 0..m {
                        let Some(d) = dist[dst] else {
                            return Err(ModularRoutingError::DisconnectedCoreTopology {
                                core_a: core_ids[src],
                                core_b: core_ids[dst],
                            });
                        };
                        hops[src][dst] = d;
                        latency_ns[src][dst] = lat_acc[dst];
                        cost_i64[src][dst] = (d as i64).saturating_mul(unit_scale as i64);
                    }
                }
                HqaCostModel::LatencyAware => {
                    // Dijkstra over integer picoseconds (1 ns = 1000 ps) for exact tie-breaking.
                    let mut dist_ps: Vec<Option<i64>> = vec![None; m];
                    let mut dist_hops: Vec<usize> = vec![usize::MAX; m];
                    let mut dist_ns: Vec<f64> = vec![f64::INFINITY; m];
                    let mut heap: BinaryHeap<Reverse<(i64, usize, usize)>> = BinaryHeap::new();

                    dist_ps[src] = Some(0);
                    dist_hops[src] = 0;
                    dist_ns[src] = 0.0;
                    heap.push(Reverse((0, 0, src)));

                    while let Some(Reverse((d_ps, h, u))) = heap.pop() {
                        if dist_ps[u] != Some(d_ps) || dist_hops[u] != h {
                            continue;
                        }
                        for &(v, edge_lat) in &adj[u] {
                            let e_ns = edge_lat.expect("validated above");
                            let scaled = e_ns * unit_scale;
                            if !scaled.is_finite() || scaled > (i64::MAX / 16) as f64 {
                                return Err(ModularRoutingError::InvalidCostMatrix {
                                    reason: format!(
                                        "link latency_ns {e_ns} overflows fixed-point scaling"
                                    ),
                                });
                            }
                            let e_ps = scaled.round() as i64;
                            let cand_ps = d_ps.saturating_add(e_ps);
                            let cand_h = h + 1;
                            let better = match dist_ps[v] {
                                None => true,
                                Some(prev_ps) => {
                                    cand_ps < prev_ps
                                        || (cand_ps == prev_ps && cand_h < dist_hops[v])
                                }
                            };
                            if better {
                                dist_ps[v] = Some(cand_ps);
                                dist_hops[v] = cand_h;
                                dist_ns[v] = dist_ns[u] + e_ns;
                                heap.push(Reverse((cand_ps, cand_h, v)));
                            }
                        }
                    }

                    for dst in 0..m {
                        let Some(d_ps) = dist_ps[dst] else {
                            return Err(ModularRoutingError::DisconnectedCoreTopology {
                                core_a: core_ids[src],
                                core_b: core_ids[dst],
                            });
                        };
                        hops[src][dst] = dist_hops[dst];
                        latency_ns[src][dst] = Some(dist_ns[dst]);
                        cost_i64[src][dst] = d_ps;
                    }
                }
            }
        }

        Ok(Self {
            core_ids,
            capacities,
            cost_i64,
            hops,
            latency_ns,
            unit_scale,
        })
    }

    #[inline]
    pub(crate) fn num_cores(&self) -> usize {
        self.core_ids.len()
    }

    #[inline]
    pub(crate) fn total_compute_capacity(&self) -> usize {
        self.capacities.iter().sum()
    }

    #[inline]
    pub(crate) fn total_pair_capacity(&self) -> usize {
        self.capacities.iter().map(|&c| c / 2).sum()
    }

    #[inline]
    pub(crate) fn max_core_capacity(&self) -> usize {
        self.capacities.iter().copied().max().unwrap_or(0)
    }
}

/// Hungarian Qubit Assignment (`HQA`) multi-core circuit partitioner (`ADR-0013`).
#[derive(Debug, Default)]
pub struct HqaPartitioner;

impl HqaPartitioner {
    /// Partitions `circuit` across the cores of `target` using exact `O(k^3)` Hungarian
    /// assignment at every time slice.
    ///
    /// # Errors
    /// - [`ModularRoutingError::NotModularTarget`] if `target.modular_topology()` is `None`.
    /// - [`ModularRoutingError::UnsupportedControlFlow`] if `circuit` contains `ControlFlow`.
    /// - [`ModularRoutingError::InsufficientCoreCapacity`] if logical width exceeds total
    ///   compute capacity, or any 2Q gate exists when no core has `>= 2` compute qubits.
    /// - [`ModularRoutingError::DisconnectedCoreTopology`] if cores are unreachable via links.
    /// - [`ModularRoutingError::MissingLinkLatency`] if `LatencyAware` mode lacks link latencies.
    pub fn partition(
        circuit: &Circuit,
        target: &Target,
        config: &HqaConfig,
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

        // First slice without cap to check whether any 2Q gate exists.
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

        // Empty circuit or 0-qubit circuit: return trivial valid plan.
        if num_logical == 0 || slices_ir.is_empty() {
            let initial_assignment: BTreeMap<LogicalQubitId, CoreId> = (0..num_logical)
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

        // Build lookahead initial assignment (seed for slice 0).
        let mut prev_owner = build_initial_assignment(num_logical, &slices_ir, &dists, config);

        let mut slice_assignments: Vec<SliceAssignment> = Vec::with_capacity(slices_ir.len());
        let mut all_transfers: Vec<InterCoreTransfer> = Vec::new();
        let mut total_epr_pairs = 0usize;
        let mut total_latency_opt: Option<f64> = Some(0.0);

        for t in 0..slices_ir.len() {
            let is_first = t == 0;
            let next_owner = assign_slice(t, &slices_ir, &prev_owner, &dists, config, is_first)?;

            // Enforce hard invariants before recording.
            verify_slice_invariants(&slices_ir[t], &next_owner, &dists)?;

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

            let assignment_map: BTreeMap<LogicalQubitId, CoreId> = next_owner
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

/// Computes an affinity-ordered initial placement respecting compute capacities.
pub(crate) fn build_initial_assignment(
    num_logical: usize,
    slices: &[CircuitSlice],
    dists: &CoreDistances,
    config: &HqaConfig,
) -> Vec<usize> {
    let window = config.lookahead_window.max(1).min(slices.len());
    let mut adj: Vec<BTreeMap<usize, f64>> = vec![BTreeMap::new(); num_logical];
    let mut total_w: Vec<f64> = vec![0.0; num_logical];

    for (t, slice) in slices.iter().take(window).enumerate() {
        let w = config.lookahead_decay.powi(t as i32);
        for &(_, q0, q1) in &slice.two_qubit_gates {
            let u = q0.0;
            let v = q1.0;
            *adj[u].entry(v).or_insert(0.0) += w;
            *adj[v].entry(u).or_insert(0.0) += w;
            total_w[u] += w;
            total_w[v] += w;
        }
    }

    // Prim-style frontier growth: always pick the unplaced qubit with highest affinity to
    // already-placed qubits (falling back to highest total lookahead weight, then lowest ID).
    let m = dists.num_cores();
    let mut used = vec![0_usize; m];
    let mut owner: Vec<Option<usize>> = vec![None; num_logical];
    let mut placed_affinity: Vec<f64> = vec![0.0; num_logical];
    let mut placed = vec![false; num_logical];

    for _ in 0..num_logical {
        let mut chosen_q = 0_usize;
        let mut best_key = (-1.0_f64, -1.0_f64, usize::MAX);
        for q in 0..num_logical {
            if placed[q] {
                continue;
            }
            let key = (placed_affinity[q], total_w[q], q);
            if key.0 > best_key.0
                || (key.0 == best_key.0 && key.1 > best_key.1)
                || (key.0 == best_key.0 && key.1 == best_key.1 && key.2 < best_key.2)
            {
                best_key = key;
                chosen_q = q;
            }
        }
        let q = chosen_q;
        placed[q] = true;

        let mut best_core = 0_usize;
        let mut best_cost = i128::MAX;
        for (c, &u) in used.iter().enumerate().take(m) {
            if u >= dists.capacities[c] {
                continue;
            }
            let mut cost = 0_i128;
            for (&partner, &w) in &adj[q] {
                if let Some(pc) = owner[partner] {
                    cost += (w * (dists.cost_i64[c][pc] as f64)).round() as i128;
                }
            }
            // Prefer keeping connected components packed onto the lowest-ID core with room.
            if cost < best_cost {
                best_cost = cost;
                best_core = c;
            }
        }
        owner[q] = Some(best_core);
        used[best_core] += 1;

        for (&partner, &w) in &adj[q] {
            if !placed[partner] {
                placed_affinity[partner] += w;
            }
        }
    }

    owner.into_iter().map(|o| o.unwrap_or(0)).collect()
}

/// Computes lookahead attraction penalty for placing `qubit` in `core_idx` given `current_owner`
/// (scaled to `i64` fixed-point matching `dists.cost_i64`).
fn lookahead_cost_i64(
    qubit: usize,
    core_idx: usize,
    slice_idx: usize,
    slices: &[CircuitSlice],
    current_owner: &[usize],
    dists: &CoreDistances,
    config: &HqaConfig,
) -> i64 {
    if config.lookahead_window == 0 || config.lookahead_weight == 0.0 {
        return 0;
    }
    let end = (slice_idx + 1 + config.lookahead_window).min(slices.len());
    let mut acc = 0.0_f64;
    for (offset, slice) in slices[(slice_idx + 1)..end].iter().enumerate() {
        let decay = config.lookahead_decay.powi((offset + 1) as i32);
        for &(_, q0, q1) in &slice.two_qubit_gates {
            let partner = if q0.0 == qubit {
                Some(q1.0)
            } else if q1.0 == qubit {
                Some(q0.0)
            } else {
                None
            };
            if let Some(p) = partner {
                let pc = current_owner[p];
                if pc != core_idx {
                    acc += decay * (dists.cost_i64[core_idx][pc] as f64);
                }
            }
        }
    }
    (acc * config.lookahead_weight).round() as i64
}

/// Runs exact Hungarian assignment for a single slice while guaranteeing feasibility,
/// capacity compliance, and 2Q co-location.
pub(crate) fn assign_slice(
    slice_idx: usize,
    slices: &[CircuitSlice],
    prev_owner: &[usize],
    dists: &CoreDistances,
    config: &HqaConfig,
    is_first: bool,
) -> Result<Vec<usize>, ModularRoutingError> {
    let slice = &slices[slice_idx];
    let n = prev_owner.len();
    let m = dists.num_cores();

    let mut is_in_2q = vec![false; n];
    let mut pairs_to_assign: Vec<(usize, usize)> = Vec::new();
    let mut colocated_used = vec![0_usize; m];

    for &(_, q0, q1) in &slice.two_qubit_gates {
        let u = q0.0;
        let v = q1.0;
        is_in_2q[u] = true;
        is_in_2q[v] = true;
        if prev_owner[u] == prev_owner[v] {
            colocated_used[prev_owner[u]] += 2;
        } else {
            pairs_to_assign.push((u, v));
        }
    }

    // If no cross-core 2Q gates exist, keep previous assignment verbatim.
    if pairs_to_assign.is_empty() {
        return Ok(prev_owner.to_vec());
    }

    // Start with all idle qubits pinned to their previous core.
    let mut next_owner = prev_owner.to_vec();
    let mut idle_per_core: Vec<Vec<usize>> = vec![Vec::new(); m];
    for q in 0..n {
        if !is_in_2q[q] {
            idle_per_core[prev_owner[q]].push(q);
        }
    }

    let mut fixed_used = vec![0_usize; m];
    for c in 0..m {
        fixed_used[c] = colocated_used[c] + idle_per_core[c].len();
    }

    // Release idle qubits that sit in cores participating in `pairs_to_assign` (or adjacent
    // odd-free cores) so Hungarian can co-locate each pair locally instead of evicting to a
    // distant core.
    let mut pair_home_cores = vec![false; m];
    for &(u, v) in &pairs_to_assign {
        pair_home_cores[prev_owner[u]] = true;
        pair_home_cores[prev_owner[v]] = true;
    }

    let mut released_idle: Vec<usize> = Vec::new();
    // First release idle qubits from odd-free cores that already hold a cross-core pair operand.
    for c in 0..m {
        if pair_home_cores[c] && (dists.capacities[c] - fixed_used[c]) % 2 == 1 {
            if let Some(q) = idle_per_core[c].pop() {
                fixed_used[c] -= 1;
                released_idle.push(q);
            }
        }
    }

    let count_pair_slots =
        |used: &[usize]| -> usize { (0..m).map(|c| (dists.capacities[c] - used[c]) / 2).sum() };

    while count_pair_slots(&fixed_used) < pairs_to_assign.len() {
        // Choose an odd-free core with an idle qubit closest to any active pair operand.
        let mut chosen_core: Option<usize> = None;
        let mut best_dist = i64::MAX;
        for c in 0..m {
            if !idle_per_core[c].is_empty() && (dists.capacities[c] - fixed_used[c]) % 2 == 1 {
                let d_min = pairs_to_assign
                    .iter()
                    .map(|&(u, v)| {
                        dists.cost_i64[prev_owner[u]][c].min(dists.cost_i64[prev_owner[v]][c])
                    })
                    .min()
                    .unwrap_or(0);
                if d_min < best_dist {
                    best_dist = d_min;
                    chosen_core = Some(c);
                }
            }
        }
        if chosen_core.is_none() {
            for (c, idle_qs) in idle_per_core.iter().enumerate() {
                if !idle_qs.is_empty() {
                    chosen_core = Some(c);
                    break;
                }
            }
        }
        let Some(c) = chosen_core else {
            return Err(ModularRoutingError::InsufficientCoreCapacity {
                logical_qubits: n,
                total_compute_capacity: dists.total_compute_capacity(),
                detail: format!(
                    "slice {slice_idx} requires {} simultaneous 2Q pairs; core pair slots exhausted",
                    pairs_to_assign.len()
                ),
            });
        };
        // Deterministically release highest-ID idle qubit (lowest priority tie-break).
        let q = idle_per_core[c].pop().expect("non-empty");
        fixed_used[c] -= 1;
        released_idle.push(q);
    }

    // Build pair-slot columns across cores.
    let mut pair_slot_cores: Vec<usize> = Vec::new();
    let mut pair_slot_ord_in_core: Vec<usize> = Vec::new();
    for (c, &used) in fixed_used.iter().enumerate() {
        let avail_pairs = (dists.capacities[c] - used) / 2;
        for ord in 0..avail_pairs {
            pair_slot_cores.push(c);
            pair_slot_ord_in_core.push(ord);
        }
    }

    let rows = pairs_to_assign.len();
    let cols = pair_slot_cores.len();
    let cong_scaled = (config.congestion_penalty * dists.unit_scale).round() as i64;
    let mut cost_matrix = vec![0_i64; rows * cols];

    for (r, &(u, v)) in pairs_to_assign.iter().enumerate() {
        for col in 0..cols {
            let c = pair_slot_cores[col];
            let move_cost = if is_first {
                0_i64
            } else {
                dists.cost_i64[prev_owner[u]][c].saturating_add(dists.cost_i64[prev_owner[v]][c])
            };
            let la = lookahead_cost_i64(u, c, slice_idx, slices, prev_owner, dists, config)
                .saturating_add(lookahead_cost_i64(
                    v, c, slice_idx, slices, prev_owner, dists, config,
                ));
            let cong = cong_scaled.saturating_mul(pair_slot_ord_in_core[col] as i64);
            cost_matrix[r * cols + col] = move_cost.saturating_add(la).saturating_add(cong);
        }
    }

    let pair_assign = solve_hungarian(&cost_matrix, rows, cols)?;
    for (r, &col) in pair_assign.iter().enumerate() {
        let c = pair_slot_cores[col];
        let (u, v) = pairs_to_assign[r];
        next_owner[u] = c;
        next_owner[v] = c;
        fixed_used[c] += 2;
    }

    // Re-assign any released idle qubits onto remaining single-qubit slots via exact Hungarian.
    if !released_idle.is_empty() {
        released_idle.sort_unstable();
        let mut single_slot_cores: Vec<usize> = Vec::new();
        for (c, &used) in fixed_used.iter().enumerate() {
            let avail = dists.capacities[c] - used;
            for _ in 0..avail {
                single_slot_cores.push(c);
            }
        }
        let r_idle = released_idle.len();
        let c_idle = single_slot_cores.len();
        let mut idle_cost = vec![0_i64; r_idle * c_idle];
        for (r, &q) in released_idle.iter().enumerate() {
            for (col, &c) in single_slot_cores.iter().enumerate() {
                let move_cost = if is_first {
                    0_i64
                } else {
                    dists.cost_i64[prev_owner[q]][c]
                };
                let la = lookahead_cost_i64(q, c, slice_idx, slices, &next_owner, dists, config);
                idle_cost[r * c_idle + col] = move_cost.saturating_add(la);
            }
        }
        let idle_assign = solve_hungarian(&idle_cost, r_idle, c_idle)?;
        for (r, &col) in idle_assign.iter().enumerate() {
            let q = released_idle[r];
            next_owner[q] = single_slot_cores[col];
        }
    }

    Ok(next_owner)
}

fn verify_slice_invariants(
    slice: &CircuitSlice,
    owner: &[usize],
    dists: &CoreDistances,
) -> Result<(), ModularRoutingError> {
    let mut used = vec![0_usize; dists.num_cores()];
    for &c in owner {
        used[c] += 1;
        if used[c] > dists.capacities[c] {
            return Err(ModularRoutingError::InsufficientCoreCapacity {
                logical_qubits: owner.len(),
                total_compute_capacity: dists.total_compute_capacity(),
                detail: format!(
                    "internal invariant error: core {} exceeded capacity {} in slice {}",
                    dists.core_ids[c], dists.capacities[c], slice.index
                ),
            });
        }
    }
    for &(_, q0, q1) in &slice.two_qubit_gates {
        if owner[q0.0] != owner[q1.0] {
            return Err(ModularRoutingError::InvalidConfig {
                reason: format!(
                    "internal invariant error: 2Q gate ({q0}, {q1}) not co-located in slice {}",
                    slice.index
                ),
            });
        }
    }
    Ok(())
}
