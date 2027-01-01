//! Regression tests for Bug #2: `barrier` pass-through across `BasisTranslationEngine`,
//! `TwoQubitDirectionCorrector`, routing, optimizer fences, and dynamic pipelines.

use qcc::compiler::{CompilerConfig, CompilerPipeline};
use qcc::frontend::lower_qasm_str;
use qcc::gate_signature::ParameterDomain;
use qcc::ir::{Circuit, Operation};
use qcc::optimizer::OptimizationLevel;
use qcc::target::{
    DynamicCapabilities, OperationConnectivity, PhysicalQubitId, Target, TargetOperationBuilder,
};

fn build_linear_5_target(directed: bool, dynamic: bool) -> Target {
    let edges: Vec<(PhysicalQubitId, PhysicalQubitId)> = (0..4)
        .map(|i| (PhysicalQubitId(i), PhysicalQubitId(i + 1)))
        .collect();
    let conn = if directed {
        OperationConnectivity::directed_two_qubit(edges)
    } else {
        OperationConnectivity::undirected_two_qubit(edges)
    };
    let mut b = Target::builder("linear_5_barrier_test", 5)
        .add_operation(
            TargetOperationBuilder::new("rz", 1)
                .add_parameter_domain(ParameterDomain::Angle4Pi)
                .connectivity(OperationConnectivity::all_single_qubits(5))
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("sx", 1)
                .connectivity(OperationConnectivity::all_single_qubits(5))
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("x", 1)
                .connectivity(OperationConnectivity::all_single_qubits(5))
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("measure", 1)
                .connectivity(OperationConnectivity::all_single_qubits(5))
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("reset", 1)
                .connectivity(OperationConnectivity::all_single_qubits(5))
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("cx", 2)
                .connectivity(conn)
                .build(),
        );
    if dynamic {
        b = b.dynamic_capabilities(DynamicCapabilities::all_enabled());
    }
    b.build().unwrap()
}

fn assert_ops_on_both_sides_of_barrier(circuit: &Circuit) {
    let nodes = circuit.graph.ordered_nodes().unwrap();
    let b_pos = nodes
        .iter()
        .position(|n| matches!(n.operation, Operation::Barrier { .. }))
        .expect("barrier must be preserved in compiled circuit");
    let before = nodes[..b_pos]
        .iter()
        .filter(|n| matches!(n.operation, Operation::Gate { .. }))
        .count();
    let after = nodes[b_pos + 1..]
        .iter()
        .filter(|n| matches!(n.operation, Operation::Gate { .. }))
        .count();
    assert!(
        before > 0 && after > 0,
        "expected non-trivial gates on both sides of barrier (before={before}, after={after})"
    );
}

#[test]
fn static_barrier_acts_as_strict_fence_across_all_opt_levels() {
    let target = build_linear_5_target(false, false);
    for (name, qasm) in [
        (
            "x_bar_x",
            r#"OPENQASM 3.0;
include "stdgates.inc";
qubit[2] q;
x q[0];
barrier q[0];
x q[0];
"#,
        ),
        (
            "rz_bar_rz",
            r#"OPENQASM 3.0;
include "stdgates.inc";
qubit[2] q;
h q[0];
rz(0.5) q[0];
barrier q[0];
rz(0.7) q[0];
h q[0];
"#,
        ),
    ] {
        let circuit = lower_qasm_str(qasm, Some(name), None).output.unwrap();
        for level in [
            OptimizationLevel::O0,
            OptimizationLevel::O1,
            OptimizationLevel::O2,
            OptimizationLevel::O3,
        ] {
            let mut cfg = CompilerConfig::for_level(level);
            cfg.verification.enabled = false;
            let res = CompilerPipeline::new(cfg)
                .compile(&circuit, &target)
                .unwrap_or_else(|e| panic!("{name} {level:?} failed: {e}"));
            assert!(res.legality_report.is_valid());
            assert_ops_on_both_sides_of_barrier(&res.physical_circuit);
        }
    }
}

#[test]
fn partial_and_two_qubit_barriers_route_cleanly_on_directed_linear5() {
    let qasm = r#"OPENQASM 3.0;
include "stdgates.inc";
qubit[5] q;
h q[0];
cx q[0], q[4];
barrier q[0];
cx q[1], q[3];
barrier q[0], q[1];
cx q[0], q[1];
"#;
    let circuit = lower_qasm_str(qasm, Some("partial_bar"), None)
        .output
        .unwrap();
    for directed in [false, true] {
        let target = build_linear_5_target(directed, false);
        for level in [
            OptimizationLevel::O0,
            OptimizationLevel::O1,
            OptimizationLevel::O2,
            OptimizationLevel::O3,
        ] {
            let mut cfg = CompilerConfig::for_level(level);
            cfg.verification.enabled = false;
            let res = CompilerPipeline::new(cfg)
                .compile(&circuit, &target)
                .unwrap_or_else(|e| panic!("directed={directed} {level:?} failed: {e}"));
            assert!(res.legality_report.is_valid());
            let barriers: Vec<_> = res
                .physical_circuit
                .graph
                .ordered_nodes()
                .unwrap()
                .into_iter()
                .filter_map(|n| match n.operation {
                    Operation::Barrier { qubits } => Some(qubits),
                    _ => None,
                })
                .collect();
            assert_eq!(barriers.len(), 2, "expected both barriers preserved");
            assert_eq!(barriers[0].len(), 1);
            assert_eq!(barriers[1].len(), 2);
            for bqs in barriers {
                for q in bqs {
                    assert!(q.0 < target.num_qubits());
                }
            }
        }
    }
}

#[test]
fn dynamic_circuit_with_final_barrier_before_measure_compiles_legally() {
    let qasm = r#"OPENQASM 3.0;
include "stdgates.inc";
qubit[5] q;
bit[5] c;
h q[0];
measure q[0] -> c[0];
if (c[0] == 1) {
    cx q[0], q[4];
} else {
    x q[2];
}
barrier q[0], q[1], q[2], q[3], q[4];
measure q[0] -> c[0];
measure q[1] -> c[1];
measure q[2] -> c[2];
measure q[3] -> c[3];
measure q[4] -> c[4];
"#;
    let circuit = lower_qasm_str(qasm, Some("dyn_final_bar"), None)
        .output
        .unwrap();
    let target = build_linear_5_target(true, true);
    for level in [
        OptimizationLevel::O0,
        OptimizationLevel::O1,
        OptimizationLevel::O2,
        OptimizationLevel::O3,
    ] {
        let mut cfg = CompilerConfig::for_level(level);
        cfg.verification.enabled = false;
        let res = CompilerPipeline::new(cfg)
            .compile(&circuit, &target)
            .unwrap_or_else(|e| panic!("dyn_final_bar {level:?} failed: {e}"));
        assert!(res.legality_report.is_valid());
        let has_barrier = res
            .physical_circuit
            .graph
            .nodes()
            .any(|n| matches!(n.operation, Operation::Barrier { .. }));
        assert!(has_barrier, "final barrier must be retained at {level:?}");
    }
}
