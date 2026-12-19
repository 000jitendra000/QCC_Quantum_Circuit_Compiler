//! Integration tests for Phase 88 deterministic `VF2Layout` and `VF2PostLayout`.

use std::time::Instant;

use qcc::backend::openqasm::{EmitterOptions, OpenQasmEmitter};
use qcc::builder::CircuitBuilder;
use qcc::compiler::config::CompilerConfig;
use qcc::compiler::CompilerPipeline;
use qcc::gate_signature::ParameterDomain;
use qcc::ir::circuit::Circuit;
use qcc::ir::operation::Operation;
use qcc::ir::parameter::ParameterExpr;
use qcc::ir::wire::QubitId;
use qcc::routing::layout::CircuitLayout;
use qcc::routing::layout_map::LayoutMap;
use qcc::routing::placement::{
    apply_vf2_post_layout, find_vf2_layout_for_circuit, is_zero_swap_layout, place_circuit,
    PlacementStrategy, TopologyDistances, Vf2Config, Vf2Outcome, Vf2PostLayoutConfig,
};
use qcc::routing::sabre::{SabreBidirectionalRouter, SabreRouterConfig};
use qcc::target::calibration::{QubitCalibration, TargetCalibration, TupleCalibration};
use qcc::target::connectivity::{CouplingGraph, Directionality, OperationConnectivity};
use qcc::target::legality::TargetLegalityValidator;
use qcc::target::model::{Target, TargetBuilder};
use qcc::target::operation::{PhysicalQubitId, TargetOperationBuilder};
use qcc::target::topologies::{grid_target, heavy_hex_127, heavy_hex_27};
use qcc::verification::layout_equivalence::LayoutEquivalenceChecker;

fn build_linear_target(n: usize) -> Target {
    let coupling = CouplingGraph::linear_chain(n, Directionality::Undirected);
    let mut builder = TargetBuilder::new(format!("linear_{n}"), n);
    builder = builder.add_operation(
        TargetOperationBuilder::new("sx", 1)
            .connectivity(OperationConnectivity::all_single_qubits(n))
            .build(),
    );
    builder = builder.add_operation(
        TargetOperationBuilder::new("rz", 1)
            .add_parameter_domain(ParameterDomain::Angle4Pi)
            .connectivity(OperationConnectivity::all_single_qubits(n))
            .build(),
    );
    builder = builder.add_operation(
        TargetOperationBuilder::new("cx", 2)
            .connectivity(OperationConnectivity::undirected_two_qubit(
                coupling.edges.clone(),
            ))
            .build(),
    );
    builder = builder.add_operation(
        TargetOperationBuilder::new("measure", 1)
            .connectivity(OperationConnectivity::all_single_qubits(n))
            .build(),
    );
    builder.build().unwrap()
}

fn build_directed_chain_target(n: usize) -> Target {
    let coupling = CouplingGraph::linear_chain(n, Directionality::Directed);
    let mut builder = TargetBuilder::new(format!("dir_linear_{n}"), n);
    builder = builder.add_operation(
        TargetOperationBuilder::new("sx", 1)
            .connectivity(OperationConnectivity::all_single_qubits(n))
            .build(),
    );
    builder = builder.add_operation(
        TargetOperationBuilder::new("rz", 1)
            .add_parameter_domain(ParameterDomain::Angle4Pi)
            .connectivity(OperationConnectivity::all_single_qubits(n))
            .build(),
    );
    builder = builder.add_operation(
        TargetOperationBuilder::new("cx", 2)
            .connectivity(OperationConnectivity::directed_two_qubit(
                coupling.edges.clone(),
            ))
            .build(),
    );
    builder.build().unwrap()
}

