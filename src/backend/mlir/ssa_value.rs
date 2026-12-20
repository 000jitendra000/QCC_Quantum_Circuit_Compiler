//! Linear SSA value-semantic MLIR dialect emitter (`!qcc.val_qubit`).
//!
//! Every quantum operation consumes input `!qcc.val_qubit` SSA values **exactly once** and
//! produces fresh output `!qcc.val_qubit` SSA values. Structured dynamic control flow
//! (`scf.if`, `scf.while`, `scf.index_switch`) threads every touched qubit through explicit
//! region results / `scf.yield` / loop iter-args so linearity and dominance hold across
//! every path.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

use crate::backend::mlir::{
    collect_condition_bits, escape_mlir_string, format_param_expr, indent, sanitize_mlir_ident,
    MlirEmitOptions, MlirError,
};
use crate::ir::circuit::Circuit;
use crate::ir::control_flow::ControlFlowOp;
use crate::ir::node::OperationId;
use crate::ir::operation::Operation;

struct SsaValueEmitter<'a> {
    out: String,
    opts: &'a MlirEmitOptions,
    next_version: BTreeMap<usize, usize>,
    next_cond_id: usize,
    next_reg_id: usize,
    num_qubits: usize,
    num_clbits: usize,
}

impl<'a> SsaValueEmitter<'a> {
    fn new(opts: &'a MlirEmitOptions, num_qubits: usize, num_clbits: usize) -> Self {
        Self {
            out: String::new(),
            opts,
            next_version: BTreeMap::new(),
            next_cond_id: 0,
            next_reg_id: 0,
            num_qubits,
            num_clbits,
        }
    }

    fn fresh_qubit_ssa(&mut self, q: usize) -> String {
        let v = self.next_version.entry(q).or_insert(0);
        let id = *v;
        *v += 1;
        format!("%q{q}_{id}")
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

    fn loc_comment(&self, op_id: OperationId) -> String {
        if self.opts.include_locations {
            format!(" // op #{}", op_id.0)
        } else {
            String::new()
        }
    }

    fn collect_touched_qubits(circuit: &Circuit, out: &mut BTreeSet<usize>) {
        for node in circuit.graph.nodes() {
            match &node.operation {
                Operation::Gate { qubits, .. }
                | Operation::Barrier { qubits }
                | Operation::BoxBoundary { qubits, .. } => {
                    for q in qubits {
                        out.insert(q.0);
                    }
                }
                Operation::Measure { qubit, .. } | Operation::Reset { qubit } => {
                    out.insert(qubit.0);
                }
                Operation::Classical { .. } => {}
                Operation::ControlFlow { qubits, op } => {
                    for q in qubits {
                        out.insert(q.0);
                    }
                    for body in op.immediate_bodies() {
                        Self::collect_touched_qubits(body, out);
                    }
                }
            }
        }
    }

    fn emit_block(
        &mut self,
        circuit: &Circuit,
        env: &mut BTreeMap<usize, String>,
        level: usize,
    ) -> Result<(), MlirError> {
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
            self.emit_operation(op_id, &node.operation, env, level)?;
        }
        Ok(())
    }

