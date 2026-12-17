//! Integration tests for Stage 4.5 Post-Routing KAK Two-Qubit Block Consolidation (ADR-0007).

use std::fs;

use qcc::backend::openqasm::emit_openqasm;
use qcc::compiler::config::CompilerConfig;
use qcc::compiler::pass_diagnostic::{PassDiagnosticConfig, PassStatus};
use qcc::compiler::pipeline::CompilerPipeline;
use qcc::frontend::{OpenQasmFrontend, SourceBuffer};
use qcc::gate_signature::ParameterDomain;
use qcc::ir::circuit::Circuit;
use qcc::optimizer::passes::KakResynthesisPass;
use qcc::target::connectivity::OperationConnectivity;
use qcc::target::model::{Target, TargetBuilder};
use qcc::target::operation::{PhysicalQubitId, TargetOperationBuilder};
use qcc::verification::layout_equivalence::LayoutEquivalenceChecker;

fn parse_qasm(name: &str, qasm: &str) -> Circuit {
    let frontend = OpenQasmFrontend::new();
    let buffer = SourceBuffer::new(name, qasm);
    frontend
        .lower(&buffer, None)
        .output
        .expect("valid OpenQASM 3 input")
}

fn make_standard_rz_sx_cx_target(
    name: &str,
    num_qubits: usize,
    is_ring: bool,
    directed_only: bool,
) -> Target {
    let mut builder = TargetBuilder::new(name, num_qubits);

    builder = builder
        .add_operation(
            TargetOperationBuilder::new("sx", 1)
                .connectivity(OperationConnectivity::all_single_qubits(num_qubits))
                .duration(30.0)
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("rz", 1)
                .add_parameter_domain(ParameterDomain::Angle4Pi)
                .connectivity(OperationConnectivity::all_single_qubits(num_qubits))
                .duration(0.0)
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("measure", 1)
                .connectivity(OperationConnectivity::all_single_qubits(num_qubits))
                .duration(500.0)
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("reset", 1)
                .connectivity(OperationConnectivity::all_single_qubits(num_qubits))
                .duration(1000.0)
                .build(),
        );

    let mut edges = Vec::new();
    for i in 0..num_qubits.saturating_sub(1) {
        edges.push((PhysicalQubitId(i as u32), PhysicalQubitId((i + 1) as u32)));
    }
    if is_ring && num_qubits > 2 {
        edges.push((PhysicalQubitId((num_qubits - 1) as u32), PhysicalQubitId(0)));
    }

    if !edges.is_empty() {
        let conn = if directed_only {
            OperationConnectivity::directed_two_qubit(edges)
        } else {
            OperationConnectivity::undirected_two_qubit(edges)
        };
        builder = builder.add_operation(
            TargetOperationBuilder::new("cx", 2)
                .connectivity(conn)
                .duration(150.0)
                .build(),
        );
    }

    builder.build().expect("valid target")
}

fn count_cx(circuit: &Circuit) -> usize {
    circuit
        .graph
        .nodes()
        .filter(|n| n.operation.name().eq_ignore_ascii_case("cx"))
        .count()
}

#[test]
fn test_kak_resynthesis_02_cx_both_directions_drops_2_to_1_cx() {
    let qasm = "OPENQASM 3.0;\ninclude \"stdgates.inc\";\n\nqubit[2] q;\n\nrz(pi / 3) q[0];\nrx(pi / 2) q[1];\ncx q[0], q[1];\nh q[0];\nrz(-pi / 4) q[1];\ncx q[1], q[0];\ns q[0];\n";
    let circuit = parse_qasm("02_cx_both_directions", qasm);
    let target = make_standard_rz_sx_cx_target("linear_2", 2, false, false);

    // Baseline with KAK explicitly disabled
    let baseline_cfg = CompilerConfig::default().with_kak_resynthesis(false);
    assert!(!baseline_cfg.kak_resynthesis);
    let baseline_res = CompilerPipeline::new(baseline_cfg)
        .compile(&circuit, &target)
        .expect("baseline compile");
    assert_eq!(count_cx(&baseline_res.physical_circuit), 2);

    // Default (v0.4.0+ has kak_resynthesis = true)
    let default_cfg = CompilerConfig::default();
    assert!(default_cfg.kak_resynthesis);
    let kak_cfg = default_cfg.with_diagnostics(PassDiagnosticConfig::basic());
    let kak_res = CompilerPipeline::new(kak_cfg)
        .compile(&circuit, &target)
        .expect("KAK compile");

    assert_eq!(count_cx(&kak_res.physical_circuit), 1);
    assert!(kak_res.legality_report.is_valid());
    assert!(kak_res.report.verification.is_equivalent);

    let verdict = LayoutEquivalenceChecker::new()
        .check_layout_equivalence(&circuit, &kak_res.physical_circuit, &kak_res.layout)
        .expect("layout equivalence");
    assert!(verdict.is_equivalent);
    assert!(verdict.max_amplitude_difference < 1e-12);

    let diag = kak_res
        .pass_diagnostics
        .iter()
        .find(|d| d.pass_id == "kak_resynthesis")
        .expect("kak_resynthesis diagnostic present");
    assert_eq!(diag.status, PassStatus::Ran);
    assert_eq!(diag.pass_config["blocks_resynthesized"], 1);
    assert_eq!(diag.pass_config["cx_before"], 2);
    assert_eq!(diag.pass_config["cx_after"], 1);
}

