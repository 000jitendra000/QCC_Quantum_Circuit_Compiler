//! Phase 112 (`V4-S05.P112`) tests for layout reconciliation, dynamic routing, and recursive compilation.

use qcc::backend::emit_openqasm;
use qcc::compiler::{CompilerConfig, CompilerPipeline};
use qcc::frontend::lower_qasm_str;
use qcc::gate_signature::ParameterDomain;
use qcc::ir::control_flow::{
    ClassicalCondition, ClassicalRegisterRef, ControlFlowOp, SwitchCaseArm,
};
use qcc::ir::operation::Operation;
use qcc::ir::wire::{ClassicalBitId, QubitId};
use qcc::ir::Circuit;
use qcc::routing::{
    emit_native_swap_ops, reconcile_layout_swaps, DynamicCircuitRouter, LayoutMap,
    SabreRouterConfig,
};
use qcc::target::{
    heavy_hex_27, heron_line_5_fractional, DynamicCapabilities, OperationConnectivity,
    PhysicalQubitId, Target, TargetLegalityValidator, TargetOperationBuilder,
};

fn eagle_linear_target(n: usize, directed: bool, dynamic: bool) -> Target {
    let mut edges = Vec::new();
    for i in 0..(n - 1) {
        edges.push((PhysicalQubitId(i as u32), PhysicalQubitId((i + 1) as u32)));
    }
    let conn = if directed {
        OperationConnectivity::directed_two_qubit(edges)
    } else {
        OperationConnectivity::undirected_two_qubit(edges)
    };
    let mut b = Target::builder(format!("eagle_linear_{n}"), n)
        .add_operation(
            TargetOperationBuilder::new("rz", 1)
                .parameter_domains(vec![ParameterDomain::Angle2Pi])
                .connectivity(OperationConnectivity::all_single_qubits(n))
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("sx", 1)
                .connectivity(OperationConnectivity::all_single_qubits(n))
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("x", 1)
                .connectivity(OperationConnectivity::all_single_qubits(n))
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("cx", 2)
                .connectivity(conn)
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("measure", 1)
                .connectivity(OperationConnectivity::all_single_qubits(n))
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("reset", 1)
                .connectivity(OperationConnectivity::all_single_qubits(n))
                .build(),
        );
    if dynamic {
        b = b.dynamic_capabilities(DynamicCapabilities::all_enabled());
    }
    b.build().unwrap()
}

fn eagle_ring_target(n: usize) -> Target {
    let mut edges = Vec::new();
    for i in 0..n {
        edges.push((
            PhysicalQubitId(i as u32),
            PhysicalQubitId(((i + 1) % n) as u32),
        ));
    }
    Target::builder(format!("eagle_ring_{n}"), n)
        .add_operation(
            TargetOperationBuilder::new("rz", 1)
                .parameter_domains(vec![ParameterDomain::Angle2Pi])
                .connectivity(OperationConnectivity::all_single_qubits(n))
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("sx", 1)
                .connectivity(OperationConnectivity::all_single_qubits(n))
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("cx", 2)
                .connectivity(OperationConnectivity::directed_two_qubit(edges))
                .build(),
        )
        .dynamic_capabilities(DynamicCapabilities::all_enabled())
        .build()
        .unwrap()
}

fn heron_dynamic_line_5() -> Target {
    let mut t = heron_line_5_fractional();
    t = t.with_dynamic_capabilities(DynamicCapabilities::all_enabled());
    t
}

fn xorshift64(state: &mut u64) -> u64 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    *state = x;
    x
}

fn random_layout(num_logical: usize, num_physical: usize, seed: &mut u64) -> LayoutMap {
    let mut phys: Vec<usize> = (0..num_physical).collect();
    for i in (1..num_physical).rev() {
        let j = (xorshift64(seed) as usize) % (i + 1);
        phys.swap(i, j);
    }
    let slice: Vec<PhysicalQubitId> = phys
        .iter()
        .take(num_logical)
        .map(|&p| PhysicalQubitId(p as u32))
        .collect();
    LayoutMap::from_slice(num_physical, &slice).unwrap()
}

