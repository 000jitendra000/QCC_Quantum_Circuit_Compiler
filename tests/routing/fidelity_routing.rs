use qcc::backend::emit_openqasm;
use qcc::compiler::{sha256_hex, CompilerConfig, CompilerPipeline, RouterChoice};
use qcc::gate_signature::ParameterDomain;
use qcc::ir::{Circuit, Operation, QubitId};
use qcc::quantum::gate::Gate;
use qcc::routing::fidelity::AnalyticalFidelityEstimator;
use qcc::routing::layout_map::LayoutMap;
use qcc::routing::placement::distance::LogInfidelityDistanceMatrix;
use qcc::routing::sabre::{
    CandidateSwap, SabreBidirectionalRouter, SabreFrontierState, SabreHeuristic, SabreRouterConfig,
};
use qcc::routing::search::{MultiCandidateRoutingConfig, RoutingObjective, SeedStrategy};
use qcc::target::{
    heavy_hex_27, heavy_hex_27_coupling, MetricKind, OperationConnectivity, PhysicalQubitId,
    Provenance, QubitCalibration, Target, TargetCalibration, TargetLegalityValidator,
    TargetOperationBuilder, TupleCalibration,
};
use qcc::verification::layout_equivalence::LayoutEquivalenceChecker;

fn build_noisy_ring_target(n: usize, hot_edges: &[(u32, u32)], hot_eps: f64) -> Target {
    let mut edges = Vec::with_capacity(n);
    for i in 0..n {
        edges.push((
            PhysicalQubitId::new(i as u32),
            PhysicalQubitId::new(((i + 1) % n) as u32),
        ));
    }
    let prov = Provenance::new("synth_noise").with_timestamp("2026-12-19T10:00:00Z");
    let mut cal = TargetCalibration::new();
    for q in 0..n as u32 {
        let p = PhysicalQubitId::new(q);
        cal.set_qubit(
            p,
            QubitCalibration {
                t1: Some(150.0),
                t2: Some(100.0),
                readout_error: Some(0.008),
                readout_duration: Some(500.0),
                frequency: Some(5.0),
                provenance: Some(prov.clone()),
                metric_kind: Some(MetricKind::Estimated),
            },
        );
        cal.set_tuple(
            "rz",
            [p],
            TupleCalibration::new()
                .with_duration(0.0)
                .with_error(0.0)
                .with_provenance(prov.clone())
                .with_metric_kind(MetricKind::Estimated),
        );
        cal.set_tuple(
            "sx",
            [p],
            TupleCalibration::new()
                .with_duration(30.0)
                .with_error(0.0004)
                .with_provenance(prov.clone())
                .with_metric_kind(MetricKind::Estimated),
        );
    }
    for &(u, v) in &edges {
        let is_hot = hot_edges
            .iter()
            .any(|&(a, b)| (a == u.0 && b == v.0) || (a == v.0 && b == u.0));
        let eps = if is_hot { hot_eps } else { 0.004 };
        cal.set_tuple(
            "cx",
            [u, v],
            TupleCalibration::new()
                .with_duration(300.0)
                .with_error(eps)
                .with_provenance(prov.clone())
                .with_metric_kind(MetricKind::Estimated),
        );
        cal.set_tuple(
            "cx",
            [v, u],
            TupleCalibration::new()
                .with_duration(300.0)
                .with_error(eps)
                .with_provenance(prov.clone())
                .with_metric_kind(MetricKind::Estimated),
        );
    }
    Target::builder(format!("noisy_ring_{n}"), n)
        .add_operation(
            TargetOperationBuilder::new("rz", 1)
                .add_parameter_domain(ParameterDomain::Angle4Pi)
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
                .connectivity(OperationConnectivity::undirected_two_qubit(edges))
                .build(),
        )
        .calibration(cal)
        .build()
        .unwrap()
}