#[test]
fn test_kak_resynthesis_qft4_showcase_linear_and_ring() {
    let qasm = fs::read_to_string("examples/showcase.qasm").expect("read examples/showcase.qasm");
    let circuit = parse_qasm("qft4_showcase", &qasm);

    for (name, is_ring, expected_base_cx) in
        [("linear_4", false, 21usize), ("ring_4", true, 18usize)]
    {
        let target = make_standard_rz_sx_cx_target(name, 4, is_ring, false);

        let base_res = CompilerPipeline::new(CompilerConfig::default().with_kak_resynthesis(false))
            .compile(&circuit, &target)
            .expect("baseline compile");
        let base_cx = count_cx(&base_res.physical_circuit);
        assert_eq!(base_cx, expected_base_cx);

        let kak_res = CompilerPipeline::new(CompilerConfig::default())
            .compile(&circuit, &target)
            .expect("KAK compile");
        let kak_cx = count_cx(&kak_res.physical_circuit);

        assert!(
            kak_cx < base_cx,
            "{name}: expected KAK CX ({kak_cx}) < baseline CX ({base_cx})"
        );
        assert!(kak_res.legality_report.is_valid());
        assert!(kak_res.report.verification.is_equivalent);

        let verdict = LayoutEquivalenceChecker::new()
            .check_layout_equivalence(&circuit, &kak_res.physical_circuit, &kak_res.layout)
            .expect("layout equivalence");
        assert!(verdict.is_equivalent);
        assert!(verdict.max_amplitude_difference < 1e-12);
    }
}

#[test]
fn test_kak_resynthesis_directed_target_respects_cx_orientation() {
    let qasm = "OPENQASM 3.0;\ninclude \"stdgates.inc\";\n\nqubit[2] q;\ncx q[0], q[1];\nh q[0];\nrz(-pi / 4) q[1];\ncx q[1], q[0];\n";
    let circuit = parse_qasm("directed_kak", qasm);
    // Directed edge ONLY 0 -> 1 (1 -> 0 is illegal!)
    let target = make_standard_rz_sx_cx_target("directed_linear_2", 2, false, true);

    let res = CompilerPipeline::new(CompilerConfig::default().with_kak_resynthesis(true))
        .compile(&circuit, &target)
        .expect("directed compile must succeed");

    assert!(res.legality_report.is_valid());
    assert_eq!(count_cx(&res.physical_circuit), 1);

    for node in res.physical_circuit.graph.ordered_nodes().unwrap() {
        if node.operation.name() == "cx" {
            assert_eq!(
                node.operation.qubits(),
                &[qcc::ir::wire::QubitId(0), qcc::ir::wire::QubitId(1)],
                "directed target allows only CX(0, 1)"
            );
        }
    }

    let verdict = LayoutEquivalenceChecker::new()
        .check_layout_equivalence(&circuit, &res.physical_circuit, &res.layout)
        .expect("layout equivalence");
    assert!(verdict.is_equivalent);
    assert!(verdict.max_amplitude_difference < 1e-12);
}

