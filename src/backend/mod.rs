//! Backend targets and format emitters for QCC.
//!
//! Submodules support exporting QccIR circuits to external target representations,
//! including OpenQASM 3, dual-dialect textual MLIR, and QIR 2.0 LLVM IR (`.ll`).

pub mod mlir;
pub mod openqasm;
pub mod qir;

pub use mlir::{
    emit_imperative_mlir, emit_mlir, emit_ssa_value_mlir, verify_mlir_module, MlirDialect,
    MlirEmitOptions, MlirError, MlirVerificationReport, MlirVerifyError,
};
pub use openqasm::{
    emit_openqasm, EmitterOptions, GlobalPhasePolicy, MeasurementSyntax, OpenQasmEmitter,
    OpenQasmError,
};
pub use qir::{
    emit_qir, validate_qir_module, verify_qir_module, QirEmitOptions, QirError, QirProfile,
    QirVerificationReport, QirVerifyError,
};