fn build_two_chain_calibrated_target() -> Target {
    // Disjoint chains: noisy 0-1-2 and clean 3-4-5.
    let mut coupling = CouplingGraph::new(6, Directionality::Undirected);
    coupling
        .add_edge(PhysicalQubitId::new(0), PhysicalQubitId::new(1))
        .unwrap();
    coupling
        .add_edge(PhysicalQubitId::new(1), PhysicalQubitId::new(2))
        .unwrap();
    coupling
        .add_edge(PhysicalQubitId::new(3), PhysicalQubitId::new(4))
        .unwrap();
    coupling
        .add_edge(PhysicalQubitId::new(4), PhysicalQubitId::new(5))
        .unwrap();

    let mut cal = TargetCalibration::new();
    for p in 0..3u32 {
        cal.set_qubit(
            PhysicalQubitId::new(p),
            QubitCalibration {
                readout_error: Some(0.08),
                ..Default::default()
            },
        );
        cal.set_tuple(
            "sx",
            [PhysicalQubitId::new(p)],
            TupleCalibration::new().with_error(0.01),
        );
        cal.set_tuple(
            "rz",
            [PhysicalQubitId::new(p)],
            TupleCalibration::new().with_error(0.005),
        );
    }
    for (u, v) in [(0, 1), (1, 0), (1, 2), (2, 1)] {
        cal.set_tuple(
            "cx",
            [PhysicalQubitId::new(u), PhysicalQubitId::new(v)],
            TupleCalibration::new().with_error(0.05),
        );
    }

    for p in 3..6u32 {
        cal.set_qubit(
            PhysicalQubitId::new(p),
            QubitCalibration {
                readout_error: Some(0.005),
                ..Default::default()
            },
        );
        cal.set_tuple(
            "sx",
            [PhysicalQubitId::new(p)],
            TupleCalibration::new().with_error(0.0002),
        );
        cal.set_tuple(
            "rz",
            [PhysicalQubitId::new(p)],
            TupleCalibration::new().with_error(0.0001),
        );
    }
    for (u, v) in [(3, 4), (4, 3), (4, 5), (5, 4)] {
        cal.set_tuple(
            "cx",
            [PhysicalQubitId::new(u), PhysicalQubitId::new(v)],
            TupleCalibration::new().with_error(0.001),
        );
    }

    TargetBuilder::new("hetero_two_chains", 6)
        .add_operation(
            TargetOperationBuilder::new("sx", 1)
                .connectivity(OperationConnectivity::all_single_qubits(6))
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("rz", 1)
                .add_parameter_domain(ParameterDomain::Angle4Pi)
                .connectivity(OperationConnectivity::all_single_qubits(6))
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("cx", 2)
                .connectivity(OperationConnectivity::undirected_two_qubit(
                    coupling.edges.clone(),
                ))
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("measure", 1)
                .connectivity(OperationConnectivity::all_single_qubits(6))
                .build(),
        )
        .calibration(cal)
        .build()
        .unwrap()
}

fn build_ghz_native(num_qubits: usize, reversed_order: bool) -> Circuit {
    let mut b = CircuitBuilder::new(format!("ghz_{num_qubits}"));
    let q = b.add_quantum_register("q", num_qubits).unwrap();
    let qs: Vec<_> = (0..num_qubits).map(|i| q.q(i).unwrap()).collect();
    b.rz(qs[0], ParameterExpr::constant(std::f64::consts::FRAC_PI_2))
        .unwrap();
    b.custom_gate("sx", &[qs[0]], vec![]).unwrap();
    b.rz(qs[0], ParameterExpr::constant(std::f64::consts::FRAC_PI_2))
        .unwrap();
    if reversed_order {
        for i in (0..(num_qubits - 1)).rev() {
            b.cx(qs[i + 1], qs[i]).unwrap();
        }
    } else {
        for i in 0..(num_qubits - 1) {
            b.cx(qs[i], qs[i + 1]).unwrap();
        }
    }
    b.finish().unwrap()
}

fn build_dense_random_circuit(num_qubits: usize, num_cx: usize, seed: u64) -> Circuit {
    let mut b = CircuitBuilder::new(format!("dense_{num_qubits}q"));
    let q = b.add_quantum_register("q", num_qubits).unwrap();
    let qs: Vec<_> = (0..num_qubits).map(|i| q.q(i).unwrap()).collect();
    let mut s = seed;
    let mut next = || {
        s = s.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = s;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };
    for &h in &qs {
        b.custom_gate("sx", &[h], vec![]).unwrap();
    }
    for _ in 0..num_cx {
        let a = (next() as usize) % num_qubits;
        let mut c = (next() as usize) % num_qubits;
        if c == a {
            c = (a + 1) % num_qubits;
        }
        b.cx(qs[a], qs[c]).unwrap();
    }
    b.finish().unwrap()
}

