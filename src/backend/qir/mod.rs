//! Pure-Rust deterministic QIR 2.0 textual LLVM IR (`.ll`) emitter and verifier (`ADR-0014`).
//!
//! Targets modern LLVM opaque `ptr` pointers exclusively (zero legacy `%Qubit*`, `%Result*`,
//! or `i8*` typed pointers) with zero external LLVM bindings:
//! - [`QirProfile::Base`]: unitary QIS calls, terminal `mz` measurements, and static result
//!   recording. Rejects branching, `reset`, `read_result`, and any gate after `mz` fail-closed.
//! - [`QirProfile::Adaptive`]: full mid-circuit measurement, `reset`, `__quantum__rt__read_result`,
//!   and structured `IfElse` / `WhileLoop` / `SwitchCase` lowered to valid single-terminator
//!   LLVM CFG basic blocks.

pub mod emitter;
pub mod intrinsics;
pub mod verifier;

use std::fmt;

use thiserror::Error;

use crate::ir::circuit::Circuit;
use crate::ir::parameter::ParameterExpr;

pub use emitter::emit_qir;
pub use intrinsics::{IntrinsicSig, QirIntrinsicKind};
pub use verifier::{validate_qir_module, verify_qir_module, QirVerificationReport, QirVerifyError};

/// Target QIR 2.0 execution profile (`ADR-0014`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum QirProfile {
    /// QIR 2.0 Base Profile (unitary body followed by terminal measurements only).
    #[default]
    Base,
    /// QIR 2.0 Adaptive Profile (mid-circuit measurement, reset, and dynamic CFG branching).
    Adaptive,
}

impl QirProfile {
    /// Returns the canonical QIR 2.0 profile attribute string.
    pub fn as_attr_str(self) -> &'static str {
        match self {
            Self::Base => "base_profile",
            Self::Adaptive => "adaptive_profile",
        }
    }
}

impl fmt::Display for QirProfile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_attr_str())
    }
}

/// Options controlling deterministic QIR 2.0 `.ll` emission.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QirEmitOptions {
    /// Target QIR profile (`Base` or `Adaptive`).
    pub profile: QirProfile,
    /// Entry-point function symbol name (sanitized; defaults to `"main"`).
    pub entry_name: String,
    /// Whether to include explicit `qcc_global_phase_rad` metadata on the entry-point attributes.
    pub include_global_phase_metadata: bool,
    /// When `true`, automatically promotes `Base` to `Adaptive` if dynamic constructs are present.
    pub auto_select_profile: bool,
}

impl Default for QirEmitOptions {
    fn default() -> Self {
        Self {
            profile: QirProfile::Base,
            entry_name: "main".to_string(),
            include_global_phase_metadata: true,
            auto_select_profile: false,
        }
    }
}

impl QirEmitOptions {
    /// Creates options targeting `profile` with default entry point `"main"`.
    pub fn for_profile(profile: QirProfile) -> Self {
        Self {
            profile,
            ..Default::default()
        }
    }
}

/// Errors produced during QIR 2.0 `.ll` emission.
#[derive(Debug, Error, Clone, PartialEq)]
pub enum QirError {
    /// Circuit contains a non-finite (`NaN`/`Inf`) parameter or global phase.
    #[error("non-finite parameter '{value}' in {context}")]
    NonFiniteParameter {
        /// Where the non-finite value appeared.
        context: String,
        /// Stringified invalid value.
        value: String,
    },

    /// Circuit contains an unresolved symbolic parameter.
    #[error("unresolved symbolic parameter '{expr}' in {context}")]
    SymbolicParameter {
        /// Where the symbolic expression appeared.
        context: String,
        /// Stringified symbolic expression.
        expr: String,
    },

    /// Gate mnemonic has no QIR 2.0 intrinsic mapping or decomposition.
    #[error("unsupported gate '{gate}' for QIR 2.0 lowering (arity {arity})")]
    UnsupportedGate {
        /// Gate mnemonic.
        gate: String,
        /// Operand arity.
        arity: usize,
    },

    /// Operation violates the QIR 2.0 Base Profile contract.
    #[error("QIR Base Profile violation: {0}")]
    BaseProfileViolation(String),

    /// Control-flow construct cannot be lowered safely.
    #[error("unsupported control-flow construct for QIR 2.0 lowering: {0}")]
    UnsupportedControlFlow(String),

    /// Wire index exceeded declared register bounds.
    #[error("invalid {kind} index {index} (capacity {capacity})")]
    InvalidWireIndex {
        /// `"qubit"` or `"classical bit"`.
        kind: &'static str,
        /// Out-of-bounds index.
        index: usize,
        /// Declared capacity.
        capacity: usize,
    },

    /// Circuit DAG failed topological ordering or classical operation cannot be lowered.
    #[error("unsupported operation '{op}' in QIR 2.0 emitter: {reason}")]
    UnsupportedOperation {
        /// Operation label.
        op: String,
        /// Failure detail.
        reason: String,
    },

    /// Emitted `.ll` failed independent structural verification.
    #[error("QIR 2.0 verification failed: {0}")]
    VerificationFailed(#[from] QirVerifyError),
}

/// Sanitizes an arbitrary identifier into a valid deterministic LLVM symbol name.
pub(crate) fn sanitize_llvm_symbol(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().max(1));
    for (idx, ch) in raw.chars().enumerate() {
        let valid = ch.is_ascii_alphanumeric() || ch == '_';
        if idx == 0 && ch.is_ascii_digit() {
            out.push('_');
        }
        out.push(if valid { ch } else { '_' });
    }
    if out.is_empty() {
        "main".to_string()
    } else {
        out
    }
}

/// Evaluates a `ParameterExpr` into a finite `f64`, failing closed on symbolic/non-finite values.
pub(crate) fn eval_finite_param(expr: &ParameterExpr, context: &str) -> Result<f64, QirError> {
    let Some(val) = expr.as_constant() else {
        return Err(QirError::SymbolicParameter {
            context: context.to_string(),
            expr: expr.to_string(),
        });
    };
    if !val.is_finite() {
        return Err(QirError::NonFiniteParameter {
            context: context.to_string(),
            value: val.to_string(),
        });
    }
    Ok(if val == 0.0 { 0.0 } else { val })
}

/// Formats a finite `f64` deterministically as a valid LLVM IR `double` literal.
pub(crate) fn format_llvm_double(val: f64, context: &str) -> Result<String, QirError> {
    if !val.is_finite() {
        return Err(QirError::NonFiniteParameter {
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

/// Formats a static QIR 2.0 opaque `ptr` value (`null` for index 0, `inttoptr` otherwise).
pub(crate) fn opaque_static_ptr(index: usize) -> String {
    if index == 0 {
        "null".to_string()
    } else {
        format!("inttoptr (i64 {index} to ptr)")
    }
}

/// Detects whether `circuit` requires QIR 2.0 Adaptive Profile features.
pub(crate) fn circuit_requires_adaptive(circuit: &Circuit) -> bool {
    let Ok(order) = circuit.graph.deterministic_topological_order() else {
        return true;
    };
    let mut seen_measure = false;
    for op_id in order {
        let Some(node) = circuit.graph.get_node(op_id) else {
            continue;
        };
        match &node.operation {
            crate::ir::operation::Operation::ControlFlow { .. }
            | crate::ir::operation::Operation::Reset { .. } => return true,
            crate::ir::operation::Operation::Measure { .. } => {
                seen_measure = true;
            }
            crate::ir::operation::Operation::Gate { .. } if seen_measure => return true,
            _ => {}
        }
    }
    false
}
