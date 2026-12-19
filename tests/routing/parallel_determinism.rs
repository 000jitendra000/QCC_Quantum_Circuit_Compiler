//! Determinism and validation tests for Phase 87 threshold-gated parallel routing and placement.

use qcc::backend::openqasm::{EmitterOptions, OpenQasmEmitter};
use qcc::builder::CircuitBuilder;
use qcc::compiler::config::{CompilerConfig, RouterChoice};
use qcc::compiler::manifest::sha256_hex;
use qcc::compiler::CompilerPipeline;
use qcc::ir::circuit::Circuit;
use qcc::ir::parameter::ParameterExpr;
use qcc::routing::placement::{InteractionGraph, TopologyDistances, WeightedPlacer};
use qcc::routing::sabre::SabreRouterConfig;
use qcc::routing::search::{
    compute_sabre_config_hash, MultiCandidateRoutingConfig, MultiCandidateSearchRunner,
    SeedStrategy,
};
use qcc::target::topologies::{grid_target, heavy_hex_127_coupling, heavy_hex_27, heavy_hex_65};

fn build_deterministic_cx_circuit(num_qubits: usize, num_cx: usize, seed: u64) -> Circuit {
    let mut builder = CircuitBuilder::new(format!("det_{num_qubits}q_{num_cx}cx"));
    let qreg = builder
        .add_quantum_register("q", num_qubits)
        .expect("add qreg");
    let handles: Vec<_> = (0..num_qubits)
        .map(|i| qreg.q(i).expect("valid q handle"))
        .collect();

    let mut state = seed;
    let mut next_u64 = || -> u64 {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };

    for (i, &h) in handles.iter().enumerate() {
        builder
            .rz(h, ParameterExpr::constant(((i + 1) as f64) * 0.13))
            .expect("rz");
        builder.custom_gate("sx", &[h], vec![]).expect("sx");
    }

    for _ in 0..num_cx {
        let a = (next_u64() as usize) % num_qubits;
        let mut b = (next_u64() as usize) % num_qubits;
        if b == a {
            b = (a + 1) % num_qubits;
        }
        builder.cx(handles[a], handles[b]).expect("cx");
        if (next_u64() & 1) == 0 {
            builder
                .rz(handles[a], ParameterExpr::constant(0.25))
                .expect("rz");
        }
    }

    builder.finish().expect("build deterministic circuit")
}

fn emit_qasm(circuit: &Circuit) -> String {
    let emitter = OpenQasmEmitter::with_options(EmitterOptions::default());
    emitter.emit(circuit).expect("emit OpenQASM 3")
}

#[test]
fn test_weighted_placer_parallel_matches_sequential_exact() {
    let cases = [
        (
            "grid_4x4",
            grid_target(4, 4).unwrap().combined_coupling_graph(),
            48usize,
        ),
        ("heavy_hex_27", heavy_hex_27().combined_coupling_graph(), 96),
        (
            "heavy_hex_65",
            heavy_hex_65().combined_coupling_graph(),
            160,
        ),
        ("heavy_hex_127", heavy_hex_127_coupling(), 220),
    ];

    let placer = WeightedPlacer::new();

    for (name, coupling, num_cx) in cases {
        let circuit = build_deterministic_cx_circuit(coupling.num_qubits, num_cx, 0xCAFE_BABE);
        let interactions = InteractionGraph::from_circuit(&circuit);
        let distances = TopologyDistances::from_coupling_graph(&coupling);

        let seq = placer
            .place_with_threads(&interactions, &distances, Some(1))
            .unwrap();
        let par4 = placer
            .place_with_threads(&interactions, &distances, Some(4))
            .unwrap();
        let auto = placer
            .place_with_threads(&interactions, &distances, None)
            .unwrap();

        assert_eq!(seq.layout, par4.layout, "{name}: threads=1 vs threads=4");
        assert_eq!(seq.score, par4.score, "{name}: score threads=1 vs 4");
        assert_eq!(seq.layout, auto.layout, "{name}: threads=1 vs auto");
        assert_eq!(seq.score, auto.score, "{name}: score threads=1 vs auto");
    }
}

#[test]
fn test_weighted_placer_tie_breaking_determinism_heavy_hex_65() {
    // Symmetric uniform ring of weight-1 interactions produces massive exact ties across anchors.
    let n = 65;
    let mut builder = CircuitBuilder::new("sym_ring_65");
    let qreg = builder.add_quantum_register("q", n).unwrap();
    let handles: Vec<_> = (0..n).map(|i| qreg.q(i).unwrap()).collect();
    for i in 0..n {
        builder.cx(handles[i], handles[(i + 1) % n]).unwrap();
    }
    let circuit = builder.finish().unwrap();
    let coupling = heavy_hex_65().combined_coupling_graph();
    let interactions = InteractionGraph::from_circuit(&circuit);
    let distances = TopologyDistances::from_coupling_graph(&coupling);
    let placer = WeightedPlacer::new();

    let seq = placer
        .place_with_threads(&interactions, &distances, Some(1))
        .unwrap();
    for t in [Some(2), Some(4), Some(8), None] {
        let res = placer
            .place_with_threads(&interactions, &distances, t)
            .unwrap();
        assert_eq!(seq.layout, res.layout, "tie-break layout drift for t={t:?}");
        assert_eq!(seq.score, res.score, "tie-break score drift for t={t:?}");
    }
}

