//! Track 3 (`v1.1.0`) Sprint 1 regression tests:
//! - Exact OpenQASM 3 lowering for `cy`, `cs`, `csdg`, `csx`, `dcx`, `iswap`, `rxx`, `ryy`
//! - Terminal-`measure` routing through bidirectional SABRE (`linear`, `ring`, `heavy_hex_27`)
//! - Routed circuit with terminal `measure` emitting verified QIR 2.0 Base Profile IR

use std::collections::BTreeMap;

use qcc::backend::qir::{emit_qir, verify_qir_module, QirEmitOptions, QirProfile};
use qcc::gate_signature::ParameterDomain;
use qcc::ir::operation::Operation;
use qcc::optimizer::OptimizationLevel;
use qcc::routing::sabre::bidirectional::{reverse_circuit, SabreBidirectionalRouter};
use qcc::target::{
    heavy_hex_27, OperationConnectivity, PhysicalQubitId, Target, TargetBuilder,
    TargetOperationBuilder,
};
use qcc::verification::layout_equivalence::LayoutEquivalenceChecker;
use qcc::{lower_qasm_str, Circuit, CompilerConfig, CompilerPipeline};

fn parse_qasm(qasm: &str, name: &str) -> Circuit {
    let res = lower_qasm_str(qasm, Some(name), None);
    res.output
        .unwrap_or_else(|| panic!("OpenQASM lowering failed for {name}: {:?}", res.diagnostics))
}

fn build_line_or_ring_target(name: &str, n: usize, is_ring: bool) -> Target {
    let mut edges = Vec::new();
    for i in 0..(n - 1) {
        edges.push((
            PhysicalQubitId::new(i as u32),
            PhysicalQubitId::new((i + 1) as u32),
        ));
    }
    if is_ring && n > 2 {
        edges.push((
            PhysicalQubitId::new((n - 1) as u32),
            PhysicalQubitId::new(0),
        ));
    }
    let single = OperationConnectivity::all_single_qubits(n);
    TargetBuilder::new(name, n)
        .add_operation(
            TargetOperationBuilder::new("sx", 1)
                .connectivity(single.clone())
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("rz", 1)
                .add_parameter_domain(ParameterDomain::Angle4Pi)
                .connectivity(single.clone())
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("measure", 1)
                .connectivity(single)
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("cx", 2)
                .connectivity(OperationConnectivity::undirected_two_qubit(edges))
                .build(),
        )
        .build()
        .expect("valid target")
}

fn compile_qasm_with_target(
    qasm: &str,
    target: &Target,
    level: OptimizationLevel,
) -> qcc::CompilationResult {
    let circuit = parse_qasm(qasm, "sprint1.qasm");
    let mut cfg = CompilerConfig::for_level(level);
    cfg.verification.enabled = false;
    CompilerPipeline::new(cfg)
        .compile(&circuit, target)
        .expect("compilation pipeline should succeed")
}

#[test]
fn qasm3_cy_and_standard_2q_gates_exact_o0_to_o3() {
    let cases = [
        ("cy", "cy q[0], q[1];", "sdg q[1];\ncx q[0], q[1];\ns q[1];"),
        (
            "cs",
            "cs q[0], q[1];",
            "rz(pi/4) q[0];\ncx q[0], q[1];\nrz(-pi/4) q[1];\ncx q[0], q[1];\nrz(pi/4) q[1];",
        ),
        (
            "csdg",
            "csdg q[0], q[1];",
            "rz(-pi/4) q[0];\ncx q[0], q[1];\nrz(pi/4) q[1];\ncx q[0], q[1];\nrz(-pi/4) q[1];",
        ),
        (
            "csx",
            "csx q[0], q[1];",
            "h q[1];\nrz(pi/4) q[0];\ncx q[0], q[1];\nrz(-pi/4) q[1];\ncx q[0], q[1];\nrz(pi/4) q[1];\nh q[1];",
        ),
        ("dcx", "dcx q[0], q[1];", "cx q[0], q[1];\ncx q[1], q[0];"),
        (
            "iswap",
            "iswap q[0], q[1];",
            "s q[0];\ns q[1];\nh q[0];\ncx q[0], q[1];\ncx q[1], q[0];\nh q[1];",
        ),
        (
            "rxx",
            "rxx(0.73) q[0], q[1];",
            "h q[0];\nh q[1];\ncx q[0], q[1];\nrz(0.73) q[1];\ncx q[0], q[1];\nh q[0];\nh q[1];",
        ),
        (
            "ryy",
            "ryy(0.73) q[0], q[1];",
            "rx(pi/2) q[0];\nrx(pi/2) q[1];\ncx q[0], q[1];\nrz(0.73) q[1];\ncx q[0], q[1];\nrx(-pi/2) q[0];\nrx(-pi/2) q[1];",
        ),
    ];

    let target = build_line_or_ring_target("linear3", 3, false);
    let checker = LayoutEquivalenceChecker::default();

    for (name, gate_stmt, ref_stmts) in cases {
        let qasm = format!("OPENQASM 3.0;\ninclude \"stdgates.inc\";\nqubit[2] q;\n{gate_stmt}\n");
        let ref_qasm =
            format!("OPENQASM 3.0;\ninclude \"stdgates.inc\";\nqubit[2] q;\n{ref_stmts}\n");
        let ref_circ = parse_qasm(&ref_qasm, "ref.qasm");
        for level in [
            OptimizationLevel::O0,
            OptimizationLevel::O1,
            OptimizationLevel::O2,
            OptimizationLevel::O3,
        ] {
            let res = compile_qasm_with_target(&qasm, &target, level);
            assert!(
                res.report.legality.is_legal,
                "{name} {level:?} must be legal"
            );
            let verdict = checker
                .check_layout_equivalence(&ref_circ, res.circuit(), &res.layout)
                .expect("layout equivalence check");
            assert!(
                verdict.is_equivalent && verdict.max_amplitude_difference < 1e-12,
                "{name} {level:?} max_diff={}",
                verdict.max_amplitude_difference
            );
        }
    }
}

