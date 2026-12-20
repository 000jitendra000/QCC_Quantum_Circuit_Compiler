//! AST-to-QccIR lowering pipeline.
//!
//! Provides the canonical [`CircuitLowerer`] driver and convenience functions to convert
//! semantically validated OpenQASM 3 AST compilation units into valid, verified QccIR
//! [`Circuit`] representations.

pub mod operations;
pub mod registers;

pub use operations::*;
pub use registers::*;

use std::collections::HashMap;

use crate::diagnostics::{qasm, Diagnostic, DiagnosticLevel};
use crate::frontend::adapter::{Frontend, OpenQasmFrontend};
use crate::frontend::ast::{AstCondition, AstProgram, AstStatement};
use crate::frontend::errors::FrontendResult;
use crate::frontend::semantic::{SemanticAnalyzer, SymbolTable};
use crate::frontend::source::SourceBuffer;
use crate::ir::circuit::Circuit;
use crate::ir::control_flow::{
    ClassicalCondition, ClassicalRegisterRef, ControlFlowOp, SwitchCaseArm,
};
use crate::ir::operation::Operation;
use crate::ir::wire::ClassicalBitId;

/// Driver lowering a validated [`AstProgram`] into a canonical QccIR [`Circuit`].
#[derive(Clone, Debug)]
pub struct CircuitLowerer<'a> {
    buffer: &'a SourceBuffer,
    circuit_name: Option<String>,
    parameter_bindings: HashMap<String, f64>,
}

impl<'a> CircuitLowerer<'a> {
    /// Creates a new [`CircuitLowerer`] over the given source buffer.
    pub fn new(buffer: &'a SourceBuffer) -> Self {
        Self {
            buffer,
            circuit_name: None,
            parameter_bindings: HashMap::new(),
        }
    }

    /// Configures an explicit circuit name for the lowered QccIR circuit.
    pub fn with_circuit_name(mut self, name: impl Into<String>) -> Self {
        self.circuit_name = Some(name.into());
        self
    }

    /// Configures pre-defined parameter bindings for symbolic parameter evaluation.
    pub fn with_bindings(mut self, bindings: HashMap<String, f64>) -> Self {
        self.parameter_bindings = bindings;
        self
    }

    /// Adds or updates a single parameter binding.
    pub fn bind_parameter(&mut self, name: impl Into<String>, value: f64) -> &mut Self {
        self.parameter_bindings.insert(name.into(), value);
        self
    }

    /// Lowers an [`AstProgram`] into a validated QccIR [`Circuit`].
    ///
    /// Automatically executes semantic analysis before lowering. If any errors are found,
    /// lowering halts immediately and returns the structured diagnostics.
    ///
    /// # Errors
    /// Returns `Err(Vec<Diagnostic>)` if semantic analysis fails, if unsupported statements
    /// are encountered, or if QccIR graph invariant validation detects a cycle or invalid wire bounds.
    pub fn lower(&self, program: &AstProgram) -> Result<Circuit, Vec<Diagnostic>> {
        let analyzer =
            SemanticAnalyzer::with_bindings(self.buffer, self.parameter_bindings.clone());
        let symbols = analyzer.analyze(program)?;
        self.lower_with_symbols(program, &symbols)
    }

    /// Lowers an [`AstProgram`] that has already been validated into a QccIR [`Circuit`],
    /// using the provided pre-computed [`SymbolTable`].
    pub fn lower_with_symbols(
        &self,
        program: &AstProgram,
        symbols: &SymbolTable,
    ) -> Result<Circuit, Vec<Diagnostic>> {
        let mut diagnostics = Vec::new();
        let file_path = self.buffer.name();

        // 1. Initialize Circuit
        let c_name = self.circuit_name.clone().unwrap_or_else(|| {
            let p = std::path::Path::new(file_path);
            p.file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("qasm_circuit")
                .to_string()
        });
        let mut circuit = Circuit::new(c_name);

        // Record source provenance in metadata
        circuit
            .metadata
            .insert("source.file".to_string(), file_path.to_string());
        circuit.metadata.insert(
            "source.program_span".to_string(),
            format!("{}", program.span()),
        );

        // 2. Allocate Registers
        for stmt in &program.statements {
            if let AstStatement::RegisterDecl(decl) = stmt {
                let res = if decl.is_qubit() {
                    lower_quantum_register_decl(&mut circuit, decl, file_path).map(|_| ())
                } else {
                    lower_classical_register_decl(&mut circuit, decl, file_path).map(|_| ())
                };
                if let Err(diag) = res {
                    diagnostics.push(*diag);
                }
            }
        }

        if diagnostics
            .iter()
            .any(|d| d.level == DiagnosticLevel::Error)
        {
            return Err(diagnostics);
        }

        // 3. Lower Statements
        self.lower_statements_into(&mut circuit, &program.statements, symbols, &mut diagnostics);

        if diagnostics
            .iter()
            .any(|d| d.level == DiagnosticLevel::Error)
        {
            return Err(diagnostics);
        }

        // 4. Validate QccIR Graph Invariants
        if let Err(val_err) = circuit.validate() {
            diagnostics.push(qasm::lowering_error(
                format!("lowered circuit failed QccIR graph validation: {val_err}"),
                program.span(),
                file_path,
            ));
            return Err(diagnostics);
        }

        Ok(circuit)
    }

