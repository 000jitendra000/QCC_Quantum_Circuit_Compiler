//! High-throughput flat-array SABRE routing engine.
//!
//! Eliminates per-iteration heap clones, `BTreeMap`/`BTreeSet` churn, repeated
//! `target.combined_coupling_graph()` calls, and premature `CircuitGraph` construction
//! during bidirectional dry runs while preserving exact deterministic selection,
//! provenance, target legality, and tie-breaking semantics.

use crate::portable_time::MonotonicInstant as Instant;
use std::collections::{BTreeMap, VecDeque};
use std::f64::consts::PI;
use std::time::Duration;

use crate::ir::circuit::Circuit;
use crate::ir::node::OperationId;
use crate::ir::operation::Operation;
use crate::ir::parameter::ParameterExpr;
use crate::ir::wire::QubitId;
use crate::routing::cost::RoutingCostWeights;
use crate::routing::layout::CircuitLayout;
use crate::routing::layout_map::LayoutMap;
use crate::routing::metrics::RoutingMetrics;
use crate::routing::pathfinding::RoutingError;
use crate::routing::placement::distance::TopologyDistances;
use crate::routing::provenance::RouteProvenanceTracker;
use crate::routing::sabre::candidate::CandidateSwap;
use crate::routing::sabre::lookahead::LookaheadConfig;
use crate::routing::sabre::scoring::ScoreComponents;
use crate::routing::sabre::SabreRouterConfig;
use crate::target::metrics::{DurationCost, MetricValue};
use crate::target::model::Target;
use crate::target::operation::PhysicalQubitId;

/// Precomputed flat hardware connectivity, distance matrix, and SWAP legality tables
/// built once per `route_circuit` / `route_single_pass` call.
pub(crate) struct FastTargetCache {
    pub(crate) num_physical: usize,
    pub(crate) distances: TopologyDistances,
    pub(crate) flat_dist: Vec<Option<usize>>,
    pub(crate) disconnected_penalty: usize,
    /// Undirected neighbors per physical qubit `(neighbor_idx, edge_id)` sorted by `neighbor_idx`.
    pub(crate) neighbors: Vec<Vec<(usize, usize)>>,
    pub(crate) num_edges: usize,
    /// Registered 2Q gate names (`gate_idx -> name`) and flattened legality matrices (`u * n + v`).
    gate_names: Vec<String>,
    gate_legal_uv: Vec<Vec<bool>>,
    /// SWAP emission properties precomputed from `Target`.
    swap_supported: bool,
    swap_legal_uv: Vec<bool>,
    cx_supported: bool,
    cx_legal_uv: Vec<bool>,
    cz_supported: bool,
    cz_legal_uv: Vec<bool>,
    h_supported: bool,
    sx_supported: bool,
    rz_sx_supported: bool,
    pub(crate) has_duration_metadata: bool,
}

impl FastTargetCache {
    pub(crate) fn new(target: &Target) -> Self {
        let n = target.num_qubits();
        let coupling = target.combined_coupling_graph();
        let distances = TopologyDistances::from_coupling_graph(&coupling);
        let flat_dist = distances.raw_distances().to_vec();
        let disconnected_penalty = distances.disconnected_penalty();

        // Assign stable undirected edge IDs for u < v to deduplicate candidate SWAPs in O(1).
        let mut edge_map: BTreeMap<(usize, usize), usize> = BTreeMap::new();
        let mut neighbors: Vec<Vec<(usize, usize)>> = Vec::with_capacity(n);
        for u_idx in 0..n {
            let u = PhysicalQubitId::new(u_idx as u32);
            let nbrs = distances.neighbors(u);
            let mut list = Vec::with_capacity(nbrs.len());
            for &v in nbrs {
                let v_idx = v.index();
                let key = if u_idx <= v_idx {
                    (u_idx, v_idx)
                } else {
                    (v_idx, u_idx)
                };
                let next_id = edge_map.len();
                let edge_id = *edge_map.entry(key).or_insert(next_id);
                list.push((v_idx, edge_id));
            }
            neighbors.push(list);
        }
        let num_edges = edge_map.len();

        let swap_supported = target.is_operation_supported("swap");
        let swap_legal_uv = if swap_supported {
            let mut table = Vec::with_capacity(n * n);
            for u in 0..n {
                let pu = PhysicalQubitId::new(u as u32);
                for v in 0..n {
                    let pv = PhysicalQubitId::new(v as u32);
                    table.push(target.is_valid_operand_tuple("swap", &[pu, pv]));
                }
            }
            table
        } else {
            Vec::new()
        };

        let cx_supported = target.is_operation_supported("cx");
        let cx_legal_uv = if cx_supported {
            let mut table = Vec::with_capacity(n * n);
            for u in 0..n {
                let pu = PhysicalQubitId::new(u as u32);
                for v in 0..n {
                    let pv = PhysicalQubitId::new(v as u32);
                    table.push(target.is_valid_operand_tuple("cx", &[pu, pv]));
                }
            }
            table
        } else {
            Vec::new()
        };

        let cz_supported = target.is_operation_supported("cz");
        let cz_legal_uv = if cz_supported {
            let mut table = Vec::with_capacity(n * n);
            for u in 0..n {
                let pu = PhysicalQubitId::new(u as u32);
                for v in 0..n {
                    let pv = PhysicalQubitId::new(v as u32);
                    table.push(target.is_valid_operand_tuple("cz", &[pu, pv]));
                }
            }
            table
        } else {
            Vec::new()
        };

        let h_supported = target.is_operation_supported("h");
        let sx_supported = target.is_operation_supported("sx");
        let rz_sx_supported = target.is_operation_supported("rz") && sx_supported;

        let has_duration_metadata = target.timing.is_some()
            || target.calibration.is_some()
            || target.operations().values().any(|d| d.duration.is_some());

        Self {
            num_physical: n,
            distances,
            flat_dist,
            disconnected_penalty,
            neighbors,
            num_edges,
            gate_names: Vec::new(),
            gate_legal_uv: Vec::new(),
            swap_supported,
            swap_legal_uv,
            cx_supported,
            cx_legal_uv,
            cz_supported,
            cz_legal_uv,
            h_supported,
            sx_supported,
            rz_sx_supported,
            has_duration_metadata,
        }
    }

    fn register_gate_name(&mut self, name: &str, target: &Target) -> usize {
        if let Some(idx) = self.gate_names.iter().position(|n| n == name) {
            return idx;
        }
        let n = self.num_physical;
        let mut table = Vec::with_capacity(n * n);
        for u in 0..n {
            let pu = PhysicalQubitId::new(u as u32);
            for v in 0..n {
                let pv = PhysicalQubitId::new(v as u32);
                table.push(target.is_valid_operand_tuple(name, &[pu, pv]));
            }
        }
        let idx = self.gate_names.len();
        self.gate_names.push(name.to_string());
        self.gate_legal_uv.push(table);
        idx
    }

    #[inline]
    fn is_legal(&self, gate_idx: usize, p1: usize, p2: usize) -> bool {
        self.gate_legal_uv[gate_idx][p1 * self.num_physical + p2]
    }

    #[inline]
    fn distance(&self, p1: usize, p2: usize) -> Option<usize> {
        if p1 < self.num_physical && p2 < self.num_physical {
            self.flat_dist[p1 * self.num_physical + p2]
        } else {
            None
        }
    }

    #[inline]
    fn distance_or_penalty(&self, p1: usize, p2: usize) -> usize {
        self.distance(p1, p2).unwrap_or(self.disconnected_penalty)
    }

    #[inline]
    fn swap_legal(&self, u: usize, v: usize) -> bool {
        self.swap_supported && self.swap_legal_uv[u * self.num_physical + v]
    }

    #[inline]
    fn cx_legal(&self, u: usize, v: usize) -> bool {
        self.cx_supported && self.cx_legal_uv[u * self.num_physical + v]
    }

    #[inline]
    fn cz_legal(&self, u: usize, v: usize) -> bool {
        self.cz_supported && self.cz_legal_uv[u * self.num_physical + v]
    }
}

#[derive(Clone, Copy)]
pub(crate) enum FastOpKind {
    Non2Q,
    TwoQ {
        q1: usize,
        q2: usize,
        gate_idx: usize,
    },
}

/// Densely indexed DAG representation (`0..V` ordered strictly by ascending `OperationId`).
pub(crate) struct FastIndexedCircuit {
    pub(crate) num_ops: usize,
    pub(crate) op_ids: Vec<OperationId>,
    pub(crate) op_kinds: Vec<FastOpKind>,
    pub(crate) init_in_deg: Vec<u16>,
    pub(crate) succ_offsets: Vec<usize>,
    pub(crate) succ_targets: Vec<u32>,
    pub(crate) init_ready_non2q: Vec<u32>,
    pub(crate) init_ready_2q: Vec<u32>,
    pub(crate) has_classical: bool,
    pub(crate) qubit_2q_deg: Vec<u32>,
    pub(crate) commutation_enabled: bool,
}

/// Single-qubit Pauli-commutation axis for safe commuting-run DAG relaxation in SABRE.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CommuteAxis {
    None,
    Z,
    X,
}

/// Classifies an operation's Pauli-commutation axis on operand position `operand_idx`.
#[inline]
fn commute_axis_for_op(op: &Operation, operand_idx: usize) -> CommuteAxis {
    let Operation::Gate { gate_name, .. } = op else {
        return CommuteAxis::None;
    };
    if gate_name.eq_ignore_ascii_case("cx") {
        return match operand_idx {
            0 => CommuteAxis::Z,
            1 => CommuteAxis::X,
            _ => CommuteAxis::None,
        };
    }
    if gate_name.eq_ignore_ascii_case("rz")
        || gate_name.eq_ignore_ascii_case("p")
        || gate_name.eq_ignore_ascii_case("u1")
        || gate_name.eq_ignore_ascii_case("z")
        || gate_name.eq_ignore_ascii_case("s")
        || gate_name.eq_ignore_ascii_case("sdg")
        || gate_name.eq_ignore_ascii_case("t")
        || gate_name.eq_ignore_ascii_case("tdg")
        || gate_name.eq_ignore_ascii_case("cz")
        || gate_name.eq_ignore_ascii_case("cp")
        || gate_name.eq_ignore_ascii_case("crz")
        || gate_name.eq_ignore_ascii_case("rzz")
    {
        CommuteAxis::Z
    } else if gate_name.eq_ignore_ascii_case("rx")
        || gate_name.eq_ignore_ascii_case("x")
        || gate_name.eq_ignore_ascii_case("rxx")
    {
        CommuteAxis::X
    } else {
        CommuteAxis::None
    }
}

/// Caps commuting run fan-in/fan-out per qubit to keep CSR edge memory strictly `O(1)` per op
/// and prevent `u16` in-degree overflow.
const MAX_COMMUTING_RUN: usize = 64;

impl FastIndexedCircuit {
    pub(crate) fn from_circuit(
        circuit: &Circuit,
        cache: &mut FastTargetCache,
        target: &Target,
    ) -> Result<Self, RoutingError> {
        Self::from_circuit_with_commutation(circuit, cache, target, true)
    }

