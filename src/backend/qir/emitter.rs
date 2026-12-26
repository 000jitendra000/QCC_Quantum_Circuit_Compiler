//! Pure-Rust deterministic QIR 2.0 textual LLVM IR (`.ll`) emitter (`ADR-0014`).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

use crate::backend::qir::intrinsics::{
    lookup_gate_intrinsic, IntrinsicSig, INTRINSIC_INIT, INTRINSIC_MZ, INTRINSIC_READ_RESULT,
    INTRINSIC_RECORD_RESULT, INTRINSIC_RECORD_TUPLE, INTRINSIC_RESET,
};
use crate::backend::qir::{
    circuit_requires_adaptive, eval_finite_param, format_llvm_double, opaque_static_ptr,
    sanitize_llvm_symbol, QirEmitOptions, QirError, QirProfile,
};
use crate::ir::circuit::Circuit;
use crate::ir::control_flow::{ClassicalCondition, ControlFlowOp};
use crate::ir::operation::Operation;
use crate::ir::wire::ClassicalBitId;

struct QirEmitter {
    body: String,
    decls: BTreeMap<&'static str, IntrinsicSig>,
    profile: QirProfile,
    num_qubits: usize,
    num_clbits: usize,
    accumulated_global_phase: f64,
    /// Tracks Base-Profile sequential measurement result indices.
    base_next_result: usize,
    /// Tracks qubits measured in Base Profile to reject any post-measure op fail-closed.
    base_measured_qubits: BTreeSet<usize>,
    /// Tracks whether any measurement has appeared in Base Profile.
    base_seen_measure: bool,
    /// Adaptive Profile: maps logical classical bit index -> current active static result slot.
    active_result_slot: BTreeMap<usize, usize>,
    /// Adaptive Profile: monotonically increasing allocator for fresh static result slots.
    next_result_slot: usize,
    /// Current nesting depth inside `if`/`else`/`switch` branches.
    in_branch_depth: usize,
    /// Current nesting depth inside `while` loop bodies.
    in_loop_depth: usize,
    /// Adaptive capability tracking: whether any `reset` intrinsic was emitted.
    used_reset: bool,
    /// Adaptive capability tracking: whether any `while` backwards branch was emitted.
    used_while: bool,
    /// Result indices recorded at function exit (sorted, deduplicated).
    recorded_results: BTreeSet<usize>,
    next_ssa: usize,
    next_block: usize,
}

impl QirEmitter {
    fn new(profile: QirProfile, num_qubits: usize, num_clbits: usize, gphase: f64) -> Self {
        Self {
            body: String::new(),
            decls: BTreeMap::new(),
            profile,
            num_qubits,
            num_clbits,
            accumulated_global_phase: gphase,
            base_next_result: 0,
            base_measured_qubits: BTreeSet::new(),
            base_seen_measure: false,
            active_result_slot: BTreeMap::new(),
            next_result_slot: num_clbits,
            in_branch_depth: 0,
            in_loop_depth: 0,
            used_reset: false,
            used_while: false,
            recorded_results: BTreeSet::new(),
            next_ssa: 0,
            next_block: 0,
        }
    }

    fn declare(&mut self, sig: IntrinsicSig) {
        self.decls.entry(sig.name).or_insert(sig);
    }

    fn fresh_ssa(&mut self, prefix: &str) -> String {
        let id = self.next_ssa;
        self.next_ssa += 1;
        format!("%{prefix}{id}")
    }

    fn fresh_block(&mut self, prefix: &str) -> String {
        let id = self.next_block;
        self.next_block += 1;
        format!("{prefix}_{id}")
    }

    fn validate_qubit(&self, q: usize) -> Result<(), QirError> {
        if q >= self.num_qubits {
            return Err(QirError::InvalidWireIndex {
                kind: "qubit",
                index: q,
                capacity: self.num_qubits,
            });
        }
        Ok(())
    }

