//! Physical topology distances and shortest path computation for placement.
//!
//! Computes all-pairs shortest path distance matrices on physical coupling graphs
//! using breadth-first search (BFS), treating physical coupling edges as undirected
//! communication channels.

use std::cmp::Ordering;
use std::collections::{BTreeSet, BinaryHeap, HashMap, VecDeque};

use thiserror::Error;

use crate::target::connectivity::{CouplingGraph, OperationConnectivity};
use crate::target::model::Target;
use crate::target::operation::{PhysicalQubitId, TargetOpId};

/// All-pairs shortest path distance matrix and connectivity metrics for a target topology.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TopologyDistances {
    num_qubits: usize,
    /// Distance matrix stored as a flattened vector `distances[u * num_qubits + v]`.
    /// `None` indicates disconnected / unreachable physical qubits.
    distances: Vec<Option<usize>>,
    /// Undirected adjacency list: physical qubit -> sorted set of physical neighbors.
    adjacency: Vec<Vec<PhysicalQubitId>>,
}

impl TopologyDistances {
    /// Computes the all-pairs shortest paths from a target's [`CouplingGraph`].
    pub fn from_coupling_graph(coupling: &CouplingGraph) -> Self {
        let n = coupling.num_qubits;
        let mut adj_sets: Vec<BTreeSet<PhysicalQubitId>> = vec![BTreeSet::new(); n];

        // Treat edges as undirected for physical communication distances
        for &(u, v) in &coupling.edges {
            if u.index() < n && v.index() < n && u != v {
                adj_sets[u.index()].insert(v);
                adj_sets[v.index()].insert(u);
            }
        }

        let adjacency: Vec<Vec<PhysicalQubitId>> = adj_sets
            .into_iter()
            .map(|set| set.into_iter().collect())
            .collect();

        let mut distances = vec![None; n * n];

        // Run BFS from each physical qubit
        for src_idx in 0..n {
            let src = PhysicalQubitId::new(src_idx as u32);
            let mut queue = VecDeque::new();
            distances[src_idx * n + src_idx] = Some(0);
            queue.push_back((src, 0));

            while let Some((curr, d)) = queue.pop_front() {
                for &neighbor in &adjacency[curr.index()] {
                    let n_idx = neighbor.index();
                    let target_slot = src_idx * n + n_idx;
                    if distances[target_slot].is_none() {
                        distances[target_slot] = Some(d + 1);
                        queue.push_back((neighbor, d + 1));
                    }
                }
            }
        }

        Self {
            num_qubits: n,
            distances,
            adjacency,
        }
    }

    /// Returns the total number of physical qubits in this topology.
    #[inline]
    pub fn num_qubits(&self) -> usize {
        self.num_qubits
    }

    /// Returns the internal flattened distance slice (`u * num_qubits + v`).
    #[inline]
    pub(crate) fn raw_distances(&self) -> &[Option<usize>] {
        &self.distances
    }

    /// Returns the shortest path distance in edge hops between two physical qubits.
    ///
    /// Returns `Some(0)` if `p1 == p2`.
    /// Returns `None` if `p1` and `p2` belong to disconnected components,
    /// or if either qubit index is out of bounds.
    #[inline]
    pub fn distance(&self, p1: PhysicalQubitId, p2: PhysicalQubitId) -> Option<usize> {
        let i = p1.index();
        let j = p2.index();
        if i < self.num_qubits && j < self.num_qubits {
            self.distances[i * self.num_qubits + j]
        } else {
            None
        }
    }

    /// Returns the shortest path distance between two physical qubits, or a default penalty
    /// if they are disconnected or out of bounds.
    #[inline]
    pub fn distance_or(&self, p1: PhysicalQubitId, p2: PhysicalQubitId, penalty: usize) -> usize {
        self.distance(p1, p2).unwrap_or(penalty)
    }

