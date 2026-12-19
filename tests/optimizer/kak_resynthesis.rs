//! Integration tests for Stage 4.5 Post-Routing KAK Two-Qubit Block Consolidation (ADR-0007).

use std::fs;

use qcc::backend::openqasm::emit_openqasm;
use qcc::compiler::config::CompilerConfig;
use qcc::compiler::pass_diagnostic::{PassDiagnosticConfig, PassStatus};
use qcc::compiler::pipeline::CompilerPipeline;
use qcc::frontend::{OpenQasmFrontend, SourceBuffer};
use qcc::gate_signature::ParameterDomain;
use qcc::ir::circuit::Circuit;
use qcc::opt::context::PassContext;
use qcc::opt::pass::CompilerPass;
use qcc::optimizer::passes::{KakResynthesisPass, OneQubitFusionPass, RotationMergePass};
use qcc::target::connectivity::OperationConnectivity;
use qcc::target::model::{Target, TargetBuilder};
use qcc::target::operation::{PhysicalQubitId, TargetOperationBuilder};
use qcc::target::synthesis_basis::SingleQubitBasis;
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

#[test]
fn test_post_kak_1q_fusion_collapses_adjacent_block_tails_and_preserves_phase() {
    // Two adjacent 2Q KAK blocks sharing q[1] with heavy 1Q rotations that collide post-KAK.
    let qasm = "\
OPENQASM 3.0;
include \"stdgates.inc\";
qubit[3] q;
rz(0.7) q[0];
ry(1.1) q[1];
cx q[0], q[1];
h q[0];
rx(0.8) q[1];
cx q[1], q[0];
ry(0.9) q[1];
rz(0.4) q[1];
ry(1.3) q[1];
cx q[1], q[2];
h q[2];
rx(0.5) q[1];
cx q[2], q[1];
rz(0.6) q[1];
";
    let circuit = parse_qasm("colliding_kak_1q", qasm);
    let target = make_standard_rz_sx_cx_target("linear_3", 3, false, false);

    // Compile end-to-end (with Stage 4.5 KAK + batched native-RzSx 1Q fusion enabled).
    let cfg = CompilerConfig::default().with_kak_resynthesis(true);
    let res = CompilerPipeline::new(cfg)
        .compile(&circuit, &target)
        .expect("compile with KAK + post-KAK 1Q fusion");
    assert!(res.legality_report.is_valid());
    assert_eq!(count_cx(&res.physical_circuit), 2);

    // Verify no qubit in the final physical circuit has > 2 consecutive sx gates or > 5 consecutive 1Q gates.
    let nodes = res.physical_circuit.graph.ordered_nodes().unwrap();
    let mut run_len = [0usize; 3];
    let mut run_sx = [0usize; 3];
    for node in &nodes {
        let qs = node.operation.qubits();
        if qs.len() == 1 {
            let q = qs[0].0;
            run_len[q] += 1;
            if node.operation.name() == "sx" {
                run_sx[q] += 1;
            }
            assert!(
                run_len[q] <= 5,
                "post-KAK 1Q chain on q[{q}] was not collapsed (len = {})",
                run_len[q]
            );
            assert!(
                run_sx[q] <= 2,
                "post-KAK 1Q chain on q[{q}] has > 2 sx gates ({})",
                run_sx[q]
            );
        } else {
            for q in qs {
                run_len[q.0] = 0;
                run_sx[q.0] = 0;
            }
        }
    }

    // Verify exact statevector + global phase equivalence (< 1e-12).
    let verdict = LayoutEquivalenceChecker::new()
        .check_layout_equivalence(&circuit, &res.physical_circuit, &res.layout)
        .unwrap();
    assert!(verdict.is_equivalent);
    assert!(
        verdict.max_amplitude_difference < 1e-12,
        "max diff = {:e}",
        verdict.max_amplitude_difference
    );

    // Directly test OneQubitFusionPass in native RzSx mode collapsing a colliding 10-gate
    // 1Q chain across a two-block tail/head collision into <= 5 gates (<= 2 sx) while
    // strictly stopping at barriers.
    let build_manual_chain = |name: &str| {
        let mut b = qcc::builder::CircuitBuilder::new(name);
        let _ = b.add_quantum_register("q", 1).unwrap();
        let q = qcc::ir::wire::QubitId(0);
        let mut c = b.finish().unwrap();
        let rz = |ang: f64| {
            qcc::ir::operation::Operation::custom_gate(
                "rz",
                vec![q],
                vec![qcc::ir::parameter::ParameterExpr::constant(ang)],
            )
        };
        let sx = || qcc::ir::operation::Operation::custom_gate("sx", vec![q], vec![]);
        for op in [
            rz(0.3),
            sx(),
            rz(1.2),
            sx(),
            rz(0.5),
            rz(0.7),
            sx(),
            rz(1.9),
            sx(),
            rz(0.4),
            qcc::ir::operation::Operation::Barrier { qubits: vec![q] },
            sx(),
            sx(),
            rz(0.2),
            sx(),
            sx(),
        ] {
            c.add_operation(op).unwrap();
        }
        c
    };

    let mut synthetic = build_manual_chain("manual_chain");
    let before_ops = synthetic.num_operations();
    assert_eq!(before_ops, 16);
    let mut fusion_pass = OneQubitFusionPass::new()
        .with_native_basis(Some(SingleQubitBasis::RzSx))
        .with_min_window_size(1);
    let mut ctx = PassContext::new();
    let pass_res = fusion_pass.run(&mut synthetic, &mut ctx).unwrap();
    assert!(pass_res.modified);
    // Also clean any identity rotations.
    RotationMergePass::new()
        .run(&mut synthetic, &mut ctx)
        .unwrap();

    let after_nodes = synthetic.graph.ordered_nodes().unwrap();
    assert!(
        after_nodes
            .iter()
            .any(|n| matches!(n.operation, qcc::ir::operation::Operation::Barrier { .. })),
        "barrier must remain preserved"
    );
    let barrier_pos = after_nodes
        .iter()
        .position(|n| matches!(n.operation, qcc::ir::operation::Operation::Barrier { .. }))
        .unwrap();
    assert!(barrier_pos <= 5, "pre-barrier chain collapsed to <= 5 ops");
    let post_barrier_sx = after_nodes[barrier_pos + 1..]
        .iter()
        .filter(|n| n.operation.name() == "sx")
        .count();
    assert!(
        post_barrier_sx <= 2,
        "post-barrier chain collapsed to <= 2 sx (got {post_barrier_sx})"
    );

    // Verify full unitary + global phase equivalence against original circuit.
    let orig = build_manual_chain("manual_chain_ref");
    let chain_verdict = qcc::verification::check_equivalence(&orig, &synthetic).unwrap();
    assert!(chain_verdict.is_equivalent);
    assert!(
        chain_verdict.max_amplitude_difference < 1e-12,
        "chain max diff = {:e}",
        chain_verdict.max_amplitude_difference
    );
}