    fn make_nested_circuit(
        &self,
        parent: &Circuit,
        name: &str,
    ) -> Result<Circuit, Vec<Diagnostic>> {
        let mut nested = Circuit::new(name);
        let file_path = self.buffer.name();
        for qreg in &parent.quantum_registers {
            if let Err(err) = nested.add_quantum_register(&qreg.name, qreg.size) {
                return Err(vec![qasm::lowering_error(
                    format!("failed to mirror quantum register '{}': {err}", qreg.name),
                    crate::diagnostics::SourceSpan::point(0, 1, 1).unwrap(),
                    file_path,
                )]);
            }
        }
        for creg in &parent.classical_registers {
            if let Err(err) = nested.add_classical_register(&creg.name, creg.size) {
                return Err(vec![qasm::lowering_error(
                    format!("failed to mirror classical register '{}': {err}", creg.name),
                    crate::diagnostics::SourceSpan::point(0, 1, 1).unwrap(),
                    file_path,
                )]);
            }
        }
        Ok(nested)
    }

    fn lower_condition(
        &self,
        cond: &AstCondition,
        symbols: &SymbolTable,
    ) -> Result<ClassicalCondition, Box<Diagnostic>> {
        let file_path = self.buffer.name();
        match cond {
            AstCondition::BitRef(bit_ref) => {
                let bit = resolve_bit_operand(symbols, bit_ref, file_path)?;
                Ok(ClassicalCondition::BitEquals {
                    bit,
                    expected: true,
                })
            }
            AstCondition::BitEquals { bit, expected, .. } => {
                let bit = resolve_bit_operand(symbols, bit, file_path)?;
                Ok(ClassicalCondition::BitEquals {
                    bit,
                    expected: *expected,
                })
            }
            AstCondition::RegisterEquals {
                register,
                value,
                span,
            } => {
                let entry = symbols
                    .classical_registers()
                    .iter()
                    .find(|e| e.name == *register)
                    .ok_or_else(|| {
                        Box::new(qasm::undeclared_register(register, *span, file_path))
                    })?;
                if entry.is_scalar && entry.size == 1 && *value <= 1 {
                    return Ok(ClassicalCondition::BitEquals {
                        bit: ClassicalBitId(entry.base_index),
                        expected: *value == 1,
                    });
                }
                let bits = (0..entry.size)
                    .map(|i| ClassicalBitId(entry.base_index + i))
                    .collect();
                Ok(ClassicalCondition::RegisterEquals {
                    bits,
                    value: *value,
                })
            }
            AstCondition::RegisterNotEquals {
                register,
                value,
                span,
            } => {
                let entry = symbols
                    .classical_registers()
                    .iter()
                    .find(|e| e.name == *register)
                    .ok_or_else(|| {
                        Box::new(qasm::undeclared_register(register, *span, file_path))
                    })?;
                if entry.is_scalar && entry.size == 1 && *value <= 1 {
                    return Ok(ClassicalCondition::BitEquals {
                        bit: ClassicalBitId(entry.base_index),
                        expected: *value == 0,
                    });
                }
                let bits = (0..entry.size)
                    .map(|i| ClassicalBitId(entry.base_index + i))
                    .collect();
                Ok(ClassicalCondition::RegisterNotEquals {
                    bits,
                    value: *value,
                })
            }
            AstCondition::Not(inner, _) => Ok(ClassicalCondition::Not(Box::new(
                self.lower_condition(inner, symbols)?,
            ))),
            AstCondition::And(a, b, _) => Ok(ClassicalCondition::And(
                Box::new(self.lower_condition(a, symbols)?),
                Box::new(self.lower_condition(b, symbols)?),
            )),
            AstCondition::Or(a, b, _) => Ok(ClassicalCondition::Or(
                Box::new(self.lower_condition(a, symbols)?),
                Box::new(self.lower_condition(b, symbols)?),
            )),
            AstCondition::Xor(a, b, _) => Ok(ClassicalCondition::Xor(
                Box::new(self.lower_condition(a, symbols)?),
                Box::new(self.lower_condition(b, symbols)?),
            )),
        }
    }