    /// Returns the standard penalty distance applied when physical qubits are in disconnected components.
    ///
    /// # Mathematical Justification
    /// In an undirected hardware coupling graph with $N$ physical qubits, the maximum possible
    /// finite shortest-path distance (graph diameter) in any connected component is at most $N - 1$.
    /// To ensure that any disconnected physical qubit pair is penalized strictly more than any
    /// physically reachable path—regardless of circuit size or layer depth—the penalty is defined as:
    ///
    /// $$\text{penalty} = \max(N, 1) \times 1000$$
    ///
    /// Because $\text{penalty} \gg N - 1$, any candidate layout or placement containing even a single
    /// disconnected interaction incurs an insurmountable penalty, preventing unreachable configurations
    /// from being evaluated as attractive or competitive compared to connected physical routing paths.
    #[inline]
    pub fn disconnected_penalty(&self) -> usize {
        self.num_qubits.max(1) * 1000
    }

    /// Returns the undirected degree (number of physical neighbors) of `qubit`.
    #[inline]
    pub fn degree(&self, qubit: PhysicalQubitId) -> usize {
        if qubit.index() < self.num_qubits {
            self.adjacency[qubit.index()].len()
        } else {
            0
        }
    }

    /// Returns the neighbors of `qubit`.
    #[inline]
    pub fn neighbors(&self, qubit: PhysicalQubitId) -> &[PhysicalQubitId] {
        if qubit.index() < self.num_qubits {
            &self.adjacency[qubit.index()]
        } else {
            &[]
        }
    }

    /// Returns whether the physical topology is fully connected.
    pub fn is_connected(&self) -> bool {
        if self.num_qubits <= 1 {
            return true;
        }
        for i in 0..self.num_qubits {
            for j in 0..self.num_qubits {
                if self.distances[i * self.num_qubits + j].is_none() {
                    return false;
                }
            }
        }
        true
    }

    /// Returns the maximum finite distance between any two reachable physical qubits.
    pub fn diameter(&self) -> usize {
        let mut max_d = 0;
        for &d in &self.distances {
            if let Some(hops) = d {
                if hops > max_d {
                    max_d = hops;
                }
            }
        }
        max_d
    }

    /// Returns a list of all physical qubits sorted by degree descending,
    /// with ties broken deterministically by physical qubit ID ascending.
    pub fn qubits_by_degree_descending(&self) -> Vec<PhysicalQubitId> {
        let mut qubits: Vec<PhysicalQubitId> = (0..self.num_qubits as u32)
            .map(PhysicalQubitId::new)
            .collect();
        qubits.sort_by(|&a, &b| {
            let deg_a = self.degree(a);
            let deg_b = self.degree(b);
            deg_b.cmp(&deg_a).then_with(|| a.cmp(&b))
        });
        qubits
    }
}

/// Errors returned when constructing a [`LogInfidelityDistanceMatrix`].
#[derive(Clone, Debug, PartialEq, Error)]
pub enum FidelityDistanceError {
    /// Target has no attached calibration database (`target.calibration.is_none()`).
    #[error("target '{target}' has no calibration data; cannot compute log-infidelity distances")]
    MissingCalibration {
        /// Target device name.
        target: String,
    },
    /// Invalid configuration parameter (e.g., negative or non-finite crosstalk penalty).
    #[error("invalid fidelity distance parameter: {0}")]
    InvalidParameter(String),
}

/// Deterministic min-heap state ordered by `(cost, hops, node)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DijkstraState {
    cost_bits: u64,
    hops: u32,
    node: u32,
}

impl DijkstraState {
    #[inline]
    fn new(cost: f64, hops: u32, node: u32) -> Self {
        let norm = if cost == 0.0 { 0.0 } else { cost };
        Self {
            cost_bits: norm.to_bits(),
            hops,
            node,
        }
    }
}

