//! Track D Phase D1 integration tests:
//! - Mid-circuit `measure` + `reset` static `compile()` (`O0`–`O3`) on `linear_5`, `grid_2x3`,
//!   and `heavy_hex_27` with `100%` legality and `1 - TVD >= 1.0 - 1e-12`.
//! - Recursive intra-block `O1`–`O3` optimization inside `if`/`else`/`while`/`switch`.
//! - Calibration-weighted dynamic routing across heterogeneous 2Q error edges.
//! - Bounded OpenQASM 3 `for`-loop unrolling (`[start:end]`, `[start:step:end]`, `{set}`, nested,
//!   `if` inside `for`, angle expressions, and fail-closed guards).

use qcc::compiler::{CompilerConfig, CompilerPipeline};
use qcc::frontend::{lower_qasm_str, MAX_FOR_UNROLL_ITERATIONS};
use qcc::ir::control_flow::ControlFlowOp;
use qcc::ir::operation::Operation;
use qcc::optimizer::OptimizationLevel;
use qcc::routing::layout_map::LayoutMap;
use qcc::simulator::{
    classical_fidelity_1_minus_tvd, enumerate_dynamic_branches, execute_circuit,
    DynamicSimulationConfig,
};
use qcc::target::calibration::{TargetCalibration, TupleCalibration};
use qcc::target::legality::TargetLegalityValidator;
use qcc::target::model::{DynamicCapabilities, Target};
use qcc::target::operation::{PhysicalQubitId, TargetOpId, TargetOperationBuilder};
use qcc::target::topologies::{grid_target, heavy_hex_27};
use qcc::target::OperationConnectivity;

fn make_target_with_reset(mut t: Target, with_dyn_caps: bool) -> Target {
    if !t.is_operation_supported("reset") {
        let n = t.num_qubits();
        let reset_desc = TargetOperationBuilder::new("reset", 1)
            .connectivity(OperationConnectivity::all_single_qubits(n))
            .build();
        t.operations.insert(TargetOpId::new("reset"), reset_desc);
    }
    if with_dyn_caps {
        t.dynamic_capabilities = Some(DynamicCapabilities::all_enabled());
    }
    t.validate().unwrap();
    t
}

fn count_ops_recursive(circuit: &qcc::Circuit) -> usize {
    let mut total = 0usize;
    for node in circuit.graph.nodes() {
        total += 1;
        if let Operation::ControlFlow { op, .. } = &node.operation {
            for body in op.immediate_bodies() {
                total += count_ops_recursive(body);
            }
        }
    }
    total
}

fn state_err_up_to_phase(a: &qcc::simulator::StateVector, b: &qcc::simulator::StateVector) -> f64 {
    let aa = a.amplitudes();
    let bb = b.amplitudes();
    assert_eq!(aa.len(), bb.len());
    let (mut ir, mut ii) = (0.0f64, 0.0f64);
    for (u, v) in aa.iter().zip(bb.iter()) {
        ir += u.re * v.re + u.im * v.im;
        ii += u.re * v.im - u.im * v.re;
    }
    let mag = (ir * ir + ii * ii).sqrt().max(1e-30);
    let (pr, pi) = (ir / mag, ii / mag);
    let mut err_sq = 0.0f64;
    for (u, v) in aa.iter().zip(bb.iter()) {
        let er = v.re - (pr * u.re - pi * u.im);
        let ei = v.im - (pr * u.im + pi * u.re);
        err_sq += er * er + ei * ei;
    }
    err_sq.sqrt()
}

fn dynamic_dist_fidelity(orig: &qcc::Circuit, compiled: &qcc::Circuit) -> f64 {
    let cfg = DynamicSimulationConfig::default();
    let d1 = enumerate_dynamic_branches(orig, &cfg).unwrap();
    let d2 = enumerate_dynamic_branches(compiled, &cfg).unwrap();
    classical_fidelity_1_minus_tvd(&d1.probabilities, &d2.probabilities)
}

