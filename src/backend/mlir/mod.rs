//! Pure-Rust deterministic textual MLIR export and independent structural verifier (`ADR-0014`).
//!
//! Supports two complementary dialects with zero external MLIR/LLVM dependencies:
//! - [`MlirDialect::ImperativeRef`]: memory/reference handles (`!qcc.qubit`, `!qcc.bit`)
//!   mutated in place by `qcc.gate`, `qcc.measure`, `qcc.reset`, `qcc.barrier`, and structured
//!   `scf.if` / `scf.while` / `scf.index_switch` control flow.
//! - [`MlirDialect::SsaValue`]: strictly linear SSA value semantics (`!qcc.val_qubit`) where
//!   every quantum operation consumes input qubit values **exactly once** and produces fresh
//!   output SSA values, terminating every live wire in `qcc.val_dealloc`.

pub mod imperative;
pub mod ssa_value;
pub mod verifier;

use std::fmt;

use thiserror::Error;

use crate::ir::circuit::Circuit;
use crate::ir::control_flow::ClassicalCondition;
use crate::ir::parameter::ParameterExpr;

pub use imperative::emit_imperative_mlir;
pub use ssa_value::emit_ssa_value_mlir;
pub use verifier::{verify_mlir_module, MlirVerificationReport, MlirVerifyError};

/// Target textual MLIR dialect (`ADR-0014`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MlirDialect {
    /// Imperative resource-reference handles (`!qcc.qubit`, `!qcc.bit`).
    #[default]
    ImperativeRef,
    /// Strictly linear SSA value-semantic qubits (`!qcc.val_qubit`).
    SsaValue,
}

impl fmt::Display for MlirDialect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ImperativeRef => write!(f, "imperative_ref"),
            Self::SsaValue => write!(f, "ssa_value"),
        }
    }
}

/// Options controlling deterministic textual MLIR emission.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MlirEmitOptions {
    /// Dialect to emit (`ImperativeRef` or `SsaValue`).
    pub dialect: MlirDialect,
    /// Optional MLIR module symbol name (defaults to sanitized `circuit.name`).
    pub module_name: Option<String>,
    /// Whether to emit `qcc.global_phase` module attribute and `qcc.gphase` op when non-zero.
    pub include_global_phase: bool,
    /// Whether to emit trailing source/sequence location comments (`// op #<id>`).
    pub include_locations: bool,
}

impl Default for MlirEmitOptions {
    fn default() -> Self {
        Self {
            dialect: MlirDialect::ImperativeRef,
            module_name: None,
            include_global_phase: true,
            include_locations: false,
        }
    }
}

impl MlirEmitOptions {
    /// Creates options for the given dialect with default settings.
    pub fn for_dialect(dialect: MlirDialect) -> Self {
        Self {
            dialect,
            ..Default::default()
        }
    }
}

/// Errors produced during textual MLIR emission.
#[derive(Debug, Error, Clone, PartialEq)]
pub enum MlirError {
    /// Circuit contains a non-finite (`NaN`/`Inf`) floating-point parameter or global phase.
    #[error("non-finite parameter '{value}' in {context}")]
    NonFiniteParameter {
        /// Context describing where the non-finite value appeared.
        context: String,
        /// Formatted invalid value.
        value: String,
    },

    /// Circuit contains an unresolved symbolic parameter not supported by MLIR literal export.
    #[error("unresolved symbolic parameter '{expr}' in {context}")]
    SymbolicParameter {
        /// Context describing where the symbolic parameter appeared.
        context: String,
        /// Stringified symbolic expression.
        expr: String,
    },

    /// Operation is not supported in the selected dialect.
    #[error("unsupported operation '{op}' in MLIR emitter: {reason}")]
    UnsupportedOperation {
        /// Operation name or category.
        op: String,
        /// Specific failure reason.
        reason: String,
    },

    /// Construct is rejected by the SSA value-semantic dialect contract.
    #[error("unsupported construct in SSA value-semantic MLIR dialect: {0}")]
    UnsupportedInSsaDialect(String),

    /// Emitted MLIR failed internal structural/linearity verification.
    #[error("MLIR verification failed: {0}")]
    VerificationFailed(#[from] MlirVerifyError),
}

/// Emits a deterministic textual MLIR module for `circuit` according to `options`.
pub fn emit_mlir(circuit: &Circuit, options: &MlirEmitOptions) -> Result<String, MlirError> {
    match options.dialect {
        MlirDialect::ImperativeRef => emit_imperative_mlir(circuit, options),
        MlirDialect::SsaValue => emit_ssa_value_mlir(circuit, options),
    }
}

/// Sanitizes an arbitrary string into a deterministic MLIR symbol identifier.
pub(crate) fn sanitize_mlir_ident(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().max(1));
    for (idx, ch) in raw.chars().enumerate() {
        let valid = ch.is_ascii_alphanumeric() || ch == '_';
        if idx == 0 && ch.is_ascii_digit() {
            out.push('_');
        }
        out.push(if valid { ch } else { '_' });
    }
    if out.is_empty() {
        "qcc_circuit".to_string()
    } else {
        out
    }
}

/// Escapes a string safely for MLIR double-quoted string literals.
pub(crate) fn escape_mlir_string(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}

/// Evaluates a `ParameterExpr` into a deterministic finite MLIR float literal (`-0.0` → `0.0`).
pub(crate) fn format_param_expr(expr: &ParameterExpr, context: &str) -> Result<String, MlirError> {
    let Some(val) = expr.as_constant() else {
        return Err(MlirError::SymbolicParameter {
            context: context.to_string(),
            expr: expr.to_string(),
        });
    };
    format_mlir_f64(val, context)
}

/// Formats a finite `f64` deterministically as a valid MLIR floating-point literal.
pub(crate) fn format_mlir_f64(val: f64, context: &str) -> Result<String, MlirError> {
    if !val.is_finite() {
        return Err(MlirError::NonFiniteParameter {
            context: context.to_string(),
            value: val.to_string(),
        });
    }
    let normalized = if val == 0.0 { 0.0 } else { val };
    let text = format!("{normalized:?}");
    if text.contains('.') || text.contains('e') || text.contains('E') {
        Ok(text)
    } else {
        Ok(format!("{text}.0"))
    }
}

/// Collects sorted, deduplicated classical bit indices referenced by a [`ClassicalCondition`].
pub(crate) fn collect_condition_bits(cond: &ClassicalCondition, out: &mut Vec<usize>) {
    match cond {
        ClassicalCondition::BitEquals { bit, .. } => out.push(bit.0),
        ClassicalCondition::RegisterEquals { bits, .. }
        | ClassicalCondition::RegisterNotEquals { bits, .. } => {
            for b in bits {
                out.push(b.0);
            }
        }
        ClassicalCondition::Not(inner) => collect_condition_bits(inner, out),
        ClassicalCondition::And(a, b)
        | ClassicalCondition::Or(a, b)
        | ClassicalCondition::Xor(a, b) => {
            collect_condition_bits(a, out);
            collect_condition_bits(b, out);
        }
    }
    out.sort_unstable();
    out.dedup();
}

/// Formats indentation (`2` spaces per nesting level).
pub(crate) fn indent(level: usize) -> String {
    "  ".repeat(level)
}
