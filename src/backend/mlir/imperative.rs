//! Imperative resource-reference MLIR dialect emitter (`!qcc.qubit`, `!qcc.bit`).

use std::fmt::Write;

use crate::backend::mlir::{
    collect_condition_bits, escape_mlir_string, format_param_expr, indent, sanitize_mlir_ident,
    MlirEmitOptions, MlirError,
};
use crate::ir::circuit::Circuit;
use crate::ir::control_flow::ControlFlowOp;
use crate::ir::node::OperationId;
use crate::ir::operation::Operation;

struct ImperativeEmitter<'a> {
    out: String,
    opts: &'a MlirEmitOptions,
    next_cond_id: usize,
    next_reg_id: usize,
    num_qubits: usize,
    num_clbits: usize,
}

impl<'a> ImperativeEmitter<'a> {
    fn new(opts: &'a MlirEmitOptions, num_qubits: usize, num_clbits: usize) -> Self {
        Self {
            out: String::new(),
            opts,
            next_cond_id: 0,
            next_reg_id: 0,
            num_qubits,
            num_clbits,
        }
    }

    fn fresh_cond(&mut self) -> String {
        let id = self.next_cond_id;
        self.next_cond_id += 1;
        format!("%cond_{id}")
    }

    fn fresh_reg(&mut self) -> String {
        let id = self.next_reg_id;
        self.next_reg_id += 1;
        format!("%idx_{id}")
    }

    fn validate_qubit(&self, q: usize, op_desc: &str) -> Result<(), MlirError> {
        if q >= self.num_qubits {
            return Err(MlirError::UnsupportedOperation {
                op: op_desc.to_string(),
                reason: format!(
                    "qubit index {q} out of bounds for {} declared qubits",
                    self.num_qubits
                ),
            });
        }
        Ok(())
    }

    fn validate_clbit(&self, c: usize, op_desc: &str) -> Result<(), MlirError> {
        if c >= self.num_clbits {
            return Err(MlirError::UnsupportedOperation {
                op: op_desc.to_string(),
                reason: format!(
                    "classical bit index {c} out of bounds for {} declared classical bits",
                    self.num_clbits
                ),
            });
        }
        Ok(())
    }

    fn emit_block(&mut self, circuit: &Circuit, level: usize) -> Result<(), MlirError> {
        let order = circuit
            .graph
            .deterministic_topological_order()
            .map_err(|e| MlirError::UnsupportedOperation {
                op: "circuit_graph".to_string(),
                reason: format!("topological sort failed: {e}"),
            })?;
        for op_id in order {
            let Some(node) = circuit.graph.get_node(op_id) else {
                continue;
            };
            self.emit_operation(op_id, &node.operation, level)?;
        }
        Ok(())
    }

    fn loc_comment(&self, op_id: OperationId) -> String {
        if self.opts.include_locations {
            format!(" // op #{}", op_id.0)
        } else {
            String::new()
        }
    }