fn build_noisy_heavy_hex_27_target() -> Target {
    let coupling = heavy_hex_27_coupling();
    let n = coupling.num_qubits;
    let prov = Provenance::new("synth_hh27").with_timestamp("2026-12-19T10:00:00Z");
    let mut cal = TargetCalibration::new();
    for q in 0..n as u32 {
        let p = PhysicalQubitId::new(q);
        // Noisy lower-index cluster (0..10), clean upper-index cluster (10..27)
        let ro = if q < 10 { 0.04 } else { 0.005 };
        let sx_err = if q < 10 { 0.004 } else { 0.0003 };
        cal.set_qubit(
            p,
            QubitCalibration {
                t1: Some(120.0),
                t2: Some(90.0),
                readout_error: Some(ro),
                readout_duration: Some(500.0),
                frequency: Some(5.0),
                provenance: Some(prov.clone()),
                metric_kind: Some(MetricKind::Estimated),
            },
        );
        cal.set_tuple(
            "rz",
            [p],
            TupleCalibration::new()
                .with_duration(0.0)
                .with_error(0.0)
                .with_provenance(prov.clone())
                .with_metric_kind(MetricKind::Estimated),
        );
        cal.set_tuple(
            "sx",
            [p],
            TupleCalibration::new()
                .with_duration(30.0)
                .with_error(sx_err)
                .with_provenance(prov.clone())
                .with_metric_kind(MetricKind::Estimated),
        );
    }
    for &(u, v) in &coupling.edges {
        let is_hot = u.0 < 10 || v.0 < 10;
        let eps = if is_hot { 0.08 } else { 0.003 };
        cal.set_tuple(
            "cx",
            [u, v],
            TupleCalibration::new()
                .with_duration(300.0)
                .with_error(eps)
                .with_provenance(prov.clone())
                .with_metric_kind(MetricKind::Estimated),
        );
        cal.set_tuple(
            "cx",
            [v, u],
            TupleCalibration::new()
                .with_duration(300.0)
                .with_error(eps)
                .with_provenance(prov.clone())
                .with_metric_kind(MetricKind::Estimated),
        );
    }
    Target::builder("noisy_heavy_hex_27", n)
        .add_operation(
            TargetOperationBuilder::new("rz", 1)
                .add_parameter_domain(ParameterDomain::Angle4Pi)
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
                .connectivity(OperationConnectivity::undirected_two_qubit(coupling.edges))
                .build(),
        )
        .calibration(cal)
        .build()
        .unwrap()
}

fn build_nonlocal_circuit(num_qubits: usize, pairs: &[(usize, usize)]) -> Circuit {
    let mut c = Circuit::new("nonlocal_fid");
    c.add_quantum_register("q", num_qubits).unwrap();
    for &(a, b) in pairs {
        c.add_operation(Operation::gate(&Gate::CX, vec![QubitId(a), QubitId(b)]))
            .unwrap();
    }
    c
}

/// Reference single-pass SABRE loop backed directly by `SabreFrontierState` + `SabreHeuristic`.
fn run_reference_fidelity_pass(
    circuit: &Circuit,
    target: &Target,
    initial_layout: &LayoutMap,
    config: &SabreRouterConfig,
    fmat: LogInfidelityDistanceMatrix,
) -> (Vec<(PhysicalQubitId, PhysicalQubitId)>, LayoutMap) {
    let mut state = SabreFrontierState::new(
        circuit,
        initial_layout.clone(),
        config.lookahead_config.clone(),
    )
    .unwrap();
    let mut heur = SabreHeuristic::with_seed_and_fidelity(
        target,
        config.heuristic_config.clone(),
        config.random_seed,
        fmat,
    )
    .unwrap();
    let mut swaps = Vec::new();
    while !state.is_fully_completed() {
        let mut progressed = false;
        // Emit non-2Q ready ops first (matching fast.rs Step A)
        let non2q_ids: Vec<_> = state
            .front_layer()
            .operations()
            .iter()
            .filter(|op| {
                let op_ref = circuit.graph.get_operation(op.id).unwrap();
                op_ref.qubits().len() != 2
            })
            .map(|op| op.id)
            .collect();
        if !non2q_ids.is_empty() {
            for id in non2q_ids {
                state.advance_operation(circuit, id).unwrap();
            }
            continue;
        }
        // Emit first legal front-layer 2Q op (Step B)
        let exec_id = state
            .front_layer()
            .operations()
            .iter()
            .find(|op| {
                let (p1, p2) = op.physical_operands();
                let name = circuit.graph.get_operation(op.id).unwrap().name();
                target.is_valid_operand_tuple(name, &[p1, p2])
            })
            .map(|op| op.id);
        if let Some(id) = exec_id {
            state.advance_operation(circuit, id).unwrap();
            heur.decay_mut().reset();
            progressed = true;
        }
        if progressed {
            continue;
        }
        // Pick best SWAP using reference SabreHeuristic (Step D)
        let ranked = heur.evaluate_and_rank_candidates(&state, target).unwrap();
        let best = ranked[0].candidate;
        state.apply_physical_swap(best.u, best.v).unwrap();
        heur.decay_mut()
            .record_swap(CandidateSwap::new(best.u, best.v))
            .unwrap();
        swaps.push((best.u, best.v));
    }
    (swaps, state.layout().clone())
}

