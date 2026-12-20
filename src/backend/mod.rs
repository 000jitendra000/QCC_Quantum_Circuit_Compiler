//! Backend targets and format emitters for QCC.
//!
//! Submodules support exporting QccIR circuits to external target representations,
//! including OpenQASM 3 and dual-dialect textual MLIR.

pub mod mlir;
pub mod openqasm;

pub use mlir::{
    emit_imperative_mlir, emit_mlir, emit_ssa_value_mlir, verify_mlir_module, MlirDialect,
    MlirEmitOptions, MlirError, MlirVerificationReport, MlirVerifyError,
};
pub use openqasm::{
    emit_openqasm, EmitterOptions, GlobalPhasePolicy, MeasurementSyntax, OpenQasmEmitter,
    OpenQasmError,
};