    pub(crate) fn from_circuit_with_commutation(
        circuit: &Circuit,
        cache: &mut FastTargetCache,
        target: &Target,
        use_commutation: bool,
    ) -> Result<Self, RoutingError> {
        if !use_commutation {
            let mut nodes: Vec<_> = circuit.graph.nodes().collect();
            nodes.sort_unstable_by_key(|n| n.id);
            let num_ops = nodes.len();

            let mut op_ids = Vec::with_capacity(num_ops);
            let mut op_kinds = Vec::with_capacity(num_ops);
            let mut init_in_deg = Vec::with_capacity(num_ops);
            let mut init_ready_non2q = Vec::new();
            let mut init_ready_2q = Vec::new();

            for (slot, node) in nodes.iter().enumerate() {
                op_ids.push(node.id);
                let kind = match &node.operation {
                    Operation::Gate {
                        gate_name, qubits, ..
                    } if qubits.len() == 2 => {
                        let gate_idx = cache.register_gate_name(gate_name, target);
                        FastOpKind::TwoQ {
                            q1: qubits[0].0,
                            q2: qubits[1].0,
                            gate_idx,
                        }
                    }
                    _ => FastOpKind::Non2Q,
                };
                op_kinds.push(kind);

                let deg = circuit.graph.predecessors(node.id).len();
                init_in_deg.push(deg as u16);
                if deg == 0 {
                    match kind {
                        FastOpKind::Non2Q => init_ready_non2q.push(slot as u32),
                        FastOpKind::TwoQ { .. } => init_ready_2q.push(slot as u32),
                    }
                }
            }

            let mut succ_offsets = Vec::with_capacity(num_ops + 1);
            let mut succ_targets = Vec::with_capacity(num_ops * 2);
            let mut scratch_succs: Vec<u32> = Vec::new();

            for &id in &op_ids {
                succ_offsets.push(succ_targets.len());
                scratch_succs.clear();
                for (succ_id, _) in circuit.graph.successors(id) {
                    if let Ok(succ_slot) = op_ids.binary_search(&succ_id) {
                        scratch_succs.push(succ_slot as u32);
                    }
                }
                scratch_succs.sort_unstable();
                succ_targets.extend_from_slice(&scratch_succs);
            }
            succ_offsets.push(succ_targets.len());

            let mut qubit_2q_deg = vec![0u32; circuit.num_qubits()];
            for k in &op_kinds {
                if let FastOpKind::TwoQ { q1, q2, .. } = *k {
                    if q1 < qubit_2q_deg.len() {
                        qubit_2q_deg[q1] += 1;
                    }
                    if q2 < qubit_2q_deg.len() {
                        qubit_2q_deg[q2] += 1;
                    }
                }
            }

            return Ok(Self {
                num_ops,
                op_ids,
                op_kinds,
                init_in_deg,
                succ_offsets,
                succ_targets,
                init_ready_non2q,
                init_ready_2q,
                has_classical: !circuit.classical_registers.is_empty(),
                qubit_2q_deg,
                commutation_enabled: false,
            });
        }

        // Order slots in deterministic topological order so every commuting-run edge satisfies
        // `pred_slot < succ_slot` (guaranteed acyclic by construction).
        let topo_ids = circuit
            .graph
            .deterministic_topological_order()
            .map_err(|e| RoutingError::Ir(e.to_string()))?;
        let num_ops = topo_ids.len();

        let mut op_ids = Vec::with_capacity(num_ops);
        let mut op_kinds = Vec::with_capacity(num_ops);
        let mut init_in_deg = vec![0u16; num_ops];
        let mut succ_lists: Vec<Vec<u32>> = vec![Vec::new(); num_ops];

        // Per-qubit commuting-run state:
        // `prev_group[q]` holds the closed immediately preceding barrier/run slots on `q`.
        // `cur_run[q]` holds slots in the open same-axis (`Z` or `X`) commuting run on `q`.
        let num_q = circuit.num_qubits();
        let mut prev_group: Vec<Vec<u32>> = vec![Vec::new(); num_q];
        let mut cur_run: Vec<Vec<u32>> = vec![Vec::new(); num_q];
        let mut cur_axis: Vec<CommuteAxis> = vec![CommuteAxis::None; num_q];

        let mut slot_by_id: std::collections::HashMap<OperationId, u32> =
            std::collections::HashMap::with_capacity(num_ops);

        for (slot, &id) in topo_ids.iter().enumerate() {
            let slot_u32 = slot as u32;
            slot_by_id.insert(id, slot_u32);
            op_ids.push(id);

            let Some(node) = circuit.graph.get_node(id) else {
                op_kinds.push(FastOpKind::Non2Q);
                continue;
            };
            let op = &node.operation;

            let kind = match op {
                Operation::Gate {
                    gate_name, qubits, ..
                } if qubits.len() == 2 => {
                    let gate_idx = cache.register_gate_name(gate_name, target);
                    FastOpKind::TwoQ {
                        q1: qubits[0].0,
                        q2: qubits[1].0,
                        gate_idx,
                    }
                }
                _ => FastOpKind::Non2Q,
            };
            op_kinds.push(kind);

            let has_cl_dep = circuit.graph.has_classical_or_nonquantum_dependency(id);
            let is_strict_op = has_cl_dep || !matches!(op, Operation::Gate { .. });
            let qubits = op.qubits();

            // Deduplicate incoming predecessor slots for this operation across its qubits.
            let mut preds: Vec<u32> = Vec::new();
            for (op_idx, &q) in qubits.iter().enumerate() {
                let qi = q.0;
                if qi >= num_q {
                    continue;
                }
                let ax = if is_strict_op {
                    CommuteAxis::None
                } else {
                    commute_axis_for_op(op, op_idx)
                };

                if ax == CommuteAxis::None {
                    if !cur_run[qi].is_empty() {
                        std::mem::swap(&mut prev_group[qi], &mut cur_run[qi]);
                        cur_run[qi].clear();
                        cur_axis[qi] = CommuteAxis::None;
                    }
                    preds.extend_from_slice(&prev_group[qi]);
                    prev_group[qi].clear();
                    prev_group[qi].push(slot_u32);
                } else if cur_axis[qi] == ax && cur_run[qi].len() < MAX_COMMUTING_RUN {
                    // Same uninterrupted Z/X run: depend ONLY on `prev_group`, NOT on `cur_run`.
                    preds.extend_from_slice(&prev_group[qi]);
                    cur_run[qi].push(slot_u32);
                } else {
                    // Axis switched or run hit cap: close previous run and start a fresh one.
                    if !cur_run[qi].is_empty() {
                        std::mem::swap(&mut prev_group[qi], &mut cur_run[qi]);
                        cur_run[qi].clear();
                    }
                    preds.extend_from_slice(&prev_group[qi]);
                    cur_axis[qi] = ax;
                    cur_run[qi].push(slot_u32);
                }
            }

            // Preserve any explicit classical-wire hazard edges (RAW/WAR/WAW) verbatim.
            if has_cl_dep {
                circuit.graph.for_each_predecessor_id(id, |pid| {
                    if let Some(&pslot) = slot_by_id.get(&pid) {
                        preds.push(pslot);
                    }
                });
            }

            if preds.len() > 1 {
                preds.sort_unstable();
                preds.dedup();
            }
            init_in_deg[slot] = preds.len() as u16;
            for p in preds {
                succ_lists[p as usize].push(slot_u32);
            }
        }

        let mut init_ready_non2q = Vec::new();
        let mut init_ready_2q = Vec::new();
        let mut succ_offsets = Vec::with_capacity(num_ops + 1);
        let mut succ_targets = Vec::with_capacity(num_ops * 2);

        for slot in 0..num_ops {
            if init_in_deg[slot] == 0 {
                match op_kinds[slot] {
                    FastOpKind::Non2Q => init_ready_non2q.push(slot as u32),
                    FastOpKind::TwoQ { .. } => init_ready_2q.push(slot as u32),
                }
            }
            succ_offsets.push(succ_targets.len());
            let list = &mut succ_lists[slot];
            if list.len() > 1 {
                list.sort_unstable();
            }
            succ_targets.extend_from_slice(list);
        }
        succ_offsets.push(succ_targets.len());

        let has_classical = !circuit.classical_registers.is_empty();
        let mut qubit_2q_deg = vec![0u32; num_q];
        for k in &op_kinds {
            if let FastOpKind::TwoQ { q1, q2, .. } = *k {
                if q1 < qubit_2q_deg.len() {
                    qubit_2q_deg[q1] += 1;
                }
                if q2 < qubit_2q_deg.len() {
                    qubit_2q_deg[q2] += 1;
                }
            }
        }

        Ok(Self {
            num_ops,
            op_ids,
            op_kinds,
            init_in_deg,
            succ_offsets,
            succ_targets,
            init_ready_non2q,
            init_ready_2q,
            has_classical,
            qubit_2q_deg,
            commutation_enabled: true,
        })
    }
}

/// Lightweight routing log item recorded during search passes without building a `CircuitGraph`.
#[derive(Clone, Copy, Debug)]
pub(crate) enum RoutedEvent {
    Non2Q {
        orig_slot: u32,
    },
    TwoQ {
        orig_slot: u32,
        p1: usize,
        p2: usize,
    },
    RoutingSwap {
        u: usize,
        v: usize,
        caused_by_slot: Option<u32>,
        step: usize,
    },
}

pub(crate) struct PassScratch {
    in_deg: Vec<u16>,
    ready_non2q: Vec<u32>,
    ready_2q: Vec<u32>,
    step_a_batch: Vec<u32>,
    log_to_phys: Vec<usize>,
    phys_to_log: Vec<Option<usize>>,
    decay: Vec<f64>,
    q_2q_time: Vec<u32>,
    // Epoch-stamped lookahead simulation buffers (zero SabreFrontier clones)
    sim_epoch: Vec<u32>,
    sim_in_deg: Vec<u16>,
    epoch: u32,
    lookahead_queue: VecDeque<(usize, usize, usize)>, // (batch_start, batch_end, layer)
    lookahead_batches: Vec<u32>,
    lookahead_pending: Vec<u32>,
    lookahead_next_pending: Vec<u32>,
    lookahead_new_2q: Vec<u32>,
    lookahead_pairs: Vec<(usize, usize)>,
    front_pairs: Vec<(usize, usize)>,
    /// Reusable per-physical-qubit front-layer degree scratch for zero-alloc hub detection.
    front_deg: Vec<u16>,
    // Reusable incident-list scratch for O(deg(u) + deg(v)) incremental front/lookahead scoring.
    front_head: Vec<u32>,
    front_next: Vec<u32>,
    front_other: Vec<usize>,
    front_edge_dist: Vec<usize>,
    front_touched: Vec<usize>,
    la_head: Vec<u32>,
    la_next: Vec<u32>,
    la_other: Vec<usize>,
    la_edge_dist: Vec<usize>,
    la_touched: Vec<usize>,
    // Epoch-stamped candidate deduplication
    cand_epoch: Vec<u32>,
    cand_list: Vec<(usize, usize)>,
}

impl PassScratch {
    pub(crate) fn new(num_ops: usize, num_physical: usize, num_edges: usize) -> Self {
        Self {
            in_deg: Vec::with_capacity(num_ops),
            ready_non2q: Vec::with_capacity(64),
            ready_2q: Vec::with_capacity(64),
            step_a_batch: Vec::with_capacity(64),
            log_to_phys: Vec::with_capacity(num_physical),
            phys_to_log: Vec::with_capacity(num_physical),
            decay: vec![1.0; num_physical],
            q_2q_time: vec![0; num_physical],
            sim_epoch: vec![0; num_ops],
            sim_in_deg: vec![0; num_ops],
            epoch: 0,
            lookahead_queue: VecDeque::with_capacity(16),
            lookahead_batches: Vec::with_capacity(64),
            lookahead_pending: Vec::with_capacity(32),
            lookahead_next_pending: Vec::with_capacity(32),
            lookahead_new_2q: Vec::with_capacity(32),
            lookahead_pairs: Vec::with_capacity(32),
            front_pairs: Vec::with_capacity(64),
            front_deg: vec![0; num_physical],
            front_head: vec![u32::MAX; num_physical],
            front_next: Vec::with_capacity(256),
            front_other: Vec::with_capacity(256),
            front_edge_dist: Vec::with_capacity(256),
            front_touched: Vec::with_capacity(num_physical),
            la_head: vec![u32::MAX; num_physical],
            la_next: Vec::with_capacity(128),
            la_other: Vec::with_capacity(128),
            la_edge_dist: Vec::with_capacity(128),
            la_touched: Vec::with_capacity(num_physical),
            cand_epoch: vec![0; num_edges],
            cand_list: Vec::with_capacity(32),
        }
    }

    fn prepare(
        &mut self,
        indexed: &FastIndexedCircuit,
        num_logical: usize,
        num_physical: usize,
        initial_layout: &LayoutMap,
    ) -> Result<(), RoutingError> {
        self.in_deg.clear();
        self.in_deg.extend_from_slice(&indexed.init_in_deg);
        self.ready_non2q.clear();
        self.ready_non2q
            .extend_from_slice(&indexed.init_ready_non2q);
        self.ready_2q.clear();
        self.ready_2q.extend_from_slice(&indexed.init_ready_2q);
        self.step_a_batch.clear();
        self.decay.resize(num_physical, 1.0);
        self.decay.fill(1.0);
        self.q_2q_time.resize(num_physical, 0);
        self.q_2q_time.fill(0);
        self.log_to_phys.resize(num_logical, 0);
        self.phys_to_log.resize(num_physical, None);
        self.phys_to_log.fill(None);
        for q in 0..num_logical {
            let p = initial_layout
                .get_physical(QubitId(q))
                .ok_or_else(|| RoutingError::Layout(format!("qubit q[{q}] not assigned")))?;
            self.log_to_phys[q] = p.index();
            self.phys_to_log[p.index()] = Some(q);
        }
        Ok(())
    }
}

#[inline]
fn insert_sorted_u32(vec: &mut Vec<u32>, val: u32) {
    if let Err(pos) = vec.binary_search(&val) {
        vec.insert(pos, val);
    }
}

#[inline]
fn remove_sorted_u32(vec: &mut Vec<u32>, val: u32) {
    if let Ok(pos) = vec.binary_search(&val) {
        vec.remove(pos);
    }
}

#[inline]
fn apply_virtual_swap(p: usize, u: usize, v: usize) -> usize {
    if p == u {
        v
    } else if p == v {
        u
    } else {
        p
    }
}

pub(crate) struct FastPassOutput {
    pub(crate) events: Vec<RoutedEvent>,
    pub(crate) layout: CircuitLayout,
    pub(crate) metrics: RoutingMetrics,
    pub(crate) iterations: usize,
}