    fn emit_operation(
        &mut self,
        op_id: OperationId,
        op: &Operation,
        level: usize,
    ) -> Result<(), MlirError> {
        let pad = indent(level);
        let loc = self.loc_comment(op_id);
        match op {
            Operation::Gate {
                gate_name,
                qubits,
                parameters,
            } => {
                for &q in qubits {
                    self.validate_qubit(q.0, gate_name)?;
                }
                let q_args = qubits
                    .iter()
                    .map(|q| format!("%q{}", q.0))
                    .collect::<Vec<_>>()
                    .join(", ");
                let q_types = vec!["!qcc.qubit"; qubits.len()].join(", ");
                let mut attr_part = String::new();
                if !parameters.is_empty() {
                    let mut p_strs = Vec::with_capacity(parameters.len());
                    for p in parameters {
                        p_strs.push(format_param_expr(p, gate_name)?);
                    }
                    attr_part = format!(" {{params = [{}]}}", p_strs.join(", "));
                }
                writeln!(
                    self.out,
                    "{pad}qcc.gate \"{}\"({q_args}){attr_part} : ({q_types}) -> (){loc}",
                    escape_mlir_string(&gate_name.to_ascii_lowercase())
                )
                .expect("writing to String cannot fail");
            }
            Operation::Measure { qubit, destination } => {
                self.validate_qubit(qubit.0, "measure")?;
                self.validate_clbit(destination.0, "measure")?;
                writeln!(
                    self.out,
                    "{pad}qcc.measure %q{}, %c{} : (!qcc.qubit, !qcc.bit) -> (){loc}",
                    qubit.0, destination.0
                )
                .expect("writing to String cannot fail");
            }
            Operation::Reset { qubit } => {
                self.validate_qubit(qubit.0, "reset")?;
                writeln!(
                    self.out,
                    "{pad}qcc.reset %q{} : (!qcc.qubit) -> (){loc}",
                    qubit.0
                )
                .expect("writing to String cannot fail");
            }
            Operation::Barrier { qubits } => {
                for &q in qubits {
                    self.validate_qubit(q.0, "barrier")?;
                }
                let q_args = qubits
                    .iter()
                    .map(|q| format!("%q{}", q.0))
                    .collect::<Vec<_>>()
                    .join(", ");
                let q_types = vec!["!qcc.qubit"; qubits.len()].join(", ");
                writeln!(
                    self.out,
                    "{pad}qcc.barrier({q_args}) : ({q_types}) -> (){loc}"
                )
                .expect("writing to String cannot fail");
            }
            Operation::BoxBoundary { qubits, annotation } => {
                for &q in qubits {
                    self.validate_qubit(q.0, "box")?;
                }
                let q_args = qubits
                    .iter()
                    .map(|q| format!("%q{}", q.0))
                    .collect::<Vec<_>>()
                    .join(", ");
                let q_types = vec!["!qcc.qubit"; qubits.len()].join(", ");
                let mut attrs = Vec::new();
                if let Some(dur) = &annotation.duration {
                    attrs.push(format!(
                        "qcc.duration = \"{}\"",
                        escape_mlir_string(&format!("{dur:?}"))
                    ));
                }
                for (k, v) in &annotation.attributes {
                    attrs.push(format!(
                        "qcc.{} = \"{}\"",
                        sanitize_mlir_ident(k),
                        escape_mlir_string(v)
                    ));
                }
                let attr_block = if attrs.is_empty() {
                    String::new()
                } else {
                    format!(" {{{}}}", attrs.join(", "))
                };
                writeln!(
                    self.out,
                    "{pad}qcc.box \"{}\"({q_args}){attr_block} : ({q_types}) -> (){loc}",
                    escape_mlir_string(&annotation.label)
                )
                .expect("writing to String cannot fail");
            }
            Operation::Classical {
                name,
                reads,
                writes,
            } => {
                for &c in reads.iter().chain(writes.iter()) {
                    self.validate_clbit(c.0, name)?;
                }
                let all_args = reads
                    .iter()
                    .chain(writes.iter())
                    .map(|c| format!("%c{}", c.0))
                    .collect::<Vec<_>>()
                    .join(", ");
                let all_types = vec!["!qcc.bit"; reads.len() + writes.len()].join(", ");
                writeln!(
                    self.out,
                    "{pad}qcc.classical \"{}\"({all_args}) : ({all_types}) -> (){loc}",
                    escape_mlir_string(name)
                )
                .expect("writing to String cannot fail");
            }
            Operation::ControlFlow { op: cf, .. } => {
                self.emit_control_flow(cf, level, &loc)?;
            }
        }
        Ok(())
    }

    fn emit_condition(
        &mut self,
        cond: &crate::ir::control_flow::ClassicalCondition,
        level: usize,
    ) -> Result<String, MlirError> {
        let mut bits = Vec::new();
        collect_condition_bits(cond, &mut bits);
        for &b in &bits {
            self.validate_clbit(b, "condition")?;
        }
        let c_args = bits
            .iter()
            .map(|b| format!("%c{b}"))
            .collect::<Vec<_>>()
            .join(", ");
        let c_types = vec!["!qcc.bit"; bits.len()].join(", ");
        let ssa = self.fresh_cond();
        let pad = indent(level);
        writeln!(
            self.out,
            "{pad}{ssa} = qcc.eval_cond \"{}\"({c_args}) : ({c_types}) -> i1",
            escape_mlir_string(&cond.to_string())
        )
        .expect("writing to String cannot fail");
        Ok(ssa)
    }

