//! Non-local value-semantic optimization IRs (`ADR-0011`, Stage `V4-S04`).
//!
//! Provides strictly convex subcircuit extraction from imperative `QccIR` basic-block
//! DAGs into algebraic IRs (`PhasePolynomial` in Phase 104–105, `PauliNetwork` in
//! Phase 106, bounded `ZxGraph` in Phase 107). Every rewrite re-enters `QccIR` strictly
//! via transactional helpers (`CircuitTransaction::replace_sequence` /
//! `replace_sequences_batch`) and never mutates raw `petgraph` internals directly.

pub mod cnot_pmh;
pub mod gray_synth;
pub mod pauli_gadget;
pub mod phase_poly;
pub mod zx_extract;
pub mod zx_graph;

use thiserror::Error;

use crate::ir::circuit::Circuit;
use crate::ir::node::OperationId;
use crate::ir::rewrite::fuse::check_convexity;

pub use cnot_pmh::{
    invert_gf2_matrix, mat_mul_gf2, simulate_cnot_matrix, synthesize_linear_cnot_best,
    synthesize_linear_cnot_pmh,
};
pub use gray_synth::synthesize_phase_polynomial;
pub use pauli_gadget::{
    extract_convex_pauli_slices, extract_pauli_network, CliffordOp, PauliExtractConfig,
    PauliGadget, PauliNetwork, PauliNetworkSlice, PauliSimplifyStats, PauliString,
    DEFAULT_MAX_SLICE_GADGETS, DEFAULT_PAULI_ANGLE_TOLERANCE, MAX_PAULI_NETWORK_QUBITS,
};
pub use phase_poly::{
    extract_convex_phase_poly_slices, normalize_rz_angle_with_phase, PhasePolyExtractConfig,
    PhasePolySlice, PhasePolynomial, DEFAULT_PHASE_POLY_ANGLE_TOLERANCE, MAX_PHASE_POLY_QUBITS,
};
pub use zx_extract::extract_circuit_from_graph_like;
pub use zx_graph::{
    ZxEdgeType, ZxExtractConfig, ZxGraph, ZxRewriteStats, ZxSlice, ZxVertex, ZxVertexKind,
    DEFAULT_ZX_MAX_EXTRACT_STEPS, DEFAULT_ZX_MAX_REWRITE_STEPS, DEFAULT_ZX_MAX_SLICE_QUBITS,
    DEFAULT_ZX_MAX_VERTICES,
};

/// Structured errors returned by non-local IR extraction and synthesis routines.
#[derive(Clone, Debug, PartialEq, Error)]
pub enum NonLocalError {
    /// Slice exceeds the supported qubit bitmask capacity (`MAX_PHASE_POLY_QUBITS = 64`).
    #[error("slice qubit count {count} exceeds maximum supported capacity {max}")]
    SliceTooWide {
        /// Active qubits in the slice.
        count: usize,
        /// Hard bitmask cap.
        max: usize,
    },

    /// Operation is missing from the circuit DAG.
    #[error("operation {id} not found in circuit graph")]
    OperationNotFound {
        /// Missing operation ID.
        id: OperationId,
    },

    /// Target slice violates strict DAG convexity.
    #[error("slice is not strictly convex in circuit DAG: {reason}")]
    NonConvexSlice {
        /// Explanation from `check_convexity`.
        reason: String,
    },

    /// Operation falls outside the algebraic IR's gate alphabet or carries unbound symbols.
    #[error("unsupported operation '{gate}' in non-local slice: {reason}")]
    UnsupportedOperation {
        /// Operation or gate mnemonic.
        gate: String,
        /// Reason it cannot be extracted.
        reason: String,
    },

    /// Extracted linear parity matrix over $\mathbb{F}_2$ is singular ($\det(A) = 0$).
    #[error("parity matrix over GF(2) is singular for {num_qubits}-qubit slice")]
    SingularParityMatrix {
        /// Local slice qubit count.
        num_qubits: usize,
    },

    /// Operand slice width does not match the algebraic IR width.
    #[error("qubit slice length mismatch: expected {expected}, got {actual}")]
    QubitWidthMismatch {
        /// Expected width.
        expected: usize,
        /// Supplied qubit slice length.
        actual: usize,
    },

    /// Floating-point parameter or angle is non-finite (`NaN` / `±Inf`).
    #[error("non-finite parameter value encountered: {value}")]
    NonFiniteParameter {
        /// Invalid numeric value.
        value: f64,
    },

    /// Bounded ZX rewrite or extraction budget was exceeded (fail-closed abort).
    #[error("non-local budget exceeded ({kind}): limit={limit}")]
    BudgetExceeded {
        /// Budget category (e.g. `"vertices"`, `"rewrite_steps"`, `"extract_steps"`).
        kind: &'static str,
        /// Configured cap.
        limit: usize,
    },

    /// gFlow-preserving ZX frontier extraction could not make progress (fail-closed abort).
    #[error("ZX circuit extraction stalled: {reason}")]
    ExtractionStuck {
        /// Diagnostic reason for the stall.
        reason: String,
    },
}

/// Returns `true` if `op_ids` forms a strictly convex subset of `circuit`'s dependency DAG.
///
/// Reuses [`check_convexity`] so Phases 104–107 share one authoritative invariant guard:
/// no external node $w \notin S$ lies on any directed path $u \to^+ w \to^+ v$ with $u, v \in S$.
#[inline]
pub fn is_slice_convex(circuit: &Circuit, op_ids: &[OperationId]) -> bool {
    check_convexity(&circuit.graph, op_ids).is_ok()
}