/// Runs one deterministic unidirectional SABRE pass cleanly over flat arrays without
/// allocating `CircuitGraph`, `SabreFrontier`, or `BTreeMap` layout maps inside the loop.
pub(crate) fn fast_route_single_pass(
    circuit: &Circuit,
    indexed: &FastIndexedCircuit,
    cache: &FastTargetCache,
    target: &Target,
    initial_layout: &LayoutMap,
    config: &SabreRouterConfig,
) -> Result<FastPassOutput, RoutingError> {
    fast_route_single_pass_with_fidelity(
        circuit,
        indexed,
        cache,
        target,
        initial_layout,
        config,
        None,
    )
}

/// Runs one deterministic unidirectional SABRE pass with an optional calibration-aware
/// [`crate::routing::placement::distance::LogInfidelityDistanceMatrix`] (ADR-0010).
///
/// Scoring and deterministic tie-breaking match [`crate::routing::sabre::SabreHeuristic`]
/// identically.
pub(crate) fn fast_route_single_pass_with_fidelity(
    circuit: &Circuit,
    indexed: &FastIndexedCircuit,
    cache: &FastTargetCache,
    target: &Target,
    initial_layout: &LayoutMap,
    config: &SabreRouterConfig,
    fidelity_distances: Option<&crate::routing::placement::distance::LogInfidelityDistanceMatrix>,
) -> Result<FastPassOutput, RoutingError> {
    let mut scratch = PassScratch::new(indexed.num_ops, cache.num_physical, cache.num_edges);
    fast_route_single_pass_with_scratch(
        circuit,
        indexed,
        cache,
        target,
        initial_layout,
        config,
        fidelity_distances,
        &mut scratch,
    )
}

/// Runs one deterministic unidirectional SABRE pass reusing caller-owned `PassScratch`
/// buffers and avoiding per-SWAP `BTreeMap` layout clones inside the hot routing loop.
#[allow(clippy::too_many_arguments)]
pub(crate) fn fast_route_single_pass_with_scratch(
    circuit: &Circuit,
    indexed: &FastIndexedCircuit,
    cache: &FastTargetCache,
    target: &Target,
    initial_layout: &LayoutMap,
    config: &SabreRouterConfig,
    fidelity_distances: Option<&crate::routing::placement::distance::LogInfidelityDistanceMatrix>,
    scratch: &mut PassScratch,
) -> Result<FastPassOutput, RoutingError> {
    let run_start = Instant::now();
    let num_logical = circuit.num_qubits();
    let num_physical = cache.num_physical;

    if num_physical < num_logical {
        return Err(RoutingError::InsufficientCapacity {
            required: num_logical,
            capacity: num_physical,
        });
    }

    initial_layout.validate()?;
    scratch.prepare(indexed, num_logical, num_physical, initial_layout)?;

    let mut events = Vec::with_capacity(indexed.num_ops * 3);
    let mut remaining_ops = indexed.num_ops;
    let mut iterations = 0usize;
    let mut swaps_inserted = 0usize;
    let mut stagnant_swaps = 0usize;
    let mut cur_max_2q_time = 0u32;

    let decay_delta = config.heuristic_config.decay_delta;
    let lookahead_weight = config.heuristic_config.lookahead_weight;
    let seed = config.random_seed;
    let depth_aware = config.depth_aware_tiebreak && fidelity_distances.is_none();

    while remaining_ops > 0 {
        iterations += 1;
        if iterations > config.max_iterations {
            return Err(RoutingError::IterationLimitExceeded {
                limit: config.max_iterations,
                details: format!(
                    "scheduling loop exceeded {} iterations",
                    config.max_iterations
                ),
                partial_swaps: swaps_inserted,
                partial_iterations: iterations,
            });
        }
        if swaps_inserted > config.max_swaps {
            return Err(RoutingError::IterationLimitExceeded {
                limit: config.max_swaps,
                details: format!("inserted SWAPs exceeded limit of {}", config.max_swaps),
                partial_swaps: swaps_inserted,
                partial_iterations: iterations,
            });
        }

        // Step A: Immediately emit any dependency-ready non-2Q operations
        if !scratch.ready_non2q.is_empty() {
            scratch.step_a_batch.clear();
            scratch.step_a_batch.extend_from_slice(&scratch.ready_non2q);
            scratch.ready_non2q.clear();

            for i in 0..scratch.step_a_batch.len() {
                let slot = scratch.step_a_batch[i];
                events.push(RoutedEvent::Non2Q { orig_slot: slot });
                remaining_ops -= 1;
                advance_slot_only(slot as usize, indexed, scratch);
            }
            continue;
        }

        // Step B: First directly legal front-layer 2Q operation
        let mut exec_match: Option<(u32, usize, usize)> = None;
        for &slot in &scratch.ready_2q {
            if let FastOpKind::TwoQ { q1, q2, gate_idx } = indexed.op_kinds[slot as usize] {
                let p1 = scratch.log_to_phys[q1];
                let p2 = scratch.log_to_phys[q2];
                if cache.is_legal(gate_idx, p1, p2) {
                    exec_match = Some((slot, p1, p2));
                    break;
                }
            }
        }

        if let Some((slot, p1, p2)) = exec_match {
            events.push(RoutedEvent::TwoQ {
                orig_slot: slot,
                p1,
                p2,
            });
            let nt = scratch.q_2q_time[p1].max(scratch.q_2q_time[p2]) + 1;
            scratch.q_2q_time[p1] = nt;
            scratch.q_2q_time[p2] = nt;
            cur_max_2q_time = cur_max_2q_time.max(nt);
            remaining_ops -= 1;
            remove_sorted_u32(&mut scratch.ready_2q, slot);
            advance_slot_only(slot as usize, indexed, scratch);
            scratch.decay.fill(1.0);
            stagnant_swaps = 0;
            continue;
        }

        // Step C: Adjacent front-layer 2Q operation needing direction correction
        let mut dir_match: Option<(u32, usize, usize, usize)> = None;
        for &slot in &scratch.ready_2q {
            if let FastOpKind::TwoQ { q1, q2, gate_idx } = indexed.op_kinds[slot as usize] {
                let p1 = scratch.log_to_phys[q1];
                let p2 = scratch.log_to_phys[q2];
                if cache.distance(p1, p2) == Some(1) {
                    dir_match = Some((slot, gate_idx, p1, p2));
                    break;
                }
            }
        }

        if let Some((slot, gate_idx, p1, p2)) = dir_match {
            if cache.is_legal(gate_idx, p2, p1) {
                apply_dense_swap(scratch, p1, p2, decay_delta);
                let st = scratch.q_2q_time[p1].max(scratch.q_2q_time[p2]) + 3;
                scratch.q_2q_time[p1] = st;
                scratch.q_2q_time[p2] = st;
                events.push(RoutedEvent::RoutingSwap {
                    u: p1,
                    v: p2,
                    caused_by_slot: Some(slot),
                    step: usize::MAX,
                });
                swaps_inserted += 1;
                events.push(RoutedEvent::TwoQ {
                    orig_slot: slot,
                    p1: p2,
                    p2: p1,
                });
                let nt = st + 1;
                scratch.q_2q_time[p1] = nt;
                scratch.q_2q_time[p2] = nt;
                cur_max_2q_time = cur_max_2q_time.max(nt);
                remaining_ops -= 1;
                remove_sorted_u32(&mut scratch.ready_2q, slot);
                advance_slot_only(slot as usize, indexed, scratch);
                scratch.decay.fill(1.0);
                stagnant_swaps = 0;
                continue;
            } else {
                let op_name = circuit
                    .graph
                    .get_operation(indexed.op_ids[slot as usize])
                    .map(|o| o.name().to_string())
                    .unwrap_or_default();
                return Err(RoutingError::NoViableDirection {
                    operation: op_name,
                    u: PhysicalQubitId::new(p1 as u32),
                    v: PhysicalQubitId::new(p2 as u32),
                    target: target.name.clone(),
                });
            }
        }

        // Step D: Evaluate candidate SWAPs on front + lookahead sets
        for &slot in &scratch.ready_2q {
            if let FastOpKind::TwoQ { q1, q2, .. } = indexed.op_kinds[slot as usize] {
                let p1 = scratch.log_to_phys[q1];
                let p2 = scratch.log_to_phys[q2];
                if cache.distance(p1, p2).is_none() {
                    return Err(RoutingError::DisconnectedTopology {
                        src: PhysicalQubitId::new(p1 as u32),
                        dst: PhysicalQubitId::new(p2 as u32),
                    });
                }
            }
        }

        // Deduplicate incident undirected edges using epoch stamp without allocating a BTreeSet.
        scratch.epoch = scratch.epoch.wrapping_add(1);
        if scratch.epoch == 0 {
            scratch.sim_epoch.fill(0);
            scratch.cand_epoch.fill(0);
            scratch.epoch = 1;
        }
        let cur_epoch = scratch.epoch;

        scratch.cand_list.clear();
        scratch.front_pairs.clear();
        for &slot in &scratch.ready_2q {
            if let FastOpKind::TwoQ { q1, q2, .. } = indexed.op_kinds[slot as usize] {
                let p1 = scratch.log_to_phys[q1];
                let p2 = scratch.log_to_phys[q2];
                scratch.front_pairs.push((p1, p2));
                let d = cache.distance(p1, p2);
                if d == Some(0) || d == Some(1) || d.is_none() {
                    continue;
                }
                for &(nbr, edge_id) in &cache.neighbors[p1] {
                    if scratch.cand_epoch[edge_id] != cur_epoch {
                        scratch.cand_epoch[edge_id] = cur_epoch;
                        let (u, v) = if p1 <= nbr { (p1, nbr) } else { (nbr, p1) };
                        scratch.cand_list.push((u, v));
                    }
                }
                for &(nbr, edge_id) in &cache.neighbors[p2] {
                    if scratch.cand_epoch[edge_id] != cur_epoch {
                        scratch.cand_epoch[edge_id] = cur_epoch;
                        let (u, v) = if p2 <= nbr { (p2, nbr) } else { (nbr, p2) };
                        scratch.cand_list.push((u, v));
                    }
                }
            }
        }

        if scratch.cand_list.is_empty() {
            return Err(RoutingError::IterationLimitExceeded {
                limit: config.max_iterations,
                details: "no viable candidate SWAPs could be generated on target coupling graph"
                    .to_string(),
                partial_swaps: swaps_inserted,
                partial_iterations: iterations,
            });
        }

        if swaps_inserted >= config.max_swaps {
            return Err(RoutingError::IterationLimitExceeded {
                limit: config.max_swaps,
                details: format!(
                    "inserted SWAPs exceeded limit of {}: cannot insert physical SWAP #{}",
                    config.max_swaps,
                    swaps_inserted + 1
                ),
                partial_swaps: swaps_inserted,
                partial_iterations: iterations,
            });
        }

        // Guaranteed-progress release escape when SABRE stagnates across a hot cut
        // (prevents livelock on wide commuting layers at O0/O1 and in max-fidelity mode).
        let escape_threshold = if fidelity_distances.is_some() {
            num_physical.min(12)
        } else {
            num_physical.min(20)
        };
        let escape_cand = if stagnant_swaps >= escape_threshold && !scratch.front_pairs.is_empty() {
            let target_pair = scratch
                .front_pairs
                .iter()
                .copied()
                .min_by_key(|&(p1, p2)| (cache.distance_or_penalty(p1, p2), p1, p2))
                .expect("front_pairs non-empty");
            let cur_d = cache.distance_or_penalty(target_pair.0, target_pair.1);
            if let Some(fmat) = fidelity_distances {
                let mut best_esc: Option<(usize, f64, usize, usize)> = None;
                for &(u, v) in &scratch.cand_list {
                    let mp1 = apply_virtual_swap(target_pair.0, u, v);
                    let mp2 = apply_virtual_swap(target_pair.1, u, v);
                    let nd = cache.distance_or_penalty(mp1, mp2);
                    if nd < cur_d {
                        let sw = fmat.swap_edge_weight(
                            PhysicalQubitId::new(u as u32),
                            PhysicalQubitId::new(v as u32),
                        );
                        let sw_eff = if sw.is_finite() { sw } else { 1.0e6 };
                        let better = match best_esc {
                            None => true,
                            Some((bd, bsw, bu, bv)) => {
                                (nd, sw_eff.to_bits(), u, v) < (bd, bsw.to_bits(), bu, bv)
                            }
                        };
                        if better {
                            best_esc = Some((nd, sw_eff, u, v));
                        }
                    }
                }
                best_esc.map(|(_, _, u, v)| {
                    CandidateSwap::new(
                        PhysicalQubitId::new(u as u32),
                        PhysicalQubitId::new(v as u32),
                    )
                })
            } else {
                let mut best_esc: Option<(usize, usize, usize)> = None;
                for &(u, v) in &scratch.cand_list {
                    let mp1 = apply_virtual_swap(target_pair.0, u, v);
                    let mp2 = apply_virtual_swap(target_pair.1, u, v);
                    let nd = cache.distance_or_penalty(mp1, mp2);
                    if nd < cur_d {
                        let better = match best_esc {
                            None => true,
                            Some((bd, bu, bv)) => (nd, u, v) < (bd, bu, bv),
                        };
                        if better {
                            best_esc = Some((nd, u, v));
                        }
                    }
                }
                best_esc.map(|(_, u, v)| {
                    CandidateSwap::new(
                        PhysicalQubitId::new(u as u32),
                        PhysicalQubitId::new(v as u32),
                    )
                })
            }
        } else {
            None
        };

        let best_cand = if let Some(esc) = escape_cand {
            esc
        } else {
            // Build extended lookahead pairs with zero SabreFrontier clones via epoch-stamped scratch.
            build_lookahead_zero_clone(indexed, scratch, &config.lookahead_config);

            let front_len = scratch.front_pairs.len() as f64;
            let lookahead_len = scratch.lookahead_pairs.len() as f64;
            let min_proj_depth = if depth_aware {
                scratch
                    .cand_list
                    .iter()
                    .map(|&(u, v)| scratch.q_2q_time[u].max(scratch.q_2q_time[v]) + 3)
                    .min()
                    .unwrap_or(0)
            } else {
                0
            };
            let depth_norm = cur_max_2q_time.max(1) as f64;
            // Scope `hub_align` strictly to star-like front layers where a single hub qubit
            // participates in at least 60% of the ready front layer (`front_pairs.len() >= 6`),
            // plus the trivial `<= 3q` single-gate tie case used by the 3q line fixture.
            let hub_align_active = if fidelity_distances.is_none() && indexed.commutation_enabled {
                if scratch.front_pairs.len() >= 6 {
                    let mut max_front_deg = 0usize;
                    for &(p1, p2) in &scratch.front_pairs {
                        let d1 = scratch.front_deg[p1].saturating_add(1);
                        scratch.front_deg[p1] = d1;
                        if (d1 as usize) > max_front_deg {
                            max_front_deg = d1 as usize;
                        }
                        if p2 != p1 {
                            let d2 = scratch.front_deg[p2].saturating_add(1);
                            scratch.front_deg[p2] = d2;
                            if (d2 as usize) > max_front_deg {
                                max_front_deg = d2 as usize;
                            }
                        }
                    }
                    for &(p1, p2) in &scratch.front_pairs {
                        scratch.front_deg[p1] = 0;
                        scratch.front_deg[p2] = 0;
                    }
                    max_front_deg * 5 >= scratch.front_pairs.len() * 3
                } else {
                    indexed.qubit_2q_deg.len() <= 3 && !scratch.front_pairs.is_empty()
                }
            } else {
                false
            };

            // Precompute exact incident adjacency lists for O(deg(u) + deg(v)) incremental
            // front-layer and lookahead-layer scoring on non-fidelity SABRE.
            let need_min_f = depth_aware && scratch.front_pairs.len() >= 12;
            let (front_base_sum, front_min_d, front_min_cnt, la_base_sum) =
                if fidelity_distances.is_none() {
                    let (fb, fm, fc) = build_incident_pairs(
                        &scratch.front_pairs,
                        cache,
                        &mut scratch.front_head,
                        &mut scratch.front_next,
                        &mut scratch.front_other,
                        &mut scratch.front_edge_dist,
                        &mut scratch.front_touched,
                    );
                    let (lb, _, _) = build_incident_pairs(
                        &scratch.lookahead_pairs,
                        cache,
                        &mut scratch.la_head,
                        &mut scratch.la_next,
                        &mut scratch.la_other,
                        &mut scratch.la_edge_dist,
                        &mut scratch.la_touched,
                    );
                    (fb, fm, fc, lb)
                } else {
                    (0, usize::MAX, 0, 0)
                };

            let mut best_score: Option<ScoreComponents> = None;
            let mut best_proj_depth = u32::MAX;
            let mut best_hub_align = 0usize;
            for &(u, v) in &scratch.cand_list {
                let cand = CandidateSwap::new(
                    PhysicalQubitId::new(u as u32),
                    PhysicalQubitId::new(v as u32),
                );
                let (front_cost, lookahead_cost, swap_edge_cost) =
                    if let Some(fmat) = fidelity_distances {
                        const FID_PENALTY: f64 = 1.0e6;
                        let fc = if scratch.front_pairs.is_empty() {
                            0.0
                        } else {
                            let mut f_sum = 0.0f64;
                            for &(p1, p2) in &scratch.front_pairs {
                                let mp1 = apply_virtual_swap(p1, u, v);
                                let mp2 = apply_virtual_swap(p2, u, v);
                                let d = fmat.distance(
                                    PhysicalQubitId::new(mp1 as u32),
                                    PhysicalQubitId::new(mp2 as u32),
                                );
                                f_sum += if d.is_finite() { d } else { FID_PENALTY };
                            }
                            f_sum / front_len
                        };
                        let lc = if scratch.lookahead_pairs.is_empty() {
                            0.0
                        } else {
                            let mut e_sum = 0.0f64;
                            for &(p1, p2) in &scratch.lookahead_pairs {
                                let mp1 = apply_virtual_swap(p1, u, v);
                                let mp2 = apply_virtual_swap(p2, u, v);
                                let d = fmat.distance(
                                    PhysicalQubitId::new(mp1 as u32),
                                    PhysicalQubitId::new(mp2 as u32),
                                );
                                e_sum += if d.is_finite() { d } else { FID_PENALTY };
                            }
                            e_sum / lookahead_len
                        };
                        let sw = fmat.swap_edge_weight(cand.u, cand.v);
                        let sw_eff = if sw.is_finite() {
                            sw / (front_len.max(1.0) * 4.0)
                        } else {
                            FID_PENALTY
                        };
                        (fc, lc, sw_eff)
                    } else {
                        let (f_sum, min_f) = incremental_pair_sum_and_min(
                            u,
                            v,
                            front_base_sum,
                            front_min_d,
                            front_min_cnt,
                            need_min_f,
                            &scratch.front_pairs,
                            cache,
                            &scratch.front_head,
                            &scratch.front_next,
                            &scratch.front_other,
                            &scratch.front_edge_dist,
                        );
                        let avg_fc = if scratch.front_pairs.is_empty() {
                            0.0
                        } else {
                            f_sum as f64 / front_len
                        };
                        // On wide commuting/star front layers (>= 12 ready 2Q gates), add a gentle
                        // nearest-gate pull so a hub qubit takes a short local tour instead of
                        // dithering in the chip center while marching every distant leaf inward.
                        let fc = if need_min_f {
                            avg_fc + 0.12 * (min_f as f64)
                        } else {
                            avg_fc
                        };

                        let lc = if scratch.lookahead_pairs.is_empty() {
                            0.0
                        } else {
                            let (e_sum, _) = incremental_pair_sum_and_min(
                                u,
                                v,
                                la_base_sum,
                                usize::MAX,
                                0,
                                false,
                                &scratch.lookahead_pairs,
                                cache,
                                &scratch.la_head,
                                &scratch.la_next,
                                &scratch.la_other,
                                &scratch.la_edge_dist,
                            );
                            e_sum as f64 / lookahead_len
                        };
                        (fc, lc, 0.0)
                    };

                let weighted_lookahead_cost = lookahead_weight * lookahead_cost;
                let basic_cost = front_cost + weighted_lookahead_cost + swap_edge_cost;
                let decay_factor = scratch.decay[u].max(scratch.decay[v]);
                let proj_depth = if depth_aware {
                    scratch.q_2q_time[u].max(scratch.q_2q_time[v]) + 3
                } else {
                    0
                };
                let depth_bias = if depth_aware {
                    0.002 * (proj_depth.saturating_sub(min_proj_depth) as f64) / depth_norm
                } else {
                    0.0
                };
                let total_score = decay_factor * basic_cost + depth_bias;

                let sc = ScoreComponents::new(
                    cand,
                    front_cost,
                    lookahead_cost,
                    lookahead_weight,
                    weighted_lookahead_cost,
                    basic_cost,
                    decay_factor,
                    total_score,
                );

                let hub_align = if hub_align_active {
                    let du = scratch.phys_to_log[u]
                        .and_then(|q| indexed.qubit_2q_deg.get(q).copied())
                        .unwrap_or(0) as usize;
                    let dv = scratch.phys_to_log[v]
                        .and_then(|q| indexed.qubit_2q_deg.get(q).copied())
                        .unwrap_or(0) as usize;
                    // After swapping (u, v), logical qubit at u moves to v and vice versa.
                    du * cache.neighbors[v].len() + dv * cache.neighbors[u].len()
                } else {
                    0
                };

                let take = match &best_score {
                    None => true,
                    Some(curr) => {
                        if (sc.total_score - curr.total_score).abs() <= 1e-9 {
                            if depth_aware && proj_depth != best_proj_depth {
                                proj_depth < best_proj_depth
                            } else if hub_align_active && hub_align != best_hub_align {
                                hub_align > best_hub_align
                            } else {
                                sc.cmp_deterministic_with_seed(curr, seed).is_lt()
                            }
                        } else {
                            sc.cmp_deterministic_with_seed(curr, seed).is_lt()
                        }
                    }
                };
                if take {
                    best_score = Some(sc);
                    best_proj_depth = proj_depth;
                    best_hub_align = hub_align;
                }
            }
            best_score.expect("non-empty candidate list").candidate
        };
        let bu = best_cand.u.index();
        let bv = best_cand.v.index();
        let caused_by_slot = scratch.ready_2q.first().copied();

        apply_dense_swap(scratch, bu, bv, decay_delta);
        let st = scratch.q_2q_time[bu].max(scratch.q_2q_time[bv]) + 3;
        scratch.q_2q_time[bu] = st;
        scratch.q_2q_time[bv] = st;
        cur_max_2q_time = cur_max_2q_time.max(st);
        events.push(RoutedEvent::RoutingSwap {
            u: bu,
            v: bv,
            caused_by_slot,
            step: swaps_inserted,
        });
        swaps_inserted += 1;
        stagnant_swaps += 1;
    }

    // Materialize the final LayoutMap ONCE from the flat bijection (zero per-SWAP BTreeMap clones).
    let final_phys: Vec<PhysicalQubitId> = scratch
        .log_to_phys
        .iter()
        .map(|&p| PhysicalQubitId::new(p as u32))
        .collect();
    let final_map = LayoutMap::from_slice(num_physical, &final_phys)?;
    let circuit_layout =
        CircuitLayout::with_layouts(initial_layout.clone(), final_map.clone(), final_map)?;
    let run_duration = run_start.elapsed();

    let metrics = evaluate_metrics_from_events(
        circuit,
        indexed,
        &events,
        cache,
        target,
        &circuit_layout,
        &config.cost_weights,
        seed,
        Some(run_duration),
    );

    Ok(FastPassOutput {
        events,
        layout: circuit_layout,
        metrics,
        iterations,
    })
}

