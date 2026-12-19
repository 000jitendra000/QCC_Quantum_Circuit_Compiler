//! End-to-end integration tests for `OptimizationLevel::O3` non-local orchestration
//! (`ADR-0011`, `V4-S04.P108`).

use qcc::backend::openqasm::{EmitterOptions, OpenQasmEmitter};
use qcc::compiler::config::{CompilerConfig, RouterChoice};
use qcc::compiler::pass_diagnostic::PassDiagnosticConfig;
use qcc::compiler::pipeline::CompilerPipeline;
use qcc::gate_signature::ParameterDomain;
use qcc::ir::annotation::{BoxAnnotation, DurationSpec, IrDurationUnit};
use qcc::ir::circuit::Circuit;
use qcc::ir::operation::Operation;
use qcc::ir::parameter::ParameterExpr;
use qcc::ir::wire::{ClassicalBitId, QubitId};
use qcc::optimizer::config::OptimizationLevel;
use qcc::routing::search::{MultiCandidateRoutingConfig, SeedStrategy};
use qcc::target::connectivity::{CouplingGraph, Directionality, OperationConnectivity};
use qcc::target::model::{Target, TargetBuilder};
use qcc::target::operation::TargetOperationBuilder;
use qcc::target::topologies::heavy_hex_127;
use qcc::verification::layout_equivalence::LayoutEquivalenceChecker;

fn count_2q(c: &Circuit) -> usize {
    c.graph
        .nodes()
        .filter(|n| {
            n.operation.qubits().len() >= 2 && matches!(n.operation, Operation::Gate { .. })
        })
        .count()
}

fn emit_qasm(circuit: &Circuit) -> String {
    OpenQasmEmitter::with_options(EmitterOptions::default())
        .emit(circuit)
        .unwrap()
}

fn make_linear_target(n: usize) -> Target {
    let coupling = CouplingGraph::linear_chain(n, Directionality::Undirected);
    TargetBuilder::new(format!("linear_o3_test_{n}"), n)
        .add_operation(
            TargetOperationBuilder::new("sx", 1)
                .connectivity(OperationConnectivity::all_single_qubits(n))
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("rz", 1)
                .add_parameter_domain(ParameterDomain::Angle4Pi)
                .connectivity(OperationConnectivity::all_single_qubits(n))
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("cx", 2)
                .connectivity(OperationConnectivity::undirected_two_qubit(coupling.edges))
                .build(),
        )
        .build()
        .expect("linear target")
}

fn build_commuting_pauli_gadget_circuit() -> Circuit {
    let mut c = Circuit::new("o3_nonlocal_pauli");
    c.add_quantum_register("q", 3).unwrap();
    let (q0, q1, q2) = (QubitId(0), QubitId(1), QubitId(2));

    for op in [
        // XX(q0, q1, 0.3)
        Operation::custom_gate("h", vec![q0], vec![]),
        Operation::custom_gate("h", vec![q1], vec![]),
        Operation::custom_gate("cx", vec![q1, q0], vec![]),
        Operation::custom_gate("rz", vec![q0], vec![ParameterExpr::constant(0.3)]),
        Operation::custom_gate("cx", vec![q1, q0], vec![]),
        Operation::custom_gate("h", vec![q0], vec![]),
        Operation::custom_gate("h", vec![q1], vec![]),
        // ZZ(q0, q1, 0.5) (commutes with XX)
        Operation::custom_gate("cx", vec![q1, q0], vec![]),
        Operation::custom_gate("rz", vec![q0], vec![ParameterExpr::constant(0.5)]),
        Operation::custom_gate("cx", vec![q1, q0], vec![]),
        // XX(q0, q1, 0.7) (commutes past ZZ and merges with first XX)
        Operation::custom_gate("h", vec![q0], vec![]),
        Operation::custom_gate("h", vec![q1], vec![]),
        Operation::custom_gate("cx", vec![q1, q0], vec![]),
        Operation::custom_gate("rz", vec![q0], vec![ParameterExpr::constant(0.7)]),
        Operation::custom_gate("cx", vec![q1, q0], vec![]),
        Operation::custom_gate("h", vec![q0], vec![]),
        Operation::custom_gate("h", vec![q1], vec![]),
        // ZZ(q0, q1, -0.5) (cancels first ZZ completely)
        Operation::custom_gate("cx", vec![q1, q0], vec![]),
        Operation::custom_gate("rz", vec![q0], vec![ParameterExpr::constant(-0.5)]),
        Operation::custom_gate("cx", vec![q1, q0], vec![]),
        // Extra commuting entanglement on q2
        Operation::custom_gate("h", vec![q2], vec![]),
        Operation::custom_gate("cx", vec![q1, q2], vec![]),
        Operation::custom_gate("rz", vec![q2], vec![ParameterExpr::constant(0.4)]),
        Operation::custom_gate("cx", vec![q1, q2], vec![]),
        Operation::custom_gate("h", vec![q2], vec![]),
    ] {
        c.add_operation(op).unwrap();
    }
    c
}