    fn emit_operation(
        &mut self,
        op_id: OperationId,
        op: &Operation,
        env: &mut BTreeMap<usize, String>,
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
                let in_args = qubits
                    .iter()
                    .map(|q| env[&q.0].clone())
                    .collect::<Vec<_>>()
                    .join(", ");
                let mut out_names = Vec::with_capacity(qubits.len());
                for &q in qubits {
                    let next = self.fresh_qubit_ssa(q.0);
                    env.insert(q.0, next.clone());
                    out_names.push(next);
                }
                let q_types = vec!["!qcc.val_qubit"; qubits.len()].join(", ");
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
                    "{pad}{} = qcc.val_gate \"{}\"({in_args}){attr_part} : ({q_types}) -> ({q_types}){loc}",
                    out_names.join(", "),
                    escape_mlir_string(&gate_name.to_ascii_lowercase())
                )
                .expect("writing to String cannot fail");
            }
            Operation::Measure { qubit, destination } => {
                self.validate_qubit(qubit.0, "measure")?;
                self.validate_clbit(destination.0, "measure")?;
                let in_q = env[&qubit.0].clone();
                let out_q = self.fresh_qubit_ssa(qubit.0);
                env.insert(qubit.0, out_q.clone());
                writeln!(
                    self.out,
                    "{pad}{out_q} = qcc.val_measure {in_q}, %c{} : (!qcc.val_qubit, !qcc.bit) -> !qcc.val_qubit{loc}",
                    destination.0
                )
                .expect("writing to String cannot fail");
            }
            Operation::Reset { qubit } => {
                self.validate_qubit(qubit.0, "reset")?;
                let in_q = env[&qubit.0].clone();
                let out_q = self.fresh_qubit_ssa(qubit.0);
                env.insert(qubit.0, out_q.clone());
                writeln!(
                    self.out,
                    "{pad}{out_q} = qcc.val_reset {in_q} : (!qcc.val_qubit) -> !qcc.val_qubit{loc}"
                )
                .expect("writing to String cannot fail");
            }
            Operation::Barrier { qubits } => {
                for &q in qubits {
                    self.validate_qubit(q.0, "barrier")?;
                }
                if qubits.is_empty() {
                    return Ok(());
                }
                let in_args = qubits
                    .iter()
                    .map(|q| env[&q.0].clone())
                    .collect::<Vec<_>>()
                    .join(", ");
                let mut out_names = Vec::with_capacity(qubits.len());
                for &q in qubits {
                    let next = self.fresh_qubit_ssa(q.0);
                    env.insert(q.0, next.clone());
                    out_names.push(next);
                }
                let q_types = vec!["!qcc.val_qubit"; qubits.len()].join(", ");
                writeln!(
                    self.out,
                    "{pad}{} = qcc.val_barrier({in_args}) : ({q_types}) -> ({q_types}){loc}",
                    out_names.join(", ")
                )
                .expect("writing to String cannot fail");
            }
            Operation::BoxBoundary { qubits, annotation } => {
                for &q in qubits {
                    self.validate_qubit(q.0, "box")?;
                }
                if qubits.is_empty() {
                    return Ok(());
                }
                let in_args = qubits
                    .iter()
                    .map(|q| env[&q.0].clone())
                    .collect::<Vec<_>>()
                    .join(", ");
                let mut out_names = Vec::with_capacity(qubits.len());
                for &q in qubits {
                    let next = self.fresh_qubit_ssa(q.0);
                    env.insert(q.0, next.clone());
                    out_names.push(next);
                }
                let q_types = vec!["!qcc.val_qubit"; qubits.len()].join(", ");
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
                    "{pad}{} = qcc.val_box \"{}\"({in_args}){attr_block} : ({q_types}) -> ({q_types}){loc}",
                    out_names.join(", "),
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
            Operation::ControlFlow { op: cf, qubits } => {
                self.emit_control_flow(cf, qubits, env, level, &loc)?;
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
        declared_qubits: &[crate::ir::wire::QubitId],
        env: &mut BTreeMap<usize, String>,
        level: usize,
        loc: &str,
    ) -> Result<(), MlirError> {
        let pad = indent(level);
        let mut touched: BTreeSet<usize> = declared_qubits.iter().map(|q| q.0).collect();
        for body in cf.immediate_bodies() {
            Self::collect_touched_qubits(body, &mut touched);
        }
        let carried: Vec<usize> = touched.into_iter().collect();
        for &q in &carried {
            self.validate_qubit(q, "control_flow")?;
        }
        let q_types = vec!["!qcc.val_qubit"; carried.len()].join(", ");

        match cf {
            ControlFlowOp::IfElse {
                condition,
                then_body,
                else_body,
            } => {
                let cond_ssa = self.emit_condition(condition, level)?;
                let mut result_ssas = Vec::with_capacity(carried.len());
                for &q in &carried {
                    result_ssas.push(self.fresh_qubit_ssa(q));
                }
                if carried.is_empty() {
                    writeln!(self.out, "{pad}scf.if {cond_ssa} {{{loc}")
                        .expect("writing to String cannot fail");
                } else {
                    writeln!(
                        self.out,
                        "{pad}{} = scf.if {cond_ssa} -> ({q_types}) {{{loc}",
                        result_ssas.join(", ")
                    )
                    .expect("writing to String cannot fail");
                }

                // Then branch consumes incoming carried values exclusively inside its branch scope.
                let mut then_env = env.clone();
                self.emit_block(then_body, &mut then_env, level + 1)?;
                let then_yields = carried
                    .iter()
                    .map(|q| then_env[q].clone())
                    .collect::<Vec<_>>()
                    .join(", ");
                if carried.is_empty() {
                    writeln!(self.out, "{}scf.yield", indent(level + 1))
                        .expect("writing to String cannot fail");
                } else {
                    writeln!(
                        self.out,
                        "{}scf.yield {then_yields} : {q_types}",
                        indent(level + 1)
                    )
                    .expect("writing to String cannot fail");
                }

                // Else branch is always emitted when carrying linear qubits so both paths yield identically.
                if let Some(eb) = else_body {
                    writeln!(self.out, "{pad}}} else {{").expect("writing to String cannot fail");
                    let mut else_env = env.clone();
                    self.emit_block(eb, &mut else_env, level + 1)?;
                    let else_yields = carried
                        .iter()
                        .map(|q| else_env[q].clone())
                        .collect::<Vec<_>>()
                        .join(", ");
                    if carried.is_empty() {
                        writeln!(self.out, "{}scf.yield", indent(level + 1))
                            .expect("writing to String cannot fail");
                    } else {
                        writeln!(
                            self.out,
                            "{}scf.yield {else_yields} : {q_types}",
                            indent(level + 1)
                        )
                        .expect("writing to String cannot fail");
                    }
                } else if !carried.is_empty() {
                    let passthrough = carried
                        .iter()
                        .map(|q| env[q].clone())
                        .collect::<Vec<_>>()
                        .join(", ");
                    writeln!(self.out, "{pad}}} else {{").expect("writing to String cannot fail");
                    writeln!(
                        self.out,
                        "{}scf.yield {passthrough} : {q_types}",
                        indent(level + 1)
                    )
                    .expect("writing to String cannot fail");
                }
                writeln!(self.out, "{pad}}}").expect("writing to String cannot fail");

                for (&q, res_ssa) in carried.iter().zip(result_ssas) {
                    env.insert(q, res_ssa);
                }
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
                let init_ssas: Vec<String> = carried.iter().map(|q| env[q].clone()).collect();
                let mut before_args = Vec::with_capacity(carried.len());
                let mut do_args = Vec::with_capacity(carried.len());
                let mut result_ssas = Vec::with_capacity(carried.len());
                for &q in &carried {
                    before_args.push(self.fresh_qubit_ssa(q));
                    do_args.push(self.fresh_qubit_ssa(q));
                    result_ssas.push(self.fresh_qubit_ssa(q));
                }

                if carried.is_empty() {
                    writeln!(self.out, "{pad}scf.while : () -> () {{{loc}")
                        .expect("writing to String cannot fail");
                    let cond_ssa = self.emit_condition(condition, level + 1)?;
                    writeln!(self.out, "{}scf.condition({cond_ssa})", indent(level + 1))
                        .expect("writing to String cannot fail");
                    writeln!(self.out, "{pad}}} do {{{iter_attr}")
                        .expect("writing to String cannot fail");
                    let mut body_env = env.clone();
                    self.emit_block(body, &mut body_env, level + 1)?;
                    writeln!(self.out, "{}scf.yield", indent(level + 1))
                        .expect("writing to String cannot fail");
                    writeln!(self.out, "{pad}}}").expect("writing to String cannot fail");
                } else {
                    let bindings = before_args
                        .iter()
                        .zip(init_ssas.iter())
                        .map(|(arg, init)| format!("{arg} = {init}"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    writeln!(
                        self.out,
                        "{pad}{} = scf.while ({bindings}) : ({q_types}) -> ({q_types}) {{{loc}",
                        result_ssas.join(", ")
                    )
                    .expect("writing to String cannot fail");
                    let cond_ssa = self.emit_condition(condition, level + 1)?;
                    writeln!(
                        self.out,
                        "{}scf.condition({cond_ssa}) {} : {q_types}",
                        indent(level + 1),
                        before_args.join(", ")
                    )
                    .expect("writing to String cannot fail");
                    let typed_do_args = do_args
                        .iter()
                        .map(|a| format!("{a}: !qcc.val_qubit"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    writeln!(self.out, "{pad}}} do {{{iter_attr}")
                        .expect("writing to String cannot fail");
                    writeln!(self.out, "{pad}^bb0({typed_do_args}):")
                        .expect("writing to String cannot fail");
                    let mut body_env = env.clone();
                    for (&q, arg) in carried.iter().zip(do_args.iter()) {
                        body_env.insert(q, arg.clone());
                    }
                    self.emit_block(body, &mut body_env, level + 1)?;
                    let body_yields = carried
                        .iter()
                        .map(|q| body_env[q].clone())
                        .collect::<Vec<_>>()
                        .join(", ");
                    writeln!(
                        self.out,
                        "{}scf.yield {body_yields} : {q_types}",
                        indent(level + 1)
                    )
                    .expect("writing to String cannot fail");
                    writeln!(self.out, "{pad}}}").expect("writing to String cannot fail");

                    for (&q, res_ssa) in carried.iter().zip(result_ssas) {
                        env.insert(q, res_ssa);
                    }
                }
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
                let mut result_ssas = Vec::with_capacity(carried.len());
                for &q in &carried {
                    result_ssas.push(self.fresh_qubit_ssa(q));
                }
                if carried.is_empty() {
                    writeln!(self.out, "{pad}scf.index_switch {idx_ssa} -> (){loc}")
                        .expect("writing to String cannot fail");
                } else {
                    writeln!(
                        self.out,
                        "{pad}{} = scf.index_switch {idx_ssa} -> ({q_types}){loc}",
                        result_ssas.join(", ")
                    )
                    .expect("writing to String cannot fail");
                }

                for arm in cases {
                    for &label in &arm.labels {
                        writeln!(self.out, "{pad}case {label} {{")
                            .expect("writing to String cannot fail");
                        let mut arm_env = env.clone();
                        self.emit_block(&arm.body, &mut arm_env, level + 1)?;
                        let arm_yields = carried
                            .iter()
                            .map(|q| arm_env[q].clone())
                            .collect::<Vec<_>>()
                            .join(", ");
                        if carried.is_empty() {
                            writeln!(self.out, "{}scf.yield", indent(level + 1))
                                .expect("writing to String cannot fail");
                        } else {
                            writeln!(
                                self.out,
                                "{}scf.yield {arm_yields} : {q_types}",
                                indent(level + 1)
                            )
                            .expect("writing to String cannot fail");
                        }
                        writeln!(self.out, "{pad}}}").expect("writing to String cannot fail");
                    }
                }

                writeln!(self.out, "{pad}default {{").expect("writing to String cannot fail");
                let mut def_env = env.clone();
                if let Some(db) = default_body {
                    self.emit_block(db, &mut def_env, level + 1)?;
                }
                let def_yields = carried
                    .iter()
                    .map(|q| def_env[q].clone())
                    .collect::<Vec<_>>()
                    .join(", ");
                if carried.is_empty() {
                    writeln!(self.out, "{}scf.yield", indent(level + 1))
                        .expect("writing to String cannot fail");
                } else {
                    writeln!(
                        self.out,
                        "{}scf.yield {def_yields} : {q_types}",
                        indent(level + 1)
                    )
                    .expect("writing to String cannot fail");
                }
                writeln!(self.out, "{pad}}}").expect("writing to String cannot fail");

                for (&q, res_ssa) in carried.iter().zip(result_ssas) {
                    env.insert(q, res_ssa);
                }
            }
        }
        Ok(())
    }
}

/// Emits a circuit in the strictly linear SSA value-semantic MLIR dialect (`!qcc.val_qubit`).
pub fn emit_ssa_value_mlir(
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

    let mut emitter = SsaValueEmitter::new(options, num_qubits, num_clbits);
    let mod_attrs = match &gphase_str {
        Some(gp) => format!(
            "attributes {{qcc.dialect = \"ssa_value\", qcc.global_phase = {gp} : f64, qcc.num_qubits = {num_qubits} : i64, qcc.num_clbits = {num_clbits} : i64}}"
        ),
        None => format!(
            "attributes {{qcc.dialect = \"ssa_value\", qcc.num_qubits = {num_qubits} : i64, qcc.num_clbits = {num_clbits} : i64}}"
        ),
    };
    writeln!(emitter.out, "module @{mod_name} {mod_attrs} {{")
        .expect("writing to String cannot fail");
    writeln!(emitter.out, "  func.func @main() {{").expect("writing to String cannot fail");

    let mut env = BTreeMap::new();
    for q in 0..num_qubits {
        let ssa = emitter.fresh_qubit_ssa(q);
        writeln!(emitter.out, "    {ssa} = qcc.val_alloc : !qcc.val_qubit")
            .expect("writing to String cannot fail");
        env.insert(q, ssa);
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

    emitter.emit_block(circuit, &mut env, 2)?;

    for q in 0..num_qubits {
        let final_ssa = &env[&q];
        writeln!(
            emitter.out,
            "    qcc.val_dealloc {final_ssa} : !qcc.val_qubit"
        )
        .expect("writing to String cannot fail");
    }
    writeln!(emitter.out, "    return").expect("writing to String cannot fail");
    writeln!(emitter.out, "  }}").expect("writing to String cannot fail");
    writeln!(emitter.out, "}}").expect("writing to String cannot fail");

    Ok(emitter.out)
}