#[test]
fn test_vf2_layout_exact_zero_swap_linear_ring_grid_heavy_hex() {
    // 1. 6q GHZ with scrambled logical order on linear_8 -> 0 SWAPs + <1e-12 equivalence
    let lin_target = build_linear_target(8);
    let mut b = CircuitBuilder::new("scrambled_chain6");
    let q = b.add_quantum_register("q", 6).unwrap();
    let perm = [3, 0, 5, 2, 1, 4];
    b.custom_gate("sx", &[q.q(perm[0]).unwrap()], vec![])
        .unwrap();
    for w in perm.windows(2) {
        b.cx(q.q(w[0]).unwrap(), q.q(w[1]).unwrap()).unwrap();
    }
    let chain6 = b.finish().unwrap();

    let cfg = CompilerConfig::default().with_vf2_layout(true);
    let res = CompilerPipeline::new(cfg)
        .compile(&chain6, &lin_target)
        .unwrap();
    assert_eq!(res.report.metrics.router_swaps_inserted, 0);
    assert!(res.report.legality.is_legal);
    let eq = LayoutEquivalenceChecker::default()
        .check_layout_equivalence_detailed(&chain6, &res.physical_circuit, &res.layout)
        .unwrap();
    assert!(eq.logical_equivalence_passed);
    assert!(eq.ancilla_zero_state_passed);
    assert!(eq.verdict.max_amplitude_difference < 1e-12);
    assert!(eq.max_ancilla_leakage < 1e-12);

    // 2. 12q ring inside heavy_hex_27 (every heavy-hex face is a 12-cycle!) -> 0 SWAPs
    let hh27 = heavy_hex_27();
    let mut b_ring = CircuitBuilder::new("ring12");
    let qr = b_ring.add_quantum_register("q", 12).unwrap();
    for i in 0..12 {
        b_ring
            .cx(qr.q(i).unwrap(), qr.q((i + 1) % 12).unwrap())
            .unwrap();
    }
    let ring12 = b_ring.finish().unwrap();
    let ring_res = CompilerPipeline::new(CompilerConfig::default().with_vf2_layout(true))
        .compile(&ring12, &hh27)
        .unwrap();
    assert_eq!(ring_res.report.metrics.router_swaps_inserted, 0);
    assert!(ring_res.report.legality.is_legal);

    // 3. 9q 3x3 grid inside grid_4x4 -> 0 SWAPs + ADR-0001 clean ancillas (16q total)
    let g4x4 = grid_target(4, 4).unwrap();
    let mut b_g = CircuitBuilder::new("grid3x3");
    let qg = b_g.add_quantum_register("q", 9).unwrap();
    for r in 0..3 {
        for c in 0..3 {
            let u = r * 3 + c;
            if c + 1 < 3 {
                b_g.cx(qg.q(u).unwrap(), qg.q(u + 1).unwrap()).unwrap();
            }
            if r + 1 < 3 {
                b_g.cx(qg.q(u).unwrap(), qg.q(u + 3).unwrap()).unwrap();
            }
        }
    }
    let grid3x3 = b_g.finish().unwrap();
    let g_res = CompilerPipeline::new(CompilerConfig::default().with_vf2_layout(true))
        .compile(&grid3x3, &g4x4)
        .unwrap();
    assert_eq!(g_res.report.metrics.router_swaps_inserted, 0);
    assert!(g_res.report.legality.is_legal);
    let eq_g = LayoutEquivalenceChecker::default()
        .check_layout_equivalence_detailed(&grid3x3, &g_res.physical_circuit, &g_res.layout)
        .unwrap();
    assert!(eq_g.logical_equivalence_passed);
    assert!(eq_g.ancilla_zero_state_passed);
    assert!(eq_g.max_ancilla_leakage < 1e-12);

    // 4. 4q star (max degree 3) inside heavy_hex_27 -> 0 SWAPs
    let mut b_s = CircuitBuilder::new("star4");
    let qs = b_s.add_quantum_register("q", 4).unwrap();
    for leaf in 1..4 {
        b_s.cx(qs.q(0).unwrap(), qs.q(leaf).unwrap()).unwrap();
    }
    let star4 = b_s.finish().unwrap();
    let s_res = CompilerPipeline::new(CompilerConfig::default().with_vf2_layout(true))
        .compile(&star4, &hh27)
        .unwrap();
    assert_eq!(s_res.report.metrics.router_swaps_inserted, 0);
    assert!(s_res.report.legality.is_legal);
}