impl Ord for DijkstraState {
    #[inline]
    fn cmp(&self, other: &Self) -> Ordering {
        // Non-negative finite IEEE-754 f64 values compare identically via to_bits().
        // Reverse ordering turns BinaryHeap into a deterministic min-heap.
        other
            .cost_bits
            .cmp(&self.cost_bits)
            .then_with(|| other.hops.cmp(&self.hops))
            .then_with(|| other.node.cmp(&self.node))
    }
}

impl PartialOrd for DijkstraState {
    #[inline]
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Flat all-pairs log-infidelity shortest-path distance matrix (ADR-0010).
///
/// Edge weights model SWAP routing infidelity:
/// - Native `"swap"` calibration if present: $w(u, v) = -\ln(1 - \epsilon_{\text{swap}}(u, v))$.
/// - Otherwise native 2Q entangler (`cx`, `cz`, `rzz`, or first calibrated 2Q op):
///   $w(u, v) = -3 \ln(1 - \epsilon_{\text{2Q}}(u, v))$.
/// - Optional additive static ZZ crosstalk penalty (`crosstalk_penalty_per_hz * |zz_hz|`,
///   defaulting to `0.0` when unconfigured or absent).
///
/// Unusable edges (`eps >= 1.0`, negative, non-finite, or missing calibration) are treated
/// as unreachable (`f64::INFINITY`), never coerced to `0.0`.
#[derive(Clone, Debug, PartialEq)]
pub struct LogInfidelityDistanceMatrix {
    num_qubits: usize,
    /// Row-major `n * n` shortest log-infidelity distances (`f64::INFINITY` if unreachable).
    distances: Vec<f64>,
    /// Row-major `n * n` hop counts along the optimal path (`u32::MAX` if unreachable).
    hops: Vec<u32>,
    /// Row-major `n * n` direct physical edge SWAP log-infidelity weight (`f64::INFINITY` if not a usable direct edge).
    direct_edge_weights: Vec<f64>,
    /// Optional additive crosstalk penalty applied per Hz of `|zz_crosstalk_hz|`.
    crosstalk_penalty_per_hz: f64,
    /// Count of undirected physical edges deemed usable.
    usable_edges: usize,
    /// Count of undirected physical edges marked unusable due to missing/invalid error or `eps >= 1.0`.
    unusable_edges: usize,
}

impl LogInfidelityDistanceMatrix {
    /// Computes the all-pairs log-infidelity distance matrix from a calibrated [`Target`]
    /// using the default zero crosstalk penalty (pure `-3 ln(1 - eps_2Q)` / `-ln(1 - eps_swap)`).
    pub fn compute(target: &Target) -> Result<Self, FidelityDistanceError> {
        Self::compute_with_crosstalk(target, 0.0)
    }