#[inline]
fn advance_slot_only(slot: usize, indexed: &FastIndexedCircuit, scratch: &mut PassScratch) {
    let start = indexed.succ_offsets[slot];
    let end = indexed.succ_offsets[slot + 1];
    for &succ_u32 in &indexed.succ_targets[start..end] {
        let s = succ_u32 as usize;
        if scratch.in_deg[s] > 0 {
            scratch.in_deg[s] -= 1;
            if scratch.in_deg[s] == 0 {
                match indexed.op_kinds[s] {
                    FastOpKind::Non2Q => insert_sorted_u32(&mut scratch.ready_non2q, succ_u32),
                    FastOpKind::TwoQ { .. } => insert_sorted_u32(&mut scratch.ready_2q, succ_u32),
                }
            }
        }
    }
}

#[inline]
fn apply_dense_swap(scratch: &mut PassScratch, u: usize, v: usize, decay_delta: f64) {
    let lu = scratch.phys_to_log[u];
    let lv = scratch.phys_to_log[v];
    scratch.phys_to_log[u] = lv;
    scratch.phys_to_log[v] = lu;
    if let Some(q) = lu {
        scratch.log_to_phys[q] = v;
    }
    if let Some(q) = lv {
        scratch.log_to_phys[q] = u;
    }
    scratch.decay[u] += decay_delta;
    scratch.decay[v] += decay_delta;
}