fn lower_dynamic_qasm(src: &str) -> Circuit {
    let res = lower_qasm_str(src, Some("dyn.qasm"), None);
    assert!(res.is_ok(), "failed to lower QASM: {:?}", res.diagnostics);
    res.output.unwrap()
}

#[test]
fn test_reconcile_layout_swaps_100_random_permutations() {
    let targets = [
        ("linear_6", eagle_linear_target(6, true, true), 4usize),
        ("ring_6", eagle_ring_target(6), 6usize),
        ("heavy_hex_27", heavy_hex_27(), 10usize),
    ];
    let heron = heron_dynamic_line_5();
    let mut seed = 0xDEAD_BEEF_CAFE_BABEu64;
    let mut total_swaps = 0usize;

    for (name, target, n_log) in &targets {
        let validator = TargetLegalityValidator::new(target.clone());
        let mut target_swaps = 0usize;
        for trial in 0..100 {
            let from = random_layout(*n_log, target.num_qubits(), &mut seed);
            let to = random_layout(*n_log, target.num_qubits(), &mut seed);
            let swaps = reconcile_layout_swaps(&from, &to, target)
                .unwrap_or_else(|e| panic!("{name} trial {trial} failed: {e}"));
            total_swaps += swaps.len();
            target_swaps += swaps.len();

            // Simulate forward and verify exact logical -> physical match
            let mut sim = from.clone();
            let mut check_c = Circuit::new("swap_check");
            check_c
                .add_quantum_register("p", target.num_qubits())
                .unwrap();
            for &(u, v) in &swaps {
                sim.swap_physical(u, v).unwrap();
                let (ops, _phase) = emit_native_swap_ops(u, v, target)
                    .unwrap_or_else(|e| panic!("{name} native SWAP ({u}, {v}) failed: {e}"));
                assert!(!ops.is_empty());
                for op in ops {
                    check_c.add_operation(op).unwrap();
                }
            }
            assert!(
                validator.validate_circuit(&check_c).is_ok(),
                "illegal SWAP op emitted on {name}"
            );
            for l in 0..*n_log {
                let lq = QubitId(l);
                assert_eq!(
                    sim.get_physical(lq),
                    to.get_physical(lq),
                    "{name} trial {trial} mismatch on {lq}"
                );
            }
        }
        eprintln!(
            "reconcile_100[{name}]: total_swaps={target_swaps}, avg={:.2}",
            target_swaps as f64 / 100.0
        );
    }

    // Also test Heron fractional CZ+RZ+SX native SWAP lowering on 20 permutations
    let heron_validator = TargetLegalityValidator::new(heron.clone());
    let mut heron_swaps = 0usize;
    for trial in 0..20 {
        let from = random_layout(5, 5, &mut seed);
        let to = random_layout(5, 5, &mut seed);
        let swaps = reconcile_layout_swaps(&from, &to, &heron).unwrap();
        heron_swaps += swaps.len();
        let mut check_c = Circuit::new("heron_swap_check");
        check_c.add_quantum_register("p", 5).unwrap();
        for &(u, v) in &swaps {
            let (ops, phase) = emit_native_swap_ops(u, v, &heron)
                .unwrap_or_else(|e| panic!("heron trial {trial} swap ({u}, {v}) failed: {e}"));
            assert!((phase - 1.5 * std::f64::consts::PI).abs() < 1e-12);
            for op in ops {
                check_c.add_operation(op).unwrap();
            }
        }
        assert!(heron_validator.validate_circuit(&check_c).is_ok());
    }
    eprintln!("reconcile_20[heron_line_5]: total_swaps={heron_swaps}");

    assert!(total_swaps > 0);
}

