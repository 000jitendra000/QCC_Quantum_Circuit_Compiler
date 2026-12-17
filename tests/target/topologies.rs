//! Integration tests for large hardware topology presets (WP7a):
//! `grid_coupling`, `grid_target`, `heavy_hex_27`, `heavy_hex_65`, `heavy_hex_127`,
//! and end-to-end 27q/65q/127q compilation scaling & >16q verification safety.

use qcc::{
    analyze_topology_invariants, grid_coupling, grid_target, heavy_hex_127, heavy_hex_127_coupling,
    heavy_hex_27, heavy_hex_27_coupling, heavy_hex_65, heavy_hex_65_coupling, CircuitBuilder,
    CompilerConfig, CompilerPipeline, MultiCandidateRoutingConfig, Operation, RouterChoice, Target,
    TargetError, TargetLegalityValidator, VerificationStatus,
};

fn build_synthetic_2q_layer_circuit(num_qubits: usize, total_cx: usize, seed: u64) -> qcc::Circuit {
    let mut builder = CircuitBuilder::new(format!("synth_{num_qubits}q_{total_cx}cx"));
    let q = builder.add_quantum_register("q", num_qubits).unwrap();

    // Deterministic SplitMix64 generator for reproducible random 2Q circuits
    let mut state = seed;
    let mut next_u64 = || {
        state = state.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    };

    for i in 0..num_qubits {
        builder.h(q[i]).unwrap();
    }

    for k in 0..total_cx {
        let a = (next_u64() as usize) % num_qubits;
        let mut b = (next_u64() as usize) % num_qubits;
        if b == a {
            b = (a + 1) % num_qubits;
        }
        builder.rz(q[a], 0.1 + 0.03 * ((k % 11) as f64)).unwrap();
        builder.cx(q[a], q[b]).unwrap();
        builder.rz(q[b], 0.2 + 0.05 * ((k % 7) as f64)).unwrap();
    }

    builder.finish().expect("synthetic circuit builds")
}

fn assert_uncalibrated_basis(target: &Target) {
    assert!(target.is_operation_supported("rz"));
    assert!(target.is_operation_supported("sx"));
    assert!(target.is_operation_supported("cx"));
    assert!(target.calibration.is_none());
    assert!(target.timing.is_none());
    for desc in target.operations().values() {
        assert!(
            desc.duration.is_none(),
            "operation '{}' must keep Explicit Unknown duration = None",
            desc.name
        );
        assert!(
            desc.error_estimate.is_none(),
            "operation '{}' must keep Explicit Unknown error = None",
            desc.name
        );
    }
}

#[test]
fn test_grid_coupling_and_target_invariants() {
    assert_eq!(grid_coupling(0, 4).unwrap_err(), TargetError::ZeroQubits);
    assert_eq!(grid_coupling(4, 0).unwrap_err(), TargetError::ZeroQubits);

    let g3x3 = grid_coupling(3, 3).unwrap();
    let s3x3 = analyze_topology_invariants(&g3x3);
    assert_eq!(s3x3.num_qubits, 9);
    assert_eq!(s3x3.undirected_edges, 12);
    assert!(s3x3.is_connected);
    assert_eq!(s3x3.max_degree, 4);
    assert_eq!(s3x3.diameter, Some(4));
    assert!(s3x3.is_bipartite);

    let g4x5 = grid_coupling(4, 5).unwrap();
    let s4x5 = analyze_topology_invariants(&g4x5);
    assert_eq!(s4x5.num_qubits, 20);
    assert_eq!(s4x5.undirected_edges, 31);
    assert!(s4x5.is_connected);
    assert_eq!(s4x5.max_degree, 4);
    assert_eq!(s4x5.diameter, Some(7));
    assert!(s4x5.is_bipartite);

    let target = grid_target(3, 3).unwrap();
    assert_eq!(target.name(), "grid_3x3");
    assert_eq!(target.num_qubits(), 9);
    assert_uncalibrated_basis(&target);
}