#[test]
fn test_vf2_1q_only_and_disconnected_deterministic() {
    let target = heavy_hex_27();

    // All 1Q-only circuit (zero 2Q edges)
    let mut b = CircuitBuilder::new("only_1q");
    let q = b.add_quantum_register("q", 5).unwrap();
    for i in 0..5 {
        b.rz(q.q(i).unwrap(), ParameterExpr::constant(0.3)).unwrap();
        b.custom_gate("sx", &[q.q(i).unwrap()], vec![]).unwrap();
    }
    let c1q = b.finish().unwrap();
    let vf2_cfg = Vf2Config::default();

    let o1 = find_vf2_layout_for_circuit(&c1q, &target, &vf2_cfg).unwrap();
    let o2 = find_vf2_layout_for_circuit(&c1q, &target, &vf2_cfg).unwrap();
    assert_eq!(o1, o2);
    match o1 {
        Vf2Outcome::Found(m) => {
            assert!(m.is_exact);
            assert_eq!(m.calls_used, 0);
            for i in 0..5 {
                assert_eq!(
                    m.layout.get_physical(QubitId(i)),
                    Some(PhysicalQubitId::new(i as u32))
                );
            }
        }
        other => panic!("expected Found for 1Q-only circuit, got {other:?}"),
    }

    // Disconnected: one 2Q edge (q2, q4) + isolated 1Q qubits q0, q1, q3
    let mut b2 = CircuitBuilder::new("disc");
    let q2 = b2.add_quantum_register("q", 5).unwrap();
    b2.custom_gate("sx", &[q2.q(0).unwrap()], vec![]).unwrap();
    b2.custom_gate("sx", &[q2.q(1).unwrap()], vec![]).unwrap();
    b2.custom_gate("sx", &[q2.q(3).unwrap()], vec![]).unwrap();
    b2.cx(q2.q(2).unwrap(), q2.q(4).unwrap()).unwrap();
    let c_disc = b2.finish().unwrap();

    let d1 = find_vf2_layout_for_circuit(&c_disc, &target, &vf2_cfg).unwrap();
    let d2 = find_vf2_layout_for_circuit(&c_disc, &target, &vf2_cfg).unwrap();
    assert_eq!(d1, d2);
    if let Vf2Outcome::Found(m) = d1 {
        let distances = TopologyDistances::from_coupling_graph(&target.combined_coupling_graph());
        assert!(is_zero_swap_layout(&c_disc, &distances, &m.layout));
        assert!(m.layout.is_fully_assigned());
    } else {
        panic!("expected Found for disconnected circuit");
    }

    // Pipeline determinism check (byte-identical OpenQASM 3)
    let em = OpenQasmEmitter::with_options(EmitterOptions::default());
    let r1 = CompilerPipeline::new(CompilerConfig::default().with_vf2_layout(true))
        .compile(&c_disc, &target)
        .unwrap();
    let r2 = CompilerPipeline::new(CompilerConfig::default().with_vf2_layout(true))
        .compile(&c_disc, &target)
        .unwrap();
    assert_eq!(
        em.emit(&r1.physical_circuit).unwrap(),
        em.emit(&r2.physical_circuit).unwrap()
    );
    assert_eq!(r1.report.metrics.router_swaps_inserted, 0);
}

#[test]
fn test_vf2_unembeddable_k5_and_dense_127q_fast_abort_and_fallback() {
    let lin = build_linear_target(6);
    let hh27 = heavy_hex_27();
    let hh127 = heavy_hex_127();

    // K_5 clique (max degree 4) cannot embed in linear (max degree 2) or Heavy-Hex (max degree 3).
    let mut b = CircuitBuilder::new("k5");
    let q = b.add_quantum_register("q", 5).unwrap();
    for i in 0..5 {
        for j in (i + 1)..5 {
            b.cx(q.q(i).unwrap(), q.q(j).unwrap()).unwrap();
        }
    }
    let k5 = b.finish().unwrap();

    for (name, target) in [("linear_6", &lin), ("heavy_hex_27", &hh27)] {
        let t0 = Instant::now();
        let outcome = find_vf2_layout_for_circuit(&k5, target, &Vf2Config::default()).unwrap();
        let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
        assert!(
            matches!(
                outcome,
                Vf2Outcome::NotEmbeddable { .. } | Vf2Outcome::CallLimitReached { .. }
            ),
            "{name} should not embed K_5"
        );
        assert!(elapsed_ms < 5.0, "{name} K_5 abort took {elapsed_ms:.3} ms");

        // Fallback to WeightedPlacer via PlacementStrategy::Vf2 succeeds cleanly.
        let p_vf2 =
            place_circuit(&k5, target, PlacementStrategy::Vf2 { call_limit: 50_000 }).unwrap();
        let p_w = place_circuit(&k5, target, PlacementStrategy::Weighted).unwrap();
        assert_eq!(p_vf2.layout, p_w.layout);
    }

    // Dense 127q random layered circuit (1,000 CX) aborts in < 5 ms cleanly.
    let dense127 = build_dense_random_circuit(127, 1000, 0xDEAD_BEEF);
    let t0 = Instant::now();
    let outcome = find_vf2_layout_for_circuit(&dense127, &hh127, &Vf2Config::default()).unwrap();
    let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
    assert!(
        matches!(
            outcome,
            Vf2Outcome::NotEmbeddable { .. } | Vf2Outcome::CallLimitReached { .. }
        ),
        "dense 127q should not embed on heavy_hex_127"
    );
    let max_abort_ms = if cfg!(debug_assertions) { 50.0 } else { 5.0 };
    assert!(
        elapsed_ms < max_abort_ms,
        "dense 127q VF2 abort took {elapsed_ms:.3} ms (outcome: {outcome:?})"
    );
    assert!(
        matches!(outcome, Vf2Outcome::NotEmbeddable { calls_used: 0 }),
        "expected instant degree-sequence pre-pruning on dense 127q, got {outcome:?}"
    );
}

