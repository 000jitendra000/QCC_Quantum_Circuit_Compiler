//! QccIR basic-block dependency DAG encapsulating petgraph internally.
//!
//! # Critical Invariants
//! - **No Exposed Graph Indices**: `petgraph::graph::NodeIndex` and `EdgeIndex` are strictly
//!   private. All external identifiers use QCC-owned stable [`OperationId`].
//! - **Per-Wire Data Hazard Modeling**: Dependency edges are induced using [`WireAccessState`]
//!   to correctly model Read-After-Write (RAW), Write-After-Read (WAR), and Write-After-Write (WAW).
//! - **Deterministic Topological Traversal**: Graph traversals use Kahn's algorithm with
//!   a deterministic priority queue ordered by [`OperationId`] / sequence number.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

use petgraph::algo::is_cyclic_directed;
use petgraph::graph::NodeIndex;
use petgraph::stable_graph::StableDiGraph;
use petgraph::visit::{EdgeRef, IntoEdgeReferences, NodeIndexable};
use petgraph::Direction;

use crate::ir::edge::{DependencyKind, WireDependency};
use crate::ir::error::IrError;
use crate::ir::node::{NodeData, OperationId};
use crate::ir::operation::Operation;
use crate::ir::wire::{QubitId, WireAccessState, WireId};

/// Canonical QccIR basic-block dependency directed acyclic graph.
#[derive(Clone, Debug)]
pub struct CircuitGraph {
    /// Internal petgraph stable directed graph.
    graph: StableDiGraph<NodeData, WireDependency>,
    /// Map from stable semantic ID to internal petgraph node index.
    node_map: HashMap<OperationId, NodeIndex>,
    /// Map from internal node index to stable semantic ID.
    id_map: HashMap<NodeIndex, OperationId>,
    /// Per-wire access state for quantum and classical wires.
    access_states: HashMap<WireId, WireAccessState>,
    /// Next available operation ID number.
    next_id: u64,
    /// Next available sequence number.
    next_sequence: u64,
}

impl Default for CircuitGraph {
    fn default() -> Self {
        Self::new()
    }
}

impl CircuitGraph {
    /// Creates a new empty `CircuitGraph`.
    pub fn new() -> Self {
        Self {
            graph: StableDiGraph::new(),
            node_map: HashMap::new(),
            id_map: HashMap::new(),
            access_states: HashMap::new(),
            next_id: 1,
            next_sequence: 1,
        }
    }

    /// Number of operations (nodes) in the graph.
    #[inline]
    pub fn node_count(&self) -> usize {
        self.graph.node_count()
    }

    /// Number of dependency edges in the graph.
    #[inline]
    pub fn edge_count(&self) -> usize {
        self.graph.edge_count()
    }