fn make_standard_rz_sx_cz_target(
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
            TargetOperationBuilder::new("cz", 2)
                .connectivity(conn)
                .duration(150.0)
                .build(),
        );
    }
    builder.build().expect("valid CZ target")
}

fn count_gate(circuit: &Circuit, name: &str) -> usize {
    circuit
        .graph
        .nodes()
        .filter(|n| n.operation.name().eq_ignore_ascii_case(name))
        .count()
}

fn count_1q(circuit: &Circuit) -> usize {
    circuit
        .graph
        .nodes()
        .filter(|n| n.operation.qubits().len() == 1)
        .count()
}

#[test]
fn test_kak_cz_end_to_end_linear_and_ring_with_clean_ancillas() {
    let qasm = "OPENQASM 3.0;\ninclude \"stdgates.inc\";\n\nqubit[4] q;\nh q[0];\ncx q[0], q[3];\nrz(pi / 5) q[0];\ncx q[3], q[0];\nswap q[1], q[2];\ncz q[0], q[2];\nrx(pi / 3) q[1];\nt q[2];\ncx q[1], q[3];\ncx q[3], q[1];\nry(pi / 4) q[3];\ncx q[0], q[1];\n";
    let circuit = parse_qasm("cz_swap_heavy_4q", qasm);

    // 4 logical qubits on 5q linear and 6q ring CZ-only targets (verifies ADR-0001 clean ancillas)
    for (name, nq, is_ring) in [("cz_linear_5", 5, false), ("cz_ring_6", 6, true)] {
        let target = make_standard_rz_sx_cz_target(name, nq, is_ring, false);

        let base_res = CompilerPipeline::new(CompilerConfig::default().with_kak_resynthesis(false))
            .compile(&circuit, &target)
            .expect("CZ baseline compile");
        assert_eq!(count_gate(&base_res.physical_circuit, "cx"), 0);
        assert!(base_res.legality_report.is_valid());

        let kak_res = CompilerPipeline::new(CompilerConfig::default().with_kak_resynthesis(true))
            .compile(&circuit, &target)
            .expect("CZ KAK compile");
        assert_eq!(count_gate(&kak_res.physical_circuit, "cx"), 0);
        assert!(kak_res.legality_report.is_valid());
        assert!(kak_res.report.verification.is_equivalent);

        for node in kak_res.physical_circuit.graph.nodes() {
            assert!(
                matches!(node.operation.name(), "rz" | "sx" | "cz"),
                "{name}: unexpected emitted op '{}'",
                node.operation.name()
            );
        }

        let base_cz = count_gate(&base_res.physical_circuit, "cz");
        let kak_cz = count_gate(&kak_res.physical_circuit, "cz");
        let base_1q = count_1q(&base_res.physical_circuit);
        let kak_1q = count_1q(&kak_res.physical_circuit);
        println!("{name}: CZ {base_cz} -> {kak_cz}, 1Q {base_1q} -> {kak_1q}");
        assert!(
            kak_cz < base_cz || (kak_cz == base_cz && kak_1q < base_1q),
            "{name}: expected CZ/1Q reduction (cz: {base_cz}->{kak_cz}, 1q: {base_1q}->{kak_1q})"
        );

        let verdict = LayoutEquivalenceChecker::new()
            .check_layout_equivalence(&circuit, &kak_res.physical_circuit, &kak_res.layout)
            .expect("layout equivalence");
        assert!(verdict.is_equivalent);
        assert!(
            verdict.max_amplitude_difference < 1e-12,
            "{name}: max diff = {:e}",
            verdict.max_amplitude_difference
        );
        println!(
            "{name}: LayoutEquivalenceChecker max_diff = {:e}",
            verdict.max_amplitude_difference
        );
    }
}