    /// Computes the all-pairs log-infidelity distance matrix with an explicit additive
    /// crosstalk penalty weight (per Hz of `|zz_crosstalk_hz|`).
    pub fn compute_with_crosstalk(
        target: &Target,
        crosstalk_penalty_per_hz: f64,
    ) -> Result<Self, FidelityDistanceError> {
        if !crosstalk_penalty_per_hz.is_finite() || crosstalk_penalty_per_hz < 0.0 {
            return Err(FidelityDistanceError::InvalidParameter(format!(
                "crosstalk_penalty_per_hz must be finite and >= 0.0, got {crosstalk_penalty_per_hz}"
            )));
        }

        let Some(cal) = target.calibration.as_ref() else {
            return Err(FidelityDistanceError::MissingCalibration {
                target: target.name.clone(),
            });
        };

        let n = target.num_qubits;
        let mut usable_edges = 0usize;
        let mut unusable_edges = 0usize;

        let candidate_2q_ops = collect_candidate_2q_ops(target);
        let swap_op = TargetOpId::new("swap");
        let has_native_swap = target.operations.contains_key(&swap_op);

        // Single-op UndirectedTwoQubit fast path: edges are already canonical, unique, and sorted!
        let mut edge_weights: Vec<(usize, usize, f64)> = Vec::with_capacity(n * 2);
        let mut degree = vec![0usize; n];
        let single_undir_fast = if !has_native_swap && candidate_2q_ops.len() == 1 {
            target
                .operations
                .get(&candidate_2q_ops[0])
                .and_then(|desc| match &desc.connectivity {
                    OperationConnectivity::UndirectedTwoQubit { edges } => Some(edges),
                    _ => None,
                })
        } else {
            None
        };

        if let Some(edges) = single_undir_fast {
            let op_name = candidate_2q_ops[0].as_str();
            let mut fast_tuples: Vec<((u32, u32), f64)> = Vec::with_capacity(cal.tuples.len());
            for entry in &cal.tuples {
                if entry.operands.len() == 2 && entry.operation.as_str() == op_name {
                    if let Some(eps) = entry.calibration.error_estimate.and_then(valid_error_prob) {
                        fast_tuples.push(((entry.operands[0].0, entry.operands[1].0), eps));
                    }
                }
            }
            fast_tuples.sort_unstable_by_key(|&(pair, _)| pair);

            let has_crosstalk = crosstalk_penalty_per_hz > 0.0 && !cal.zz_crosstalk_hz.is_empty();
            for &(u, v) in edges {
                let ui = u.index();
                let vi = v.index();
                if ui >= n || vi >= n || ui == vi {
                    continue;
                }
                let mut best: Option<f64> = None;
                for pair in [(u.0, v.0), (v.0, u.0)] {
                    if let Ok(idx) = fast_tuples.binary_search_by_key(&pair, |&(p, _)| p) {
                        let eps = fast_tuples[idx].1;
                        best = Some(match best {
                            Some(prev) => prev.min(eps),
                            None => eps,
                        });
                    }
                }
                let Some(eps) = best else {
                    unusable_edges += 1;
                    continue;
                };
                let mut w = -3.0 * (1.0 - eps).ln();
                if has_crosstalk {
                    if let Some(hz) = cal.zz_crosstalk_hz_value(u, v) {
                        if hz.is_finite() {
                            w += crosstalk_penalty_per_hz * hz.abs();
                        }
                    }
                }
                if !w.is_finite() || w < 0.0 {
                    unusable_edges += 1;
                    continue;
                }
                let norm_w = if w == 0.0 { 0.0 } else { w };
                edge_weights.push((ui, vi, norm_w));
                degree[ui] += 1;
                degree[vi] += 1;
                usable_edges += 1;
            }
        } else {
            // General path for directed, multi-op, native-SWAP, or AllToAll targets.
            let mut undirected: Vec<(usize, usize)> = Vec::with_capacity(n * 2);
            for op in target.operations.values() {
                if !op.is_two_qubit() {
                    continue;
                }
                match &op.connectivity {
                    OperationConnectivity::DirectedTwoQubit { edges }
                    | OperationConnectivity::UndirectedTwoQubit { edges } => {
                        for &(u, v) in edges {
                            let ui = u.index();
                            let vi = v.index();
                            if ui < n && vi < n && ui != vi {
                                undirected.push(if ui < vi { (ui, vi) } else { (vi, ui) });
                            }
                        }
                    }
                    OperationConnectivity::AllToAll => {
                        for i in 0..n {
                            for j in (i + 1)..n {
                                undirected.push((i, j));
                            }
                        }
                    }
                    OperationConnectivity::General { tuples } => {
                        for t in tuples {
                            if t.len() == 2 {
                                let ui = t[0].index();
                                let vi = t[1].index();
                                if ui < n && vi < n && ui != vi {
                                    undirected.push(if ui < vi { (ui, vi) } else { (vi, ui) });
                                }
                            }
                        }
                    }
                    OperationConnectivity::SingleQubit { .. } => {}
                }
            }
            undirected.sort_unstable();
            undirected.dedup();

            let mut map = HashMap::with_capacity(cal.tuples.len());
            for entry in &cal.tuples {
                if entry.operands.len() == 2 {
                    if let Some(eps) = entry.calibration.error_estimate.and_then(valid_error_prob) {
                        if let Some(desc) = target.operations.get(&entry.operation) {
                            if desc.is_valid_operands(&entry.operands) {
                                map.insert(
                                    (
                                        entry.operation.as_str(),
                                        entry.operands[0].0,
                                        entry.operands[1].0,
                                    ),
                                    eps,
                                );
                            }
                        }
                    }
                }
            }

            for (ui, vi) in undirected {
                let u = PhysicalQubitId::new(ui as u32);
                let v = PhysicalQubitId::new(vi as u32);
                let Some(mut w) = compute_edge_log_infidelity_weight(
                    &map,
                    u,
                    v,
                    has_native_swap,
                    &swap_op,
                    &candidate_2q_ops,
                ) else {
                    unusable_edges += 1;
                    continue;
                };
                if crosstalk_penalty_per_hz > 0.0 {
                    if let Some(hz) = cal.zz_crosstalk_hz_value(u, v) {
                        if hz.is_finite() {
                            w += crosstalk_penalty_per_hz * hz.abs();
                        }
                    }
                }
                if !w.is_finite() || w < 0.0 {
                    unusable_edges += 1;
                    continue;
                }
                let norm_w = if w == 0.0 { 0.0 } else { w };
                edge_weights.push((ui, vi, norm_w));
                degree[ui] += 1;
                degree[vi] += 1;
                usable_edges += 1;
            }
        }

        let mut direct_edge_weights = vec![f64::INFINITY; n * n];
        for (ui, vi, w) in &edge_weights {
            direct_edge_weights[ui * n + vi] = *w;
            direct_edge_weights[vi * n + ui] = *w;
        }

        // Build CSR arrays in a single pass with zero per-vertex Vec allocations.
        let mut offsets = Vec::with_capacity(n + 1);
        offsets.push(0usize);
        for &d in &degree {
            offsets.push(offsets.last().copied().unwrap() + d);
        }
        let mut cursor = offsets[..n].to_vec();
        let mut flat_edges: Vec<(u32, f64)> = vec![(0, 0.0); usable_edges * 2];
        for (ui, vi, w) in edge_weights {
            let cu = cursor[ui];
            flat_edges[cu] = (vi as u32, w);
            cursor[ui] = cu + 1;
            let cv = cursor[vi];
            flat_edges[cv] = (ui as u32, w);
            cursor[vi] = cv + 1;
        }

        let mut distances = vec![f64::INFINITY; n * n];
        let mut hops = vec![u32::MAX; n * n];

        if usable_edges <= n * 4 {
            // Fast exact shortest-path solver for sparse hardware graphs (linear/ring/grid/Heavy-Hex):
            // avoids BinaryHeap sift-up/sift-down and branch mispredicts while guaranteeing exact
            // (min_cost, min_hops) optimality for all non-negative finite weights.
            let mut queue: Vec<u32> = Vec::with_capacity(n * 2);
            let mut in_queue_stamp = vec![0u32; n];

            for src in 0..n {
                let row = src * n;
                let stamp = (src as u32) + 1;
                queue.clear();
                distances[row + src] = 0.0;
                hops[row + src] = 0;
                queue.push(src as u32);
                in_queue_stamp[src] = stamp;

                let mut head = 0usize;
                while head < queue.len() {
                    let u = queue[head] as usize;
                    head += 1;
                    in_queue_stamp[u] = 0;

                    let cur_cost = distances[row + u];
                    let next_hops = hops[row + u] + 1;
                    let start = offsets[u];
                    let end = offsets[u + 1];
                    for &(nbr_u32, w) in &flat_edges[start..end] {
                        let nbr = nbr_u32 as usize;
                        let next_cost = cur_cost + w;
                        let idx = row + nbr;
                        let ex_d = distances[idx];
                        let ex_h = hops[idx];
                        if next_cost < ex_d || (next_cost == ex_d && next_hops < ex_h) {
                            distances[idx] = next_cost;
                            hops[idx] = next_hops;
                            if in_queue_stamp[nbr] != stamp {
                                in_queue_stamp[nbr] = stamp;
                                queue.push(nbr_u32);
                            }
                        }
                    }
                }
            }
        } else {
            let mut heap = BinaryHeap::with_capacity(n);
            let mut settled_stamp = vec![0u32; n];

            for src in 0..n {
                let row = src * n;
                if src + 1 == n {
                    distances[row + src] = 0.0;
                    hops[row + src] = 0;
                    break;
                }

                let stamp = (src as u32) + 1;
                let mut remaining_ge_src = n - src;
                heap.clear();
                distances[row + src] = 0.0;
                hops[row + src] = 0;
                heap.push(DijkstraState::new(0.0, 0, src as u32));

                while let Some(state) = heap.pop() {
                    let u = state.node as usize;
                    if settled_stamp[u] == stamp {
                        continue;
                    }
                    settled_stamp[u] = stamp;

                    if u >= src {
                        remaining_ge_src -= 1;
                        if remaining_ge_src == 0 {
                            break;
                        }
                    }

                    let cur_cost = f64::from_bits(state.cost_bits);
                    let start = offsets[u];
                    let end = offsets[u + 1];
                    for &(nbr_u32, w) in &flat_edges[start..end] {
                        let nbr = nbr_u32 as usize;
                        if settled_stamp[nbr] == stamp {
                            continue;
                        }
                        let next_cost = cur_cost + w;
                        let next_hops = state.hops + 1;
                        let idx = row + nbr;
                        let ex_d = distances[idx];
                        let ex_h = hops[idx];
                        if next_cost < ex_d || (next_cost == ex_d && next_hops < ex_h) {
                            distances[idx] = next_cost;
                            hops[idx] = next_hops;
                            heap.push(DijkstraState::new(next_cost, next_hops, nbr_u32));
                        }
                    }
                }
            }

            // Fill symmetric lower triangle strictly from settled upper-triangle entries.
            for src in 0..n {
                let row = src * n;
                for dst in 0..src {
                    let rev = dst * n + src;
                    distances[row + dst] = distances[rev];
                    hops[row + dst] = hops[rev];
                }
            }
        }

        Ok(Self {
            num_qubits: n,
            distances,
            hops,
            direct_edge_weights,
            crosstalk_penalty_per_hz,
            usable_edges,
            unusable_edges,
        })
    }