#[test]
fn test_o2_emits_zero_nonlocal_diagnostics_and_o3_reduces_2q_with_exact_equivalence() {
    let circuit = build_commuting_pauli_gadget_circuit();
    let target = make_linear_target(4); // 1 spare physical ancilla (ADR-0001 check!)

    let cfg_o2 = CompilerConfig::for_level(OptimizationLevel::O2)
        .with_diagnostics(PassDiagnosticConfig::standard());
    let res_o2 = CompilerPipeline::new(cfg_o2)
        .compile(&circuit, &target)
        .expect("O2 compile");
    let o2_ids: Vec<&str> = res_o2
        .pass_diagnostics
        .iter()
        .map(|d| d.pass_id.as_str())
        .collect();
    assert!(!o2_ids.contains(&"phase_polynomial"));
    assert!(!o2_ids.contains(&"pauli_network"));
    assert!(!o2_ids.contains(&"zx_simplify"));

    let cfg_o3 = CompilerConfig::for_level(OptimizationLevel::O3)
        .with_diagnostics(PassDiagnosticConfig::standard());
    let res_o3 = CompilerPipeline::new(cfg_o3)
        .compile(&circuit, &target)
        .expect("O3 compile");
    let o3_ids: Vec<&str> = res_o3
        .pass_diagnostics
        .iter()
        .map(|d| d.pass_id.as_str())
        .collect();
    assert!(o3_ids.contains(&"phase_polynomial"));
    assert!(o3_ids.contains(&"pauli_network"));
    assert!(o3_ids.contains(&"zx_simplify"));

    assert!(res_o3.report.legality.is_legal);
    let eq = LayoutEquivalenceChecker::default()
        .check_layout_equivalence_detailed(&circuit, &res_o3.physical_circuit, &res_o3.layout)
        .expect("layout equivalence check");
    assert!(eq.logical_equivalence_passed);
    assert!(eq.ancilla_zero_state_passed);
    assert!(eq.verdict.max_amplitude_difference < 1e-12);
    assert!(eq.max_ancilla_leakage < 1e-12);

    assert!(
        count_2q(&res_o3.physical_circuit) <= count_2q(&res_o2.physical_circuit),
        "expected O3 ({}) <= O2 ({}) 2Q count",
        count_2q(&res_o3.physical_circuit),
        count_2q(&res_o2.physical_circuit),
    );
    // Without KAK masking the 2Q {q0, q1} block, O3's non-local passes strictly cut 2Q gates.
    let mut cfg_o2_nk = CompilerConfig::for_level(OptimizationLevel::O2);
    cfg_o2_nk.kak_resynthesis = false;
    let mut cfg_o3_nk = CompilerConfig::for_level(OptimizationLevel::O3);
    cfg_o3_nk.kak_resynthesis = false;
    let res_o2_nk = CompilerPipeline::new(cfg_o2_nk)
        .compile(&circuit, &target)
        .expect("O2 no-KAK compile");
    let res_o3_nk = CompilerPipeline::new(cfg_o3_nk)
        .compile(&circuit, &target)
        .expect("O3 no-KAK compile");
    assert!(
        count_2q(&res_o3_nk.physical_circuit) < count_2q(&res_o2_nk.physical_circuit),
        "expected O3 no-KAK ({}) < O2 no-KAK ({}) 2Q count",
        count_2q(&res_o3_nk.physical_circuit),
        count_2q(&res_o2_nk.physical_circuit),
    );
}