#[test]
fn test_kak_cz_directed_edge_exploits_symmetry_without_hadamards() {
    let qasm = "OPENQASM 3.0;\ninclude \"stdgates.inc\";\nqubit[2] q;\ncz q[1], q[0];\nrz(0.4) q[0];\ncx q[0], q[1];\n";
    let circuit = parse_qasm("cz_directed_2q", qasm);
    // Only directed cz(0, 1) allowed; cz(1, 0) disallowed
    let target = make_standard_rz_sx_cz_target("cz_directed_2", 2, false, true);

    let res = CompilerPipeline::new(CompilerConfig::default().with_kak_resynthesis(true))
        .compile(&circuit, &target)
        .expect("directed CZ compile");
    assert!(res.legality_report.is_valid());
    assert_eq!(count_gate(&res.physical_circuit, "cx"), 0);
    assert_eq!(count_gate(&res.physical_circuit, "h"), 0);

    let verdict = LayoutEquivalenceChecker::new()
        .check_layout_equivalence(&circuit, &res.physical_circuit, &res.layout)
        .expect("layout equivalence");
    assert!(verdict.is_equivalent);
    assert!(verdict.max_amplitude_difference < 1e-12);
}

#[test]
fn test_kak_cz_heavy_hex_133_smoke_200_cx() {
    let mut b = qcc::builder::CircuitBuilder::new("heavy_hex_133_smoke_200_cx");
    let q = b.add_quantum_register("q", 133).unwrap();
    let mut rng = 0x51A7_BEEFu64;
    let mut next_u64 = || {
        rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
        rng
    };

    for i in 0..133 {
        let angle = ((next_u64() % 1000) as f64) * 0.006283185307179586;
        b.rz(q[i], angle).unwrap();
    }
    for _ in 0..200 {
        let a = (next_u64() % 133) as usize;
        let mut c = (next_u64() % 133) as usize;
        if c == a {
            c = (a + 1) % 133;
        }
        b.cx(q[a], q[c]).unwrap();
    }
    let circuit = b.finish().unwrap();
    let target = qcc::target::heavy_hex_133();

    let start = std::time::Instant::now();
    let res = CompilerPipeline::new(CompilerConfig::default().with_kak_resynthesis(true))
        .compile(&circuit, &target)
        .expect("heavy_hex_133 compile");
    let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;

    assert!(res.legality_report.is_valid());
    assert_eq!(count_gate(&res.physical_circuit, "cx"), 0);
    let cz_count = count_gate(&res.physical_circuit, "cz");
    let total_ops = res.physical_circuit.num_operations();
    for node in res.physical_circuit.graph.nodes() {
        assert!(
            matches!(node.operation.name(), "rz" | "sx" | "cz"),
            "unexpected op '{}' on heavy_hex_133",
            node.operation.name()
        );
    }
    println!(
        "heavy_hex_133 smoke (200 in_cx): {elapsed_ms:.2} ms (debug), cz={cz_count}, total_ops={total_ops}, legal={}",
        res.legality_report.is_valid()
    );
}