    fn validate_clbit(&self, c: usize) -> Result<(), QirError> {
        if c >= self.num_clbits {
            return Err(QirError::InvalidWireIndex {
                kind: "classical bit",
                index: c,
                capacity: self.num_clbits,
            });
        }
        Ok(())
    }

    fn emit_call(&mut self, sig: IntrinsicSig, args: &[String]) {
        self.declare(sig.clone());
        writeln!(self.body, "  call void @{}({})", sig.name, args.join(", "))
            .expect("writing to String cannot fail");
    }

    fn emit_read_result(&mut self, clbit: usize) -> Result<String, QirError> {
        self.validate_clbit(clbit)?;
        if self.profile == QirProfile::Base {
            return Err(QirError::BaseProfileViolation(
                "classical result readout is forbidden in QIR Base Profile".to_string(),
            ));
        }
        self.declare(INTRINSIC_READ_RESULT);
        let ssa = self.fresh_ssa("r");
        let slot = self
            .active_result_slot
            .get(&clbit)
            .copied()
            .unwrap_or(clbit);
        let rptr = opaque_static_ptr(slot);
        writeln!(
            self.body,
            "  {ssa} = call i1 @{}(ptr {rptr})",
            INTRINSIC_READ_RESULT.name
        )
        .expect("writing to String cannot fail");
        Ok(ssa)
    }

    fn emit_register_i64(&mut self, bits: &[ClassicalBitId]) -> Result<String, QirError> {
        if bits.is_empty() || bits.len() > 64 {
            return Err(QirError::UnsupportedControlFlow(format!(
                "classical register width {} out of supported 1..=64 range",
                bits.len()
            )));
        }
        let mut acc = self.fresh_ssa("reg");
        let b0 = self.emit_read_result(bits[0].0)?;
        writeln!(self.body, "  {acc} = zext i1 {b0} to i64")
            .expect("writing to String cannot fail");

        for (shift, bit_id) in bits.iter().enumerate().skip(1) {
            let bi = self.emit_read_result(bit_id.0)?;
            let ext = self.fresh_ssa("ext");
            let shl = self.fresh_ssa("shl");
            let next_acc = self.fresh_ssa("reg");
            writeln!(self.body, "  {ext} = zext i1 {bi} to i64")
                .expect("writing to String cannot fail");
            writeln!(self.body, "  {shl} = shl i64 {ext}, {shift}")
                .expect("writing to String cannot fail");
            writeln!(self.body, "  {next_acc} = or i64 {acc}, {shl}")
                .expect("writing to String cannot fail");
            acc = next_acc;
        }
        Ok(acc)
    }

    fn emit_condition(&mut self, cond: &ClassicalCondition) -> Result<String, QirError> {
        match cond {
            ClassicalCondition::BitEquals { bit, expected } => {
                let b = self.emit_read_result(bit.0)?;
                if *expected {
                    Ok(b)
                } else {
                    let inv = self.fresh_ssa("not");
                    writeln!(self.body, "  {inv} = xor i1 {b}, true")
                        .expect("writing to String cannot fail");
                    Ok(inv)
                }
            }
            ClassicalCondition::RegisterEquals { bits, value } => {
                let reg = self.emit_register_i64(bits)?;
                let cmp = self.fresh_ssa("cmp");
                writeln!(self.body, "  {cmp} = icmp eq i64 {reg}, {value}")
                    .expect("writing to String cannot fail");
                Ok(cmp)
            }
            ClassicalCondition::RegisterNotEquals { bits, value } => {
                let reg = self.emit_register_i64(bits)?;
                let cmp = self.fresh_ssa("cmp");
                writeln!(self.body, "  {cmp} = icmp ne i64 {reg}, {value}")
                    .expect("writing to String cannot fail");
                Ok(cmp)
            }
            ClassicalCondition::Not(inner) => {
                let a = self.emit_condition(inner)?;
                let out = self.fresh_ssa("not");
                writeln!(self.body, "  {out} = xor i1 {a}, true")
                    .expect("writing to String cannot fail");
                Ok(out)
            }
            ClassicalCondition::And(lhs, rhs) => {
                let a = self.emit_condition(lhs)?;
                let b = self.emit_condition(rhs)?;
                let out = self.fresh_ssa("and");
                writeln!(self.body, "  {out} = and i1 {a}, {b}")
                    .expect("writing to String cannot fail");
                Ok(out)
            }
            ClassicalCondition::Or(lhs, rhs) => {
                let a = self.emit_condition(lhs)?;
                let b = self.emit_condition(rhs)?;
                let out = self.fresh_ssa("or");
                writeln!(self.body, "  {out} = or i1 {a}, {b}")
                    .expect("writing to String cannot fail");
                Ok(out)
            }
            ClassicalCondition::Xor(lhs, rhs) => {
                let a = self.emit_condition(lhs)?;
                let b = self.emit_condition(rhs)?;
                let out = self.fresh_ssa("xor");
                writeln!(self.body, "  {out} = xor i1 {a}, {b}")
                    .expect("writing to String cannot fail");
                Ok(out)
            }
        }
    }