#[test]
fn test_heavy_hex_27_65_127_graph_invariants() {
    // Falcon 27q: 27 qubits, 28 undirected edges, connected, max degree 3, bipartite
    let c27 = heavy_hex_27_coupling();
    let s27 = analyze_topology_invariants(&c27);
    assert_eq!(s27.num_qubits, 27);
    assert_eq!(s27.undirected_edges, 28);
    assert!(s27.is_connected);
    assert_eq!(s27.max_degree, 3);
    assert!(s27.is_bipartite);
    assert!(s27.diameter.is_some());

    // Hummingbird 65q: 65 qubits, 72 undirected edges, connected, max degree 3, bipartite
    let c65 = heavy_hex_65_coupling();
    let s65 = analyze_topology_invariants(&c65);
    assert_eq!(s65.num_qubits, 65);
    assert_eq!(s65.undirected_edges, 72);
    assert!(s65.is_connected);
    assert_eq!(s65.max_degree, 3);
    assert!(s65.is_bipartite);
    assert!(s65.diameter.is_some());

    // Eagle 127q: 127 qubits, 144 undirected edges, connected, max degree 3, bipartite
    let c127 = heavy_hex_127_coupling();
    let s127 = analyze_topology_invariants(&c127);
    assert_eq!(s127.num_qubits, 127);
    assert_eq!(s127.undirected_edges, 144);
    assert!(s127.is_connected);
    assert_eq!(s127.max_degree, 3);
    assert!(s127.is_bipartite);
    assert!(s127.diameter.is_some());

    // Verify full Target invariants and Explicit Unknown metadata
    for (target, expected_name, expected_n) in [
        (heavy_hex_27(), "heavy_hex_27", 27),
        (heavy_hex_65(), "heavy_hex_65", 65),
        (heavy_hex_127(), "heavy_hex_127", 127),
    ] {
        assert_eq!(target.name(), expected_name);
        assert_eq!(target.num_qubits(), expected_n);
        assert_uncalibrated_basis(&target);
        target.validate().expect("preset target validates cleanly");
    }
}

#[test]
fn test_compile_27q_65q_127q_with_and_without_kak_and_truthful_verification() {
    let cases = [
        (heavy_hex_27(), 27, 60, 0x101u64),
        (heavy_hex_65(), 65, 100, 0x202u64),
        (heavy_hex_127(), 127, 140, 0x303u64),
    ];

    for (target, num_q, cx_count, seed) in cases {
        let circuit = build_synthetic_2q_layer_circuit(num_q, cx_count, seed);

        for use_kak in [false, true] {
            let mut cfg = CompilerConfig::o2();
            cfg.kak_resynthesis = use_kak;
            let result = CompilerPipeline::new(cfg)
                .compile(&circuit, &target)
                .expect("large target compile must not panic or OOM");

            // Legality must be strictly verified
            assert!(result.report.legality.is_legal);
            assert_eq!(result.report.legality.violation_count, 0);
            assert!(TargetLegalityValidator::new(target.clone())
                .check_circuit(&result.physical_circuit)
                .unwrap()
                .is_valid());

            // Verification status MUST truthfully report SkippedExceedsQubitLimit, never VerifiedEquivalent
            assert!(matches!(
                result.report.verification.status,
                VerificationStatus::SkippedExceedsQubitLimit {
                    qubit_count,
                    max_allowed: 16
                } if qubit_count == num_q
            ));
            assert!(!result.report.verification.is_equivalent);
            assert!(!result.report.metrics.is_verified);
            assert!(result.report.is_successful());

            // Physical circuit gates must remain within {rz, sx, cx}
            for node in result.physical_circuit.graph.nodes() {
                if let Operation::Gate { gate_name, .. } = &node.operation {
                    assert!(
                        matches!(gate_name.as_str(), "rz" | "sx" | "cx"),
                        "unexpected gate '{gate_name}' emitted on {num_q}q target"
                    );
                }
            }
        }
    }
}

#[test]
fn test_compile_27q_multi_candidate_search_routing_candidates_4() {
    let target = heavy_hex_27();
    let circuit = build_synthetic_2q_layer_circuit(27, 50, 0x404);

    let search_cfg = MultiCandidateRoutingConfig::builder()
        .candidate_count(4)
        .seed_strategy(qcc::SeedStrategy::Derived {
            base_seed: 42,
            count: 4,
        })
        .build()
        .unwrap();

    let mut cfg = CompilerConfig::o2();
    cfg.router = RouterChoice::MultiCandidate(Box::new(search_cfg));
    let result = CompilerPipeline::new(cfg)
        .compile(&circuit, &target)
        .expect("27q multi-candidate routing must succeed using TargetLegality");

    assert!(result.report.legality.is_legal);
    assert!(matches!(
        result.report.verification.status,
        VerificationStatus::SkippedExceedsQubitLimit {
            qubit_count: 27,
            max_allowed: 16
        }
    ));
    assert!(!result.report.verification.is_equivalent);
    assert!(!result.report.metrics.is_verified);
}
