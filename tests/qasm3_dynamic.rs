//! Phase 111 (`V4-S05.P111`) tests for dynamic OpenQASM 3 parsing, lowering, emission, and round-trip.

use qcc::backend::emit_openqasm;
use qcc::frontend::{lower_qasm_str, Frontend, OpenQasmFrontend, SourceBuffer};
use qcc::ir::control_flow::{ClassicalCondition, ControlFlowOp};
use qcc::ir::operation::Operation;
use qcc::ir::parameter::ParameterExpr;
use qcc::ir::wire::{ClassicalBitId, QubitId};
use qcc::ir::Circuit;

fn parse_and_lower(name: &str, src: &str) -> Circuit {
    let res = lower_qasm_str(src, Some(name), None);
    if !res.is_ok() {
        panic!(
            "failed to lower {name}:\n{:?}\nsource:\n{src}",
            res.diagnostics
        );
    }
    res.output.expect("circuit output")
}

fn control_flow_ops(circuit: &Circuit) -> Vec<ControlFlowOp> {
    let order = circuit.graph.deterministic_topological_order().unwrap();
    order
        .into_iter()
        .filter_map(|id| match &circuit.graph.get_node(id)?.operation {
            Operation::ControlFlow { op, .. } => Some(op.as_ref().clone()),
            _ => None,
        })
        .collect()
}

fn cf_structure(op: &ControlFlowOp) -> String {
    match op {
        ControlFlowOp::IfElse {
            condition,
            then_body,
            else_body,
        } => {
            let then_ops = circuit_ops_structure(then_body);
            let else_ops = else_body.as_ref().map(|eb| circuit_ops_structure(eb));
            format!("IfElse({condition:?}, then={then_ops:?}, else={else_ops:?})")
        }
        ControlFlowOp::WhileLoop {
            condition,
            body,
            max_iterations,
        } => {
            let body_ops = circuit_ops_structure(body);
            format!("WhileLoop({condition:?}, max={max_iterations:?}, body={body_ops:?})")
        }
        ControlFlowOp::SwitchCase {
            register,
            cases,
            default_body,
        } => {
            let case_strs: Vec<_> = cases
                .iter()
                .map(|arm| (arm.labels.clone(), circuit_ops_structure(&arm.body)))
                .collect();
            let def_ops = default_body.as_ref().map(|db| circuit_ops_structure(db));
            format!("SwitchCase({register:?}, cases={case_strs:?}, default={def_ops:?})")
        }
    }
}

fn circuit_ops_structure(circuit: &Circuit) -> Vec<String> {
    circuit
        .graph
        .deterministic_topological_order()
        .unwrap()
        .into_iter()
        .filter_map(|id| match &circuit.graph.get_node(id)?.operation {
            Operation::ControlFlow { op, .. } => Some(cf_structure(op)),
            other => Some(format!("{other:?}")),
        })
        .collect()
}

fn assert_qasm_roundtrip(name: &str, src: &str) -> String {
    let c1 = parse_and_lower(name, src);
    let emitted1 = emit_openqasm(&c1).expect("emit pass 1");
    let c2 = parse_and_lower(&format!("{name}.rt"), &emitted1);
    let emitted2 = emit_openqasm(&c2).expect("emit pass 2");
    assert_eq!(
        emitted1, emitted2,
        "deterministic re-emission mismatch for {name}"
    );
    let s1: Vec<_> = control_flow_ops(&c1).iter().map(cf_structure).collect();
    let s2: Vec<_> = control_flow_ops(&c2).iter().map(cf_structure).collect();
    assert_eq!(
        s1, s2,
        "ControlFlowOp structural round-trip mismatch for {name}"
    );
    emitted1
}

#[test]
fn test_teleportation_if_roundtrip_and_qiskit_syntax() {
    let src = r#"OPENQASM 3.0;
include "stdgates.inc";
qubit[3] q;
bit[2] c;
h q[1];
cx q[1], q[2];
cx q[0], q[1];
h q[0];
c[0] = measure q[0];
c[1] = measure q[1];
if (c[0] == 1) z q[2];
if (c[1] == 1) {
    x q[2];
}
"#;
    let emitted = assert_qasm_roundtrip("teleport.qasm", src);
    assert!(emitted.contains("if (c[0] == true) {"));
    assert!(emitted.contains("if (c[1] == true) {"));
    assert!(emitted.contains("z q[2];"));
    assert!(emitted.contains("x q[2];"));
}

#[test]
fn test_while_loop_rus_roundtrip_and_qiskit_syntax() {
    let src = r#"OPENQASM 3.0;
include "stdgates.inc";
qubit[2] q;
bit[1] c;
while (c[0] == 0) {
    reset q[0];
    h q[0];
    cx q[0], q[1];
    c[0] = measure q[0];
}
"#;
    let emitted = assert_qasm_roundtrip("rus.qasm", src);
    assert!(emitted.contains("while (c[0] == false) {"));
    assert!(emitted.contains("reset q[0];"));
}

