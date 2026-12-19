//! Integration tests for Phase 89 post-routing resynthesis-aware candidate scoring (`--score-after-kak`).

use qcc::backend::openqasm::{EmitterOptions, OpenQasmEmitter};
use qcc::builder::CircuitBuilder;
use qcc::compiler::config::{CompilerConfig, RouterChoice};
use qcc::compiler::manifest::sha256_hex;
use qcc::compiler::CompilerPipeline;
use qcc::gate_signature::ParameterDomain;
use qcc::ir::circuit::Circuit;
use qcc::ir::operation::Operation;
use qcc::ir::parameter::ParameterExpr;
use qcc::routing::search::{MultiCandidateRoutingConfig, SeedStrategy};
use qcc::target::connectivity::{CouplingGraph, Directionality, OperationConnectivity};
use qcc::target::model::{Target, TargetBuilder};
use qcc::target::operation::TargetOperationBuilder;
use qcc::target::topologies::{grid_target, heavy_hex_27};
use qcc::verification::layout_equivalence::LayoutEquivalenceChecker;

fn build_linear_target(n: usize) -> Target {
    let coupling = CouplingGraph::linear_chain(n, Directionality::Undirected);
    TargetBuilder::new(format!("linear_{n}"), n)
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
                .connectivity(OperationConnectivity::undirected_two_qubit(
                    coupling.edges.clone(),
                ))
                .build(),
        )
        .build()
        .unwrap()
}

fn build_dense_circuit(num_qubits: usize, num_cx: usize, seed: u64) -> Circuit {
    let mut b = CircuitBuilder::new(format!("post_kak_{num_qubits}q"));
    let q = b.add_quantum_register("q", num_qubits).unwrap();
    let qs: Vec<_> = (0..num_qubits).map(|i| q.q(i).unwrap()).collect();

    let mut s = seed;
    let mut next = || -> u64 {
        s = s.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = s;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };

    for &h in &qs {
        b.rz(h, ParameterExpr::constant(0.17)).unwrap();
        b.custom_gate("sx", &[h], vec![]).unwrap();
    }
    for k in 0..num_cx {
        let a = (next() as usize) % num_qubits;
        let mut c = (next() as usize) % num_qubits;
        if c == a {
            c = (a + 1) % num_qubits;
        }
        b.cx(qs[a], qs[c]).unwrap();
        if k % 2 == 0 {
            b.rz(qs[a], ParameterExpr::constant(0.31)).unwrap();
        }
    }
    b.finish().unwrap()
}

fn count_2q(circuit: &Circuit) -> usize {
    circuit
        .graph
        .nodes()
        .filter(|n| matches!(&n.operation, Operation::Gate { qubits, .. } if qubits.len() == 2))
        .count()
}

fn emit_qasm(circuit: &Circuit) -> String {
    OpenQasmEmitter::with_options(EmitterOptions::default())
        .emit(circuit)
        .unwrap()
}

#[test]
fn test_post_kak_scoring_telemetry_legality_and_equivalence() {
    let target = grid_target(2, 3).unwrap();
    let circuit = build_dense_circuit(6, 28, 777);

    let search_cfg = MultiCandidateRoutingConfig::builder()
        .candidate_count(4)
        .score_after_kak(true)
        .post_kak_top_k(4)
        .seed_strategy(SeedStrategy::Derived {
            base_seed: 42,
            count: 4,
        })
        .build()
        .unwrap();

    let cfg = CompilerConfig::default()
        .with_router(RouterChoice::MultiCandidate(Box::new(search_cfg)))
        .with_score_after_kak(true)
        .with_post_kak_top_k(4)
        .with_diagnostics(qcc::compiler::pass_diagnostic::PassDiagnosticConfig::basic());

    let res = CompilerPipeline::new(cfg)
        .compile(&circuit, &target)
        .unwrap();

    assert!(res.report.legality.is_legal);
    assert!(res
        .report
        .routing
        .router_name
        .contains("MultiCandidate PostKAK"));
    let cands = &res.report.routing.post_kak_candidates;
    assert!(!cands.is_empty());
    assert!(cands.len() <= 4);
    assert_eq!(cands.iter().filter(|c| c.selected).count(), 1);
    let winner = cands.iter().find(|c| c.selected).unwrap();
    assert!(winner.is_legal);
    assert_eq!(winner.post_kak_2q_count, count_2q(&res.physical_circuit));

    // Confirm winner is indeed the minimum lexicographic legal tuple.
    let best_key = cands
        .iter()
        .filter(|c| c.is_legal)
        .map(|c| {
            (
                c.post_kak_2q_count,
                c.post_kak_depth,
                c.post_kak_total_gates,
                c.pre_kak_rank_index,
            )
        })
        .min()
        .unwrap();
    assert_eq!(
        (
            winner.post_kak_2q_count,
            winner.post_kak_depth,
            winner.post_kak_total_gates,
            winner.pre_kak_rank_index
        ),
        best_key
    );

    // ADR-0001 layout-aware equivalence (< 1e-12)
    let eq = LayoutEquivalenceChecker::default()
        .check_layout_equivalence_detailed(&circuit, &res.physical_circuit, &res.layout)
        .unwrap();
    assert!(eq.logical_equivalence_passed);
    assert!(eq.ancilla_zero_state_passed);
    assert!(eq.verdict.max_amplitude_difference < 1e-12);
    assert!(eq.max_ancilla_leakage < 1e-12);

    // Diagnostic record emitted cleanly once
    assert_eq!(
        res.pass_diagnostics
            .iter()
            .filter(|d| d.pass_id == "kak_resynthesis")
            .count(),
        1
    );
}