    /// Returns the number of physical qubits indexed by this matrix.
    #[inline]
    pub fn num_qubits(&self) -> usize {
        self.num_qubits
    }

    /// Returns the raw row-major flat distance slice (`u * num_qubits + v`).
    #[inline]
    pub fn raw_distances(&self) -> &[f64] {
        &self.distances
    }

    /// Returns the additive crosstalk penalty per Hz configured when building this matrix.
    #[inline]
    pub fn crosstalk_penalty_per_hz(&self) -> f64 {
        self.crosstalk_penalty_per_hz
    }

    /// Returns the count of usable undirected edges.
    #[inline]
    pub fn usable_edges(&self) -> usize {
        self.usable_edges
    }

    /// Returns the count of unusable undirected edges (missing/invalid error or `eps >= 1.0`).
    #[inline]
    pub fn unusable_edges(&self) -> usize {
        self.unusable_edges
    }

    /// Returns the minimum log-infidelity distance between physical qubits `p1` and `p2`.
    ///
    /// Returns `0.0` if `p1 == p2`, and `f64::INFINITY` if unreachable or out of bounds.
    #[inline]
    pub fn distance(&self, p1: PhysicalQubitId, p2: PhysicalQubitId) -> f64 {
        let i = p1.index();
        let j = p2.index();
        if i < self.num_qubits && j < self.num_qubits {
            self.distances[i * self.num_qubits + j]
        } else {
            f64::INFINITY
        }
    }