#[test]
fn test_multi_candidate_runner_parallel_matches_sequential_exact() {
    let cases = [
        ("grid_3x4", grid_target(3, 4).unwrap(), 40usize),
        ("heavy_hex_27", heavy_hex_27(), 80),
        ("heavy_hex_65", heavy_hex_65(), 140),
    ];

    for (name, target, num_cx) in cases {
        let circuit = build_deterministic_cx_circuit(target.num_qubits(), num_cx, 12345);

        let build_cfg = |threads: Option<usize>| {
            MultiCandidateRoutingConfig::builder()
                .candidate_count(4)
                .threads(threads)
                .seed_strategy(SeedStrategy::Derived {
                    base_seed: 42,
                    count: 4,
                })
                .build()
                .unwrap()
        };

        let cfg_seq = build_cfg(Some(1));
        let cfg_par = build_cfg(Some(4));
        let cfg_auto = build_cfg(None);

        let rep_seq = MultiCandidateSearchRunner::new(&circuit, &target, &cfg_seq)
            .run()
            .unwrap();
        let rep_par = MultiCandidateSearchRunner::new(&circuit, &target, &cfg_par)
            .run()
            .unwrap();
        let rep_auto = MultiCandidateSearchRunner::new(&circuit, &target, &cfg_auto)
            .run()
            .unwrap();

        let sel_seq = rep_seq.select_candidate().unwrap();
        let sel_par = rep_par.select_candidate().unwrap();
        let sel_auto = rep_auto.select_candidate().unwrap();

        let qasm_seq = emit_qasm(sel_seq.routed_circuit);
        let qasm_par = emit_qasm(sel_par.routed_circuit);
        let qasm_auto = emit_qasm(sel_auto.routed_circuit);

        let sha_seq = sha256_hex(qasm_seq.as_bytes());
        let sha_par = sha256_hex(qasm_par.as_bytes());
        let sha_auto = sha256_hex(qasm_auto.as_bytes());

        assert_eq!(sel_seq.candidate_id, sel_par.candidate_id, "{name} cid 1v4");
        assert_eq!(
            sel_seq.candidate_id, sel_auto.candidate_id,
            "{name} cid 1vauto"
        );
        assert_eq!(
            sel_seq.sabre_report.layout.initial(),
            sel_par.sabre_report.layout.initial(),
            "{name} init layout 1v4"
        );
        assert_eq!(
            sel_seq.sabre_report.layout.current(),
            sel_par.sabre_report.layout.current(),
            "{name} final layout 1v4"
        );
        assert_eq!(
            sel_seq.sabre_report.layout.current(),
            sel_auto.sabre_report.layout.current(),
            "{name} final layout 1vauto"
        );
        assert_eq!(sha_seq, sha_par, "{name} qasm sha256 1v4");
        assert_eq!(sha_seq, sha_auto, "{name} qasm sha256 1vauto");
        assert_eq!(
            rep_seq.cumulative_swaps, rep_par.cumulative_swaps,
            "{name} cumulative swaps 1v4"
        );
        assert_eq!(
            rep_seq.cumulative_iterations, rep_par.cumulative_iterations,
            "{name} cumulative iters 1v4"
        );
    }
}

#[test]
fn test_compiler_pipeline_parallel_qasm_sha256_identical() {
    for (name, target, num_cx) in [
        ("grid_3x4", grid_target(3, 4).unwrap(), 40usize),
        ("heavy_hex_27", heavy_hex_27(), 80),
    ] {
        let circuit = build_deterministic_cx_circuit(target.num_qubits(), num_cx, 999);
        let search_cfg = MultiCandidateRoutingConfig::builder()
            .candidate_count(4)
            .seed_strategy(SeedStrategy::Derived {
                base_seed: 42,
                count: 4,
            })
            .build()
            .unwrap();

        let compile_with = |threads: Option<usize>| {
            let cfg = CompilerConfig::default()
                .with_router(RouterChoice::MultiCandidate(Box::new(search_cfg.clone())))
                .with_threads(threads);
            let res = CompilerPipeline::new(cfg)
                .compile(&circuit, &target)
                .unwrap();
            let qasm = emit_qasm(&res.physical_circuit);
            let sha = sha256_hex(qasm.as_bytes());
            (res.layout, sha)
        };

        let (layout_seq, sha_seq) = compile_with(Some(1));
        let (layout_par, sha_par) = compile_with(Some(4));
        let (layout_auto, sha_auto) = compile_with(None);

        assert_eq!(sha_seq, sha_par, "{name} pipeline qasm sha256 1v4");
        assert_eq!(sha_seq, sha_auto, "{name} pipeline qasm sha256 1vauto");
        assert_eq!(
            layout_seq.initial(),
            layout_par.initial(),
            "{name} init layout"
        );
        assert_eq!(
            layout_seq.current(),
            layout_par.current(),
            "{name} final layout"
        );
        assert_eq!(
            layout_seq.current(),
            layout_auto.current(),
            "{name} auto final layout"
        );
    }
}

#[test]
fn test_compute_sabre_config_hash_ignores_threads() {
    let base = SabreRouterConfig::default();
    let t1 = SabreRouterConfig {
        threads: Some(1),
        ..Default::default()
    };
    let t4 = SabreRouterConfig {
        threads: Some(4),
        ..Default::default()
    };

    let h_base = compute_sabre_config_hash(&base);
    assert_eq!(h_base, compute_sabre_config_hash(&t1));
    assert_eq!(h_base, compute_sabre_config_hash(&t4));
}

#[test]
fn test_zero_threads_rejected() {
    let err = MultiCandidateRoutingConfig::builder()
        .threads(Some(0))
        .build();
    assert!(err.is_err(), "expected threads=Some(0) to be rejected");

    let target = grid_target(2, 2).unwrap();
    let circuit = build_deterministic_cx_circuit(2, 2, 1);
    let cfg = CompilerConfig::default().with_threads(Some(0));
    let res = CompilerPipeline::new(cfg).compile(&circuit, &target);
    assert!(
        res.is_err(),
        "expected CompilerPipeline to reject threads=Some(0)"
    );
}