#[test]
fn test_teleportation_compiles_on_dynamic_eagle_and_heron() {
    let qasm = r#"OPENQASM 3.0;
include "stdgates.inc";
qubit[3] q;
bit[2] c;
h q[1];
cx q[1], q[2];
cx q[0], q[1];
h q[0];
c[0] = measure q[0];
c[1] = measure q[1];
if (c[0] == 1) {
    z q[2];
}
if (c[1] == 1) {
    x q[2];
}
"#;
    let circuit = lower_dynamic_qasm(qasm);
    let pipeline = CompilerPipeline::new(CompilerConfig::default());

    for target in [eagle_linear_target(5, true, true), heron_dynamic_line_5()] {
        let res = pipeline
            .compile(&circuit, &target)
            .unwrap_or_else(|e| panic!("teleport compile failed on {}: {e}", target.name()));
        assert!(res.legality_report.is_valid());
        assert!(
            TargetLegalityValidator::new(target.clone())
                .validate_circuit(&res.physical_circuit)
                .is_ok(),
            "recursive legality failed on {}",
            target.name()
        );
        let emitted = emit_openqasm(&res.physical_circuit).expect("emit dynamic physical QASM");
        assert!(emitted.starts_with("OPENQASM 3.0;"));
        assert!(emitted.contains("if (c[0] == true) {"));
        assert!(emitted.contains("if (c[1] == true) {"));
        // Verify Qiskit 2.6.2 `qasm3.loads` accepts the emitted physical dynamic OpenQASM 3.
        let py = std::path::Path::new(".venv/bin/python3");
        if py.exists() {
            let out = std::process::Command::new(py)
                .arg("-c")
                .arg("import sys; from qiskit import qasm3; qc = qasm3.loads(sys.stdin.read()); assert qc.count_ops().get('if_else', 0) == 2")
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .and_then(|mut child| {
                    use std::io::Write;
                    child.stdin.take().unwrap().write_all(emitted.as_bytes())?;
                    child.wait_with_output()
                })
                .expect("run qiskit qasm3.loads");
            assert!(
                out.status.success(),
                "qiskit.qasm3.loads failed on {}:\n{}\nQASM:\n{emitted}",
                target.name(),
                String::from_utf8_lossy(&out.stderr)
            );
        }
        eprintln!(
            "teleport[{}]: swaps={}, final_gates={}, legal={}",
            target.name(),
            res.report.metrics.swaps_inserted,
            res.report.metrics.final_gate_count,
            res.legality_report.is_valid()
        );
    }
}

#[test]
fn test_if_else_two_branches_and_outer_followup_gate() {
    let qasm = r#"OPENQASM 3.0;
include "stdgates.inc";
qubit[5] q;
bit[1] c;
h q[0];
c[0] = measure q[0];
if (c[0] == 1) {
    cx q[0], q[4];
    cx q[1], q[3];
} else {
    cx q[0], q[3];
    cx q[2], q[4];
}
cx q[0], q[4];
"#;
    let circuit = lower_dynamic_qasm(qasm);
    let target = eagle_linear_target(5, true, true);
    let res = CompilerPipeline::new(CompilerConfig::default())
        .compile(&circuit, &target)
        .expect("if/else dynamic compile");
    assert!(res.legality_report.is_valid());
    let _emitted = emit_openqasm(&res.physical_circuit).expect("emit if/else physical QASM");
}

#[test]
fn test_while_loop_rus_invariant_layout_and_legal() {
    let qasm_loop_only = r#"OPENQASM 3.0;
include "stdgates.inc";
qubit[5] q;
bit[1] c;
while (c[0] == 0) {
    reset q[0];
    h q[0];
    cx q[0], q[4];
    cx q[1], q[3];
    c[0] = measure q[0];
}
"#;
    let loop_only = lower_dynamic_qasm(qasm_loop_only);
    let target = eagle_linear_target(5, true, true);
    let router = DynamicCircuitRouter::with_config(SabreRouterConfig::default());
    let (routed, layout, stats) = router
        .route_circuit(&loop_only, &target, &target, None)
        .expect("while loop dynamic route");
    assert_eq!(stats.max_nesting_depth, 1);
    assert!(stats.branches_routed >= 1);
    assert_eq!(layout.initial(), layout.final_layout());
    assert!(routed.contains_control_flow());

    let qasm_with_followup = format!("{qasm_loop_only}cx q[0], q[4];\n");
    let full = lower_dynamic_qasm(&qasm_with_followup);
    let res = CompilerPipeline::new(CompilerConfig::default())
        .compile(&full, &target)
        .expect("while loop end-to-end compile");
    assert!(res.legality_report.is_valid());
}