    /// Returns the minimum log-infidelity distance if finite/reachable, else `None`.
    #[inline]
    pub fn distance_opt(&self, p1: PhysicalQubitId, p2: PhysicalQubitId) -> Option<f64> {
        let d = self.distance(p1, p2);
        if d.is_finite() {
            Some(d)
        } else {
            None
        }
    }

    /// Returns the direct physical edge SWAP log-infidelity weight for adjacent edge `(p1, p2)`,
    /// or `f64::INFINITY` if `(p1, p2)` is not a usable calibrated direct coupling edge.
    #[inline]
    pub fn swap_edge_weight(&self, p1: PhysicalQubitId, p2: PhysicalQubitId) -> f64 {
        let i = p1.index();
        let j = p2.index();
        if i < self.num_qubits && j < self.num_qubits {
            self.direct_edge_weights[i * self.num_qubits + j]
        } else {
            f64::INFINITY
        }
    }

    /// Returns the hop count along the optimal log-infidelity path, or `None` if unreachable.
    #[inline]
    pub fn path_hops(&self, p1: PhysicalQubitId, p2: PhysicalQubitId) -> Option<usize> {
        let i = p1.index();
        let j = p2.index();
        if i < self.num_qubits && j < self.num_qubits {
            let h = self.hops[i * self.num_qubits + j];
            if h == u32::MAX {
                None
            } else {
                Some(h as usize)
            }
        } else {
            None
        }
    }
}

fn collect_candidate_2q_ops(target: &Target) -> Vec<TargetOpId> {
    let mut ops = Vec::new();
    for preferred in ["cx", "cz", "rzz", "rxx", "iswap", "ecr"] {
        let id = TargetOpId::new(preferred);
        if target.operations.contains_key(&id) {
            ops.push(id);
        }
    }
    if ops.is_empty() {
        for (id, desc) in &target.operations {
            if desc.is_two_qubit() && id.as_str() != "swap" {
                ops.push(id.clone());
            }
        }
    }
    ops
}

fn valid_error_prob(eps: f64) -> Option<f64> {
    if eps.is_finite() && (0.0..1.0).contains(&eps) {
        Some(eps)
    } else {
        None
    }
}

fn compute_edge_log_infidelity_weight(
    tuple_err_index: &HashMap<(&str, u32, u32), f64>,
    u: PhysicalQubitId,
    v: PhysicalQubitId,
    has_native_swap: bool,
    swap_op: &TargetOpId,
    candidate_2q_ops: &[TargetOpId],
) -> Option<f64> {
    // Prefer native SWAP calibration when explicitly available on this edge.
    if has_native_swap {
        let mut best_swap_eps: Option<f64> = None;
        for pair in [[u, v], [v, u]] {
            if let Some(&eps) = tuple_err_index.get(&(swap_op.as_str(), pair[0].0, pair[1].0)) {
                best_swap_eps = Some(match best_swap_eps {
                    Some(prev) => prev.min(eps),
                    None => eps,
                });
            }
        }
        if let Some(eps) = best_swap_eps {
            return Some(-(1.0 - eps).ln());
        }
    }

    // Otherwise fall back to the first declared 2Q entangler with valid calibration on (u, v) or (v, u).
    for op_id in candidate_2q_ops {
        let mut best_eps: Option<f64> = None;
        for pair in [[u, v], [v, u]] {
            if let Some(&eps) = tuple_err_index.get(&(op_id.as_str(), pair[0].0, pair[1].0)) {
                best_eps = Some(match best_eps {
                    Some(prev) => prev.min(eps),
                    None => eps,
                });
            }
        }
        if let Some(eps) = best_eps {
            return Some(-3.0 * (1.0 - eps).ln());
        }
    }

    None
}
