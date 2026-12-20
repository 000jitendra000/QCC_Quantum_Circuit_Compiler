//! Fine-grained semantic checks for OpenQASM 3 AST programs.
//!
//! Enforces:
//! - Register domain and declaration integrity.
//! - Gate existence, case-sensitivity, and parameter/qubit arities.
//! - Parameter expression validity, symbol resolution, and domain checks.
//! - Multi-qubit gate operand distinctness (no duplicate qubits in 2-qubit gates).
//! - Measurement source (quantum) and destination (classical) typing and size matching.
//! - Reset and barrier operand domain typing.

use std::collections::BTreeSet;

use crate::diagnostics::qasm;
use crate::diagnostics::Diagnostic;
use crate::frontend::ast::{
    AstBarrier, AstCondition, AstGateCall, AstGlobalPhase, AstIfElse, AstMeasure, AstProgram,
    AstReset, AstStatement, AstSwitchCase, AstWhileLoop,
};
use crate::frontend::parser::expressions::{evaluate_expression, ExpressionEvaluationError};
use crate::frontend::parser::gates::{find_similar_gate, lookup_gate_signature};
use crate::frontend::parser::registers::RegisterError;
use crate::frontend::semantic::symbols::SymbolTable;
use crate::frontend::source::SourceBuffer;
use crate::ir::control_flow::MAX_CLASSICAL_REGISTER_WIDTH;

/// Semantic checker responsible for validating AST statements against a [`SymbolTable`].
pub struct SemanticChecker<'a> {
    buffer: &'a SourceBuffer,
    symbols: &'a SymbolTable,
    diagnostics: Vec<Diagnostic>,
}

impl<'a> SemanticChecker<'a> {
    /// Constructs a new [`SemanticChecker`].
    pub fn new(buffer: &'a SourceBuffer, symbols: &'a SymbolTable) -> Self {
        Self {
            buffer,
            symbols,
            diagnostics: Vec::new(),
        }
    }

    /// Validates all statements in an [`AstProgram`], accumulating structured diagnostics.
    pub fn check_program(mut self, program: &AstProgram) -> Vec<Diagnostic> {
        for stmt in &program.statements {
            self.check_statement(stmt);
        }
        self.diagnostics
    }

    /// Dispatches validation for an individual AST statement.
    pub fn check_statement(&mut self, stmt: &AstStatement) {
        match stmt {
            AstStatement::RegisterDecl(_) => {
                // Register declarations are checked when building the SymbolTable.
            }
            AstStatement::GateCall(call) => self.check_gate_call(call),
            AstStatement::Measure(measure) => self.check_measurement(measure),
            AstStatement::Reset(reset) => self.check_reset(reset),
            AstStatement::Barrier(barrier) => self.check_barrier(barrier),
            AstStatement::GlobalPhase(gphase) => self.check_global_phase(gphase),
            AstStatement::IfElse(stmt) => self.check_if_else(stmt),
            AstStatement::WhileLoop(stmt) => self.check_while_loop(stmt),
            AstStatement::SwitchCase(stmt) => self.check_switch_case(stmt),
            AstStatement::Unsupported(unsupported) => {
                let code = match unsupported.kind.as_str() {
                    "legacy_keyword" => qasm::QASM_RESERVED_KEYWORD,
                    "three_qubit_gate" => qasm::QASM_UNSUPPORTED_3Q_GATE,
                    "unsupported_gate" => qasm::QASM_UNSUPPORTED_GATE,
                    _ => qasm::QASM_UNSUPPORTED_FEATURE,
                };
                let msg = format!(
                    "unsupported construct '{}' cannot be analyzed or lowered",
                    unsupported.kind
                );
                self.diagnostics.push(
                    Diagnostic::error(msg)
                        .with_code(code)
                        .with_span(unsupported.span)
                        .with_file_path(self.buffer.name()),
                );
            }
        }
    }

