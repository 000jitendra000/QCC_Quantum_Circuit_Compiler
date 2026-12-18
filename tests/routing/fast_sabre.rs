//! Targeted correctness, parity, hazard, and target-legality tests for WP10 fast SABRE & WeightedPlacer.

use qcc::gate_signature::ParameterDomain;
use qcc::ir::operation::Operation;
use qcc::routing::layout_map::LayoutMap;
use qcc::routing::metrics::RoutingMetrics;
use qcc::routing::placement::{place_circuit, PlacementStrategy};
use qcc::routing::sabre::{SabreBidirectionalRouter, SabreRouterConfig};
use qcc::routing::swap_insertion::emit_physical_swap_with_provenance;
use qcc::routing::{CircuitLayout, RoutingError};
use qcc::target::operation::TargetOperationBuilder;
use qcc::target::{
    grid_target, DurationCost, OperationConnectivity, PhysicalQubitId, Target, TargetBuilder,
    TargetLegalityValidator,
};
use qcc::CircuitBuilder;

fn make_strictly_directed_linear(n: usize) -> Target {
    let edges: Vec<(PhysicalQubitId, PhysicalQubitId)> = (0..n.saturating_sub(1))
        .map(|i| {
            (
                PhysicalQubitId::new(i as u32),
                PhysicalQubitId::new((i + 1) as u32),
            )
        })
        .collect();
    let rz_desc = TargetOperationBuilder::new("rz", 1)
        .add_parameter_domain(ParameterDomain::Angle4Pi)
        .connectivity(OperationConnectivity::all_single_qubits(n))
        .build();
    let sx_desc = TargetOperationBuilder::new("sx", 1)
        .connectivity(OperationConnectivity::all_single_qubits(n))
        .build();
    let cx_desc = TargetOperationBuilder::new("cx", 2)
        .connectivity(OperationConnectivity::directed_two_qubit(edges))
        .build();
    TargetBuilder::new("strict_directed_linear", n)
        .add_operation(rz_desc)
        .add_operation(sx_desc)
        .add_operation(cx_desc)
        .build()
        .unwrap()
}

fn make_calibrated_linear(n: usize) -> Target {
    let edges: Vec<(PhysicalQubitId, PhysicalQubitId)> = (0..n.saturating_sub(1))
        .map(|i| {
            (
                PhysicalQubitId::new(i as u32),
                PhysicalQubitId::new((i + 1) as u32),
            )
        })
        .collect();
    let rz_desc = TargetOperationBuilder::new("rz", 1)
        .add_parameter_domain(ParameterDomain::Angle4Pi)
        .connectivity(OperationConnectivity::all_single_qubits(n))
        .duration(10.0)
        .error_estimate(1e-4)
        .build();
    let s_desc = TargetOperationBuilder::new("s", 1)
        .connectivity(OperationConnectivity::all_single_qubits(n))
        .duration(30.0)
        .error_estimate(2e-4)
        .build();
    let sx_desc = TargetOperationBuilder::new("sx", 1)
        .connectivity(OperationConnectivity::all_single_qubits(n))
        .duration(30.0)
        .error_estimate(2e-4)
        .build();
    let cx_desc = TargetOperationBuilder::new("cx", 2)
        .connectivity(OperationConnectivity::undirected_two_qubit(edges))
        .duration(250.0)
        .error_estimate(5e-3)
        .build();
    TargetBuilder::new("calibrated_linear", n)
        .add_operation(rz_desc)
        .add_operation(s_desc)
        .add_operation(sx_desc)
        .add_operation(cx_desc)
        .build()
        .unwrap()
}

#[test]
fn test_fast_sabre_strictly_directed_target_and_nonadjacent_swap_rejection() {
    let target = make_strictly_directed_linear(3);

    // Confirm emit_physical_swap_with_provenance recognizes directed (0, 1) as legal SWAP edge
    // and strictly rejects non-adjacent (0, 2) without calling combined_coupling_graph.
    let mut dummy_builder = CircuitBuilder::new("swap_check");
    dummy_builder.add_quantum_register("p", 3).unwrap();
    let mut dummy = dummy_builder.finish().unwrap();
    let mut dummy_layout = CircuitLayout::new(LayoutMap::identity(3, 3).unwrap());
    let non_adj = emit_physical_swap_with_provenance(
        &target,
        &mut dummy,
        &mut dummy_layout,
        PhysicalQubitId::new(0),
        PhysicalQubitId::new(2),
        None,
        0,
        None,
    );
    assert!(matches!(
        non_adj,
        Err(RoutingError::DisconnectedTopology { .. })
    ));

    let adj = emit_physical_swap_with_provenance(
        &target,
        &mut dummy,
        &mut dummy_layout,
        PhysicalQubitId::new(0),
        PhysicalQubitId::new(1),
        None,
        0,
        None,
    );
    assert!(adj.is_ok(), "adjacent directed (0,1) edge must accept SWAP");

    // Route reverse-oriented and non-adjacent CX on strictly directed target without native SWAP
    let mut b = CircuitBuilder::new("directed_route");
    let q = b.add_quantum_register("q", 3).unwrap();
    b.cx(q[2], q[0]).unwrap();
    b.cx(q[1], q[0]).unwrap();
    b.rz(q[2], 0.7).unwrap();
    let circuit = b.finish().unwrap();

    let router = SabreBidirectionalRouter::new();
    let (routed, report) = router.route_circuit(&circuit, &target, None).unwrap();

    let leg = TargetLegalityValidator::new(target)
        .check_circuit(&routed)
        .unwrap();
    assert!(leg.is_valid(), "violations: {:?}", leg.violations);
    assert_eq!(report.layout.initial().num_logical(), 3);
}

