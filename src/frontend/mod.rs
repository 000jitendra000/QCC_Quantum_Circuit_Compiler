//! OpenQASM 3 frontend adapter boundary, source buffer, lexer, AST, and diagnostics.
//!
//! This module isolates parser implementations from compiler core (QccIR and optimizer).
//! Compiler pipelines interact exclusively through the abstract [`Frontend`] trait,
//! which consumes a [`SourceBuffer`] and produces a typed, span-annotated [`AstProgram`].

pub mod adapter;
pub mod ast;
pub mod errors;
pub mod for_unroll;
pub mod lexer;
pub mod lowering;
pub mod parser;
pub mod semantic;
pub mod source;
pub mod token;
pub mod unsupported;

pub use adapter::{Frontend, OpenQasmFrontend};
pub use ast::{
    AstBarrier, AstBitRef, AstCondition, AstExprKind, AstExpression, AstGateCall, AstGlobalPhase,
    AstIfElse, AstInclude, AstMeasure, AstProgram, AstQubitRef, AstRegisterDecl, AstRegisterKind,
    AstReset, AstStatement, AstSwitchCase, AstSwitchCaseArm, AstUnsupported, AstVersion,
    AstWhileLoop,
};
pub use errors::{FrontendError, FrontendResult};
pub use for_unroll::{unroll_for_loops, MAX_FOR_UNROLL_ITERATIONS};
pub use lexer::{LexResult, Lexer, LexerLimits};
pub use lowering::{
    lower_barrier_statement, lower_classical_register_decl, lower_gate_statement,
    lower_global_phase_statement, lower_measure_statement, lower_parameter_expr, lower_qasm_str,
    lower_quantum_register_decl, lower_reset_statement, CircuitLowerer,
};
pub use parser::{
    evaluate_expression, find_similar_gate, is_literal_zero, lookup_gate_signature, BarrierParser,
    BitId, ClassicalRegisterEntry, ClassicalRegisterId, DeclarationParser,
    ExpressionEvaluationError, ExpressionParser, GateParser, GateSignature, MeasurementParser,
    OperandParser, QuantumRegisterEntry, QuantumRegisterId, QubitId, RegisterEntry, RegisterError,
    RegisterKind, RegisterTable, ResetParser, ResolvedBit, ResolvedQubit, SUPPORTED_GATES,
};
pub use semantic::{SemanticAnalyzer, SemanticChecker, SymbolTable};
pub use source::SourceBuffer;
pub use token::{Token, TokenKind};
pub use unsupported::{classify_unsupported_token, UnsupportedConstruct};