#[test]
fn test_kak_resynthesis_terminates_at_barriers_measurements_resets_and_third_qubit() {
    let target = make_standard_rz_sx_cx_target("linear_3", 3, false, false);

    // 1. Barrier between two identical CXs must NOT merge/cancel across the barrier
    let barrier_qasm = "OPENQASM 3.0;\ninclude \"stdgates.inc\";\nqubit[2] q;\ncx q[0], q[1];\nbarrier q[0], q[1];\ncx q[0], q[1];\n";
    let mut barrier_circ = parse_qasm("barrier_split", barrier_qasm);
    let stats_b = KakResynthesisPass::new()
        .run(&mut barrier_circ, &target)
        .unwrap();
    assert_eq!(stats_b.blocks_resynthesized, 0);
    assert_eq!(count_cx(&barrier_circ), 2);

    // 2. Measurement / reset between two CXs must terminate the block
    let meas_qasm = "OPENQASM 3.0;\ninclude \"stdgates.inc\";\nqubit[2] q;\nbit[1] c;\ncx q[0], q[1];\nc[0] = measure q[0];\nreset q[0];\ncx q[0], q[1];\n";
    let mut meas_circ = parse_qasm("meas_split", meas_qasm);
    let stats_m = KakResynthesisPass::new()
        .run(&mut meas_circ, &target)
        .unwrap();
    assert_eq!(stats_m.blocks_resynthesized, 0);
    assert_eq!(count_cx(&meas_circ), 2);

    // 3. Interleaved third-qubit CX(1,2) between two CX(0,1) gates must split blocks cleanly
    let third_qasm = "OPENQASM 3.0;\ninclude \"stdgates.inc\";\nqubit[3] q;\ncx q[0], q[1];\ncx q[1], q[2];\ncx q[0], q[1];\n";
    let mut third_circ = parse_qasm("third_qubit_split", third_qasm);
    let stats_3 = KakResynthesisPass::new()
        .run(&mut third_circ, &target)
        .unwrap();
    assert_eq!(stats_3.blocks_resynthesized, 0);
    assert_eq!(count_cx(&third_circ), 3);
    third_circ
        .validate()
        .expect("valid DAG after third-qubit split");
}

#[test]
fn test_kak_resynthesis_adr0001_clean_ancillas_and_default_off_invariance() {
    // 2 logical qubits on 4 physical qubits (2 unused ancillas must stay |0>)
    let qasm = "OPENQASM 3.0;\ninclude \"stdgates.inc\";\nqubit[2] q;\nrz(pi / 3) q[0];\ncx q[0], q[1];\nh q[0];\nrz(-pi / 4) q[1];\ncx q[1], q[0];\n";
    let circuit = parse_qasm("ancilla_kak", qasm);
    let target = make_standard_rz_sx_cx_target("linear_4", 4, false, false);

    // Verify explicit opt-out (kak_resynthesis = false) gives diagnostic Skipped
    let optout_cfg = CompilerConfig::default()
        .with_kak_resynthesis(false)
        .with_diagnostics(PassDiagnosticConfig::basic());
    let optout_res = CompilerPipeline::new(optout_cfg)
        .compile(&circuit, &target)
        .unwrap();
    assert_eq!(count_cx(&optout_res.physical_circuit), 2);
    let skipped_diag = optout_res
        .pass_diagnostics
        .iter()
        .find(|d| d.pass_id == "kak_resynthesis")
        .unwrap();
    assert_eq!(skipped_diag.status, PassStatus::Skipped);

    // Default (kak_resynthesis = true) matches explicit with_kak_resynthesis(true) and satisfies ADR-0001
    let default_res = CompilerPipeline::new(CompilerConfig::default())
        .compile(&circuit, &target)
        .unwrap();
    let kak_res = CompilerPipeline::new(CompilerConfig::default().with_kak_resynthesis(true))
        .compile(&circuit, &target)
        .unwrap();
    let qasm_default = emit_openqasm(&default_res.physical_circuit).unwrap();
    let qasm_explicit = emit_openqasm(&kak_res.physical_circuit).unwrap();
    assert_eq!(qasm_default, qasm_explicit);
    assert_eq!(count_cx(&kak_res.physical_circuit), 1);
    assert_eq!(
        kak_res.layout.final_layout().unused_physical_qubits().len(),
        2
    );
    assert!(kak_res.report.verification.is_equivalent);

    let verdict = LayoutEquivalenceChecker::new()
        .check_layout_equivalence(&circuit, &kak_res.physical_circuit, &kak_res.layout)
        .unwrap();
    assert!(verdict.is_equivalent);
    assert!(verdict.max_amplitude_difference < 1e-12);
}