#[test]
fn test_fast_sabre_classical_hazards_trailing_classical_depth_and_barriers() {
    let target = grid_target(1, 3).unwrap();

    let mut b = CircuitBuilder::new("classical_barrier_test");
    let q = b.add_quantum_register("q", 3).unwrap();
    let c = b.add_classical_register("c", 3).unwrap();

    b.rz(q[0], 0.5).unwrap();
    b.cx(q[0], q[2]).unwrap(); // non-adjacent on 3q linear -> triggers SWAP
    b.barrier(&[q[0], q[1], q[2]]).unwrap();
    b.measure(q[0], c[0]).unwrap();
    b.measure(q[2], c[1]).unwrap();
    // Trailing 0-qubit Classical operations exercising RAW + WAR + WAW hazards
    b.classical("xor_bits", &[c[0], c[1]], &[c[2]]).unwrap();
    b.classical("latched", &[c[2]], &[c[1]]).unwrap();
    let circuit = b.finish().unwrap();

    // Non-unitary circuit runs single-pass SABRE cleanly without unitary equivalence checking
    let cfg = SabreRouterConfig {
        refinement_rounds: 1,
        verify_equivalence: false,
        ..Default::default()
    };
    let router = SabreBidirectionalRouter::with_config(cfg);
    let (routed, report) = router.route_circuit(&circuit, &target, None).unwrap();

    // Verify fast event metrics match DAG-based RoutingMetrics::evaluate_with_weights exactly
    let ref_metrics = RoutingMetrics::evaluate(
        &routed,
        &target,
        &report.layout,
        &report.provenance,
        report.metrics.seed,
        report.metrics.run_duration,
    );
    assert!(
        report.metrics.is_deterministic_match(&ref_metrics),
        "trailing 0-qubit Classical depth mismatch: fast={} vs ref={}",
        report.metrics.circuit_depth,
        ref_metrics.circuit_depth
    );
    assert_eq!(report.metrics.circuit_depth, ref_metrics.circuit_depth);
    assert_eq!(report.metrics.two_qubit_depth, ref_metrics.two_qubit_depth);

    // Verify Barrier & Measure destinations & trailing Classical op survived in valid chronological order
    let ops = routed.graph.ordered_nodes().unwrap();
    let pos_barrier = ops
        .iter()
        .position(|n| matches!(n.operation, Operation::Barrier { ref qubits } if qubits.len() == 3))
        .expect("3-qubit barrier preserved");
    let pos_m0 = ops
        .iter()
        .position(
            |n| matches!(n.operation, Operation::Measure { destination, .. } if destination.0 == 0),
        )
        .expect("measure c[0] preserved");
    let pos_m1 = ops
        .iter()
        .position(
            |n| matches!(n.operation, Operation::Measure { destination, .. } if destination.0 == 1),
        )
        .expect("measure c[1] preserved");
    let pos_cl = ops
        .iter()
        .position(
            |n| matches!(n.operation, Operation::Classical { ref name, .. } if name == "xor_bits"),
        )
        .expect("trailing Classical op preserved");
    assert!(pos_barrier < pos_m0 && pos_barrier < pos_m1);
    assert!(pos_m0 < pos_cl && pos_m1 < pos_cl);
    let pos_latched = ops
        .iter()
        .position(
            |n| matches!(n.operation, Operation::Classical { ref name, .. } if name == "latched"),
        )
        .expect("second trailing Classical op preserved");
    assert!(pos_cl < pos_latched);
}

#[test]
fn test_fast_sabre_preserves_unknown_and_calibrated_durations() {
    let mut b = CircuitBuilder::new("duration_policy");
    let q = b.add_quantum_register("q", 3).unwrap();
    b.rz(q[0], 0.3).unwrap();
    b.rz(q[1], 1.57).unwrap();
    b.cx(q[0], q[2]).unwrap();
    let circuit = b.finish().unwrap();

    // 1. Uncalibrated target must strictly report DurationCost::Unknown (never 0.0 ns)
    let uncal = grid_target(1, 3).unwrap();
    let (_routed_u, rep_u) = SabreBidirectionalRouter::new()
        .route_circuit(&circuit, &uncal, None)
        .unwrap();
    assert_eq!(rep_u.metrics.duration, DurationCost::Unknown);

    // 2. Calibrated target must compute exact total ns matching RoutingMetrics::evaluate
    let cal = make_calibrated_linear(3);
    let (routed_c, rep_c) = SabreBidirectionalRouter::new()
        .route_circuit(&circuit, &cal, None)
        .unwrap();
    let ref_c = RoutingMetrics::evaluate(
        &routed_c,
        &cal,
        &rep_c.layout,
        &rep_c.provenance,
        rep_c.metrics.seed,
        rep_c.metrics.run_duration,
    );
    assert!(matches!(rep_c.metrics.duration, DurationCost::Exact { .. }));
    assert!(rep_c.metrics.is_deterministic_match(&ref_c));
}

#[test]
fn test_weighted_placer_dense_deterministic_and_adjacency_preserving() {
    let mut b = CircuitBuilder::new("placer_edge");
    let q = b.add_quantum_register("q", 4).unwrap();
    for _ in 0..5 {
        b.cx(q[0], q[3]).unwrap();
    }
    b.cx(q[1], q[2]).unwrap();
    let circuit = b.finish().unwrap();
    let target = grid_target(2, 2).unwrap();

    let res1 = place_circuit(&circuit, &target, PlacementStrategy::Weighted).unwrap();
    let res2 = place_circuit(&circuit, &target, PlacementStrategy::Weighted).unwrap();
    assert_eq!(res1.layout, res2.layout);
    assert_eq!(res1.score, res2.score);
    assert_eq!(res1.score.disconnected_pairs, 0);
}