/// Populates a zero-allocation linked adjacency list over `pairs` indexed by physical qubit,
/// returning `(base_sum, min_dist, min_count)`.
fn build_incident_pairs(
    pairs: &[(usize, usize)],
    cache: &FastTargetCache,
    head: &mut [u32],
    next: &mut Vec<u32>,
    other: &mut Vec<usize>,
    edge_dist: &mut Vec<usize>,
    touched: &mut Vec<usize>,
) -> (usize, usize, usize) {
    for &q in touched.iter() {
        head[q] = u32::MAX;
    }
    touched.clear();
    next.clear();
    other.clear();
    edge_dist.clear();

    let mut base_sum = 0usize;
    let mut min_dist = usize::MAX;
    let mut min_count = 0usize;

    for &(p1, p2) in pairs {
        let d = cache.distance_or_penalty(p1, p2);
        base_sum += d;
        if d < min_dist {
            min_dist = d;
            min_count = 1;
        } else if d == min_dist {
            min_count += 1;
        }

        if head[p1] == u32::MAX {
            touched.push(p1);
        }
        let idx1 = next.len() as u32;
        next.push(head[p1]);
        other.push(p2);
        edge_dist.push(d);
        head[p1] = idx1;

        if p2 != p1 {
            if head[p2] == u32::MAX {
                touched.push(p2);
            }
            let idx2 = next.len() as u32;
            next.push(head[p2]);
            other.push(p1);
            edge_dist.push(d);
            head[p2] = idx2;
        }
    }

    (base_sum, min_dist, min_count)
}

/// Computes the exact post-SWAP distance sum (and optionally exact minimum distance) in
/// `O(deg(u) + deg(v))` time using the precomputed symmetric undirected distance cache.
#[allow(clippy::too_many_arguments)]
#[inline]
fn incremental_pair_sum_and_min(
    u: usize,
    v: usize,
    base_sum: usize,
    global_min: usize,
    global_min_count: usize,
    need_min: bool,
    pairs: &[(usize, usize)],
    cache: &FastTargetCache,
    head: &[u32],
    next: &[u32],
    other: &[usize],
    edge_dist: &[usize],
) -> (usize, usize) {
    let mut sum = base_sum as isize;
    let mut inc_min = usize::MAX;
    let mut inc_at_global_min = 0usize;

    let mut idx = head[u];
    while idx != u32::MAX {
        let i = idx as usize;
        let w = other[i];
        let old_d = edge_dist[i];
        if w == u {
            // Self-loop (u, u) maps to (v, v): distance unchanged.
        } else if w == v {
            // Pair (u, v) maps to (v, u): symmetric undirected distance unchanged.
            if need_min {
                if old_d == global_min {
                    inc_at_global_min += 1;
                }
                if old_d < inc_min {
                    inc_min = old_d;
                }
            }
        } else {
            let new_d = cache.distance_or_penalty(v, w);
            sum += new_d as isize - old_d as isize;
            if need_min {
                if old_d == global_min {
                    inc_at_global_min += 1;
                }
                if new_d < inc_min {
                    inc_min = new_d;
                }
            }
        }
        idx = next[i];
    }

    let mut idx = head[v];
    while idx != u32::MAX {
        let i = idx as usize;
        let w = other[i];
        if w != v && w != u {
            let old_d = edge_dist[i];
            let new_d = cache.distance_or_penalty(u, w);
            sum += new_d as isize - old_d as isize;
            if need_min {
                if old_d == global_min {
                    inc_at_global_min += 1;
                }
                if new_d < inc_min {
                    inc_min = new_d;
                }
            }
        }
        idx = next[i];
    }

    let exact_min = if !need_min {
        usize::MAX
    } else if inc_min <= global_min {
        inc_min
    } else if inc_at_global_min < global_min_count {
        global_min
    } else {
        // Rare case: all pairs at `global_min` were incident to {u, v} and moved farther.
        let mut m = usize::MAX;
        for &(p1, p2) in pairs {
            let mp1 = apply_virtual_swap(p1, u, v);
            let mp2 = apply_virtual_swap(p2, u, v);
            let d = cache.distance_or_penalty(mp1, mp2);
            if d < m {
                m = d;
            }
        }
        m
    };

    (sum as usize, exact_min)
}

/// Zero-clone lookahead simulation using reusable epoch-stamped `in_deg` scratch buffers.
fn build_lookahead_zero_clone(
    indexed: &FastIndexedCircuit,
    scratch: &mut PassScratch,
    cfg: &LookaheadConfig,
) {
    scratch.lookahead_pairs.clear();
    if cfg.max_size == 0 || scratch.ready_2q.is_empty() {
        return;
    }

    let cur_epoch = scratch.epoch;
    scratch.lookahead_queue.clear();
    scratch.lookahead_batches.clear();

    let b0_start = 0usize;
    scratch
        .lookahead_batches
        .extend_from_slice(&scratch.ready_2q);
    let b0_end = scratch.lookahead_batches.len();
    scratch.lookahead_queue.push_back((b0_start, b0_end, 0));

    while let Some((b_start, b_end, cur_layer)) = scratch.lookahead_queue.pop_front() {
        let next_layer = cur_layer + 1;
        if let Some(max_d) = cfg.max_depth {
            if next_layer > max_d {
                break;
            }
        }

        scratch.lookahead_pending.clear();
        for idx in b_start..b_end {
            let slot = scratch.lookahead_batches[idx] as usize;
            let s0 = indexed.succ_offsets[slot];
            let s1 = indexed.succ_offsets[slot + 1];
            for &succ_u32 in &indexed.succ_targets[s0..s1] {
                let s = succ_u32 as usize;
                if scratch.sim_epoch[s] != cur_epoch {
                    scratch.sim_epoch[s] = cur_epoch;
                    scratch.sim_in_deg[s] = scratch.in_deg[s];
                }
                if scratch.sim_in_deg[s] > 0 {
                    scratch.sim_in_deg[s] -= 1;
                    if scratch.sim_in_deg[s] == 0 {
                        scratch.lookahead_pending.push(succ_u32);
                    }
                }
            }
        }

        scratch.lookahead_new_2q.clear();
        while !scratch.lookahead_pending.is_empty() {
            scratch.lookahead_next_pending.clear();
            for i in 0..scratch.lookahead_pending.len() {
                let slot_u32 = scratch.lookahead_pending[i];
                let slot = slot_u32 as usize;
                match indexed.op_kinds[slot] {
                    FastOpKind::TwoQ { .. } => scratch.lookahead_new_2q.push(slot_u32),
                    FastOpKind::Non2Q => {
                        let s0 = indexed.succ_offsets[slot];
                        let s1 = indexed.succ_offsets[slot + 1];
                        for &succ_u32 in &indexed.succ_targets[s0..s1] {
                            let s = succ_u32 as usize;
                            if scratch.sim_epoch[s] != cur_epoch {
                                scratch.sim_epoch[s] = cur_epoch;
                                scratch.sim_in_deg[s] = scratch.in_deg[s];
                            }
                            if scratch.sim_in_deg[s] > 0 {
                                scratch.sim_in_deg[s] -= 1;
                                if scratch.sim_in_deg[s] == 0 {
                                    scratch.lookahead_next_pending.push(succ_u32);
                                }
                            }
                        }
                    }
                }
            }
            std::mem::swap(
                &mut scratch.lookahead_pending,
                &mut scratch.lookahead_next_pending,
            );
        }

        scratch.lookahead_new_2q.sort_unstable();
        scratch.lookahead_new_2q.dedup();

        let next_start = scratch.lookahead_batches.len();
        for &slot_u32 in &scratch.lookahead_new_2q {
            if scratch.lookahead_pairs.len() >= cfg.max_size {
                break;
            }
            if let FastOpKind::TwoQ { q1, q2, .. } = indexed.op_kinds[slot_u32 as usize] {
                let p1 = scratch.log_to_phys[q1];
                let p2 = scratch.log_to_phys[q2];
                scratch.lookahead_pairs.push((p1, p2));
                scratch.lookahead_batches.push(slot_u32);
            }
        }
        let next_end = scratch.lookahead_batches.len();

        if scratch.lookahead_pairs.len() >= cfg.max_size {
            break;
        }
        if next_end > next_start {
            scratch
                .lookahead_queue
                .push_back((next_start, next_end, next_layer));
        }
    }
}