#[test]
fn test_vf2_post_layout_remaps_ops_and_layouts_to_cleaner_chain() {
    let target = build_two_chain_calibrated_target();
    let logical = build_ghz_native(3, false);

    // Explicitly route onto the noisy chain {0, 1, 2}.
    let noisy_initial = LayoutMap::from_mappings(
        3,
        6,
        [
            (QubitId(0), PhysicalQubitId::new(0)),
            (QubitId(1), PhysicalQubitId::new(1)),
            (QubitId(2), PhysicalQubitId::new(2)),
        ],
    )
    .unwrap();
    let mut phys = SabreBidirectionalRouter::with_config(SabreRouterConfig::default())
        .route_circuit(&logical, &target, Some(noisy_initial.clone()))
        .unwrap()
        .0;
    let mut layout = CircuitLayout::new(noisy_initial);

    let report = apply_vf2_post_layout(
        &mut phys,
        &mut layout,
        &target,
        &Vf2PostLayoutConfig::default(),
    )
    .unwrap();
    assert!(
        report.remapped,
        "VF2PostLayout must remap onto clean chain 3-4-5"
    );
    assert!(
        report.selected_score.total_error.unwrap() < report.original_score.total_error.unwrap(),
        "selected error {:?} must be strictly below original {:?}",
        report.selected_score.total_error,
        report.original_score.total_error
    );

    // Verify EVERY operation in `phys` now sits strictly on {3, 4, 5}.
    for node in phys.graph.nodes() {
        for q in node.operation.qubits() {
            assert!(
                (3..6).contains(&q.0),
                "operation {:?} left on noisy qubit {}",
                node.operation,
                q.0
            );
        }
    }

    // Verify BOTH initial_layout and final_layout now map onto {3, 4, 5}.
    for l_idx in 0..3 {
        let p_init = layout.initial().get_physical(QubitId(l_idx)).unwrap();
        let p_fin = layout.final_layout().get_physical(QubitId(l_idx)).unwrap();
        assert!((3..6).contains(&p_init.index()));
        assert!((3..6).contains(&p_fin.index()));
    }

    // Target legality + ADR-0001 layout-aware equivalence (< 1e-12)
    let leg = TargetLegalityValidator::new(target.clone())
        .validate_circuit(&phys)
        .unwrap();
    assert!(leg.is_valid(), "{}", leg.summary());
    let eq = LayoutEquivalenceChecker::default()
        .check_layout_equivalence_detailed(&logical, &phys, &layout)
        .unwrap();
    assert!(eq.logical_equivalence_passed);
    assert!(eq.ancilla_zero_state_passed);
    assert!(eq.verdict.max_amplitude_difference < 1e-12);
    assert!(eq.max_ancilla_leakage < 1e-12);

    // Also test end-to-end CompilerPipeline with vf2_post_layout enabled + Measure ops + diagnostics
    let mut bm = CircuitBuilder::new("ghz_meas");
    let q = bm.add_quantum_register("q", 3).unwrap();
    let c = bm.add_classical_register("c", 3).unwrap();
    bm.custom_gate("sx", &[q.q(0).unwrap()], vec![]).unwrap();
    bm.cx(q.q(0).unwrap(), q.q(1).unwrap()).unwrap();
    bm.cx(q.q(1).unwrap(), q.q(2).unwrap()).unwrap();
    for i in 0..3 {
        bm.measure(q.q(i).unwrap(), c.c(i).unwrap()).unwrap();
    }
    let meas_circuit = bm.finish().unwrap();

    let noisy_init_meas = LayoutMap::from_mappings(
        3,
        6,
        [
            (QubitId(0), PhysicalQubitId::new(0)),
            (QubitId(1), PhysicalQubitId::new(1)),
            (QubitId(2), PhysicalQubitId::new(2)),
        ],
    )
    .unwrap();
    let pipe_cfg = CompilerConfig::default()
        .with_router(qcc::compiler::config::RouterChoice::Sabre(
            SabreRouterConfig {
                refinement_rounds: 1,
                verify_equivalence: false,
                ..Default::default()
            },
        ))
        .with_verification(false)
        .with_initial_layout(noisy_init_meas)
        .with_vf2_post_layout(true)
        .with_diagnostics(qcc::compiler::pass_diagnostic::PassDiagnosticConfig::basic());
    let pipe_res = CompilerPipeline::new(pipe_cfg)
        .compile(&meas_circuit, &target)
        .unwrap();
    assert!(pipe_res.report.legality.is_legal);
    for node in pipe_res.physical_circuit.graph.nodes() {
        match &node.operation {
            Operation::Gate { qubits, .. } => {
                for q in qubits {
                    assert!((3..6).contains(&q.0));
                }
            }
            Operation::Measure { qubit, .. } => {
                assert!((3..6).contains(&qubit.0));
            }
            _ => {}
        }
    }
    assert!(pipe_res
        .pass_diagnostics
        .iter()
        .any(|d| d.pass_id == "vf2_post_layout"));
}