    fn emit_circuit_body(&mut self, circuit: &Circuit) -> Result<(), QirError> {
        let order = circuit
            .graph
            .deterministic_topological_order()
            .map_err(|e| QirError::UnsupportedOperation {
                op: "circuit_graph".to_string(),
                reason: format!("topological sort failed: {e}"),
            })?;
        for op_id in order {
            let Some(node) = circuit.graph.get_node(op_id) else {
                continue;
            };
            self.emit_operation(&node.operation)?;
        }
        Ok(())
    }

    fn emit_operation(&mut self, op: &Operation) -> Result<(), QirError> {
        match op {
            Operation::Gate {
                gate_name,
                qubits,
                parameters,
            } => {
                let name = gate_name.to_ascii_lowercase();
                if self.profile == QirProfile::Base && self.base_seen_measure {
                    return Err(QirError::BaseProfileViolation(format!(
                        "reversible gate '{name}' appears after measurement in QIR Base Profile"
                    )));
                }
                for q in qubits {
                    self.validate_qubit(q.0)?;
                    if self.profile == QirProfile::Base && self.base_measured_qubits.contains(&q.0)
                    {
                        return Err(QirError::BaseProfileViolation(format!(
                            "qubit {} used by gate '{name}' after measurement",
                            q.0
                        )));
                    }
                }
                if name == "id" && qubits.len() == 1 && parameters.is_empty() {
                    writeln!(self.body, "  ; id(q{})", qubits[0].0)
                        .expect("writing to String cannot fail");
                    return Ok(());
                }
                if matches!(name.as_str(), "p" | "u1") && qubits.len() == 1 && parameters.len() == 1
                {
                    let lam = eval_finite_param(&parameters[0], &name)?;
                    self.accumulated_global_phase += 0.5 * lam;
                    let lam_s = format_llvm_double(lam, &name)?;
                    let sig = lookup_gate_intrinsic("rz", 1).expect("rz intrinsic exists");
                    self.emit_call(
                        sig,
                        &[
                            format!("double {lam_s}"),
                            format!("ptr {}", opaque_static_ptr(qubits[0].0)),
                        ],
                    );
                    return Ok(());
                }
                if name == "cp" && qubits.len() == 2 && parameters.len() == 1 {
                    let theta = eval_finite_param(&parameters[0], "cp")?;
                    let half = format_llvm_double(0.5 * theta, "cp")?;
                    let neg_half = format_llvm_double(-0.5 * theta, "cp")?;
                    let c_ptr = format!("ptr {}", opaque_static_ptr(qubits[0].0));
                    let t_ptr = format!("ptr {}", opaque_static_ptr(qubits[1].0));
                    let rz = lookup_gate_intrinsic("rz", 1).expect("rz");
                    let cx = lookup_gate_intrinsic("cx", 2).expect("cx");
                    self.emit_call(rz.clone(), &[format!("double {half}"), c_ptr.clone()]);
                    self.emit_call(rz.clone(), &[format!("double {half}"), t_ptr.clone()]);
                    self.emit_call(cx.clone(), &[c_ptr.clone(), t_ptr.clone()]);
                    self.emit_call(rz, &[format!("double {neg_half}"), t_ptr.clone()]);
                    self.emit_call(cx, &[c_ptr, t_ptr]);
                    return Ok(());
                }

                let Some(sig) = lookup_gate_intrinsic(&name, qubits.len()) else {
                    return Err(QirError::UnsupportedGate {
                        gate: name,
                        arity: qubits.len(),
                    });
                };

                let expected_params = sig.param_tys.iter().filter(|&&t| t == "double").count();
                if parameters.len() != expected_params {
                    return Err(QirError::UnsupportedOperation {
                        op: name,
                        reason: format!(
                            "expected {expected_params} parameter(s), found {}",
                            parameters.len()
                        ),
                    });
                }

                let mut args = Vec::with_capacity(parameters.len() + qubits.len());
                for p in parameters {
                    let v = eval_finite_param(p, &name)?;
                    let vs = format_llvm_double(v, &name)?;
                    args.push(format!("double {vs}"));
                }
                for q in qubits {
                    args.push(format!("ptr {}", opaque_static_ptr(q.0)));
                }
                self.emit_call(sig, &args);
            }
            Operation::Measure { qubit, destination } => {
                self.validate_qubit(qubit.0)?;
                self.validate_clbit(destination.0)?;
                let res_idx = if self.profile == QirProfile::Base {
                    if self.base_measured_qubits.contains(&qubit.0) {
                        return Err(QirError::BaseProfileViolation(format!(
                            "qubit {} measured more than once in QIR Base Profile",
                            qubit.0
                        )));
                    }
                    self.base_seen_measure = true;
                    self.base_measured_qubits.insert(qubit.0);
                    let idx = self.base_next_result;
                    self.base_next_result += 1;
                    self.recorded_results.insert(idx);
                    idx
                } else {
                    let slot = if self.in_branch_depth == 0 && self.in_loop_depth == 0 {
                        if !self.active_result_slot.contains_key(&destination.0) {
                            destination.0
                        } else {
                            let fresh = self.next_result_slot;
                            self.next_result_slot += 1;
                            fresh
                        }
                    } else {
                        // Inside branches or while loops, share a fixed static slot per clbit so
                        // post-join reads and bounded dynamic iterations never alias or grow.
                        *self
                            .active_result_slot
                            .entry(destination.0)
                            .or_insert(destination.0)
                    };
                    self.active_result_slot.insert(destination.0, slot);
                    slot
                };
                self.emit_call(
                    INTRINSIC_MZ,
                    &[
                        format!("ptr {}", opaque_static_ptr(qubit.0)),
                        format!("ptr {}", opaque_static_ptr(res_idx)),
                    ],
                );
            }
            Operation::Reset { qubit } => {
                self.validate_qubit(qubit.0)?;
                if self.profile == QirProfile::Base {
                    return Err(QirError::BaseProfileViolation(
                        "active reset is forbidden in QIR Base Profile".to_string(),
                    ));
                }
                self.used_reset = true;
                self.emit_call(
                    INTRINSIC_RESET,
                    &[format!("ptr {}", opaque_static_ptr(qubit.0))],
                );
            }
            Operation::Barrier { qubits } => {
                for q in qubits {
                    self.validate_qubit(q.0)?;
                }
                let list = qubits
                    .iter()
                    .map(|q| format!("q{}", q.0))
                    .collect::<Vec<_>>()
                    .join(", ");
                writeln!(self.body, "  ; barrier({list})").expect("writing to String cannot fail");
            }
            Operation::BoxBoundary { qubits, annotation } => {
                for q in qubits {
                    self.validate_qubit(q.0)?;
                }
                writeln!(self.body, "  ; box \"{}\"", annotation.label)
                    .expect("writing to String cannot fail");
            }
            Operation::Classical { name, .. } => {
                writeln!(self.body, "  ; classical \"{name}\"")
                    .expect("writing to String cannot fail");
            }
            Operation::ControlFlow { op: cf, .. } => {
                if self.profile == QirProfile::Base {
                    return Err(QirError::BaseProfileViolation(
                        "dynamic control flow is forbidden in QIR Base Profile".to_string(),
                    ));
                }
                self.emit_control_flow(cf)?;
            }
        }
        Ok(())
    }