#[test]
fn test_mid_circuit_measure_and_reset_compile_o0_to_o3() {
    let qasm = r#"
OPENQASM 3.0;
include "stdgates.inc";
qubit[3] q;
bit[3] c;
x q[0];
cx q[0], q[2];
measure q[0] -> c[0];
reset q[0];
h q[0];
cx q[0], q[1];
measure q[1] -> c[1];
measure q[2] -> c[2];
"#;
    let circuit = lower_qasm_str(qasm, Some("mid_meas_reset"), None)
        .output
        .unwrap();

    let linear5 = make_target_with_reset(grid_target(1, 5).unwrap(), false);
    let grid2x3 = make_target_with_reset(grid_target(2, 3).unwrap(), false);
    let hh27 = make_target_with_reset(heavy_hex_27(), false);

    for target in [&linear5, &grid2x3, &hh27] {
        for level in [
            OptimizationLevel::O0,
            OptimizationLevel::O1,
            OptimizationLevel::O2,
            OptimizationLevel::O3,
        ] {
            let cfg = CompilerConfig::for_level(level);
            let res = CompilerPipeline::new(cfg)
                .compile(&circuit, target)
                .unwrap();
            assert!(
                TargetLegalityValidator::new(target.clone())
                    .is_circuit_legal(&res.physical_circuit),
                "illegal circuit on {} at {level:?}",
                target.name
            );
            if target.num_qubits() <= 8 {
                let fid = dynamic_dist_fidelity(&circuit, &res.physical_circuit);
                assert!(
                    fid >= 1.0 - 1e-12,
                    "1 - TVD = {fid} on {} at {level:?}",
                    target.name
                );
            }
        }
    }
}

#[test]
fn test_intra_block_optimization_o1_to_o3_and_exact_fidelity() {
    let qasm = r#"
OPENQASM 3.0;
include "stdgates.inc";
qubit[3] q;
bit[2] c;
h q[0];
measure q[0] -> c[0];
if (c[0] == 1) {
    h q[1];
    h q[1];
    cx q[1], q[2];
    cx q[1], q[2];
    rz(0.3) q[1];
    rz(0.7) q[1];
    x q[1];
} else {
    h q[2];
    h q[2];
    rz(0.5) q[2];
    rz(-0.5) q[2];
    z q[2];
}
while (c[0] == 1) {
    h q[0];
    h q[0];
    reset q[0];
    measure q[0] -> c[0];
}
switch (c) {
    case 0 {
        h q[0];
        h q[0];
        x q[0];
    }
    default {
        cx q[0], q[1];
        cx q[0], q[1];
        z q[0];
    }
}
measure q[1] -> c[1];
"#;
    let circuit = lower_qasm_str(qasm, Some("intra_block_opt"), None)
        .output
        .unwrap();
    let target = make_target_with_reset(grid_target(1, 5).unwrap(), true);

    let cfg0 = CompilerConfig::for_level(OptimizationLevel::O0);
    let res0 = CompilerPipeline::new(cfg0)
        .compile(&circuit, &target)
        .unwrap();
    let ops_o0 = count_ops_recursive(&res0.physical_circuit);
    println!("INTRA_BLOCK O0 ops={ops_o0}");

    for level in [
        OptimizationLevel::O1,
        OptimizationLevel::O2,
        OptimizationLevel::O3,
    ] {
        let cfg = CompilerConfig::for_level(level);
        let res = CompilerPipeline::new(cfg)
            .compile(&circuit, &target)
            .unwrap();
        let ops_opt = count_ops_recursive(&res.physical_circuit);
        println!("INTRA_BLOCK {level:?} ops={ops_opt}");
        assert!(
            TargetLegalityValidator::new(target.clone()).is_circuit_legal(&res.physical_circuit),
            "illegal dynamic circuit at {level:?}"
        );
        assert!(
            ops_opt < ops_o0,
            "expected intra-block {level:?} ({ops_opt}) < O0 ({ops_o0})"
        );
        let fid = dynamic_dist_fidelity(&circuit, &res.physical_circuit);
        assert!(fid >= 1.0 - 1e-12, "1 - TVD = {fid} at {level:?}");
    }

    // ADR-0012 fail-closed check: static target MUST still reject ControlFlow.
    let static_target = make_target_with_reset(grid_target(1, 5).unwrap(), false);
    assert!(CompilerPipeline::default()
        .compile(&circuit, &static_target)
        .is_err());
}

#[test]
fn test_calibration_weighted_dynamic_routing_end_to_end() {
    let mut target = make_target_with_reset(grid_target(1, 4).unwrap(), true);
    let mut cal = TargetCalibration::new();
    let p: Vec<PhysicalQubitId> = (0..4).map(PhysicalQubitId::new).collect();
    for (a, b, err) in [(0, 1, 0.001), (1, 2, 0.001), (2, 3, 0.05)] {
        cal.set_tuple(
            TargetOpId::new("cx"),
            [p[a], p[b]],
            TupleCalibration::new().with_error(err),
        );
        cal.set_tuple(
            TargetOpId::new("cx"),
            [p[b], p[a]],
            TupleCalibration::new().with_error(err),
        );
    }
    target.calibration = Some(cal);
    target.validate().unwrap();

    let qasm = r#"
OPENQASM 3.0;
include "stdgates.inc";
qubit[3] q;
bit[1] c;
h q[0];
measure q[0] -> c[0];
if (c[0] == 1) {
    cx q[0], q[2];
} else {
    cx q[0], q[1];
}
"#;
    let circuit = lower_qasm_str(qasm, Some("cal_join"), None).output.unwrap();
    let mut cfg = CompilerConfig::for_level(OptimizationLevel::O2);
    cfg.auto_calibration_aware = true;
    cfg.explicit_initial_layout = Some(LayoutMap::identity(3, 4).unwrap());
    let res = CompilerPipeline::new(cfg)
        .compile(&circuit, &target)
        .unwrap();
    let routed = res.physical_circuit;
    assert!(TargetLegalityValidator::new(target).is_circuit_legal(&routed));
    let has_cf = routed.graph.nodes().any(|n| {
        matches!(
            &n.operation,
            Operation::ControlFlow { op, .. } if matches!(op.as_ref(), ControlFlowOp::IfElse { .. })
        )
    });
    assert!(has_cf);
}