#[test]
fn test_vf2_post_layout_uncalibrated_preserves_none() {
    let target = build_linear_target(6);
    let logical = build_ghz_native(3, false);
    let init = LayoutMap::identity(3, 6).unwrap();
    let mut phys = SabreBidirectionalRouter::with_config(SabreRouterConfig::default())
        .route_circuit(&logical, &target, Some(init.clone()))
        .unwrap()
        .0;
    let mut layout = CircuitLayout::new(init);

    let rep = apply_vf2_post_layout(
        &mut phys,
        &mut layout,
        &target,
        &Vf2PostLayoutConfig::default(),
    )
    .unwrap();
    assert!(rep.original_score.total_error.is_none());
    assert!(rep.selected_score.total_error.is_none());
    assert!(!rep.remapped);
}

#[test]
fn test_vf2_strict_directed_target_compatibility() {
    let dir_target = build_directed_chain_target(4);

    // Directed chain 0->1, 1->2, 2->3 fits strictly on directed linear 4.
    let fwd = build_ghz_native(4, false);
    let strict_cfg = Vf2Config {
        call_limit: 50_000,
        max_trials: 16,
        strict_direction: true,
    };
    let ok = find_vf2_layout_for_circuit(&fwd, &dir_target, &strict_cfg).unwrap();
    if let Vf2Outcome::Found(m) = ok {
        // Every CX must satisfy strict directed legality.
        for node in fwd.graph.nodes() {
            if let Operation::Gate {
                gate_name, qubits, ..
            } = &node.operation
            {
                if gate_name == "cx" {
                    let p0 = m.layout.get_physical(qubits[0]).unwrap();
                    let p1 = m.layout.get_physical(qubits[1]).unwrap();
                    assert!(
                        dir_target.is_valid_operand_tuple("cx", &[p0, p1]),
                        "illegal directed CX ({p0}, {p1})"
                    );
                }
            }
        }
    } else {
        panic!("expected strict directed embedding, got {ok:?}");
    }

    // Bidirectional pair cx(0,1); cx(1,0) cannot embed strictly in a one-way directed chain.
    let mut b_bi = CircuitBuilder::new("bidir_pair");
    let q = b_bi.add_quantum_register("q", 2).unwrap();
    b_bi.cx(q.q(0).unwrap(), q.q(1).unwrap()).unwrap();
    b_bi.cx(q.q(1).unwrap(), q.q(0).unwrap()).unwrap();
    let bidir = b_bi.finish().unwrap();
    let rejected = find_vf2_layout_for_circuit(&bidir, &dir_target, &strict_cfg).unwrap();
    assert!(
        matches!(rejected, Vf2Outcome::NotEmbeddable { .. }),
        "expected NotEmbeddable for bidirectional edge on directed chain, got {rejected:?}"
    );
}
