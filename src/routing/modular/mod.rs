//! Modular multi-core circuit slicing, exact Hungarian assignment, and `HQA` partitioning
//! (`ADR-0013`, `V4-S06.P117`).
//!
//! All solvers and partitioners in this module are 100% pure safe Rust, strictly
//! deterministic (`Vec` / `BTreeMap` / `BTreeSet`), and honor the Explicit Unknown Principle
//! (`Option<f64>` link latencies are never coerced to `0.0`).

pub mod co_router;
pub mod fgp_roee;
pub mod hqa;
pub mod hungarian;
pub mod slicer;

use thiserror::Error;

use crate::target::error::TargetError;
use crate::target::modular::{CoreId, LinkId};

pub use co_router::{
    verify_modular_equivalence, verify_modular_routing_invariants, InterCoreLinkTransfer,
    ModularPartitionerChoice, ModularRoutedCircuit, ModularRouter, ModularRoutingConfig,
    ModularRoutingReport,
};
pub use fgp_roee::{FgpRoeeConfig, FgpRoeePartitioner};
pub use hqa::{HqaConfig, HqaCostModel, HqaPartitioner};
pub use hungarian::{solve_hungarian, solve_hungarian_f64};
pub use slicer::{
    slice_circuit, slice_circuit_with_pair_capacity, CircuitSlice, InterCoreTransfer,
    ModularPartitionPlan, SliceAssignment,
};

/// Structured errors returned by modular multi-core partitioning and routing.
#[derive(Clone, Debug, PartialEq, Error)]
pub enum ModularRoutingError {
    /// Target does not declare a [`crate::target::ModularTopology`].
    #[error("target '{target}' does not declare a modular_topology (ADR-0013)")]
    NotModularTarget {
        /// Target identifier.
        target: String,
    },

    /// Circuit contains structured dynamic `ControlFlow` not yet supported in modular routing.
    #[error("modular partitioning does not support dynamic control_flow operations")]
    UnsupportedControlFlow,

    /// Cost matrix passed to the Hungarian solver is invalid.
    #[error("invalid Hungarian cost matrix: {reason}")]
    InvalidCostMatrix {
        /// Validation failure detail.
        reason: String,
    },

    /// No feasible finite-cost assignment exists for a row.
    #[error("infeasible Hungarian assignment: no valid column reachable for row {row}")]
    InfeasibleAssignment {
        /// Zero-indexed infeasible row.
        row: usize,
    },

    /// Logical circuit qubit count (or 2Q co-location requirement) exceeds core compute capacity.
    #[error(
        "insufficient modular compute capacity: circuit needs {logical_qubits} qubit(s), total compute capacity is {total_compute_capacity} ({detail})"
    )]
    InsufficientCoreCapacity {
        /// Required logical qubits.
        logical_qubits: usize,
        /// Sum of `compute_qubits.len()` across all cores.
        total_compute_capacity: usize,
        /// Additional context.
        detail: String,
    },

    /// Modular core graph is disconnected.
    #[error(
        "disconnected modular topology: no inter-core link path between {core_a} and {core_b}"
    )]
    DisconnectedCoreTopology {
        /// Source core.
        core_a: CoreId,
        /// Unreachable destination core.
        core_b: CoreId,
    },

    /// No direct link connects two adjacent cores.
    #[error("no inter-core link connects {core_a} and {core_b}")]
    NoConnectingLink {
        /// First core.
        core_a: CoreId,
        /// Second core.
        core_b: CoreId,
    },

    /// Latency-aware cost mode requested on a topology missing explicit `latency_ns`.
    #[error(
        "latency-aware HQA requires explicit latency_ns on {link_id}; missing calibration must not be coerced to 0.0"
    )]
    MissingLinkLatency {
        /// Link missing latency metadata.
        link_id: LinkId,
    },

    /// Invalid partitioner configuration parameter.
    #[error("invalid modular routing configuration: {reason}")]
    InvalidConfig {
        /// Failure reason.
        reason: String,
    },

    /// Underlying circuit DAG traversal failure.
    #[error("circuit DAG error during modular slicing: {0}")]
    DagError(String),

    /// Target validation error.
    #[error("target validation error: {0}")]
    Target(#[from] TargetError),
}