    fn emit_control_flow(&mut self, cf: &ControlFlowOp) -> Result<(), QirError> {
        match cf {
            ControlFlowOp::IfElse {
                condition,
                then_body,
                else_body,
            } => {
                let cond_ssa = self.emit_condition(condition)?;
                let then_lbl = self.fresh_block("then");
                let merge_lbl = self.fresh_block("endif");
                if let Some(eb) = else_body {
                    let else_lbl = self.fresh_block("else");
                    writeln!(
                        self.body,
                        "  br i1 {cond_ssa}, label %{then_lbl}, label %{else_lbl}"
                    )
                    .expect("writing to String cannot fail");

                    writeln!(self.body, "\n{then_lbl}:").expect("writing to String cannot fail");
                    self.in_branch_depth += 1;
                    self.emit_circuit_body(then_body)?;
                    self.in_branch_depth -= 1;
                    writeln!(self.body, "  br label %{merge_lbl}")
                        .expect("writing to String cannot fail");

                    writeln!(self.body, "\n{else_lbl}:").expect("writing to String cannot fail");
                    self.in_branch_depth += 1;
                    self.emit_circuit_body(eb)?;
                    self.in_branch_depth -= 1;
                    writeln!(self.body, "  br label %{merge_lbl}")
                        .expect("writing to String cannot fail");
                } else {
                    writeln!(
                        self.body,
                        "  br i1 {cond_ssa}, label %{then_lbl}, label %{merge_lbl}"
                    )
                    .expect("writing to String cannot fail");

                    writeln!(self.body, "\n{then_lbl}:").expect("writing to String cannot fail");
                    self.in_branch_depth += 1;
                    self.emit_circuit_body(then_body)?;
                    self.in_branch_depth -= 1;
                    writeln!(self.body, "  br label %{merge_lbl}")
                        .expect("writing to String cannot fail");
                }
                writeln!(self.body, "\n{merge_lbl}:").expect("writing to String cannot fail");
            }
            ControlFlowOp::WhileLoop {
                condition,
                body,
                max_iterations,
            } => {
                self.used_while = true;
                let cond_lbl = self.fresh_block("while_cond");
                let body_lbl = self.fresh_block("while_body");
                let exit_lbl = self.fresh_block("while_exit");
                writeln!(self.body, "  br label %{cond_lbl}")
                    .expect("writing to String cannot fail");

                writeln!(self.body, "\n{cond_lbl}:").expect("writing to String cannot fail");
                if let Some(n) = max_iterations {
                    writeln!(self.body, "  ; qcc.max_iterations = {n}")
                        .expect("writing to String cannot fail");
                }
                let cond_ssa = self.emit_condition(condition)?;
                writeln!(
                    self.body,
                    "  br i1 {cond_ssa}, label %{body_lbl}, label %{exit_lbl}"
                )
                .expect("writing to String cannot fail");

                writeln!(self.body, "\n{body_lbl}:").expect("writing to String cannot fail");
                self.in_loop_depth += 1;
                self.emit_circuit_body(body)?;
                self.in_loop_depth -= 1;
                writeln!(self.body, "  br label %{cond_lbl}")
                    .expect("writing to String cannot fail");

                writeln!(self.body, "\n{exit_lbl}:").expect("writing to String cannot fail");
            }
            ControlFlowOp::SwitchCase {
                register,
                cases,
                default_body,
            } => {
                let reg_ssa = self.emit_register_i64(&register.bits)?;
                let def_lbl = self.fresh_block("sw_default");
                let merge_lbl = self.fresh_block("sw_end");

                let mut arm_entries: Vec<(u64, String, &Circuit)> = Vec::new();
                for arm in cases {
                    for &label in &arm.labels {
                        let blk = self.fresh_block(&format!("sw_case_{label}"));
                        arm_entries.push((label, blk, arm.body.as_ref()));
                    }
                }

                writeln!(self.body, "  switch i64 {reg_ssa}, label %{def_lbl} [")
                    .expect("writing to String cannot fail");
                for (val, blk, _) in &arm_entries {
                    writeln!(self.body, "    i64 {val}, label %{blk}")
                        .expect("writing to String cannot fail");
                }
                writeln!(self.body, "  ]").expect("writing to String cannot fail");

                for (_, blk, arm_body) in arm_entries {
                    writeln!(self.body, "\n{blk}:").expect("writing to String cannot fail");
                    self.in_branch_depth += 1;
                    self.emit_circuit_body(arm_body)?;
                    self.in_branch_depth -= 1;
                    writeln!(self.body, "  br label %{merge_lbl}")
                        .expect("writing to String cannot fail");
                }

                writeln!(self.body, "\n{def_lbl}:").expect("writing to String cannot fail");
                if let Some(db) = default_body {
                    self.in_branch_depth += 1;
                    self.emit_circuit_body(db)?;
                    self.in_branch_depth -= 1;
                }
                writeln!(self.body, "  br label %{merge_lbl}")
                    .expect("writing to String cannot fail");

                writeln!(self.body, "\n{merge_lbl}:").expect("writing to String cannot fail");
            }
        }
        Ok(())
    }
}