#[test]
fn test_o3_preserves_box_boundary_barrier_and_measure() {
    let mut c = Circuit::new("o3_boundaries");
    c.add_quantum_register("q", 2).unwrap();
    c.add_classical_register("c", 1).unwrap();
    let (q0, q1) = (QubitId(0), QubitId(1));

    let box_ann = BoxAnnotation::new("protected_region")
        .with_duration(DurationSpec::fixed(60.0, IrDurationUnit::Ns));
    c.add_operation(Operation::custom_gate("h", vec![q0], vec![]))
        .unwrap();
    c.add_operation(Operation::custom_gate("cx", vec![q0, q1], vec![]))
        .unwrap();
    c.add_operation(Operation::box_boundary(vec![q0, q1], box_ann.clone()))
        .unwrap();
    c.add_operation(Operation::custom_gate("cx", vec![q0, q1], vec![]))
        .unwrap();
    c.add_operation(Operation::barrier(vec![q0, q1])).unwrap();
    c.add_operation(Operation::measure(q0, ClassicalBitId(0)))
        .unwrap();

    let report = qcc::optimizer::pipeline::OptimizerPipeline::for_level(OptimizationLevel::O3)
        .optimize(&mut c)
        .expect("O3 optimizer boundary preservation");
    c.validate().expect("valid acyclic DAG after O3");
    assert!(report
        .passes
        .iter()
        .any(|p| p.pass_id.0 == "phase_polynomial"));
    assert!(report.passes.iter().any(|p| p.pass_id.0 == "pauli_network"));
    assert!(report.passes.iter().any(|p| p.pass_id.0 == "zx_simplify"));
    assert!(c.graph.nodes().any(|n| match &n.operation {
        Operation::BoxBoundary { annotation, .. } => annotation == &box_ann,
        _ => false,
    }));
    assert!(c
        .graph
        .nodes()
        .any(|n| matches!(n.operation, Operation::Barrier { .. })));
    assert!(c
        .graph
        .nodes()
        .any(|n| matches!(n.operation, Operation::Measure { .. })));
}

#[test]
fn test_o3_parallel_determinism_b4_threads_1_vs_4() {
    let circuit = build_commuting_pauli_gadget_circuit();
    let target = make_linear_target(4);

    let run = |threads: usize| {
        let mut cfg = CompilerConfig::for_level(OptimizationLevel::O3);
        cfg.threads = Some(threads);
        let search_cfg = MultiCandidateRoutingConfig::builder()
            .candidate_count(4)
            .threads(Some(threads))
            .seed_strategy(SeedStrategy::Derived {
                base_seed: 42,
                count: 4,
            })
            .build()
            .unwrap();
        cfg.router = RouterChoice::MultiCandidate(Box::new(search_cfg));
        let res = CompilerPipeline::new(cfg)
            .compile(&circuit, &target)
            .expect("O3 B=4 compile");
        let qasm = emit_qasm(&res.physical_circuit);
        (
            qasm,
            res.layout.initial().clone(),
            res.layout.final_layout().clone(),
        )
    };

    let (q1, i1, f1) = run(1);
    let (q4, i4, f4) = run(4);
    assert_eq!(
        q1, q4,
        "O3 B=4 QASM must be byte-identical across thread counts"
    );
    assert_eq!(i1, i4);
    assert_eq!(f1, f4);
}

#[test]
fn test_o3_heavy_hex_127_bounded_smoke() {
    let mut c = Circuit::new("o3_hh127_smoke");
    c.add_quantum_register("q", 127).unwrap();
    for q in 0..127 {
        c.add_operation(Operation::custom_gate("h", vec![QubitId(q)], vec![]))
            .unwrap();
    }
    for q in 0..126 {
        c.add_operation(Operation::custom_gate(
            "cx",
            vec![QubitId(q), QubitId(q + 1)],
            vec![],
        ))
        .unwrap();
        if q % 5 == 0 {
            c.add_operation(Operation::custom_gate(
                "rz",
                vec![QubitId(q + 1)],
                vec![ParameterExpr::constant(0.25)],
            ))
            .unwrap();
        }
    }

    let target = heavy_hex_127();
    let res = CompilerPipeline::new(CompilerConfig::for_level(OptimizationLevel::O3))
        .compile(&c, &target)
        .expect("O3 127q compile");
    assert!(res.report.legality.is_legal);
    assert_eq!(res.physical_circuit.num_qubits(), 127);
}