#[test]
fn test_nested_if_in_while_and_switch_case_exhaustive_and_non_exhaustive() {
    let qasm_non_exh = r#"OPENQASM 3.0;
include "stdgates.inc";
qubit[5] q;
bit[2] c;
while (c[0] == 0) {
    if (c[1] == 1) {
        cx q[0], q[4];
    } else {
        cx q[1], q[3];
    }
    c[0] = measure q[0];
}
switch (c) {
    case 0 {
        cx q[0], q[4];
    }
    case 1, 2 {
        cx q[2], q[4];
    }
}
"#;
    let circuit_non_exh = lower_dynamic_qasm(qasm_non_exh);
    let target = eagle_linear_target(5, true, true);
    let res1 = CompilerPipeline::new(CompilerConfig::default())
        .compile(&circuit_non_exh, &target)
        .expect("nested while/if + non-exhaustive switch compile");
    assert!(res1.legality_report.is_valid());

    // Exhaustive switch with default
    let mut root = Circuit::new("exhaustive_switch");
    root.add_quantum_register("q", 5).unwrap();
    root.add_classical_register("c", 2).unwrap();
    let make_arm = |a: usize, b: usize| {
        let mut c = Circuit::new("arm");
        c.add_quantum_register("q", 5).unwrap();
        c.add_classical_register("c", 2).unwrap();
        c.add_operation(Operation::Gate {
            gate_name: "cx".to_string(),
            qubits: vec![QubitId(a), QubitId(b)],
            parameters: vec![],
        })
        .unwrap();
        Box::new(c)
    };
    root.add_operation(Operation::control_flow(ControlFlowOp::SwitchCase {
        register: ClassicalRegisterRef::new("c", vec![ClassicalBitId(0), ClassicalBitId(1)]),
        cases: vec![
            SwitchCaseArm {
                labels: vec![0],
                body: make_arm(0, 4),
            },
            SwitchCaseArm {
                labels: vec![1, 2],
                body: make_arm(1, 3),
            },
        ],
        default_body: Some(make_arm(2, 4)),
    }))
    .unwrap();
    let res2 = CompilerPipeline::new(CompilerConfig::default())
        .compile(&root, &target)
        .expect("exhaustive switch compile");
    assert!(res2.legality_report.is_valid());

    // Also test direct IfElse one-armed reconciliation
    let mut one_arm = Circuit::new("one_arm_if");
    one_arm.add_quantum_register("q", 5).unwrap();
    one_arm.add_classical_register("c", 2).unwrap();
    one_arm
        .add_operation(Operation::control_flow(ControlFlowOp::IfElse {
            condition: ClassicalCondition::BitEquals {
                bit: ClassicalBitId(0),
                expected: true,
            },
            then_body: make_arm(0, 4),
            else_body: None,
        }))
        .unwrap();
    let res3 = CompilerPipeline::new(CompilerConfig::default())
        .compile(&one_arm, &target)
        .expect("one-arm if compile");
    assert!(res3.legality_report.is_valid());
}

#[test]
fn test_static_targets_fail_closed_on_dynamic_circuit() {
    let qasm = r#"OPENQASM 3.0;
include "stdgates.inc";
qubit[3] q;
bit[1] c;
if (c[0] == 1) {
    x q[0];
}
"#;
    let circuit = lower_dynamic_qasm(qasm);
    let pipeline = CompilerPipeline::new(CompilerConfig::default());

    for static_target in [eagle_linear_target(5, true, false), heavy_hex_27()] {
        let err = pipeline
            .compile(&circuit, &static_target)
            .expect_err("static target must reject dynamic circuit");
        assert!(
            err.to_string().contains("dynamic_capabilities"),
            "expected dynamic_capabilities in error for {}, got: {err}",
            static_target.name()
        );
    }
}