#[test]
fn terminal_measure_routes_on_linear_ring_and_heavy_hex_o0_to_o3() {
    let bell = "OPENQASM 3.0;\ninclude \"stdgates.inc\";\nqubit[2] q;\nbit[2] c;\nh q[0];\ncx q[0], q[1];\nc[0] = measure q[0];\nc[1] = measure q[1];\n";
    let ghz5 = "OPENQASM 3.0;\ninclude \"stdgates.inc\";\nqubit[5] q;\nbit[5] c;\nh q[0];\ncx q[0], q[1];\ncx q[1], q[2];\ncx q[2], q[3];\ncx q[3], q[4];\nc[0] = measure q[0];\nc[1] = measure q[1];\nc[2] = measure q[2];\nc[3] = measure q[3];\nc[4] = measure q[4];\n";
    let tri3 = "OPENQASM 3.0;\ninclude \"stdgates.inc\";\nqubit[3] q;\nbit[3] c;\nh q[0];\ncx q[0], q[1];\ncx q[0], q[2];\ncx q[1], q[2];\nc[0] = measure q[0];\nc[1] = measure q[1];\nc[2] = measure q[2];\n";

    let targets = [
        ("linear", build_line_or_ring_target("linear5", 5, false)),
        ("ring", build_line_or_ring_target("ring5", 5, true)),
        ("heavy_hex_27", heavy_hex_27()),
    ];

    for (tname, target) in &targets {
        for (cname, qasm, n_meas) in [("bell", bell, 2usize), ("ghz5", ghz5, 5), ("tri3", tri3, 3)]
        {
            for level in [
                OptimizationLevel::O0,
                OptimizationLevel::O1,
                OptimizationLevel::O2,
                OptimizationLevel::O3,
            ] {
                let res = compile_qasm_with_target(qasm, target, level);
                assert!(
                    res.report.legality.is_legal,
                    "{cname} on {tname} {level:?} must be legal"
                );
                let final_layout = res.layout.final_layout();
                let mut meas_map = BTreeMap::new();
                for node in res.circuit().graph.ordered_nodes().expect("topo") {
                    if let Operation::Measure { qubit, destination } = &node.operation {
                        meas_map.insert(destination.0, qubit.0);
                    }
                }
                assert_eq!(meas_map.len(), n_meas, "{cname} on {tname} {level:?}");
                for lq in 0..n_meas {
                    let expected_phys = final_layout
                        .get_physical(qcc::QubitId(lq))
                        .expect("final layout entry")
                        .index();
                    assert_eq!(
                        meas_map.get(&lq).copied(),
                        Some(expected_phys),
                        "{cname} on {tname} {level:?} clbit {lq}"
                    );
                }

                // Verify QIR 2.0 Base Profile emission succeeds cleanly on routed measured circuit.
                if cname == "tri3" && *tname == "linear" && level == OptimizationLevel::O2 {
                    let opts = QirEmitOptions::for_profile(QirProfile::Base);
                    let qir = emit_qir(res.circuit(), &opts)
                        .expect("QIR 2.0 Base emission on routed measured circuit");
                    verify_qir_module(&qir).expect("QIR 2.0 Base structural verification");
                    assert!(qir.contains("__quantum__qis__mz__body"));
                }
            }
        }
    }
}

#[test]
fn non_terminal_measure_remains_rejected_by_reverse_circuit_and_router() {
    let mid_meas = "OPENQASM 3.0;\ninclude \"stdgates.inc\";\nqubit[2] q;\nbit[1] c;\nh q[0];\nc[0] = measure q[0];\nx q[0];\n";
    let circuit = parse_qasm(mid_meas, "mid_meas.qasm");
    assert!(reverse_circuit(&circuit).is_err());

    let router = SabreBidirectionalRouter::new();
    let target = build_line_or_ring_target("linear3", 3, false);
    let err = router
        .route_circuit(&circuit, &target, None)
        .expect_err("mid-circuit measurement must stay fail-closed in bidirectional SABRE");
    assert!(
        err.to_string().contains("non-unitary"),
        "unexpected error: {err}"
    );
}