    fn check_condition(&mut self, cond: &AstCondition) {
        match cond {
            AstCondition::BitRef(bit) | AstCondition::BitEquals { bit, .. } => {
                if let Err(err) = self.symbols.validate_bit_ref(bit, false) {
                    self.diagnostics.push(err.to_diagnostic(self.buffer.name()));
                }
            }
            AstCondition::RegisterEquals {
                register,
                value,
                span,
            }
            | AstCondition::RegisterNotEquals {
                register,
                value,
                span,
            } => {
                let Some(entry) = self
                    .symbols
                    .classical_registers()
                    .iter()
                    .find(|e| e.name == *register)
                else {
                    self.diagnostics.push(qasm::undeclared_register(
                        register,
                        *span,
                        self.buffer.name(),
                    ));
                    return;
                };
                if entry.size == 0 || entry.size > MAX_CLASSICAL_REGISTER_WIDTH {
                    self.diagnostics.push(
                        Diagnostic::error(format!(
                            "classical register '{register}' width {} exceeds maximum {MAX_CLASSICAL_REGISTER_WIDTH}",
                            entry.size
                        ))
                        .with_code(qasm::QASM_LOWERING_ERROR)
                        .with_span(*span)
                        .with_file_path(self.buffer.name()),
                    );
                    return;
                }
                if entry.size < MAX_CLASSICAL_REGISTER_WIDTH {
                    let limit = 1u64 << entry.size;
                    if *value >= limit {
                        self.diagnostics.push(
                            Diagnostic::error(format!(
                                "constant {value} out of range for {}-bit classical register '{register}' (must be < {limit})",
                                entry.size
                            ))
                            .with_code(qasm::QASM_LOWERING_ERROR)
                            .with_span(*span)
                            .with_file_path(self.buffer.name()),
                        );
                    }
                }
            }
            AstCondition::Not(inner, _) => self.check_condition(inner),
            AstCondition::And(a, b, _) | AstCondition::Or(a, b, _) | AstCondition::Xor(a, b, _) => {
                self.check_condition(a);
                self.check_condition(b);
            }
        }
    }

    fn check_nested_body(&mut self, body: &[AstStatement]) {
        for stmt in body {
            if let AstStatement::RegisterDecl(decl) = stmt {
                self.diagnostics.push(
                    Diagnostic::error(format!(
                        "register declaration '{}' is not permitted inside a control-flow body",
                        decl.name
                    ))
                    .with_code(qasm::QASM_LOWERING_ERROR)
                    .with_span(decl.span)
                    .with_file_path(self.buffer.name()),
                );
            } else {
                self.check_statement(stmt);
            }
        }
    }

    fn check_if_else(&mut self, stmt: &AstIfElse) {
        self.check_condition(&stmt.condition);
        self.check_nested_body(&stmt.then_body);
        if let Some(else_body) = &stmt.else_body {
            self.check_nested_body(else_body);
        }
    }

    fn check_while_loop(&mut self, stmt: &AstWhileLoop) {
        self.check_condition(&stmt.condition);
        self.check_nested_body(&stmt.body);
    }

    fn check_switch_case(&mut self, stmt: &AstSwitchCase) {
        let Some(entry) = self
            .symbols
            .classical_registers()
            .iter()
            .find(|e| e.name == stmt.register)
        else {
            self.diagnostics.push(qasm::undeclared_register(
                &stmt.register,
                stmt.register_span,
                self.buffer.name(),
            ));
            return;
        };
        if entry.size == 0 || entry.size > MAX_CLASSICAL_REGISTER_WIDTH {
            self.diagnostics.push(
                Diagnostic::error(format!(
                    "switch register '{}' width {} exceeds maximum {MAX_CLASSICAL_REGISTER_WIDTH}",
                    stmt.register, entry.size
                ))
                .with_code(qasm::QASM_LOWERING_ERROR)
                .with_span(stmt.register_span)
                .with_file_path(self.buffer.name()),
            );
            return;
        }
        if stmt.cases.is_empty() && stmt.default_body.is_none() {
            self.diagnostics.push(
                Diagnostic::error("switch statement must contain at least one case or default arm")
                    .with_code(qasm::QASM_LOWERING_ERROR)
                    .with_span(stmt.span)
                    .with_file_path(self.buffer.name()),
            );
            return;
        }
        let mut seen = BTreeSet::new();
        for arm in &stmt.cases {
            if arm.labels.is_empty() {
                self.diagnostics.push(
                    Diagnostic::error("switch case arm must specify at least one integer label")
                        .with_code(qasm::QASM_LOWERING_ERROR)
                        .with_span(arm.span)
                        .with_file_path(self.buffer.name()),
                );
            }
            for &lbl in &arm.labels {
                if entry.size < MAX_CLASSICAL_REGISTER_WIDTH {
                    let limit = 1u64 << entry.size;
                    if lbl >= limit {
                        self.diagnostics.push(
                            Diagnostic::error(format!(
                                "switch case label {lbl} out of range for {}-bit register '{}' (must be < {limit})",
                                entry.size, stmt.register
                            ))
                            .with_code(qasm::QASM_LOWERING_ERROR)
                            .with_span(arm.span)
                            .with_file_path(self.buffer.name()),
                        );
                    }
                }
                if !seen.insert(lbl) {
                    self.diagnostics.push(
                        Diagnostic::error(format!(
                            "duplicate switch case label {lbl} for register '{}'",
                            stmt.register
                        ))
                        .with_code(qasm::QASM_LOWERING_ERROR)
                        .with_span(arm.span)
                        .with_file_path(self.buffer.name()),
                    );
                }
            }
            self.check_nested_body(&arm.body);
        }
        if let Some(default_body) = &stmt.default_body {
            self.check_nested_body(default_body);
        }
    }