#[test]
fn test_bounded_openqasm3_for_unrolling_and_fail_closed() {
    // 1. GHZ ladder via `for int i in [0:3]` (inclusive: 0,1,2,3 -> 4 CNOTs on 5q).
    let ghz_for = r#"
OPENQASM 3.0;
include "stdgates.inc";
qubit[5] q;
h q[0];
for int i in [0:3] {
    cx q[i], q[i + 1];
}
"#;
    let ghz_ref = r#"
OPENQASM 3.0;
include "stdgates.inc";
qubit[5] q;
h q[0];
cx q[0], q[1];
cx q[1], q[2];
cx q[2], q[3];
cx q[3], q[4];
"#;
    let c_for = lower_qasm_str(ghz_for, Some("ghz_for"), None)
        .output
        .unwrap();
    let c_ref = lower_qasm_str(ghz_ref, Some("ghz_ref"), None)
        .output
        .unwrap();
    let err = state_err_up_to_phase(
        &execute_circuit(&c_for).unwrap().0,
        &execute_circuit(&c_ref).unwrap().0,
    );
    assert!(err < 1e-12, "GHZ for-loop mismatch: {err:.3e}");

    // 2. Strided range [0:2:3], negative step [3:-1:1], explicit set {0, 2}, and angle expressions.
    let stride_for = r#"
OPENQASM 3.0;
include "stdgates.inc";
qubit[4] q;
for int i in [0:2:3] {
    h q[i];
    rz(0.25 * i) q[i];
}
for int j in [3:-1:1] {
    rx(0.1 * j) q[j];
}
for int k in {0, 2} {
    z q[k];
}
"#;
    let stride_ref = r#"
OPENQASM 3.0;
include "stdgates.inc";
qubit[4] q;
h q[0];
rz(0.0) q[0];
h q[2];
rz(0.5) q[2];
rx(0.3) q[3];
rx(0.2) q[2];
rx(0.1) q[1];
z q[0];
z q[2];
"#;
    let cs = lower_qasm_str(stride_for, Some("stride_for"), None)
        .output
        .unwrap();
    let cr = lower_qasm_str(stride_ref, Some("stride_ref"), None)
        .output
        .unwrap();
    let err2 = state_err_up_to_phase(
        &execute_circuit(&cs).unwrap().0,
        &execute_circuit(&cr).unwrap().0,
    );
    assert!(
        err2 < 1e-12,
        "strided/negative/set for-loop mismatch: {err2:.3e}"
    );

    // 3. Nested `for` + `if` inside `for`.
    let nested_for = r#"
OPENQASM 3.0;
include "stdgates.inc";
qubit[3] q;
bit[1] c;
for int i in [0:1] {
    for int j in [i + 1:2] {
        cx q[i], q[j];
    }
}
measure q[0] -> c[0];
for int k in [1:2] {
    if (c[0] == 1) {
        x q[k];
    }
}
"#;
    let c_nested = lower_qasm_str(nested_for, Some("nested_for"), None)
        .output
        .unwrap();
    assert_eq!(c_nested.num_qubits(), 3);
    let has_if = c_nested
        .graph
        .nodes()
        .any(|n| matches!(n.operation, Operation::ControlFlow { .. }));
    assert!(has_if);

    // 4. Fail-closed: step == 0.
    let zero_step = r#"
OPENQASM 3.0;
include "stdgates.inc";
qubit[2] q;
for int i in [0:0:2] {
    h q[i];
}
"#;
    assert!(lower_qasm_str(zero_step, Some("zero_step"), None)
        .output
        .is_none());

    // 5. Fail-closed: iterations > MAX_FOR_UNROLL_ITERATIONS.
    let too_many = format!(
        "OPENQASM 3.0;\ninclude \"stdgates.inc\";\nqubit[1] q;\nfor int i in [0:{}] {{\n    x q[0];\n}}\n",
        MAX_FOR_UNROLL_ITERATIONS + 10
    );
    assert!(lower_qasm_str(&too_many, Some("too_many"), None)
        .output
        .is_none());
}