#[test]
fn test_fast_vs_reference_fidelity_sabre_parity_6q_10q_12q() {
    let cases = vec![
        (
            6usize,
            vec![(0, 1), (2, 3)],
            vec![(0, 3), (1, 4), (2, 5), (0, 2), (3, 5), (1, 5)],
        ),
        (
            10usize,
            vec![(0, 1), (4, 5), (7, 8)],
            vec![(0, 5), (1, 6), (2, 7), (3, 8), (4, 9), (0, 4), (5, 9)],
        ),
        (
            12usize,
            vec![(0, 1), (5, 6), (9, 10)],
            vec![
                (0, 6),
                (1, 7),
                (2, 8),
                (3, 9),
                (4, 10),
                (5, 11),
                (0, 3),
                (6, 9),
            ],
        ),
    ];

    for (n, hot, pairs) in cases {
        let target = build_noisy_ring_target(n, &hot, 0.09);
        let circuit = build_nonlocal_circuit(n, &pairs);
        let init_layout = LayoutMap::identity(n, n).unwrap();
        let cfg = SabreRouterConfig {
            refinement_rounds: 1,
            fidelity_aware: true,
            verify_equivalence: false,
            ..Default::default()
        };
        let fmat = LogInfidelityDistanceMatrix::compute(&target).unwrap();

        let (ref_swaps, ref_final) =
            run_reference_fidelity_pass(&circuit, &target, &init_layout, &cfg, fmat);
        let (_fast_circuit, fast_report) = SabreBidirectionalRouter::with_config(cfg)
            .route_circuit(&circuit, &target, Some(init_layout))
            .unwrap();

        assert_eq!(
            fast_report.swaps_inserted,
            ref_swaps.len(),
            "SWAP count mismatch on noisy_{n}q: fast={} ref={}",
            fast_report.swaps_inserted,
            ref_swaps.len()
        );
        assert_eq!(
            fast_report.layout.final_layout(),
            &ref_final,
            "final_layout mismatch on noisy_{n}q"
        );
        println!(
            "[P100] parity noisy_ring_{n}q: EXACT MATCH swaps={} final_layout identical",
            fast_report.swaps_inserted
        );
    }
}