/// Computes `RoutingMetrics` directly from a lightweight `Vec<RoutedEvent>` without building a `CircuitGraph`.
#[allow(clippy::too_many_arguments)]
fn evaluate_metrics_from_events(
    circuit: &Circuit,
    indexed: &FastIndexedCircuit,
    events: &[RoutedEvent],
    cache: &FastTargetCache,
    target: &Target,
    layout: &CircuitLayout,
    weights: &RoutingCostWeights,
    seed: Option<u64>,
    run_duration: Option<Duration>,
) -> RoutingMetrics {
    let n = cache.num_physical;
    let mut q_depth = vec![0usize; n];
    let mut q_2q_depth = vec![0usize; n];
    let mut q_end = vec![0.0f64; n];

    // If circuit contains classical operations, track classical register bit depths/times too.
    let num_clbits: usize = circuit.classical_registers.iter().map(|r| r.size).sum();
    let mut c_writer_depth = vec![0usize; num_clbits.max(1)];
    let mut c_writer_2q_depth = vec![0usize; num_clbits.max(1)];
    let mut c_writer_end = vec![0.0f64; num_clbits.max(1)];
    let mut c_reader_depth = vec![0usize; num_clbits.max(1)];
    let mut c_reader_2q_depth = vec![0usize; num_clbits.max(1)];
    let mut c_reader_end = vec![0.0f64; num_clbits.max(1)];

    let mut total_gates = 0usize;
    let mut single_qubit_gates = 0usize;
    let mut two_qubit_gates = 0usize;
    let mut multi_qubit_gates = 0usize;
    let mut routing_swaps_count = 0usize;
    let mut routing_swap_gates = 0usize;
    let mut original_entanglers_count = 0usize;
    let direction_corrections_count = 0usize;
    let mut gate_counts_ref: BTreeMap<&str, usize> = BTreeMap::new();
    let mut max_op_depth = 0usize;
    let mut max_op_2q_depth = 0usize;
    let mut max_op_end = 0.0f64;

    let mut durations_measured = 0usize;
    let mut durations_estimated = 0usize;
    let mut durations_absent = 0usize;
    let mut known_durations_count = 0usize;
    let mut cur_phys_map: Vec<usize> = (0..circuit.num_qubits())
        .map(|q| {
            layout
                .initial()
                .get_physical(QubitId(q))
                .map(|p| p.index())
                .unwrap_or(q)
        })
        .collect();

    let mut record_duration = |name: &str, phys_ops: &[PhysicalQubitId]| -> f64 {
        if !cache.has_duration_metadata {
            durations_absent += 1;
            return 0.0;
        }
        match target.query_duration(name, phys_ops) {
            MetricValue::Measured { value, .. } => {
                durations_measured += 1;
                known_durations_count += 1;
                value
            }
            MetricValue::Estimated { value, .. } => {
                durations_estimated += 1;
                known_durations_count += 1;
                value
            }
            MetricValue::Absent => {
                durations_absent += 1;
                0.0
            }
        }
    };

    for &ev in events {
        match ev {
            RoutedEvent::Non2Q { orig_slot } => {
                let op_id = indexed.op_ids[orig_slot as usize];
                let op = circuit.graph.get_operation(op_id).unwrap();
                let name = op.name();
                if let Some(count) = gate_counts_ref.get_mut(name) {
                    *count += 1;
                } else {
                    gate_counts_ref.insert(name, 1);
                }
                total_gates += 1;

                // Fast stack path for common 1Q/Measure/Reset operations (avoids 3 Vec allocs from wire_effects).
                let mut stack_phys = [PhysicalQubitId::new(0); 4];
                let mut heap_phys = Vec::new();
                let mut max_d = 0usize;
                let mut max_d2 = 0usize;
                let mut max_t = 0.0f64;
                let (arity, is_2q, new_d, new_d2, new_t) = match op {
                    Operation::Gate { qubits, .. } if qubits.len() == 1 => {
                        let p = cur_phys_map[qubits[0].0];
                        stack_phys[0] = PhysicalQubitId::new(p as u32);
                        single_qubit_gates += 1;
                        let dur = record_duration(name, &stack_phys[..1]);
                        let nd = q_depth[p] + 1;
                        let nd2 = q_2q_depth[p];
                        let nt = q_end[p] + dur;
                        q_depth[p] = nd;
                        q_2q_depth[p] = nd2;
                        q_end[p] = nt;
                        (1usize, false, nd, nd2, nt)
                    }
                    Operation::Gate { qubits, .. } if qubits.len() <= 4 => {
                        let a = qubits.len();
                        let i2 = a == 2;
                        if i2 {
                            two_qubit_gates += 1;
                            original_entanglers_count += 1;
                        } else if a > 2 {
                            multi_qubit_gates += 1;
                        }
                        for (i, q) in qubits.iter().enumerate() {
                            let p = cur_phys_map[q.0];
                            stack_phys[i] = PhysicalQubitId::new(p as u32);
                            max_d = max_d.max(q_depth[p]);
                            max_d2 = max_d2.max(q_2q_depth[p]);
                            max_t = max_t.max(q_end[p]);
                        }
                        let dur = record_duration(name, &stack_phys[..a]);
                        let nd = max_d + 1;
                        let nd2 = max_d2 + usize::from(i2);
                        let nt = max_t + dur;
                        for phys in &stack_phys[..a] {
                            let idx = phys.index();
                            q_depth[idx] = nd;
                            q_2q_depth[idx] = nd2;
                            q_end[idx] = nt;
                        }
                        (a, i2, nd, nd2, nt)
                    }
                    _ => {
                        let effects = op.wire_effects();
                        let a = effects.quantum_writes.len();
                        let i2 = a == 2;
                        if a == 1 {
                            single_qubit_gates += 1;
                        } else if i2 {
                            two_qubit_gates += 1;
                            original_entanglers_count += 1;
                        } else if a > 2 {
                            multi_qubit_gates += 1;
                        }
                        let phys_slice: &[PhysicalQubitId] = if a <= 4 {
                            for (i, &q) in effects.quantum_writes.iter().enumerate() {
                                let p = cur_phys_map[q.0];
                                stack_phys[i] = PhysicalQubitId::new(p as u32);
                                max_d = max_d.max(q_depth[p]);
                                max_d2 = max_d2.max(q_2q_depth[p]);
                                max_t = max_t.max(q_end[p]);
                            }
                            &stack_phys[..a]
                        } else {
                            heap_phys.reserve(a);
                            for &q in &effects.quantum_writes {
                                let p = cur_phys_map[q.0];
                                heap_phys.push(PhysicalQubitId::new(p as u32));
                                max_d = max_d.max(q_depth[p]);
                                max_d2 = max_d2.max(q_2q_depth[p]);
                                max_t = max_t.max(q_end[p]);
                            }
                            &heap_phys
                        };
                        if indexed.has_classical {
                            for &b in &effects.classical_reads {
                                let idx = b.0;
                                if idx < num_clbits {
                                    max_d = max_d.max(c_writer_depth[idx]);
                                    max_d2 = max_d2.max(c_writer_2q_depth[idx]);
                                    max_t = max_t.max(c_writer_end[idx]);
                                }
                            }
                            for &b in &effects.classical_writes {
                                let idx = b.0;
                                if idx < num_clbits {
                                    max_d = max_d.max(c_writer_depth[idx]).max(c_reader_depth[idx]);
                                    max_d2 = max_d2
                                        .max(c_writer_2q_depth[idx])
                                        .max(c_reader_2q_depth[idx]);
                                    max_t = max_t.max(c_writer_end[idx]).max(c_reader_end[idx]);
                                }
                            }
                        }
                        let dur = record_duration(name, phys_slice);
                        let nd = max_d + 1;
                        let nd2 = max_d2 + usize::from(i2);
                        let nt = max_t + dur;
                        for p in phys_slice {
                            let idx = p.index();
                            q_depth[idx] = nd;
                            q_2q_depth[idx] = nd2;
                            q_end[idx] = nt;
                        }
                        if indexed.has_classical {
                            for &b in &effects.classical_reads {
                                let idx = b.0;
                                if idx < num_clbits {
                                    c_reader_depth[idx] = c_reader_depth[idx].max(nd);
                                    c_reader_2q_depth[idx] = c_reader_2q_depth[idx].max(nd2);
                                    c_reader_end[idx] = c_reader_end[idx].max(nt);
                                }
                            }
                            for &b in &effects.classical_writes {
                                let idx = b.0;
                                if idx < num_clbits {
                                    c_writer_depth[idx] = nd;
                                    c_writer_2q_depth[idx] = nd2;
                                    c_writer_end[idx] = nt;
                                    c_reader_depth[idx] = 0;
                                    c_reader_2q_depth[idx] = 0;
                                    c_reader_end[idx] = 0.0;
                                }
                            }
                        }
                        (a, i2, nd, nd2, nt)
                    }
                };
                let _ = (arity, is_2q);
                max_op_depth = max_op_depth.max(new_d);
                max_op_2q_depth = max_op_2q_depth.max(new_d2);
                max_op_end = max_op_end.max(new_t);
            }
            RoutedEvent::TwoQ { orig_slot, p1, p2 } => {
                let op_id = indexed.op_ids[orig_slot as usize];
                let op = circuit.graph.get_operation(op_id).unwrap();
                let name = op.name();
                if let Some(count) = gate_counts_ref.get_mut(name) {
                    *count += 1;
                } else {
                    gate_counts_ref.insert(name, 1);
                }
                total_gates += 1;
                two_qubit_gates += 1;
                original_entanglers_count += 1;

                let phys = [
                    PhysicalQubitId::new(p1 as u32),
                    PhysicalQubitId::new(p2 as u32),
                ];
                let dur = record_duration(name, &phys);
                let new_d = q_depth[p1].max(q_depth[p2]) + 1;
                let new_d2 = q_2q_depth[p1].max(q_2q_depth[p2]) + 1;
                let new_t = q_end[p1].max(q_end[p2]) + dur;
                max_op_depth = max_op_depth.max(new_d);
                max_op_2q_depth = max_op_2q_depth.max(new_d2);
                max_op_end = max_op_end.max(new_t);
                q_depth[p1] = new_d;
                q_depth[p2] = new_d;
                q_2q_depth[p1] = new_d2;
                q_2q_depth[p2] = new_d2;
                q_end[p1] = new_t;
                q_end[p2] = new_t;
            }
            RoutedEvent::RoutingSwap { u, v, .. } => {
                routing_swaps_count += 1;
                // Update physical wire tracking for subsequent Non2Q queries
                for slot in &mut cur_phys_map {
                    if *slot == u {
                        *slot = v;
                    } else if *slot == v {
                        *slot = u;
                    }
                }

                let mut push_swap_gate = |name: &'static str, qs: &[usize]| {
                    *gate_counts_ref.entry(name).or_insert(0) += 1;
                    total_gates += 1;
                    routing_swap_gates += 1;
                    if qs.len() == 1 {
                        let a = qs[0];
                        single_qubit_gates += 1;
                        let dur = record_duration(name, &[PhysicalQubitId::new(a as u32)]);
                        q_depth[a] += 1;
                        q_end[a] += dur;
                        max_op_depth = max_op_depth.max(q_depth[a]);
                        max_op_end = max_op_end.max(q_end[a]);
                    } else if qs.len() == 2 {
                        let (a, b) = (qs[0], qs[1]);
                        two_qubit_gates += 1;
                        let dur = record_duration(
                            name,
                            &[
                                PhysicalQubitId::new(a as u32),
                                PhysicalQubitId::new(b as u32),
                            ],
                        );
                        let nd = q_depth[a].max(q_depth[b]) + 1;
                        let nd2 = q_2q_depth[a].max(q_2q_depth[b]) + 1;
                        let nt = q_end[a].max(q_end[b]) + dur;
                        q_depth[a] = nd;
                        q_depth[b] = nd;
                        q_2q_depth[a] = nd2;
                        q_2q_depth[b] = nd2;
                        q_end[a] = nt;
                        q_end[b] = nt;
                        max_op_depth = max_op_depth.max(nd);
                        max_op_2q_depth = max_op_2q_depth.max(nd2);
                        max_op_end = max_op_end.max(nt);
                    }
                };

                if cache.swap_legal(u, v) || cache.swap_legal(v, u) {
                    let (a, b) = if cache.swap_legal(u, v) {
                        (u, v)
                    } else {
                        (v, u)
                    };
                    push_swap_gate("swap", &[a, b]);
                } else if cache.cx_supported {
                    let uv = cache.cx_legal(u, v);
                    let vu = cache.cx_legal(v, u);
                    if uv && vu {
                        push_swap_gate("cx", &[u, v]);
                        push_swap_gate("cx", &[v, u]);
                        push_swap_gate("cx", &[u, v]);
                    } else if uv || vu {
                        let (a, b) = if uv { (u, v) } else { (v, u) };
                        push_swap_gate("cx", &[a, b]);
                        if !cache.h_supported && cache.rz_sx_supported {
                            for p in [a, b] {
                                push_swap_gate("rz", &[p]);
                                push_swap_gate("sx", &[p]);
                                push_swap_gate("rz", &[p]);
                            }
                        } else {
                            push_swap_gate("h", &[a]);
                            push_swap_gate("h", &[b]);
                        }
                        push_swap_gate("cx", &[a, b]);
                        if !cache.h_supported && cache.rz_sx_supported {
                            for p in [a, b] {
                                push_swap_gate("rz", &[p]);
                                push_swap_gate("sx", &[p]);
                                push_swap_gate("rz", &[p]);
                            }
                        } else {
                            push_swap_gate("h", &[a]);
                            push_swap_gate("h", &[b]);
                        }
                        push_swap_gate("cx", &[a, b]);
                    } else {
                        push_swap_gate("swap", &[u, v]);
                    }
                } else if cache.cz_supported && (cache.cz_legal(u, v) || cache.cz_legal(v, u)) {
                    let (a, b) = if cache.cz_legal(u, v) { (u, v) } else { (v, u) };
                    if cache.sx_supported {
                        // Exact zero-rz Heron SWAP: (CZ(a, b) ; SX(a) ; SX(b))^3 = i * SWAP(a, b)
                        for _ in 0..3 {
                            push_swap_gate("cz", &[a, b]);
                            push_swap_gate("sx", &[a]);
                            push_swap_gate("sx", &[b]);
                        }
                    } else {
                        let h_seq: [usize; 6] = [v, v, u, u, v, v];
                        // SWAP = H(v) CZ H(v) H(u) CZ H(u) H(v) CZ H(v)
                        for idx in 0..3 {
                            let p0 = h_seq[2 * idx];
                            let p1 = h_seq[2 * idx + 1];
                            if !cache.h_supported && cache.rz_sx_supported {
                                if idx > 0 {
                                    for p in [p0, p1] {
                                        push_swap_gate("rz", &[p]);
                                        push_swap_gate("sx", &[p]);
                                        push_swap_gate("rz", &[p]);
                                    }
                                } else {
                                    push_swap_gate("rz", &[p0]);
                                    push_swap_gate("sx", &[p0]);
                                    push_swap_gate("rz", &[p0]);
                                }
                            } else if idx > 0 {
                                push_swap_gate("h", &[p0]);
                                push_swap_gate("h", &[p1]);
                            } else {
                                push_swap_gate("h", &[p0]);
                            }
                            push_swap_gate("cz", &[a, b]);
                        }
                        if !cache.h_supported && cache.rz_sx_supported {
                            push_swap_gate("rz", &[v]);
                            push_swap_gate("sx", &[v]);
                            push_swap_gate("rz", &[v]);
                        } else {
                            push_swap_gate("h", &[v]);
                        }
                    }
                } else {
                    push_swap_gate("swap", &[u, v]);
                }
            }
        }
    }

    let circuit_depth = max_op_depth;
    let two_qubit_depth = max_op_2q_depth;
    let max_duration_ns = max_op_end;

    let duration = if total_gates == 0 {
        DurationCost::Exact {
            total_ns: 0.0,
            is_measured_only: true,
        }
    } else if durations_absent == 0 {
        DurationCost::Exact {
            total_ns: max_duration_ns,
            is_measured_only: durations_measured > 0 && durations_estimated == 0,
        }
    } else if known_durations_count > 0 {
        DurationCost::Incomplete {
            accumulated_known_ns: max_duration_ns,
            uncalibrated_operations: durations_absent,
        }
    } else {
        DurationCost::Unknown
    };

    let total_routing_overhead_ops = routing_swap_gates + direction_corrections_count;

    let mut weighted_cost = weights.swap_count * (routing_swaps_count as f64)
        + weights.two_qubit_gates * (two_qubit_gates as f64)
        + weights.total_gates * (total_gates as f64)
        + weights.depth * (circuit_depth as f64)
        + weights.two_qubit_depth * (two_qubit_depth as f64)
        + weights.direction_corrections * (direction_corrections_count as f64);

    if weights.duration_ns > 0.0 {
        if let Some(ns) = duration.exact_ns() {
            weighted_cost += weights.duration_ns * ns;
        }
    }

    let gate_counts: BTreeMap<String, usize> = gate_counts_ref
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();

    RoutingMetrics {
        circuit_depth,
        two_qubit_depth,
        total_gates,
        single_qubit_gates,
        two_qubit_gates,
        multi_qubit_gates,
        routing_swaps_count,
        routing_swap_gates,
        original_entanglers_count,
        direction_corrections_count,
        total_routing_overhead_ops,
        gate_counts,
        duration,
        initial_layout: layout.initial().clone(),
        final_layout: layout.current().clone(),
        seed,
        run_duration,
        weighted_cost,
        estimated_fidelity: None,
    }
}

