//! Structured error types for `qcc-ftqc` (`ADR-0015`).

use thiserror::Error;

/// Errors returned by `qcc-ftqc` estimators, synthesizers, and routers.
#[derive(Debug, Error, Clone, PartialEq)]
pub enum FtqcError {
    /// Parameter expression contains an unresolved symbolic variable.
    #[error("unresolved symbolic parameter '{expr}' in {context}")]
    SymbolicParameter {
        /// Operation or field context.
        context: String,
        /// Stringified symbolic expression.
        expr: String,
    },

    /// Floating-point value is `NaN` or infinite.
    #[error("non-finite value '{value}' in {context}")]
    NonFiniteParameter {
        /// Operation or field context.
        context: String,
        /// Formatted invalid value.
        value: String,
    },

    /// Wire index exceeded declared circuit register bounds.
    #[error("invalid {kind} index {index} (capacity {capacity})")]
    InvalidWireIndex {
        /// `"qubit"` or `"classical bit"`.
        kind: &'static str,
        /// Offending index.
        index: usize,
        /// Declared capacity.
        capacity: usize,
    },

    /// Gate or operation is unrecognized or unsupported by the resource estimator.
    #[error("unsupported operation '{op}' in FTQC estimator: {reason}")]
    UnsupportedOperation {
        /// Gate or operation mnemonic.
        op: String,
        /// Specific reason.
        reason: String,
    },

    /// Magic-state distillation factory specification failed validation.
    #[error("invalid distillation factory specification: {0}")]
    InvalidFactorySpec(String),

    /// Surface-code physical error / threshold / distance model failed validation.
    #[error("invalid surface-code error model: {0}")]
    InvalidErrorModel(String),

    /// Input circuit DAG failed deterministic topological ordering.
    #[error("circuit DAG ordering failed: {0}")]
    InvalidCircuitGraph(String),

    /// Input matrix failed finite or unitarity validation.
    #[error("non-unitary matrix in {context}: residual {residual:.3e}")]
    NonUnitaryMatrix {
        /// Function or gate context.
        context: String,
        /// Unitarity residual `||U†U - I||_F`.
        residual: f64,
    },

    /// Solovay–Kitaev configuration parameter failed validation.
    #[error("invalid Solovay-Kitaev configuration: {0}")]
    InvalidSolovayKitaevConfig(String),

    /// Solovay–Kitaev recursion did not achieve requested operator-norm error bound.
    #[error("Solovay-Kitaev did not converge: achieved {achieved:.3e} > target {target:.3e} at depth {depth}")]
    ApproximationNotConverged {
        /// Achieved phase-invariant spectral operator distance.
        achieved: f64,
        /// Requested upper bound.
        target: f64,
        /// Recursion depth attempted.
        depth: usize,
    },

    /// Multi-controlled X (`MCX`) synthesis specification failed validation.
    #[error("invalid MCX synthesis specification: {0}")]
    InvalidMcxSpec(String),

    /// Lattice surgery floorplan, PBC extraction, routing, or validation error.
    #[error("lattice surgery error: {0}")]
    LatticeSurgeryError(String),

    /// Ross–Selinger / Gridsynth synthesis configuration or solver error.
    #[error("gridsynth error: {0}")]
    GridsynthError(String),
}