#[test]
fn test_post_kak_scoring_parallel_determinism_sha256() {
    let target = heavy_hex_27();
    let circuit = build_dense_circuit(27, 80, 0xABCD_1234);

    let search_cfg = MultiCandidateRoutingConfig::builder()
        .candidate_count(4)
        .seed_strategy(SeedStrategy::Derived {
            base_seed: 42,
            count: 4,
        })
        .build()
        .unwrap();

    let run = |threads: Option<usize>| {
        let cfg = CompilerConfig::default()
            .with_router(RouterChoice::MultiCandidate(Box::new(search_cfg.clone())))
            .with_score_after_kak(true)
            .with_post_kak_top_k(4)
            .with_threads(threads);
        let res = CompilerPipeline::new(cfg)
            .compile(&circuit, &target)
            .unwrap();
        let sha = sha256_hex(emit_qasm(&res.physical_circuit).as_bytes());
        (res.report.routing.post_kak_candidates, res.layout, sha)
    };

    let (c1, l1, s1) = run(Some(1));
    let (c4, l4, s4) = run(Some(4));
    assert_eq!(s1, s4, "QASM SHA-256 must match across --threads 1 and 4");
    assert_eq!(l1.initial(), l4.initial());
    assert_eq!(l1.final_layout(), l4.final_layout());
    assert_eq!(c1, c4);
}

#[test]
fn test_post_kak_scoring_off_preserves_default_and_noop_guards() {
    let target = build_linear_target(6);
    let circuit = build_dense_circuit(6, 20, 42);

    let search_cfg = MultiCandidateRoutingConfig::builder()
        .candidate_count(4)
        .seed_strategy(SeedStrategy::Derived {
            base_seed: 42,
            count: 4,
        })
        .build()
        .unwrap();

    let off = CompilerPipeline::new(
        CompilerConfig::default()
            .with_router(RouterChoice::MultiCandidate(Box::new(search_cfg.clone()))),
    )
    .compile(&circuit, &target)
    .unwrap();
    assert!(off.report.routing.post_kak_candidates.is_empty());
    assert!(off.report.routing.router_name.contains("Provisional"));

    // No-op clean fallback when kak_resynthesis == false
    let no_kak = CompilerPipeline::new(
        CompilerConfig::default()
            .with_router(RouterChoice::MultiCandidate(Box::new(search_cfg)))
            .with_kak_resynthesis(false)
            .with_score_after_kak(true),
    )
    .compile(&circuit, &target)
    .unwrap();
    assert!(no_kak.report.routing.post_kak_candidates.is_empty());
    assert!(no_kak.report.legality.is_legal);

    // No-op clean fallback on B=1
    let b1 = CompilerPipeline::new(CompilerConfig::default().with_score_after_kak(true))
        .compile(&circuit, &target)
        .unwrap();
    assert!(b1.report.routing.post_kak_candidates.is_empty());
    assert!(b1.report.legality.is_legal);
}

#[test]
fn test_post_kak_top_k_zero_rejected() {
    let err = MultiCandidateRoutingConfig::builder()
        .post_kak_top_k(0)
        .build();
    assert!(err.is_err());

    let target = build_linear_target(4);
    let circuit = build_dense_circuit(4, 4, 1);
    let res = CompilerPipeline::new(CompilerConfig::default().with_post_kak_top_k(0))
        .compile(&circuit, &target);
    assert!(res.is_err());
}