#[test]
fn test_switch_case_multilabel_and_default_roundtrip() {
    let src = r#"OPENQASM 3.0;
include "stdgates.inc";
qubit[2] q;
bit[2] c;
switch (c) {
    case 0 {
        x q[0];
    }
    case 1, 2 {
        z q[1];
    }
    default {
        cx q[0], q[1];
    }
}
"#;
    let emitted = assert_qasm_roundtrip("switch.qasm", src);
    assert!(emitted.contains("switch (c) {"));
    assert!(emitted.contains("case 0 {"));
    assert!(emitted.contains("case 1, 2 {"));
    assert!(emitted.contains("default {"));
}

#[test]
fn test_if_else_if_else_and_compound_predicates() {
    let src = r#"OPENQASM 3.0;
include "stdgates.inc";
qubit[2] q;
bit[2] c;
if (!c[0] && (c[1] || c == 3)) {
    x q[0];
} else if (c[0] ^ c[1]) {
    y q[0];
} else {
    z q[1];
}
"#;
    let emitted = assert_qasm_roundtrip("compound.qasm", src);
    let c = parse_and_lower("compound.qasm", &emitted);
    let ops = control_flow_ops(&c);
    assert_eq!(ops.len(), 1);
    match &ops[0] {
        ControlFlowOp::IfElse {
            condition,
            else_body: Some(eb),
            ..
        } => {
            assert!(matches!(condition, ClassicalCondition::And(_, _)));
            assert_eq!(control_flow_ops(eb).len(), 1);
        }
        other => panic!("expected IfElse with else-if, got {other:?}"),
    }
}

#[test]
fn test_rzz_inside_if_emits_preamble() {
    let mut then_body = Circuit::new("if_then");
    then_body.add_quantum_register("q", 2).unwrap();
    then_body.add_classical_register("c", 1).unwrap();
    then_body
        .add_operation(Operation::Gate {
            gate_name: "rzz".to_string(),
            qubits: vec![QubitId(0), QubitId(1)],
            parameters: vec![ParameterExpr::constant(0.5)],
        })
        .unwrap();

    let mut c = Circuit::new("rzz_if");
    c.add_quantum_register("q", 2).unwrap();
    c.add_classical_register("c", 1).unwrap();
    c.add_operation(Operation::control_flow(ControlFlowOp::IfElse {
        condition: ClassicalCondition::BitEquals {
            bit: ClassicalBitId(0),
            expected: true,
        },
        then_body: Box::new(then_body),
        else_body: None,
    }))
    .unwrap();

    let emitted = emit_openqasm(&c).unwrap();
    assert!(emitted.contains("include \"stdgates.inc\";"));
    assert!(emitted.contains("gate rzz(theta) a, b {"));
    assert!(emitted.contains("rzz(0.5) q[0], q[1];"));
}

#[test]
fn test_invalid_dynamic_constructs_fail_cleanly() {
    let frontend = OpenQasmFrontend::new();

    // 1. Out-of-range integer constant on 2-bit register
    let out_of_range = r#"OPENQASM 3.0;
qubit[1] q;
bit[2] c;
if (c == 4) { x q[0]; }
"#;
    assert!(!lower_qasm_str(out_of_range, Some("oor.qasm"), None).is_ok());

    // 2. Duplicate switch case label
    let dup_label = r#"OPENQASM 3.0;
qubit[1] q;
bit[2] c;
switch (c) {
    case 1 { x q[0]; }
    case 1, 2 { z q[0]; }
}
"#;
    assert!(!lower_qasm_str(dup_label, Some("dup.qasm"), None).is_ok());

    // 3. Register declaration inside control-flow block
    let inner_decl = r#"OPENQASM 3.0;
qubit[1] q;
bit[1] c;
if (c[0] == 1) {
    qubit[1] extra;
    x q[0];
}
"#;
    assert!(!lower_qasm_str(inner_decl, Some("inner_decl.qasm"), None).is_ok());

    // 4. Undeclared register in condition
    let undecl = r#"OPENQASM 3.0;
qubit[1] q;
if (missing[0] == 1) { x q[0]; }
"#;
    assert!(!lower_qasm_str(undecl, Some("undecl.qasm"), None).is_ok());

    // 5. Invalid single-bit comparison literal `2`
    let bad_lit = r#"OPENQASM 3.0;
qubit[1] q;
bit[1] c;
if (c[0] == 2) { x q[0]; }
"#;
    assert!(!frontend
        .parse(&SourceBuffer::new("bad_lit.qasm", bad_lit))
        .is_ok());
}