/// Emits a deterministic QIR 2.0 textual LLVM IR (`.ll`) module for `circuit`.
pub fn emit_qir(circuit: &Circuit, options: &QirEmitOptions) -> Result<String, QirError> {
    let profile = if options.auto_select_profile && circuit_requires_adaptive(circuit) {
        QirProfile::Adaptive
    } else {
        options.profile
    };
    let entry_name = sanitize_llvm_symbol(&options.entry_name);
    let init_gphase = eval_finite_param(circuit.global_phase(), "global_phase")?;

    let mut emitter = QirEmitter::new(
        profile,
        circuit.num_qubits(),
        circuit.num_classical_bits(),
        init_gphase,
    );
    emitter.emit_call(INTRINSIC_INIT, &["ptr null".to_string()]);
    emitter.emit_circuit_body(circuit)?;

    // Record output results deterministically before `ret void`.
    let recorded: Vec<usize> = if profile == QirProfile::Base {
        emitter.recorded_results.iter().copied().collect()
    } else {
        // Record each classical bit's final active static result handle (sorted by slot).
        let unique: BTreeSet<usize> = emitter.active_result_slot.values().copied().collect();
        unique.into_iter().collect()
    };
    if recorded.len() > 1 {
        emitter.emit_call(
            INTRINSIC_RECORD_TUPLE,
            &[format!("i64 {}", recorded.len()), "ptr null".to_string()],
        );
    }
    for res_idx in &recorded {
        emitter.emit_call(
            INTRINSIC_RECORD_RESULT,
            &[
                format!("ptr {}", opaque_static_ptr(*res_idx)),
                "ptr null".to_string(),
            ],
        );
    }
    writeln!(emitter.body, "  ret void").expect("writing to String cannot fail");

    let req_results = if profile == QirProfile::Base {
        emitter.base_next_result
    } else {
        emitter.next_result_slot.max(
            recorded
                .last()
                .map(|&idx| idx + 1)
                .unwrap_or(0)
                .max(circuit.num_classical_bits()),
        )
    };
    let req_qubits = circuit.num_qubits();
    let gphase_str = format_llvm_double(emitter.accumulated_global_phase, "global_phase")?;

    let mut out = String::new();
    writeln!(out, "; ModuleID = '{entry_name}'").expect("writing to String cannot fail");
    writeln!(out, "; QIR 2.0 generated by QCC (opaque ptr, pure Rust)")
        .expect("writing to String cannot fail");
    writeln!(out).expect("writing to String cannot fail");
    writeln!(out, "define void @{entry_name}() #0 {{").expect("writing to String cannot fail");
    writeln!(out, "entry:").expect("writing to String cannot fail");
    out.push_str(&emitter.body);
    writeln!(out, "}}").expect("writing to String cannot fail");
    writeln!(out).expect("writing to String cannot fail");

    let mut has_irreversible_attr = false;
    for sig in emitter.decls.values() {
        let is_irrev = profile == QirProfile::Adaptive
            && matches!(
                sig.kind,
                crate::backend::qir::intrinsics::QirIntrinsicKind::Measurement
                    | crate::backend::qir::intrinsics::QirIntrinsicKind::Reset
            );
        if is_irrev {
            has_irreversible_attr = true;
            writeln!(out, "{} #1", sig.format_declare()).expect("writing to String cannot fail");
        } else {
            writeln!(out, "{}", sig.format_declare()).expect("writing to String cannot fail");
        }
    }
    writeln!(out).expect("writing to String cannot fail");

    let phase_attr = if options.include_global_phase_metadata {
        format!(" \"qcc_global_phase_rad\"=\"{gphase_str}\"")
    } else {
        String::new()
    };
    writeln!(
        out,
        "attributes #0 = {{ \"entry_point\" \"output_labeling_schema\" \"qir_profiles\"=\"{}\" \"required_num_qubits\"=\"{req_qubits}\" \"required_num_results\"=\"{req_results}\"{phase_attr} }}",
        profile.as_attr_str()
    )
    .expect("writing to String cannot fail");
    if has_irreversible_attr {
        writeln!(out, "attributes #1 = {{ \"irreversible\" }}")
            .expect("writing to String cannot fail");
    }
    writeln!(out).expect("writing to String cannot fail");
    if profile == QirProfile::Adaptive {
        writeln!(out, "!llvm.module.flags = !{{!0, !1, !2, !3, !4, !5, !6}}")
            .expect("writing to String cannot fail");
        writeln!(out, "!0 = !{{i32 1, !\"qir_major_version\", i32 2}}")
            .expect("writing to String cannot fail");
        writeln!(out, "!1 = !{{i32 7, !\"qir_minor_version\", i32 0}}")
            .expect("writing to String cannot fail");
        writeln!(
            out,
            "!2 = !{{i32 1, !\"dynamic_qubit_management\", i1 false}}"
        )
        .expect("writing to String cannot fail");
        writeln!(
            out,
            "!3 = !{{i32 1, !\"dynamic_result_management\", i1 false}}"
        )
        .expect("writing to String cannot fail");
        writeln!(
            out,
            "!4 = !{{i32 1, !\"qubit_resetting\", i1 {}}}",
            emitter.used_reset
        )
        .expect("writing to String cannot fail");
        writeln!(
            out,
            "!5 = !{{i32 1, !\"backwards_branching\", i1 {}}}",
            emitter.used_while
        )
        .expect("writing to String cannot fail");
        writeln!(
            out,
            "!6 = !{{i32 1, !\"irreversible_result_interpretation\", i1 true}}"
        )
        .expect("writing to String cannot fail");
    } else {
        writeln!(out, "!llvm.module.flags = !{{!0, !1, !2, !3}}")
            .expect("writing to String cannot fail");
        writeln!(out, "!0 = !{{i32 1, !\"qir_major_version\", i32 2}}")
            .expect("writing to String cannot fail");
        writeln!(out, "!1 = !{{i32 7, !\"qir_minor_version\", i32 0}}")
            .expect("writing to String cannot fail");
        writeln!(
            out,
            "!2 = !{{i32 1, !\"dynamic_qubit_management\", i1 false}}"
        )
        .expect("writing to String cannot fail");
        writeln!(
            out,
            "!3 = !{{i32 1, !\"dynamic_result_management\", i1 false}}"
        )
        .expect("writing to String cannot fail");
    }

    Ok(out)
}