#[test]
fn test_max_fidelity_lifts_f_est_over_min_swaps_12q_and_27q() {
    // 1. Noisy 12q ring (hot corridor on 0-1-2-3-4 vs clean corridor on 5..11)
    let target_12 = build_noisy_ring_target(12, &[(0, 1), (1, 2), (2, 3), (3, 4)], 0.09);
    let circuit_12 = build_nonlocal_circuit(
        6,
        &[
            (0, 1),
            (1, 2),
            (2, 3),
            (3, 4),
            (4, 5),
            (0, 3),
            (1, 4),
            (2, 5),
        ],
    );

    let cfg_swaps_12 = CompilerConfig {
        auto_calibration_aware: false,
        router: RouterChoice::Sabre(SabreRouterConfig {
            fidelity_aware: false,
            verify_equivalence: false,
            ..Default::default()
        }),
        verification: qcc::compiler::VerificationConfig {
            enabled: false,
            ..Default::default()
        },
        ..Default::default()
    };
    let cfg_fid_12 = CompilerConfig {
        router: RouterChoice::Sabre(SabreRouterConfig {
            fidelity_aware: true,
            verify_equivalence: false,
            ..Default::default()
        }),
        verification: qcc::compiler::VerificationConfig {
            enabled: false,
            ..Default::default()
        },
        ..Default::default()
    };

    let res_swaps_12 = CompilerPipeline::new(cfg_swaps_12)
        .compile(&circuit_12, &target_12)
        .unwrap();
    let res_fid_12 = CompilerPipeline::new(cfg_fid_12)
        .compile(&circuit_12, &target_12)
        .unwrap();

    let f_swaps_12 =
        AnalyticalFidelityEstimator::estimate(res_swaps_12.circuit(), &target_12, None)
            .gate_and_readout()
            .unwrap();
    let f_fid_12 = AnalyticalFidelityEstimator::estimate(res_fid_12.circuit(), &target_12, None)
        .gate_and_readout()
        .unwrap();

    assert!(
        f_fid_12 > f_swaps_12,
        "12q max-fidelity ({f_fid_12:.6}) must strictly exceed min-swaps ({f_swaps_12:.6})"
    );
    let validator_12 = TargetLegalityValidator::new(target_12);
    assert!(validator_12
        .check_circuit(res_fid_12.circuit())
        .unwrap()
        .is_valid());
    let equiv_12 = LayoutEquivalenceChecker::default()
        .check_layout_equivalence(&circuit_12, res_fid_12.circuit(), res_fid_12.layout())
        .unwrap();
    assert!(equiv_12.is_equivalent);
    assert!(equiv_12.max_amplitude_difference < 1e-12);
    println!(
        "[P100] 12q ring: min-swaps F={f_swaps_12:.6} -> max-fidelity F={f_fid_12:.6} (+{:.6}), max_diff={:.3e}",
        f_fid_12 - f_swaps_12,
        equiv_12.max_amplitude_difference
    );

    // 2. Noisy 27q Heavy-Hex (noisy cluster 0..10 vs clean cluster 10..27)
    let target_27 = build_noisy_heavy_hex_27_target();
    let circuit_27 = build_nonlocal_circuit(
        8,
        &[
            (0, 1),
            (1, 2),
            (2, 3),
            (3, 4),
            (4, 5),
            (5, 6),
            (6, 7),
            (0, 4),
            (1, 5),
            (2, 6),
            (3, 7),
        ],
    );

    let cfg_swaps_27 = CompilerConfig {
        auto_calibration_aware: false,
        router: RouterChoice::Sabre(SabreRouterConfig {
            fidelity_aware: false,
            verify_equivalence: false,
            ..Default::default()
        }),
        verification: qcc::compiler::VerificationConfig {
            enabled: false,
            ..Default::default()
        },
        ..Default::default()
    };
    let mc_fid_27 = MultiCandidateRoutingConfig::builder()
        .candidate_count(4)
        .objective(RoutingObjective::maximize_fidelity())
        .seed_strategy(SeedStrategy::Derived {
            base_seed: 42,
            count: 4,
        })
        .build()
        .unwrap();
    let cfg_fid_27 = CompilerConfig {
        router: RouterChoice::MultiCandidate(Box::new(mc_fid_27)),
        verification: qcc::compiler::VerificationConfig {
            enabled: false,
            ..Default::default()
        },
        ..Default::default()
    };

    let res_swaps_27 = CompilerPipeline::new(cfg_swaps_27)
        .compile(&circuit_27, &target_27)
        .unwrap();
    let res_fid_27 = CompilerPipeline::new(cfg_fid_27)
        .compile(&circuit_27, &target_27)
        .unwrap();

    let f_swaps_27 =
        AnalyticalFidelityEstimator::estimate(res_swaps_27.circuit(), &target_27, None)
            .gate_and_readout()
            .unwrap();
    let f_fid_27 = AnalyticalFidelityEstimator::estimate(res_fid_27.circuit(), &target_27, None)
        .gate_and_readout()
        .unwrap();

    assert!(
        f_fid_27 > f_swaps_27,
        "27q Heavy-Hex max-fidelity ({f_fid_27:.6}) must strictly exceed min-swaps ({f_swaps_27:.6})"
    );
    let validator_27 = TargetLegalityValidator::new(target_27);
    assert!(validator_27
        .check_circuit(res_fid_27.circuit())
        .unwrap()
        .is_valid());
    println!(
        "[P100] 27q heavy-hex (B=4): min-swaps F={f_swaps_27:.6} -> max-fidelity F={f_fid_27:.6} (+{:.6})",
        f_fid_27 - f_swaps_27
    );
}

