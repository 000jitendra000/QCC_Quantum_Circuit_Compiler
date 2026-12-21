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
}