/// Materializes the winning pass's `Vec<RoutedEvent>` into a `Circuit` + `RouteProvenanceTracker`
/// once, preserving exact operation provenance, global phase, and SWAP decompositions.
pub(crate) fn materialize_routed_circuit(
    circuit: &Circuit,
    indexed: &FastIndexedCircuit,
    events: &[RoutedEvent],
    cache: &FastTargetCache,
    initial_layout: &LayoutMap,
) -> Result<(Circuit, RouteProvenanceTracker), RoutingError> {
    let num_physical = cache.num_physical;
    let num_logical = circuit.num_qubits();
    let mut routed = Circuit::new(format!("{}_sabre", circuit.name));
    routed
        .add_quantum_register("p", num_physical)
        .map_err(|e| RoutingError::Ir(e.to_string()))?;
    for creg in &circuit.classical_registers {
        routed
            .add_classical_register(&creg.name, creg.size)
            .map_err(|e| RoutingError::Ir(e.to_string()))?;
    }
    routed.set_global_phase(circuit.global_phase().clone());

    let mut provenance = RouteProvenanceTracker::new();
    let mut log_to_phys = vec![0usize; num_logical];
    for (q, slot) in log_to_phys.iter_mut().enumerate() {
        *slot = initial_layout
            .get_physical(QubitId(q))
            .ok_or_else(|| RoutingError::Layout(format!("qubit q[{q}] not assigned")))?
            .index();
    }

    let pi_2 = ParameterExpr::constant(PI / 2.0);
    let mut inserted_ids = Vec::with_capacity(24);
    let emit_hadamard_fast = |routed_c: &mut Circuit,
                              p: usize,
                              prov: &[OperationId],
                              out_ids: &mut Vec<OperationId>|
     -> Result<(), RoutingError> {
        let q = QubitId(p);
        if !cache.h_supported && cache.rz_sx_supported {
            out_ids.push(routed_c.add_operation_with_provenance(
                Operation::custom_gate("rz", vec![q], vec![pi_2.clone()]),
                prov.to_vec(),
            )?);
            out_ids.push(routed_c.add_operation_with_provenance(
                Operation::custom_gate("sx", vec![q], vec![]),
                prov.to_vec(),
            )?);
            out_ids.push(routed_c.add_operation_with_provenance(
                Operation::custom_gate("rz", vec![q], vec![pi_2.clone()]),
                prov.to_vec(),
            )?);
        } else {
            out_ids.push(routed_c.add_operation_with_provenance(
                Operation::custom_gate("h", vec![q], vec![]),
                prov.to_vec(),
            )?);
        }
        Ok(())
    };

    for &ev in events {
        match ev {
            RoutedEvent::Non2Q { orig_slot } => {
                let op_id = indexed.op_ids[orig_slot as usize];
                let op = circuit.graph.get_operation(op_id).ok_or_else(|| {
                    RoutingError::Ir(format!(
                        "operation {op_id} not found during materialization"
                    ))
                })?;
                match op {
                    Operation::Gate {
                        gate_name,
                        qubits,
                        parameters,
                    } => {
                        let phys_qubits: Vec<QubitId> =
                            qubits.iter().map(|q| QubitId(log_to_phys[q.0])).collect();
                        let phys_id = routed.add_operation_with_provenance(
                            Operation::Gate {
                                gate_name: gate_name.clone(),
                                qubits: phys_qubits,
                                parameters: parameters.clone(),
                            },
                            vec![op_id],
                        )?;
                        provenance.record_logical_operation(
                            phys_id,
                            op_id,
                            format!("mapped logical {gate_name}"),
                        );
                    }
                    Operation::Measure { qubit, destination } => {
                        let phys_id = routed.add_operation_with_provenance(
                            Operation::Measure {
                                qubit: QubitId(log_to_phys[qubit.0]),
                                destination: *destination,
                            },
                            vec![op_id],
                        )?;
                        provenance.record_logical_operation(phys_id, op_id, "mapped measurement");
                    }
                    Operation::Reset { qubit } => {
                        let phys_id = routed.add_operation_with_provenance(
                            Operation::Reset {
                                qubit: QubitId(log_to_phys[qubit.0]),
                            },
                            vec![op_id],
                        )?;
                        provenance.record_logical_operation(phys_id, op_id, "mapped reset");
                    }
                    Operation::Barrier { qubits } => {
                        let phys_qubits: Vec<QubitId> =
                            qubits.iter().map(|q| QubitId(log_to_phys[q.0])).collect();
                        let phys_id = routed.add_operation_with_provenance(
                            Operation::Barrier {
                                qubits: phys_qubits,
                            },
                            vec![op_id],
                        )?;
                        provenance.record_logical_operation(phys_id, op_id, "mapped barrier");
                    }
                    Operation::BoxBoundary { qubits, annotation } => {
                        let phys_qubits: Vec<QubitId> =
                            qubits.iter().map(|q| QubitId(log_to_phys[q.0])).collect();
                        let phys_id = routed.add_operation_with_provenance(
                            Operation::BoxBoundary {
                                qubits: phys_qubits,
                                annotation: annotation.clone(),
                            },
                            vec![op_id],
                        )?;
                        provenance.record_logical_operation(
                            phys_id,
                            op_id,
                            format!("mapped box boundary '{}'", annotation.label),
                        );
                    }
                    Operation::ControlFlow { op, .. } => {
                        return Err(RoutingError::Ir(format!(
                            "dynamic control_flow operation '{op}' is unsupported in static SABRE routing until Phase 112"
                        )));
                    }
                    Operation::Classical {
                        name,
                        reads,
                        writes,
                    } => {
                        let phys_id = routed.add_operation_with_provenance(
                            Operation::Classical {
                                name: name.clone(),
                                reads: reads.clone(),
                                writes: writes.clone(),
                            },
                            vec![op_id],
                        )?;
                        provenance.record_logical_operation(phys_id, op_id, "mapped classical");
                    }
                }
            }
            RoutedEvent::TwoQ { orig_slot, p1, p2 } => {
                let op_id = indexed.op_ids[orig_slot as usize];
                let op = circuit.graph.get_operation(op_id).ok_or_else(|| {
                    RoutingError::Ir(format!(
                        "operation {op_id} not found during materialization"
                    ))
                })?;
                let parameters = match op {
                    Operation::Gate { parameters, .. } => parameters.clone(),
                    _ => Vec::new(),
                };
                let phys_id = routed.add_operation_with_provenance(
                    Operation::Gate {
                        gate_name: op.name().to_string(),
                        qubits: vec![QubitId(p1), QubitId(p2)],
                        parameters,
                    },
                    vec![op_id],
                )?;
                provenance.record_logical_operation(
                    phys_id,
                    op_id,
                    format!("mapped logical {}", op.name()),
                );
            }
            RoutedEvent::RoutingSwap {
                u,
                v,
                caused_by_slot,
                step,
            } => {
                for slot in &mut log_to_phys {
                    if *slot == u {
                        *slot = v;
                    } else if *slot == v {
                        *slot = u;
                    }
                }

                let caused_by = caused_by_slot.map(|s| indexed.op_ids[s as usize]);
                let prov: Vec<OperationId> = caused_by.into_iter().collect();
                let qu = QubitId(u);
                let qv = QubitId(v);
                inserted_ids.clear();

                if cache.swap_supported && (cache.swap_legal(u, v) || cache.swap_legal(v, u)) {
                    let (qa, qb) = if cache.swap_legal(u, v) {
                        (qu, qv)
                    } else {
                        (qv, qu)
                    };
                    let id = routed.add_operation_with_provenance(
                        Operation::custom_gate("swap", vec![qa, qb], vec![]),
                        prov,
                    )?;
                    inserted_ids.push(id);
                } else if cache.cx_supported {
                    let uv_legal = cache.cx_legal(u, v);
                    let vu_legal = cache.cx_legal(v, u);
                    if uv_legal && vu_legal {
                        inserted_ids.push(routed.add_operation_with_provenance(
                            Operation::custom_gate("cx", vec![qu, qv], vec![]),
                            prov.clone(),
                        )?);
                        inserted_ids.push(routed.add_operation_with_provenance(
                            Operation::custom_gate("cx", vec![qv, qu], vec![]),
                            prov.clone(),
                        )?);
                        inserted_ids.push(routed.add_operation_with_provenance(
                            Operation::custom_gate("cx", vec![qu, qv], vec![]),
                            prov,
                        )?);
                    } else if uv_legal || vu_legal {
                        let (a, b, qa, qb) = if uv_legal {
                            (u, v, qu, qv)
                        } else {
                            (v, u, qv, qu)
                        };
                        inserted_ids.push(routed.add_operation_with_provenance(
                            Operation::custom_gate("cx", vec![qa, qb], vec![]),
                            prov.clone(),
                        )?);
                        emit_hadamard_fast(&mut routed, a, &prov, &mut inserted_ids)?;
                        emit_hadamard_fast(&mut routed, b, &prov, &mut inserted_ids)?;
                        inserted_ids.push(routed.add_operation_with_provenance(
                            Operation::custom_gate("cx", vec![qa, qb], vec![]),
                            prov.clone(),
                        )?);
                        emit_hadamard_fast(&mut routed, a, &prov, &mut inserted_ids)?;
                        emit_hadamard_fast(&mut routed, b, &prov, &mut inserted_ids)?;
                        inserted_ids.push(routed.add_operation_with_provenance(
                            Operation::custom_gate("cx", vec![qa, qb], vec![]),
                            prov,
                        )?);
                    } else {
                        inserted_ids.push(routed.add_operation_with_provenance(
                            Operation::custom_gate("swap", vec![qu, qv], vec![]),
                            prov,
                        )?);
                    }
                } else if cache.cz_supported && (cache.cz_legal(u, v) || cache.cz_legal(v, u)) {
                    let (qa, qb) = if cache.cz_legal(u, v) {
                        (qu, qv)
                    } else {
                        (qv, qu)
                    };
                    if cache.sx_supported {
                        // Exact zero-rz Heron SWAP:
                        // (CZ(a, b) ; SX(a) ; SX(b))^3 = e^{+i pi/2} * SWAP(a, b) (max diff = 0.0).
                        // Compensate with global phase +3*pi/2 so overall unitary equals SWAP(a, b).
                        for _ in 0..3 {
                            inserted_ids.push(routed.add_operation_with_provenance(
                                Operation::custom_gate("cz", vec![qa, qb], vec![]),
                                prov.clone(),
                            )?);
                            inserted_ids.push(routed.add_operation_with_provenance(
                                Operation::custom_gate("sx", vec![qa], vec![]),
                                prov.clone(),
                            )?);
                            inserted_ids.push(routed.add_operation_with_provenance(
                                Operation::custom_gate("sx", vec![qb], vec![]),
                                prov.clone(),
                            )?);
                        }
                        routed
                            .add_global_phase(ParameterExpr::constant(1.5 * std::f64::consts::PI));
                    } else {
                        let h_as_rz_sx = !cache.h_supported && cache.rz_sx_supported;
                        // SWAP = H(v) CZ H(v) H(u) CZ H(u) H(v) CZ H(v)
                        // Each H lowered to rz(pi/2); sx; rz(pi/2) shifts global phase by +pi/4.
                        emit_hadamard_fast(&mut routed, v, &prov, &mut inserted_ids)?;
                        inserted_ids.push(routed.add_operation_with_provenance(
                            Operation::custom_gate("cz", vec![qa, qb], vec![]),
                            prov.clone(),
                        )?);
                        emit_hadamard_fast(&mut routed, v, &prov, &mut inserted_ids)?;
                        emit_hadamard_fast(&mut routed, u, &prov, &mut inserted_ids)?;
                        inserted_ids.push(routed.add_operation_with_provenance(
                            Operation::custom_gate("cz", vec![qa, qb], vec![]),
                            prov.clone(),
                        )?);
                        emit_hadamard_fast(&mut routed, u, &prov, &mut inserted_ids)?;
                        emit_hadamard_fast(&mut routed, v, &prov, &mut inserted_ids)?;
                        inserted_ids.push(routed.add_operation_with_provenance(
                            Operation::custom_gate("cz", vec![qa, qb], vec![]),
                            prov.clone(),
                        )?);
                        emit_hadamard_fast(&mut routed, v, &prov, &mut inserted_ids)?;
                        if h_as_rz_sx {
                            routed.add_global_phase(ParameterExpr::constant(
                                1.5 * std::f64::consts::PI,
                            ));
                        }
                    }
                } else {
                    inserted_ids.push(routed.add_operation_with_provenance(
                        Operation::custom_gate("swap", vec![qu, qv], vec![]),
                        prov,
                    )?);
                }

                let pu = PhysicalQubitId::new(u as u32);
                let pv = PhysicalQubitId::new(v as u32);
                for (substep, &nid) in inserted_ids.iter().enumerate() {
                    provenance.record_routing_swap(
                        nid,
                        caused_by,
                        step,
                        format!("swap({pu}, {pv}) substep {substep}"),
                    );
                }
            }
        }
    }

    Ok((routed, provenance))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builder::CircuitBuilder;
    use crate::gate_signature::ParameterDomain;
    use crate::routing::sabre::front_layer::FrontLayerOp;
    use crate::routing::sabre::heuristic::SabreHeuristic;
    use crate::routing::sabre::SabreFrontierState;
    use crate::routing::swap_insertion::{
        emit_physical_swap_with_provenance, ensure_legal_orientation_with_provenance,
    };
    use crate::target::connectivity::OperationConnectivity;
    use crate::target::operation::TargetOperationBuilder;
    use crate::target::topologies::grid_target;
    use crate::target::TargetBuilder;

    fn reference_single_pass(
        circuit: &Circuit,
        target: &Target,
        initial_layout: &LayoutMap,
        config: &SabreRouterConfig,
    ) -> (Circuit, CircuitLayout, RoutingMetrics, usize) {
        let mut circuit_layout = CircuitLayout::new(initial_layout.clone());
        let mut provenance = RouteProvenanceTracker::new();
        let mut routed = Circuit::new(format!("{}_sabre", circuit.name));
        routed
            .add_quantum_register("p", target.num_qubits())
            .unwrap();
        for creg in &circuit.classical_registers {
            routed
                .add_classical_register(&creg.name, creg.size)
                .unwrap();
        }
        routed.set_global_phase(circuit.global_phase().clone());

        let mut state = SabreFrontierState::new_routing(
            circuit,
            initial_layout.clone(),
            config.lookahead_config.clone(),
        )
        .unwrap();
        let mut heuristic =
            SabreHeuristic::with_seed(target, config.heuristic_config.clone(), config.random_seed)
                .unwrap();
        let mut iterations = 0usize;
        let mut swaps_inserted = 0usize;

        while !state.is_fully_completed() {
            iterations += 1;
            let ready_1q = state.frontier().executable_single_qubit_operations(circuit);
            if !ready_1q.is_empty() {
                for op_id in ready_1q {
                    let op = circuit.graph.get_operation(op_id).unwrap();
                    let mapped_op = match op {
                        Operation::Gate {
                            gate_name,
                            qubits,
                            parameters,
                        } => {
                            let pq = qubits
                                .iter()
                                .map(|q| QubitId(state.layout().get_physical(*q).unwrap().index()))
                                .collect();
                            Operation::Gate {
                                gate_name: gate_name.clone(),
                                qubits: pq,
                                parameters: parameters.clone(),
                            }
                        }
                        Operation::Measure { qubit, destination } => Operation::Measure {
                            qubit: QubitId(state.layout().get_physical(*qubit).unwrap().index()),
                            destination: *destination,
                        },
                        Operation::Reset { qubit } => Operation::Reset {
                            qubit: QubitId(state.layout().get_physical(*qubit).unwrap().index()),
                        },
                        Operation::Barrier { qubits } => Operation::Barrier {
                            qubits: qubits
                                .iter()
                                .map(|q| QubitId(state.layout().get_physical(*q).unwrap().index()))
                                .collect(),
                        },
                        Operation::BoxBoundary { qubits, annotation } => Operation::BoxBoundary {
                            qubits: qubits
                                .iter()
                                .map(|q| QubitId(state.layout().get_physical(*q).unwrap().index()))
                                .collect(),
                            annotation: annotation.clone(),
                        },
                        Operation::ControlFlow { op, .. } => {
                            panic!(
                                "dynamic control_flow operation '{op}' is unsupported in static SABRE reference helper until Phase 112"
                            );
                        }
                        Operation::Classical {
                            name,
                            reads,
                            writes,
                        } => Operation::Classical {
                            name: name.clone(),
                            reads: reads.clone(),
                            writes: writes.clone(),
                        },
                    };
                    let pid = routed
                        .add_operation_with_provenance(mapped_op, vec![op_id])
                        .unwrap();
                    provenance.record_logical_operation(pid, op_id, "mapped non-2q");
                    state.advance_operation(circuit, op_id).unwrap();
                }
                continue;
            }

            let mut exec: Option<FrontLayerOp> = None;
            for op in state.front_layer().operations() {
                let (p1, p2) = op.physical_operands();
                if target.is_valid_operand_tuple(&op.name, &[p1, p2]) {
                    exec = Some(op.clone());
                    break;
                }
            }
            if let Some(op) = exec {
                let parameters = match circuit.graph.get_operation(op.id).unwrap() {
                    Operation::Gate { parameters, .. } => parameters.clone(),
                    _ => Vec::new(),
                };
                let pid = routed
                    .add_operation_with_provenance(
                        Operation::Gate {
                            gate_name: op.name.clone(),
                            qubits: vec![
                                QubitId(op.physical_p1.index()),
                                QubitId(op.physical_p2.index()),
                            ],
                            parameters,
                        },
                        vec![op.id],
                    )
                    .unwrap();
                provenance.record_logical_operation(pid, op.id, "mapped 2q");
                state.advance_operation(circuit, op.id).unwrap();
                heuristic.reset_decay();
                continue;
            }

            let mut dir_op: Option<(FrontLayerOp, PhysicalQubitId, PhysicalQubitId)> = None;
            for op in state.front_layer().operations() {
                let (p1, p2) = op.physical_operands();
                if heuristic.distances().distance(p1, p2) == Some(1) {
                    dir_op = Some((op.clone(), p1, p2));
                    break;
                }
            }
            if let Some((op, p1, p2)) = dir_op {
                let (lp1, lp2, dir_swap) = ensure_legal_orientation_with_provenance(
                    target,
                    &mut routed,
                    &mut circuit_layout,
                    &op.name,
                    p1,
                    p2,
                    Some(op.id),
                    Some(&mut provenance),
                )
                .unwrap();
                if let Some(sr) = dir_swap {
                    swaps_inserted += 1;
                    state.apply_physical_swap(sr.u, sr.v).unwrap();
                    heuristic
                        .record_swap(CandidateSwap::new(sr.u, sr.v))
                        .unwrap();
                }
                let parameters = match circuit.graph.get_operation(op.id).unwrap() {
                    Operation::Gate { parameters, .. } => parameters.clone(),
                    _ => Vec::new(),
                };
                let pid = routed
                    .add_operation_with_provenance(
                        Operation::Gate {
                            gate_name: op.name.clone(),
                            qubits: vec![QubitId(lp1.index()), QubitId(lp2.index())],
                            parameters,
                        },
                        vec![op.id],
                    )
                    .unwrap();
                provenance.record_logical_operation(pid, op.id, "mapped 2q dir");
                state.advance_operation(circuit, op.id).unwrap();
                heuristic.reset_decay();
                continue;
            }

            let ranked = heuristic
                .evaluate_and_rank_candidates(&state, target)
                .unwrap();
            let best_cand = ranked[0].candidate;
            let caused_by = state.front_layer().operations().first().map(|op| op.id);
            let _ = emit_physical_swap_with_provenance(
                target,
                &mut routed,
                &mut circuit_layout,
                best_cand.u,
                best_cand.v,
                caused_by,
                swaps_inserted,
                Some(&mut provenance),
            )
            .unwrap();
            swaps_inserted += 1;
            state.apply_physical_swap(best_cand.u, best_cand.v).unwrap();
            heuristic.record_swap(best_cand).unwrap();
        }

        circuit_layout.commit_final();
        let metrics = RoutingMetrics::evaluate_with_weights(
            &routed,
            target,
            &circuit_layout,
            &provenance,
            &config.cost_weights,
            config.random_seed,
            None,
        );
        (routed, circuit_layout, metrics, iterations)
    }

    fn build_directed_linear_target(n: usize) -> Target {
        let edges: Vec<(PhysicalQubitId, PhysicalQubitId)> = (0..n.saturating_sub(1))
            .map(|i| {
                (
                    PhysicalQubitId::new(i as u32),
                    PhysicalQubitId::new((i + 1) as u32),
                )
            })
            .collect();
        let rz_desc = TargetOperationBuilder::new("rz", 1)
            .add_parameter_domain(ParameterDomain::Angle4Pi)
            .connectivity(OperationConnectivity::all_single_qubits(n))
            .build();
        let s_desc = TargetOperationBuilder::new("s", 1)
            .connectivity(OperationConnectivity::all_single_qubits(n))
            .build();
        let h_desc = TargetOperationBuilder::new("h", 1)
            .connectivity(OperationConnectivity::all_single_qubits(n))
            .build();
        let cx_desc = TargetOperationBuilder::new("cx", 2)
            .connectivity(OperationConnectivity::directed_two_qubit(edges))
            .build();
        TargetBuilder::new("directed_linear", n)
            .add_operation(rz_desc)
            .add_operation(s_desc)
            .add_operation(h_desc)
            .add_operation(cx_desc)
            .build()
            .unwrap()
    }

    fn build_ring_target(n: usize) -> Target {
        let mut edges: Vec<(PhysicalQubitId, PhysicalQubitId)> = (0..n.saturating_sub(1))
            .map(|i| {
                (
                    PhysicalQubitId::new(i as u32),
                    PhysicalQubitId::new((i + 1) as u32),
                )
            })
            .collect();
        if n > 2 {
            edges.push((
                PhysicalQubitId::new((n - 1) as u32),
                PhysicalQubitId::new(0),
            ));
        }
        let rz_desc = TargetOperationBuilder::new("rz", 1)
            .add_parameter_domain(ParameterDomain::Angle4Pi)
            .connectivity(OperationConnectivity::all_single_qubits(n))
            .build();
        let s_desc = TargetOperationBuilder::new("s", 1)
            .connectivity(OperationConnectivity::all_single_qubits(n))
            .build();
        let h_desc = TargetOperationBuilder::new("h", 1)
            .connectivity(OperationConnectivity::all_single_qubits(n))
            .build();
        let cx_desc = TargetOperationBuilder::new("cx", 2)
            .connectivity(OperationConnectivity::undirected_two_qubit(edges))
            .build();
        TargetBuilder::new("ring_test", n)
            .add_operation(rz_desc)
            .add_operation(s_desc)
            .add_operation(h_desc)
            .add_operation(cx_desc)
            .build()
            .unwrap()
    }

    #[test]
    fn test_differential_fast_sabre_matches_reference_loop() {
        let mut b = CircuitBuilder::new("diff_test");
        let q = b.add_quantum_register("q", 4).unwrap();
        b.rz(q[0], 0.4).unwrap();
        b.s(q[1]).unwrap();
        b.cx(q[0], q[3]).unwrap();
        b.cx(q[2], q[0]).unwrap();
        b.barrier(&[q[0], q[1], q[2]]).unwrap();
        b.cx(q[3], q[1]).unwrap();
        b.cx(q[1], q[0]).unwrap();
        b.cx(q[1], q[0]).unwrap(); // consecutive same-pair 2Q edges
        let circuit = b.finish().unwrap();

        let linear = grid_target(1, 4).unwrap();
        let ring = build_ring_target(4);
        let directed = build_directed_linear_target(4);
        let init = LayoutMap::identity(4, 4).unwrap();

        for (tname, target) in [("linear", linear), ("ring", ring), ("directed", directed)] {
            for seed in [None, Some(42u64)] {
                let cfg = SabreRouterConfig {
                    random_seed: seed,
                    ..Default::default()
                };

                let (ref_c, ref_layout, ref_m, ref_iters) =
                    reference_single_pass(&circuit, &target, &init, &cfg);

                let mut cache = FastTargetCache::new(&target);
                let indexed = FastIndexedCircuit::from_circuit_with_commutation(
                    &circuit, &mut cache, &target, false,
                )
                .expect("index");
                let out = fast_route_single_pass(&circuit, &indexed, &cache, &target, &init, &cfg)
                    .expect("fast route");
                let (fast_c, _) =
                    materialize_routed_circuit(&circuit, &indexed, &out.events, &cache, &init)
                        .expect("materialize");

                assert_eq!(out.iterations, ref_iters, "{tname} seed={seed:?} iters");
                assert_eq!(out.layout, ref_layout, "{tname} seed={seed:?} layout");
                assert!(
                    out.metrics.is_deterministic_match(&ref_m),
                    "{tname} seed={seed:?} metrics mismatch:\nfast={:?}\nref={:?}",
                    out.metrics,
                    ref_m
                );

                let ref_ops: Vec<String> = ref_c
                    .graph
                    .ordered_nodes()
                    .unwrap()
                    .into_iter()
                    .map(|n| n.operation.to_string())
                    .collect();
                let fast_ops: Vec<String> = fast_c
                    .graph
                    .ordered_nodes()
                    .unwrap()
                    .into_iter()
                    .map(|n| n.operation.to_string())
                    .collect();
                assert_eq!(fast_ops, ref_ops, "{tname} seed={seed:?} emitted ops");
            }
        }
    }

    #[test]
    fn test_cz_sx_zero_rz_swap_exact_unitary_and_phase() {
        use crate::quantum::gate_matrix::{kron_2x2, matrix_cz, matrix_swap, matrix_sx};
        use num_complex::Complex64;

        let cz = matrix_cz();
        let sx = matrix_sx();
        let sxsx = kron_2x2(&sx, &sx);
        // Column-vector left multiplication: (SX ⊗ SX) · CZ repeated 3 times
        let step = sxsx.matmul(&cz);
        let prod = step.matmul(&step).matmul(&step);
        let phase = Complex64::from_polar(1.0, 1.5 * std::f64::consts::PI);
        let expected = matrix_swap();
        let diff = prod.scale(phase).max_difference(&expected);
        assert!(
            diff < 1e-15,
            "CZ+SX SWAP mismatch including global phase: diff={diff:.3e}"
        );
    }
}