    /// Returns `true` if the graph contains no operations.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.graph.node_count() == 0
    }

    /// Returns `true` if operation with the given ID exists in the graph.
    #[inline]
    pub fn contains_operation(&self, id: OperationId) -> bool {
        self.node_map.contains_key(&id)
    }

    /// Returns node data for the operation, if found.
    pub fn get_node(&self, id: OperationId) -> Option<&NodeData> {
        self.node_map
            .get(&id)
            .and_then(|&idx| self.graph.node_weight(idx))
    }

    /// Returns a reference to the operation payload, if found.
    pub fn get_operation(&self, id: OperationId) -> Option<&Operation> {
        self.get_node(id).map(|node| &node.operation)
    }

    /// Returns the next operation ID that will be allocated.
    #[inline]
    pub fn next_operation_id(&self) -> OperationId {
        OperationId(self.next_id)
    }

    /// Returns the next sequence number that will be assigned.
    #[inline]
    pub fn next_sequence_number(&self) -> u64 {
        self.next_sequence
    }

    /// Allocates a new unique [`OperationId`] without inserting a node yet.
    pub fn allocate_operation_id(&mut self) -> OperationId {
        let op_id = OperationId(self.next_id);
        self.next_id += 1;
        op_id
    }

    /// Adds an operation to the graph, automatically inducing typed dependency edges
    /// on affected quantum and classical wires using [`WireAccessState`].
    pub fn add_operation(&mut self, operation: Operation) -> Result<OperationId, IrError> {
        let op_id = OperationId(self.next_id);
        self.next_id += 1;

        let seq = self.next_sequence;
        self.next_sequence += 1;

        let node_data = NodeData::new(op_id, seq, operation);
        self.add_node_data_internal(node_data)
    }

    /// Adds an operation to the graph with explicit provenance tracking, automatically
    /// inducing typed dependency edges on affected quantum and classical wires.
    pub fn add_operation_with_provenance(
        &mut self,
        operation: Operation,
        provenance: Vec<OperationId>,
    ) -> Result<OperationId, IrError> {
        let op_id = OperationId(self.next_id);
        self.next_id += 1;

        let seq = self.next_sequence;
        self.next_sequence += 1;

        let node_data = NodeData::with_provenance(op_id, seq, operation, provenance);
        self.add_node_data_internal(node_data)
    }

    /// Internal helper to insert a complete [`NodeData`] item and connect its wire dependencies.
    fn add_node_data_internal(&mut self, node_data: NodeData) -> Result<OperationId, IrError> {
        let op_id = node_data.id;
        if self.node_map.contains_key(&op_id) {
            return Err(IrError::Validation(
                crate::ir::error::IrValidationError::InvalidOperationIdSequence {
                    message: format!("duplicate operation ID {:?}", op_id),
                },
            ));
        }

        let effects_opt;
        let (quantum_writes, classical_reads, classical_writes, is_barrier): (
            &[QubitId],
            &[crate::ir::wire::ClassicalBitId],
            &[crate::ir::wire::ClassicalBitId],
            bool,
        ) = match &node_data.operation {
            Operation::Gate { qubits, .. } => {
                if qubits.len() == 2 && qubits[0] == qubits[1] {
                    return Err(IrError::Validation(
                        crate::ir::error::IrValidationError::WireDependencyInconsistent {
                            reason: format!(
                                "operation '{}' references duplicate qubit {}",
                                node_data.operation.name(),
                                qubits[0]
                            ),
                        },
                    ));
                } else if qubits.len() > 2 {
                    let mut distinct = std::collections::HashSet::with_capacity(qubits.len());
                    for &q in qubits {
                        if !distinct.insert(q) {
                            return Err(IrError::Validation(
                                crate::ir::error::IrValidationError::WireDependencyInconsistent {
                                    reason: format!(
                                        "operation '{}' references duplicate qubit {}",
                                        node_data.operation.name(),
                                        q
                                    ),
                                },
                            ));
                        }
                    }
                }
                (qubits.as_slice(), &[], &[], false)
            }
            _ => {
                effects_opt = Some(node_data.operation.wire_effects());
                let effects = effects_opt.as_ref().expect("just set");
                if effects.quantum_writes.len() == 2
                    && effects.quantum_writes[0] == effects.quantum_writes[1]
                {
                    return Err(IrError::Validation(
                        crate::ir::error::IrValidationError::WireDependencyInconsistent {
                            reason: format!(
                                "operation '{}' references duplicate qubit {}",
                                node_data.operation.name(),
                                effects.quantum_writes[0]
                            ),
                        },
                    ));
                } else if effects.quantum_writes.len() > 2 {
                    let mut distinct =
                        std::collections::HashSet::with_capacity(effects.quantum_writes.len());
                    for &q in &effects.quantum_writes {
                        if !distinct.insert(q) {
                            return Err(IrError::Validation(
                                crate::ir::error::IrValidationError::WireDependencyInconsistent {
                                    reason: format!(
                                        "operation '{}' references duplicate qubit {}",
                                        node_data.operation.name(),
                                        q
                                    ),
                                },
                            ));
                        }
                    }
                }
                (
                    effects.quantum_writes.as_slice(),
                    effects.classical_reads.as_slice(),
                    effects.classical_writes.as_slice(),
                    effects.is_barrier,
                )
            }
        };

        let quantum_writes_owned: Vec<QubitId> = if quantum_writes.is_empty() {
            Vec::new()
        } else {
            quantum_writes.to_vec()
        };
        let classical_reads_owned: Vec<crate::ir::wire::ClassicalBitId> =
            if classical_reads.is_empty() {
                Vec::new()
            } else {
                classical_reads.to_vec()
            };
        let classical_writes_owned: Vec<crate::ir::wire::ClassicalBitId> =
            if classical_writes.is_empty() {
                Vec::new()
            } else {
                classical_writes.to_vec()
            };

        let node_idx = self.graph.add_node(node_data);

        self.node_map.insert(op_id, node_idx);
        self.id_map.insert(node_idx, op_id);

        // 1. Quantum wire dependencies
        for &qubit in &quantum_writes_owned {
            let wire = WireId::Quantum(qubit);
            let state = self.access_states.entry(wire).or_default();
            let (prev_writer, prev_readers) = state.record_quantum_update(op_id);

            if let Some(prev) = prev_writer {
                let is_prev_barrier = self
                    .get_operation(prev)
                    .is_some_and(|op| matches!(op, Operation::Barrier { .. }));
                let kind = if is_barrier || is_prev_barrier {
                    DependencyKind::BarrierBoundary
                } else {
                    DependencyKind::QuantumOrder
                };
                self.add_edge_internal(prev, op_id, WireDependency::new(wire, kind))?;
            }
            for reader in prev_readers {
                let is_reader_barrier = self
                    .get_operation(reader)
                    .is_some_and(|op| matches!(op, Operation::Barrier { .. }));
                let kind = if is_barrier || is_reader_barrier {
                    DependencyKind::BarrierBoundary
                } else {
                    DependencyKind::QuantumOrder
                };
                self.add_edge_internal(reader, op_id, WireDependency::new(wire, kind))?;
            }
        }

        // 2. Classical wire reads (RAW)
        for &bit in &classical_reads_owned {
            let wire = WireId::Classical(bit);
            let state = self.access_states.entry(wire).or_default();
            if let Some(prev_writer) = state.record_read(op_id) {
                self.add_edge_internal(
                    prev_writer,
                    op_id,
                    WireDependency::new(wire, DependencyKind::ClassicalRaw),
                )?;
            }
        }

        // 3. Classical wire writes (WAW and WAR)
        for &bit in &classical_writes_owned {
            let wire = WireId::Classical(bit);
            let state = self.access_states.entry(wire).or_default();
            let (prev_writer, prev_readers) = state.record_write(op_id);

            // Write-After-Write
            if let Some(prev) = prev_writer {
                if prev != op_id {
                    self.add_edge_internal(
                        prev,
                        op_id,
                        WireDependency::new(wire, DependencyKind::ClassicalWaw),
                    )?;
                }
            }

            // Write-After-Read (to all outstanding readers; skip self when one op reads & writes the same bit)
            for reader in prev_readers {
                if reader != op_id {
                    self.add_edge_internal(
                        reader,
                        op_id,
                        WireDependency::new(wire, DependencyKind::ClassicalWar),
                    )?;
                }
            }
        }

        Ok(op_id)
    }

    /// Internal helper to insert a dependency edge between two operations.
    fn add_edge_internal(
        &mut self,
        from: OperationId,
        to: OperationId,
        dep: WireDependency,
    ) -> Result<(), IrError> {
        let from_idx = *self
            .node_map
            .get(&from)
            .ok_or(IrError::UnknownOperation { id: from })?;
        let to_idx = *self
            .node_map
            .get(&to)
            .ok_or(IrError::UnknownOperation { id: to })?;

        // Prevent self-loops
        if from_idx == to_idx {
            return Err(IrError::CycleDetected);
        }

        // Avoid duplicate identical edges
        let already_exists = self
            .graph
            .edges_connecting(from_idx, to_idx)
            .any(|e| *e.weight() == dep);

        if !already_exists {
            self.graph.add_edge(from_idx, to_idx, dep);
        }

        Ok(())
    }

    /// Directly adds a typed dependency edge between two operations.
    pub fn add_dependency_edge(
        &mut self,
        from: OperationId,
        to: OperationId,
        dep: WireDependency,
    ) -> Result<(), IrError> {
        self.add_edge_internal(from, to, dep)?;
        if is_cyclic_directed(&self.graph) {
            return Err(IrError::CycleDetected);
        }
        Ok(())
    }

    /// Returns `true` if the graph contains any directed cycle.
    pub fn is_cyclic(&self) -> bool {
        is_cyclic_directed(&self.graph)
    }

    /// Returns an iterator over all direct predecessors of `id` and their connecting dependency edge.
    pub fn predecessors(&self, id: OperationId) -> Vec<(OperationId, WireDependency)> {
        let mut preds = Vec::new();
        if let Some(&node_idx) = self.node_map.get(&id) {
            for edge in self.graph.edges_directed(node_idx, Direction::Incoming) {
                let source_idx = edge.source();
                if let Some(&source_id) = self.id_map.get(&source_idx) {
                    preds.push((source_id, edge.weight().clone()));
                }
            }
        }
        preds
    }

    /// Returns an iterator over all direct successors of `id` and their connecting dependency edge.
    pub fn successors(&self, id: OperationId) -> Vec<(OperationId, WireDependency)> {
        let mut succs = Vec::new();
        if let Some(&node_idx) = self.node_map.get(&id) {
            for edge in self.graph.edges_directed(node_idx, Direction::Outgoing) {
                let target_idx = edge.target();
                if let Some(&target_id) = self.id_map.get(&target_idx) {
                    succs.push((target_id, edge.weight().clone()));
                }
            }
        }
        succs
    }

    /// Returns the unique direct successor on quantum wire `qubit` without allocating.
    #[inline]
    pub(crate) fn adjacent_quantum_successor(
        &self,
        id: OperationId,
        qubit: QubitId,
    ) -> Option<OperationId> {
        let wire = WireId::Quantum(qubit);
        let node_idx = *self.node_map.get(&id)?;
        let mut direct_succ = None;
        for edge in self.graph.edges_directed(node_idx, Direction::Outgoing) {
            if edge.weight().wire == wire {
                if direct_succ.is_some() {
                    return None;
                }
                direct_succ = Some(*self.id_map.get(&edge.target())?);
            }
        }
        direct_succ
    }

    /// Returns the unique direct predecessor on quantum wire `qubit` without allocating.
    #[inline]
    pub(crate) fn adjacent_quantum_predecessor(
        &self,
        id: OperationId,
        qubit: QubitId,
    ) -> Option<OperationId> {
        let wire = WireId::Quantum(qubit);
        let node_idx = *self.node_map.get(&id)?;
        let mut direct_pred = None;
        for edge in self.graph.edges_directed(node_idx, Direction::Incoming) {
            if edge.weight().wire == wire {
                if direct_pred.is_some() {
                    return None;
                }
                direct_pred = Some(*self.id_map.get(&edge.source())?);
            }
        }
        direct_pred
    }

    /// Returns `true` if `id` has any incoming or outgoing classical/non-quantum dependency edge.
    #[inline]
    pub(crate) fn has_classical_or_nonquantum_dependency(&self, id: OperationId) -> bool {
        let Some(&node_idx) = self.node_map.get(&id) else {
            return false;
        };
        let is_classical = |dep: &WireDependency| {
            matches!(
                dep.kind,
                DependencyKind::ClassicalRaw
                    | DependencyKind::ClassicalWar
                    | DependencyKind::ClassicalWaw
            ) || !matches!(dep.wire, WireId::Quantum(_))
        };
        self.graph
            .edges_directed(node_idx, Direction::Incoming)
            .any(|e| is_classical(e.weight()))
            || self
                .graph
                .edges_directed(node_idx, Direction::Outgoing)
                .any(|e| is_classical(e.weight()))
    }

    /// Iterates direct successor `OperationId`s without allocating a vector or cloning edge weights.
    #[inline]
    pub(crate) fn for_each_successor_id(&self, id: OperationId, mut f: impl FnMut(OperationId)) {
        if let Some(&node_idx) = self.node_map.get(&id) {
            for edge in self.graph.edges_directed(node_idx, Direction::Outgoing) {
                if let Some(&succ_id) = self.id_map.get(&edge.target()) {
                    f(succ_id);
                }
            }
        }
    }

    /// Iterates direct predecessor `OperationId`s without allocating a vector or cloning edge weights.
    #[inline]
    pub(crate) fn for_each_predecessor_id(&self, id: OperationId, mut f: impl FnMut(OperationId)) {
        if let Some(&node_idx) = self.node_map.get(&id) {
            for edge in self.graph.edges_directed(node_idx, Direction::Incoming) {
                if let Some(&pred_id) = self.id_map.get(&edge.source()) {
                    f(pred_id);
                }
            }
        }
    }

    /// Computes critical-path DAG depth without allocating per-node predecessor vectors or hash maps.
    pub(crate) fn critical_path_depth(&self) -> Result<usize, IrError> {
        let order = self.deterministic_topological_order()?;
        if order.is_empty() {
            return Ok(0);
        }
        let mut depths = vec![0usize; self.graph.node_bound()];
        let mut max_depth = 0usize;
        for id in order {
            let Some(&idx) = self.node_map.get(&id) else {
                continue;
            };
            let mut max_pred = 0usize;
            for edge in self.graph.edges_directed(idx, Direction::Incoming) {
                max_pred = max_pred.max(depths[edge.source().index()]);
            }
            let d = max_pred + 1;
            depths[idx.index()] = d;
            if d > max_depth {
                max_depth = d;
            }
        }
        Ok(max_depth)
    }

    /// Returns `true` if there is a direct dependency edge `from -> to` on `wire`.
    #[inline]
    pub(crate) fn has_direct_wire_edge(
        &self,
        from: OperationId,
        to: OperationId,
        wire: WireId,
    ) -> bool {
        let Some(&from_idx) = self.node_map.get(&from) else {
            return false;
        };
        let Some(&to_idx) = self.node_map.get(&to) else {
            return false;
        };
        self.graph
            .edges_directed(from_idx, Direction::Outgoing)
            .any(|edge| edge.target() == to_idx && edge.weight().wire == wire)
    }

    /// Returns all edges in the graph as tuples `(from, to, dependency)`.
    pub fn all_edges(&self) -> Vec<(OperationId, OperationId, WireDependency)> {
        let mut edges = Vec::with_capacity(self.graph.edge_count());
        for edge in self.graph.edge_references() {
            if let (Some(&from_id), Some(&to_id)) = (
                self.id_map.get(&edge.source()),
                self.id_map.get(&edge.target()),
            ) {
                edges.push((from_id, to_id, edge.weight().clone()));
            }
        }
        edges
    }

    /// Computes a strictly deterministic topological ordering of all operations in the graph.
    ///
    /// Uses Kahn's algorithm with a [`BinaryHeap`] min-priority queue ordered by [`OperationId`].
    /// Any tie-break is resolved deterministically by operation ID sequence number, guaranteeing
    /// identical output sequences across repeated executions and platforms.
    ///
    /// # Errors
    /// Returns [`IrError::CycleDetected`] if a cycle exists in the graph.
    pub fn deterministic_topological_order(&self) -> Result<Vec<OperationId>, IrError> {
        let node_count = self.graph.node_count();
        if node_count == 0 {
            return Ok(Vec::new());
        }

        // 1. Calculate in-degrees using a flat Vec indexed by NodeIndex
        let mut in_degrees: Vec<usize> = vec![0usize; self.graph.node_bound()];
        let mut ready_queue: BinaryHeap<Reverse<OperationId>> =
            BinaryHeap::with_capacity(node_count.min(256));
        for idx in self.graph.node_indices() {
            let deg = self.graph.edges_directed(idx, Direction::Incoming).count();
            in_degrees[idx.index()] = deg;
            if deg == 0 {
                if let Some(&op_id) = self.id_map.get(&idx) {
                    ready_queue.push(Reverse(op_id));
                }
            }
        }

        let mut order = Vec::with_capacity(node_count);

        // 3. Process ready queue in deterministic order (min OperationId via BinaryHeap<Reverse>)
        while let Some(Reverse(op_id)) = ready_queue.pop() {
            order.push(op_id);
            let node_idx = *self
                .node_map
                .get(&op_id)
                .expect("node_map consistency invariant");

            for edge in self.graph.edges_directed(node_idx, Direction::Outgoing) {
                let succ_idx = edge.target();
                let deg = &mut in_degrees[succ_idx.index()];
                *deg = deg.saturating_sub(1);
                if *deg == 0 {
                    let succ_id = *self
                        .id_map
                        .get(&succ_idx)
                        .expect("id_map consistency invariant");
                    ready_queue.push(Reverse(succ_id));
                }
            }
        }

        if order.len() != node_count {
            return Err(IrError::CycleDetected);
        }

        Ok(order)
    }

    /// Validates wire consistency across all graph edges without intermediate edge Vec clones.
    pub(crate) fn validate_wire_edges(&self) -> Result<(), crate::ir::error::IrValidationError> {
        use crate::ir::error::IrValidationError;
        for edge in self.graph.edge_references() {
            let src_idx = edge.source();
            let dst_idx = edge.target();
            let dep = edge.weight();
            let from_node = self.graph.node_weight(src_idx).ok_or_else(|| {
                IrValidationError::WireDependencyInconsistent {
                    reason: "edge references missing source node".to_string(),
                }
            })?;
            let to_node = self.graph.node_weight(dst_idx).ok_or_else(|| {
                IrValidationError::WireDependencyInconsistent {
                    reason: "edge references missing target node".to_string(),
                }
            })?;
            let from_id = from_node.id;
            let to_id = to_node.id;
            let from_op = &from_node.operation;
            let to_op = &to_node.operation;

            match dep.wire {
                WireId::Quantum(q) => {
                    if !from_op.qubits().contains(&q) {
                        return Err(IrValidationError::WireDependencyInconsistent {
                            reason: format!(
                                "edge ({:?} -> {:?}) on quantum wire {} invalid: source does not touch wire",
                                from_id, to_id, q
                            ),
                        });
                    }
                    if !to_op.qubits().contains(&q) {
                        return Err(IrValidationError::WireDependencyInconsistent {
                            reason: format!(
                                "edge ({:?} -> {:?}) on quantum wire {} invalid: target does not touch wire",
                                from_id, to_id, q
                            ),
                        });
                    }
                }
                WireId::Classical(c) => {
                    let from_effects = from_op.wire_effects();
                    let to_effects = to_op.wire_effects();
                    match dep.kind {
                        DependencyKind::ClassicalRaw => {
                            if !from_effects.classical_writes.contains(&c) {
                                return Err(IrValidationError::WireDependencyInconsistent {
                                    reason: format!(
                                        "RAW edge ({:?} -> {:?}) on bit {}: source does not write to bit",
                                        from_id, to_id, c
                                    ),
                                });
                            }
                            if !to_effects.classical_reads.contains(&c) {
                                return Err(IrValidationError::WireDependencyInconsistent {
                                    reason: format!(
                                        "RAW edge ({:?} -> {:?}) on bit {}: target does not read bit",
                                        from_id, to_id, c
                                    ),
                                });
                            }
                        }
                        DependencyKind::ClassicalWar => {
                            if !from_effects.classical_reads.contains(&c) {
                                return Err(IrValidationError::WireDependencyInconsistent {
                                    reason: format!(
                                        "WAR edge ({:?} -> {:?}) on bit {}: source does not read bit",
                                        from_id, to_id, c
                                    ),
                                });
                            }
                            if !to_effects.classical_writes.contains(&c) {
                                return Err(IrValidationError::WireDependencyInconsistent {
                                    reason: format!(
                                        "WAR edge ({:?} -> {:?}) on bit {}: target does not write to bit",
                                        from_id, to_id, c
                                    ),
                                });
                            }
                        }
                        DependencyKind::ClassicalWaw => {
                            if !from_effects.classical_writes.contains(&c) {
                                return Err(IrValidationError::WireDependencyInconsistent {
                                    reason: format!(
                                        "WAW edge ({:?} -> {:?}) on bit {}: source does not write to bit",
                                        from_id, to_id, c
                                    ),
                                });
                            }
                            if !to_effects.classical_writes.contains(&c) {
                                return Err(IrValidationError::WireDependencyInconsistent {
                                    reason: format!(
                                        "WAW edge ({:?} -> {:?}) on bit {}: target does not write to bit",
                                        from_id, to_id, c
                                    ),
                                });
                            }
                        }
                        _ => {
                            return Err(IrValidationError::WireDependencyInconsistent {
                                reason: format!(
                                    "unexpected dependency kind {:?} on classical wire {}",
                                    dep.kind, c
                                ),
                            });
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Returns an iterator over all node payloads in the graph.
    pub fn nodes(&self) -> impl Iterator<Item = &NodeData> {
        self.graph.node_weights()
    }

    /// Returns all nodes in the graph in deterministic topological order.
    pub fn ordered_nodes(&self) -> Result<Vec<NodeData>, IrError> {
        let order = self.deterministic_topological_order()?;
        let mut nodes = Vec::with_capacity(order.len());
        for id in order {
            if let Some(node) = self.get_node(id) {
                nodes.push(node.clone());
            }
        }
        Ok(nodes)
    }

    /// Rebuilds a new `CircuitGraph` from an ordered list of [`NodeData`].
    ///
    /// Preserves existing [`OperationId`]s and provenances while re-indexing sequence
    /// numbers monotonically and reconstructing all quantum and classical wire
    /// dependencies according to [`WireAccessState`].
    pub fn rebuild_from_ordered_nodes(
        &self,
        ordered_nodes: Vec<NodeData>,
    ) -> Result<Self, IrError> {
        let n = ordered_nodes.len();
        let mut new_graph = CircuitGraph {
            graph: StableDiGraph::with_capacity(n, n * 2),
            node_map: HashMap::with_capacity(n),
            id_map: HashMap::with_capacity(n),
            access_states: HashMap::with_capacity(self.access_states.len()),
            next_id: 1,
            next_sequence: 1,
        };
        let mut max_id = self.next_id;

        for (i, mut node_data) in ordered_nodes.into_iter().enumerate() {
            if node_data.id.0 >= max_id {
                max_id = node_data.id.0 + 1;
            }
            node_data.sequence_number = (i + 1) as u64;
            new_graph.add_node_data_internal(node_data)?;
        }

        new_graph.next_id = max_id;
        new_graph.next_sequence = (new_graph.node_count() + 1) as u64;

        if new_graph.is_cyclic() {
            return Err(IrError::CycleDetected);
        }

        Ok(new_graph)
    }

    /// Reconstructs a `CircuitGraph` from explicit nodes and dependency edges.
    ///
    /// Restores internal mappings, sequence counters, access states, and verifies acyclicity.
    pub fn from_nodes_and_edges(
        nodes: Vec<NodeData>,
        edges: Vec<(OperationId, OperationId, WireDependency)>,
    ) -> Result<Self, IrError> {
        let mut graph = StableDiGraph::new();
        let mut node_map = HashMap::new();
        let mut id_map = HashMap::new();
        let mut max_id: u64 = 0;
        let mut max_seq: u64 = 0;

        for node_data in nodes {
            let op_id = node_data.id;
            let seq = node_data.sequence_number;
            if op_id.0 > max_id {
                max_id = op_id.0;
            }
            if seq > max_seq {
                max_seq = seq;
            }
            let idx = graph.add_node(node_data);
            node_map.insert(op_id, idx);
            id_map.insert(idx, op_id);
        }

        let mut circuit_graph = Self {
            graph,
            node_map,
            id_map,
            access_states: HashMap::new(),
            next_id: max_id + 1,
            next_sequence: max_seq + 1,
        };

        for (from, to, dep) in edges {
            circuit_graph.add_edge_internal(from, to, dep)?;
        }

        if circuit_graph.is_cyclic() {
            return Err(IrError::CycleDetected);
        }

        if let Ok(order) = circuit_graph.deterministic_topological_order() {
            for op_id in order {
                if let Some(op) = circuit_graph.get_operation(op_id) {
                    let effects = op.wire_effects();
                    for &qubit in &effects.quantum_writes {
                        let wire = WireId::Quantum(qubit);
                        circuit_graph
                            .access_states
                            .entry(wire)
                            .or_default()
                            .record_quantum_update(op_id);
                    }
                    for &bit in &effects.classical_reads {
                        let wire = WireId::Classical(bit);
                        circuit_graph
                            .access_states
                            .entry(wire)
                            .or_default()
                            .record_read(op_id);
                    }
                    for &bit in &effects.classical_writes {
                        let wire = WireId::Classical(bit);
                        circuit_graph
                            .access_states
                            .entry(wire)
                            .or_default()
                            .record_write(op_id);
                    }
                }
            }
        }

        Ok(circuit_graph)
    }
}

impl PartialEq for CircuitGraph {
    fn eq(&self, other: &Self) -> bool {
        if self.node_count() != other.node_count()
            || self.edge_count() != other.edge_count()
            || self.next_id != other.next_id
            || self.next_sequence != other.next_sequence
            || self.access_states != other.access_states
        {
            return false;
        }
        for node in self.nodes() {
            match other.get_node(node.id) {
                Some(other_node) if node == other_node => {}
                _ => return false,
            }
        }
        let mut self_edges = self.all_edges();
        let mut other_edges = other.all_edges();
        self_edges.sort();
        other_edges.sort();
        self_edges == other_edges
    }
}

impl Eq for CircuitGraph {}