    fn emit_control_flow(
        &mut self,
        cf: &ControlFlowOp,
        level: usize,
        loc: &str,
    ) -> Result<(), MlirError> {
        let pad = indent(level);
        match cf {
            ControlFlowOp::IfElse {
                condition,
                then_body,
                else_body,
            } => {
                let cond_ssa = self.emit_condition(condition, level)?;
                writeln!(self.out, "{pad}scf.if {cond_ssa} {{{loc}")
                    .expect("writing to String cannot fail");
                self.emit_block(then_body, level + 1)?;
                writeln!(self.out, "{}scf.yield", indent(level + 1))
                    .expect("writing to String cannot fail");
                if let Some(eb) = else_body {
                    writeln!(self.out, "{pad}}} else {{").expect("writing to String cannot fail");
                    self.emit_block(eb, level + 1)?;
                    writeln!(self.out, "{}scf.yield", indent(level + 1))
                        .expect("writing to String cannot fail");
                }
                writeln!(self.out, "{pad}}}").expect("writing to String cannot fail");
            }
            ControlFlowOp::WhileLoop {
                condition,
                body,
                max_iterations,
            } => {
                let iter_attr = match max_iterations {
                    Some(n) => format!(" attributes {{qcc.max_iterations = {n} : i32}}"),
                    None => String::new(),
                };
                writeln!(self.out, "{pad}scf.while : () -> () {{{loc}")
                    .expect("writing to String cannot fail");
                let cond_ssa = self.emit_condition(condition, level + 1)?;
                writeln!(self.out, "{}scf.condition({cond_ssa})", indent(level + 1))
                    .expect("writing to String cannot fail");
                writeln!(self.out, "{pad}}} do {{{iter_attr}")
                    .expect("writing to String cannot fail");
                self.emit_block(body, level + 1)?;
                writeln!(self.out, "{}scf.yield", indent(level + 1))
                    .expect("writing to String cannot fail");
                writeln!(self.out, "{pad}}}").expect("writing to String cannot fail");
            }
            ControlFlowOp::SwitchCase {
                register,
                cases,
                default_body,
            } => {
                for &b in &register.bits {
                    self.validate_clbit(b.0, "switch")?;
                }
                let reg_args = register
                    .bits
                    .iter()
                    .map(|b| format!("%c{}", b.0))
                    .collect::<Vec<_>>()
                    .join(", ");
                let reg_types = vec!["!qcc.bit"; register.bits.len()].join(", ");
                let idx_ssa = self.fresh_reg();
                writeln!(
                    self.out,
                    "{pad}{idx_ssa} = qcc.read_reg({reg_args}) : ({reg_types}) -> index"
                )
                .expect("writing to String cannot fail");
                writeln!(self.out, "{pad}scf.index_switch {idx_ssa} -> (){loc}")
                    .expect("writing to String cannot fail");
                for arm in cases {
                    for &label in &arm.labels {
                        writeln!(self.out, "{pad}case {label} {{")
                            .expect("writing to String cannot fail");
                        self.emit_block(&arm.body, level + 1)?;
                        writeln!(self.out, "{}scf.yield", indent(level + 1))
                            .expect("writing to String cannot fail");
                        writeln!(self.out, "{pad}}}").expect("writing to String cannot fail");
                    }
                }
                writeln!(self.out, "{pad}default {{").expect("writing to String cannot fail");
                if let Some(db) = default_body {
                    self.emit_block(db, level + 1)?;
                }
                writeln!(self.out, "{}scf.yield", indent(level + 1))
                    .expect("writing to String cannot fail");
                writeln!(self.out, "{pad}}}").expect("writing to String cannot fail");
            }
        }
        Ok(())
    }
}

/// Emits a circuit in the imperative resource-reference MLIR dialect (`!qcc.qubit`, `!qcc.bit`).
pub fn emit_imperative_mlir(
    circuit: &Circuit,
    options: &MlirEmitOptions,
) -> Result<String, MlirError> {
    let mod_name = sanitize_mlir_ident(options.module_name.as_deref().unwrap_or(&circuit.name));
    let num_qubits = circuit.num_qubits();
    let num_clbits = circuit.num_classical_bits();
    let gphase_str = if options.include_global_phase {
        Some(format_param_expr(circuit.global_phase(), "global_phase")?)
    } else {
        None
    };

    let mut emitter = ImperativeEmitter::new(options, num_qubits, num_clbits);
    let mod_attrs = match &gphase_str {
        Some(gp) => format!(
            "attributes {{qcc.dialect = \"imperative_ref\", qcc.global_phase = {gp} : f64, qcc.num_qubits = {num_qubits} : i64, qcc.num_clbits = {num_clbits} : i64}}"
        ),
        None => format!(
            "attributes {{qcc.dialect = \"imperative_ref\", qcc.num_qubits = {num_qubits} : i64, qcc.num_clbits = {num_clbits} : i64}}"
        ),
    };
    writeln!(emitter.out, "module @{mod_name} {mod_attrs} {{")
        .expect("writing to String cannot fail");
    writeln!(emitter.out, "  func.func @main() {{").expect("writing to String cannot fail");

    for q in 0..num_qubits {
        writeln!(emitter.out, "    %q{q} = qcc.alloc : !qcc.qubit")
            .expect("writing to String cannot fail");
    }
    for c in 0..num_clbits {
        writeln!(emitter.out, "    %c{c} = qcc.alloc_bit : !qcc.bit")
            .expect("writing to String cannot fail");
    }
    if let Some(gp) = &gphase_str {
        if circuit.global_phase().as_constant().unwrap_or(0.0) != 0.0 {
            writeln!(emitter.out, "    qcc.gphase({gp} : f64)")
                .expect("writing to String cannot fail");
        }
    }

    emitter.emit_block(circuit, 2)?;

    for q in 0..num_qubits {
        writeln!(emitter.out, "    qcc.dealloc %q{q} : !qcc.qubit")
            .expect("writing to String cannot fail");
    }
    writeln!(emitter.out, "    return").expect("writing to String cannot fail");
    writeln!(emitter.out, "  }}").expect("writing to String cannot fail");
    writeln!(emitter.out, "}}").expect("writing to String cannot fail");

    Ok(emitter.out)
}
