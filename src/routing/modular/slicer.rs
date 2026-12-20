//! Deterministic ASAP time-slicing and modular partition plan types (`ADR-0013`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ir::circuit::Circuit;
use crate::ir::node::OperationId;
use crate::ir::operation::Operation;
use crate::ir::wire::QubitId;
use crate::routing::layout_map::LogicalQubitId;
use crate::routing::modular::hqa::HqaCostModel;
use crate::routing::modular::ModularRoutingError;
use crate::target::modular::{CoreId, InterCoreLinkKind};

/// One deterministic topological ASAP execution layer of a [`Circuit`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CircuitSlice {
    /// Zero-based sequential slice index.
    pub index: usize,
    /// Stable operation identifiers belonging to this slice, sorted by [`OperationId`].
    pub operations: Vec<OperationId>,
    /// Two-qubit gate operations in this slice: `(op_id, q0, q1)`.
    pub two_qubit_gates: Vec<(OperationId, LogicalQubitId, LogicalQubitId)>,
    /// Single-qubit operations in this slice: `(op_id, q0)`.
    pub single_qubit_ops: Vec<(OperationId, LogicalQubitId)>,
    /// Whether this slice contains a `Barrier` or `BoxBoundary`.
    pub has_barrier_or_box: bool,
}

/// Record of a logical qubit migrating between two cores prior to executing a slice.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InterCoreTransfer {
    /// Slice index before which this transfer must complete.
    pub slice_index: usize,
    /// Logical qubit being transferred.
    pub qubit: LogicalQubitId,
    /// Source core owning `qubit` before the transfer.
    pub from_core: CoreId,
    /// Destination core owning `qubit` after the transfer.
    pub to_core: CoreId,
    /// Communication primitive used (`Teledata` for migration).
    pub kind: InterCoreLinkKind,
    /// Shortest-path core-graph hop count (`>= 1`, equals EPR pairs consumed for 1-hop swaps).
    pub hops: usize,
    /// Total shortest-path link latency in nanoseconds (`None` if any traversed link is uncalibrated).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latency_ns: Option<f64>,
}

/// Per-slice core ownership map and incoming inter-core transfers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SliceAssignment {
    /// Zero-based slice index matching [`CircuitSlice::index`].
    pub slice_index: usize,
    /// Complete assignment of every logical qubit `0..num_qubits` to its owning [`CoreId`].
    pub assignment: BTreeMap<LogicalQubitId, CoreId>,
    /// Inter-core transfers executed immediately before this slice (empty for slice `0`).
    pub transitions: Vec<InterCoreTransfer>,
}

/// Complete deterministic multi-core partition plan produced by [`super::HqaPartitioner`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModularPartitionPlan {
    /// Initial core assignment for slice `0`.
    pub initial_assignment: BTreeMap<LogicalQubitId, CoreId>,
    /// Ordered circuit slices (may split wide ASAP layers when pair capacity requires it).
    pub slices_ir: Vec<CircuitSlice>,
    /// Per-slice logical-to-core assignments and incoming migrations.
    pub slices: Vec<SliceAssignment>,
    /// Flat chronological ledger of all inter-core migrations across the circuit.
    pub inter_core_communications: Vec<InterCoreTransfer>,
    /// Total EPR pairs consumed across all migrations (sum of shortest-path hops).
    pub total_epr_pairs: usize,
    /// Total estimated inter-core latency in nanoseconds (`Some` iff every transfer has known latency).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_latency_ns: Option<f64>,
    /// Cost model used to produce this partition plan.
    pub cost_model: HqaCostModel,
    /// Compute capacity (`compute_qubits.len()`) per core used during validation.
    pub core_capacities: BTreeMap<CoreId, usize>,
}

impl ModularPartitionPlan {
    /// Returns the number of slices in this partition plan.
    #[inline]
    pub fn num_slices(&self) -> usize {
        self.slices.len()
    }

    /// Returns the number of logical qubit migration events (`inter_core_communications.len()`).
    #[inline]
    pub fn num_transfers(&self) -> usize {
        self.inter_core_communications.len()
    }
}

/// Decomposes `circuit` into deterministic ASAP topological layers.
///
/// # Errors
/// - Returns [`ModularRoutingError::UnsupportedControlFlow`] if `circuit` contains dynamic
///   `Operation::ControlFlow`.
/// - Returns [`ModularRoutingError::DagError`] if topological ordering fails.
pub fn slice_circuit(circuit: &Circuit) -> Result<Vec<CircuitSlice>, ModularRoutingError> {
    slice_circuit_with_pair_capacity(circuit, None)
}