    /// Checks a gate call statement for signature match, arities, operand validity,
    /// duplicate operands, and parameter expression evaluation.
    pub fn check_gate_call(&mut self, call: &AstGateCall) {
        let sig = match lookup_gate_signature(&call.name) {
            Some(s) => s,
            None => {
                let suggestion = find_similar_gate(&call.name);
                let name_span = self
                    .buffer
                    .span(call.span.start(), call.span.start() + call.name.len())
                    .unwrap_or(call.span);
                self.diagnostics.push(qasm::unknown_gate(
                    &call.name,
                    name_span,
                    suggestion,
                    self.buffer.name(),
                ));
                return;
            }
        };

        // 1. Check parameter count and presence
        if !sig.is_parameterized {
            if !call.parameters.is_empty() {
                let span = if let (Some(first), Some(last)) =
                    (call.parameters.first(), call.parameters.last())
                {
                    self.buffer
                        .span(first.span.start(), last.span.end())
                        .unwrap_or(call.span)
                } else {
                    call.span
                };
                self.diagnostics.push(qasm::gate_param_arity(
                    &call.name,
                    0,
                    call.parameters.len(),
                    span,
                    self.buffer.name(),
                ));
            }
        } else if call.parameters.len() != sig.num_params {
            let span = if let (Some(first), Some(last)) =
                (call.parameters.first(), call.parameters.last())
            {
                self.buffer
                    .span(first.span.start(), last.span.end())
                    .unwrap_or(call.span)
            } else {
                call.span
            };
            self.diagnostics.push(qasm::gate_param_arity(
                &call.name,
                sig.num_params,
                call.parameters.len(),
                span,
                self.buffer.name(),
            ));
        }

        // 2. Validate and evaluate parameter expressions
        for param in &call.parameters {
            match evaluate_expression(param, self.symbols.parameter_bindings()) {
                Ok(val) => {
                    if !val.is_finite() {
                        self.diagnostics.push(qasm::non_finite_parameter(
                            val,
                            param.span,
                            self.buffer.name(),
                        ));
                    }
                }
                Err(err) => match err {
                    ExpressionEvaluationError::UnresolvedSymbol { name, span } => {
                        self.diagnostics.push(qasm::unresolved_symbol(
                            &name,
                            &format!("gate '{}'", call.name),
                            span,
                            self.buffer.name(),
                        ));
                    }
                    ExpressionEvaluationError::DivisionByZero { span } => {
                        self.diagnostics
                            .push(qasm::division_by_zero(span, self.buffer.name()));
                    }
                    ExpressionEvaluationError::EvaluationFailed { message, span } => {
                        self.diagnostics.push(
                            Diagnostic::error(message)
                                .with_code(qasm::QASM_NON_FINITE_PARAM)
                                .with_span(span)
                                .with_file_path(self.buffer.name()),
                        );
                    }
                },
            }
        }

        // 3. Check qubit operand count (arity)
        if call.qubits.len() != sig.num_qubits {
            let span = if call.qubits.len() > sig.num_qubits {
                if let (Some(first), Some(last)) = (call.qubits.first(), call.qubits.last()) {
                    self.buffer
                        .span(first.span.start(), last.span.end())
                        .unwrap_or(call.span)
                } else {
                    call.span
                }
            } else if call.qubits.is_empty() {
                self.buffer
                    .span(call.span.start(), call.span.start() + call.name.len())
                    .unwrap_or(call.span)
            } else if let Some(last) = call.qubits.last() {
                self.buffer
                    .span(call.span.start(), last.span.end())
                    .unwrap_or(call.span)
            } else {
                call.span
            };
            self.diagnostics.push(qasm::gate_qubit_arity(
                &call.name,
                sig.num_qubits,
                call.qubits.len(),
                span,
                self.buffer.name(),
            ));
            return;
        }

        // 4. Resolve each qubit operand against declared quantum registers
        let mut resolved_qubits = Vec::with_capacity(call.qubits.len());
        let mut resolution_succeeded = true;

        for qubit_ref in &call.qubits {
            match self.symbols.resolve_qubit(qubit_ref) {
                Ok(resolved) => resolved_qubits.push(resolved),
                Err(err) => {
                    resolution_succeeded = false;
                    self.diagnostics.push(self.convert_register_error(&err));
                }
            }
        }

        // 5. Check duplicate qubit operands in multi-qubit gates
        if resolution_succeeded && sig.num_qubits > 1 {
            for i in 0..resolved_qubits.len() {
                for j in (i + 1)..resolved_qubits.len() {
                    if resolved_qubits[i].flat_qubit_id == resolved_qubits[j].flat_qubit_id {
                        let qubit_str = format!("{}", call.qubits[j]);
                        self.diagnostics.push(qasm::duplicate_qubit_operand(
                            &call.name,
                            &qubit_str,
                            call.qubits[j].span,
                            self.buffer.name(),
                        ));
                    }
                }
            }
        }
    }