    fn lower_nested_body(
        &self,
        parent: &Circuit,
        name: &str,
        stmts: &[AstStatement],
        symbols: &SymbolTable,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Option<Box<Circuit>> {
        let mut nested = match self.make_nested_circuit(parent, name) {
            Ok(c) => c,
            Err(mut ds) => {
                diagnostics.append(&mut ds);
                return None;
            }
        };
        self.lower_statements_into(&mut nested, stmts, symbols, diagnostics);
        Some(Box::new(nested))
    }

    fn lower_statements_into(
        &self,
        circuit: &mut Circuit,
        stmts: &[AstStatement],
        symbols: &SymbolTable,
        diagnostics: &mut Vec<Diagnostic>,
    ) {
        let file_path = self.buffer.name();
        for stmt in stmts {
            match stmt {
                AstStatement::RegisterDecl(_) => {
                    // Handled in allocation pass above (top-level only)
                }
                AstStatement::GateCall(call) => {
                    if let Err(diag) = lower_gate_statement(
                        circuit,
                        call,
                        symbols,
                        &self.parameter_bindings,
                        file_path,
                    ) {
                        diagnostics.push(*diag);
                    }
                }
                AstStatement::Measure(measure) => {
                    if let Err(diag) = lower_measure_statement(circuit, measure, symbols, file_path)
                    {
                        diagnostics.push(*diag);
                    }
                }
                AstStatement::Reset(reset) => {
                    if let Err(diag) = lower_reset_statement(circuit, reset, symbols, file_path) {
                        diagnostics.push(*diag);
                    }
                }
                AstStatement::Barrier(barrier) => {
                    if let Err(diag) = lower_barrier_statement(circuit, barrier, symbols, file_path)
                    {
                        diagnostics.push(*diag);
                    }
                }
                AstStatement::GlobalPhase(gphase) => {
                    if let Err(diag) = lower_global_phase_statement(
                        circuit,
                        gphase,
                        &self.parameter_bindings,
                        file_path,
                    ) {
                        diagnostics.push(*diag);
                    }
                }
                AstStatement::IfElse(if_stmt) => {
                    let condition = match self.lower_condition(&if_stmt.condition, symbols) {
                        Ok(c) => c,
                        Err(d) => {
                            diagnostics.push(*d);
                            continue;
                        }
                    };
                    let Some(then_body) = self.lower_nested_body(
                        circuit,
                        "if_then",
                        &if_stmt.then_body,
                        symbols,
                        diagnostics,
                    ) else {
                        continue;
                    };
                    let else_body = if let Some(eb) = &if_stmt.else_body {
                        match self.lower_nested_body(circuit, "if_else", eb, symbols, diagnostics) {
                            Some(c) => Some(c),
                            None => continue,
                        }
                    } else {
                        None
                    };
                    let op = Operation::control_flow(ControlFlowOp::IfElse {
                        condition,
                        then_body,
                        else_body,
                    });
                    if let Err(err) = circuit.add_operation(op) {
                        diagnostics.push(qasm::lowering_error(
                            format!("failed to lower if/else operation: {err}"),
                            if_stmt.span,
                            file_path,
                        ));
                    }
                }
                AstStatement::WhileLoop(wl) => {
                    let condition = match self.lower_condition(&wl.condition, symbols) {
                        Ok(c) => c,
                        Err(d) => {
                            diagnostics.push(*d);
                            continue;
                        }
                    };
                    let Some(body) = self.lower_nested_body(
                        circuit,
                        "while_body",
                        &wl.body,
                        symbols,
                        diagnostics,
                    ) else {
                        continue;
                    };
                    let op = Operation::control_flow(ControlFlowOp::WhileLoop {
                        condition,
                        body,
                        max_iterations: None,
                    });
                    if let Err(err) = circuit.add_operation(op) {
                        diagnostics.push(qasm::lowering_error(
                            format!("failed to lower while loop: {err}"),
                            wl.span,
                            file_path,
                        ));
                    }
                }
                AstStatement::SwitchCase(sw) => {
                    let Some(entry) = symbols
                        .classical_registers()
                        .iter()
                        .find(|e| e.name == sw.register)
                    else {
                        diagnostics.push(qasm::undeclared_register(
                            &sw.register,
                            sw.register_span,
                            file_path,
                        ));
                        continue;
                    };
                    let bits = (0..entry.size)
                        .map(|i| ClassicalBitId(entry.base_index + i))
                        .collect();
                    let register = ClassicalRegisterRef::new(entry.name.clone(), bits);
                    let mut cases = Vec::with_capacity(sw.cases.len());
                    let mut failed = false;
                    for (idx, arm) in sw.cases.iter().enumerate() {
                        if let Some(body) = self.lower_nested_body(
                            circuit,
                            &format!("switch_case_{idx}"),
                            &arm.body,
                            symbols,
                            diagnostics,
                        ) {
                            cases.push(SwitchCaseArm {
                                labels: arm.labels.clone(),
                                body,
                            });
                        } else {
                            failed = true;
                        }
                    }
                    if failed {
                        continue;
                    }
                    let default_body = if let Some(db) = &sw.default_body {
                        match self.lower_nested_body(
                            circuit,
                            "switch_default",
                            db,
                            symbols,
                            diagnostics,
                        ) {
                            Some(c) => Some(c),
                            None => continue,
                        }
                    } else {
                        None
                    };
                    let op = Operation::control_flow(ControlFlowOp::SwitchCase {
                        register,
                        cases,
                        default_body,
                    });
                    if let Err(err) = circuit.add_operation(op) {
                        diagnostics.push(qasm::lowering_error(
                            format!("failed to lower switch statement: {err}"),
                            sw.span,
                            file_path,
                        ));
                    }
                }
                AstStatement::Unsupported(unsupported) => {
                    let code = match unsupported.kind.as_str() {
                        "legacy_keyword" => qasm::QASM_RESERVED_KEYWORD,
                        "three_qubit_gate" => qasm::QASM_UNSUPPORTED_3Q_GATE,
                        "unsupported_gate" => qasm::QASM_UNSUPPORTED_GATE,
                        _ => qasm::QASM_UNSUPPORTED_FEATURE,
                    };
                    let diag = Diagnostic::error(format!(
                        "unsupported construct '{}' cannot be lowered to QccIR",
                        unsupported.kind
                    ))
                    .with_code(code)
                    .with_span(unsupported.span)
                    .with_file_path(file_path);
                    diagnostics.push(diag);
                }
            }
        }
    }

    /// Lowers an [`AstProgram`], returning a [`FrontendResult<Circuit>`].
    pub fn lower_result(&self, program: &AstProgram) -> FrontendResult<Circuit> {
        match self.lower(program) {
            Ok(circuit) => FrontendResult::success(circuit),
            Err(diagnostics) => FrontendResult::failure(diagnostics),
        }
    }

    /// Parses, semantically analyzes, and lowers the entire underlying [`SourceBuffer`].
    pub fn lower_source_buffer(&self) -> FrontendResult<Circuit> {
        let frontend = OpenQasmFrontend::new();
        let parse_res = frontend.parse(self.buffer);
        let mut diagnostics = parse_res.diagnostics;

        if let Some(program) = parse_res.output {
            match self.lower(&program) {
                Ok(circuit) => FrontendResult::with_diagnostics(circuit, diagnostics),
                Err(lower_diags) => {
                    diagnostics.extend(lower_diags);
                    FrontendResult::failure(diagnostics)
                }
            }
        } else {
            FrontendResult::failure(diagnostics)
        }
    }
}

/// Convenience standalone function to parse, validate, and lower an OpenQASM 3 source string.
pub fn lower_qasm_str(
    source: &str,
    circuit_name: Option<&str>,
    bindings: Option<HashMap<String, f64>>,
) -> FrontendResult<Circuit> {
    let buffer = SourceBuffer::new("<input>", source);
    let mut lowerer = CircuitLowerer::new(&buffer);
    if let Some(name) = circuit_name {
        lowerer = lowerer.with_circuit_name(name);
    }
    if let Some(b) = bindings {
        lowerer = lowerer.with_bindings(b);
    }
    lowerer.lower_source_buffer()
}