/// Decomposes `circuit` into deterministic ASAP topological layers, optionally splitting
/// any layer containing more simultaneous 2-qubit gates than `max_pairs_per_slice`.
///
/// Preserves all DAG dependencies: for every edge `u -> v`, `slice(u) < slice(v)`.
pub fn slice_circuit_with_pair_capacity(
    circuit: &Circuit,
    max_pairs_per_slice: Option<usize>,
) -> Result<Vec<CircuitSlice>, ModularRoutingError> {
    if circuit.contains_control_flow() {
        return Err(ModularRoutingError::UnsupportedControlFlow);
    }

    let topo = circuit
        .graph
        .deterministic_topological_order()
        .map_err(|e| ModularRoutingError::DagError(e.to_string()))?;

    let mut layer_of: BTreeMap<OperationId, usize> = BTreeMap::new();
    let mut raw_layers: BTreeMap<usize, Vec<OperationId>> = BTreeMap::new();

    for op_id in topo {
        let mut layer = 0usize;
        for (pred_id, _) in circuit.graph.predecessors(op_id) {
            if let Some(&pred_layer) = layer_of.get(&pred_id) {
                layer = layer.max(pred_layer + 1);
            }
        }
        layer_of.insert(op_id, layer);
        raw_layers.entry(layer).or_default().push(op_id);
    }

    let mut slices: Vec<CircuitSlice> = Vec::new();
    for mut ops in raw_layers.into_values() {
        ops.sort_by_key(|id| id.0);

        // Optionally split wide layers whose simultaneous 2Q gate count exceeds hardware
        // pair capacity across all cores (preserving DAG order and disjointness).
        if let Some(cap) = max_pairs_per_slice {
            let cap = cap.max(1);
            let mut two_q_ops: Vec<OperationId> = Vec::new();
            let mut other_ops: Vec<OperationId> = Vec::new();
            for op_id in ops {
                let is_2q = matches!(
                    circuit.graph.get_operation(op_id),
                    Some(Operation::Gate { qubits, .. }) if qubits.len() == 2
                );
                if is_2q {
                    two_q_ops.push(op_id);
                } else {
                    other_ops.push(op_id);
                }
            }

            if two_q_ops.len() > cap {
                let mut chunks = two_q_ops.chunks(cap);
                if let Some(first_chunk) = chunks.next() {
                    let mut first_ops = Vec::with_capacity(other_ops.len() + first_chunk.len());
                    first_ops.extend(other_ops);
                    first_ops.extend_from_slice(first_chunk);
                    first_ops.sort_by_key(|id| id.0);
                    slices.push(build_slice(circuit, slices.len(), first_ops));
                }
                for chunk in chunks {
                    slices.push(build_slice(circuit, slices.len(), chunk.to_vec()));
                }
                continue;
            }

            let mut all_ops = Vec::with_capacity(other_ops.len() + two_q_ops.len());
            all_ops.extend(other_ops);
            all_ops.extend(two_q_ops);
            all_ops.sort_by_key(|id| id.0);
            slices.push(build_slice(circuit, slices.len(), all_ops));
        } else {
            slices.push(build_slice(circuit, slices.len(), ops));
        }
    }

    Ok(slices)
}

fn build_slice(circuit: &Circuit, index: usize, operations: Vec<OperationId>) -> CircuitSlice {
    let mut two_qubit_gates = Vec::new();
    let mut single_qubit_ops = Vec::new();
    let mut has_barrier_or_box = false;

    for &op_id in &operations {
        if let Some(op) = circuit.graph.get_operation(op_id) {
            match op {
                Operation::Gate { qubits, .. } if qubits.len() == 2 => {
                    two_qubit_gates.push((op_id, qubits[0], qubits[1]));
                }
                Operation::Gate { qubits, .. } if qubits.len() == 1 => {
                    single_qubit_ops.push((op_id, qubits[0]));
                }
                Operation::Measure { qubit, .. } | Operation::Reset { qubit } => {
                    single_qubit_ops.push((op_id, QubitId(qubit.0)));
                }
                Operation::Barrier { .. } | Operation::BoxBoundary { .. } => {
                    has_barrier_or_box = true;
                }
                _ => {}
            }
        }
    }

    CircuitSlice {
        index,
        operations,
        two_qubit_gates,
        single_qubit_ops,
        has_barrier_or_box,
    }
}