#[test]
fn test_max_fidelity_fails_closed_on_uncalibrated_targets() {
    let uncal = heavy_hex_27();
    let circuit = build_nonlocal_circuit(4, &[(0, 2), (1, 3)]);

    // Single-candidate Sabre fidelity_aware fails closed
    let cfg_s = CompilerConfig {
        router: RouterChoice::Sabre(SabreRouterConfig {
            fidelity_aware: true,
            ..Default::default()
        }),
        ..Default::default()
    };
    assert!(
        CompilerPipeline::new(cfg_s)
            .compile(&circuit, &uncal)
            .is_err(),
        "max-fidelity Sabre must fail closed on uncalibrated heavy_hex_27"
    );

    // MultiCandidate max-fidelity fails closed
    let mc = MultiCandidateRoutingConfig::builder()
        .candidate_count(4)
        .objective(RoutingObjective::maximize_fidelity())
        .build()
        .unwrap();
    assert!(
        mc.validate_with_target(&uncal).is_err(),
        "MultiCandidate max-fidelity must fail closed on uncalibrated heavy_hex_27"
    );
}

#[test]
fn test_max_fidelity_parallel_determinism_sha256_27q() {
    let target = build_noisy_heavy_hex_27_target();
    let circuit = build_nonlocal_circuit(8, &[(0, 3), (1, 4), (2, 5), (3, 6), (4, 7), (0, 7)]);

    let run = |threads: usize| -> (String, LayoutMap, LayoutMap, Option<f64>) {
        let mc = MultiCandidateRoutingConfig::builder()
            .candidate_count(4)
            .objective(RoutingObjective::maximize_fidelity())
            .threads(Some(threads))
            .seed_strategy(SeedStrategy::Derived {
                base_seed: 42,
                count: 4,
            })
            .build()
            .unwrap();
        let cfg = CompilerConfig {
            router: RouterChoice::MultiCandidate(Box::new(mc)),
            threads: Some(threads),
            verification: qcc::compiler::VerificationConfig {
                enabled: false,
                ..Default::default()
            },
            ..Default::default()
        };
        let res = CompilerPipeline::new(cfg)
            .compile(&circuit, &target)
            .unwrap();
        let qasm = emit_openqasm(res.circuit()).unwrap();
        let f_gr =
            AnalyticalFidelityEstimator::estimate(res.circuit(), &target, None).gate_and_readout();
        (
            sha256_hex(qasm.as_bytes()),
            res.layout().initial().clone(),
            res.layout().final_layout().clone(),
            f_gr,
        )
    };

    let (h1, i1, f1, e1) = run(1);
    let (h4, i4, f4, e4) = run(4);
    assert_eq!(
        h1, h4,
        "SHA-256 mismatch between --threads 1 and --threads 4"
    );
    assert_eq!(i1, i4, "initial_layout mismatch");
    assert_eq!(f1, f4, "final_layout mismatch");
    assert_eq!(e1, e4, "estimated fidelity mismatch");
    println!(
        "[P100] determinism 27q max-fidelity B=4: threads=1 == threads=4 sha256={} F={:.6}",
        &h1[..16],
        e1.unwrap()
    );
}