    /// Checks a measurement statement for quantum source, classical target, and size matching.
    pub fn check_measurement(&mut self, measure: &AstMeasure) {
        // 1. Validate quantum source
        if let Err(err) = self.symbols.validate_qubit_ref(&measure.qubit, true) {
            self.diagnostics.push(self.convert_register_error(&err));
        }

        // 2. Validate classical destination
        if let Err(err) = self.symbols.validate_bit_ref(&measure.bit, true) {
            self.diagnostics.push(self.convert_register_error(&err));
        }

        // 3. Validate measurement sizing and alignment
        if let Err(err) =
            self.symbols
                .validate_measurement(&measure.qubit, &measure.bit, measure.span)
        {
            // Avoid duplicate error if either operand reference already failed validation
            if !matches!(
                err,
                RegisterError::UndeclaredRegister { .. } | RegisterError::TypeMismatch { .. }
            ) {
                self.diagnostics.push(self.convert_register_error(&err));
            }
        }
    }

    /// Checks an active reset statement.
    pub fn check_reset(&mut self, reset: &AstReset) {
        if let Err(err) = self.symbols.validate_qubit_ref(&reset.qubit, true) {
            self.diagnostics.push(self.convert_register_error(&err));
        }
    }

    /// Checks a synchronization barrier statement.
    pub fn check_barrier(&mut self, barrier: &AstBarrier) {
        if barrier.is_global() {
            return;
        }

        for q in &barrier.qubits {
            if let Err(err) = self.symbols.validate_qubit_ref(q, true) {
                self.diagnostics.push(self.convert_register_error(&err));
            }
        }
    }

    /// Checks a global phase statement.
    pub fn check_global_phase(&mut self, gphase: &AstGlobalPhase) {
        match evaluate_expression(&gphase.angle, self.symbols.parameter_bindings()) {
            Ok(val) => {
                if !val.is_finite() {
                    self.diagnostics.push(qasm::non_finite_parameter(
                        val,
                        gphase.angle.span,
                        self.buffer.name(),
                    ));
                }
            }
            Err(err) => match err {
                ExpressionEvaluationError::UnresolvedSymbol { name, span } => {
                    self.diagnostics.push(qasm::unresolved_symbol(
                        &name,
                        "global phase directive 'gphase'",
                        span,
                        self.buffer.name(),
                    ));
                }
                ExpressionEvaluationError::DivisionByZero { span } => {
                    self.diagnostics
                        .push(qasm::division_by_zero(span, self.buffer.name()));
                }
                ExpressionEvaluationError::EvaluationFailed { message, span } => {
                    self.diagnostics.push(
                        Diagnostic::error(message)
                            .with_code(qasm::QASM_NON_FINITE_PARAM)
                            .with_span(span)
                            .with_file_path(self.buffer.name()),
                    );
                }
            },
        }
    }

    /// Converts a [`RegisterError`] into a source-located compiler [`Diagnostic`].
    fn convert_register_error(&self, err: &RegisterError) -> Diagnostic {
        err.to_diagnostic(self.buffer.name())
    }
}
