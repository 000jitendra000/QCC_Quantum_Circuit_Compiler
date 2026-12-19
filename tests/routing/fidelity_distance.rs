use std::collections::BTreeMap;
use std::time::Instant;

use qcc::backend::openqasm::{GlobalPhasePolicy, MeasurementSyntax};
use qcc::compiler::{
    CompilationManifest, CompilerConfig, CompilerPipeline, ManifestBuildContext, ManifestInputKind,
    ManifestOutputDestination, ManifestOutputFormat, RouterChoice, SchedulerChoice,
};
use qcc::ir::{Circuit, ClassicalBitId, Operation, QubitId};
use qcc::quantum::gate::Gate;
use qcc::routing::fidelity::AnalyticalFidelityEstimator;
use qcc::routing::placement::distance::{
    FidelityDistanceError, LogInfidelityDistanceMatrix, TopologyDistances,
};
use qcc::routing::BaselineRouterConfig;
use qcc::scheduler::{AsapScheduler, ScheduleConfig};
use qcc::target::{
    heavy_hex_156, heavy_hex_156_coupling, MetricKind, OperationConnectivity, OperationDuration,
    PhysicalQubitId, Provenance, QubitCalibration, ResourceModel, Target, TargetCalibration,
    TargetOperationBuilder, TimingModel, TupleCalibration,
};

fn build_uniform_ring_target(n: usize, eps_2q: f64) -> Target {
    let mut edges = Vec::new();
    for i in 0..n {
        let j = (i + 1) % n;
        edges.push((
            PhysicalQubitId::new(i as u32),
            PhysicalQubitId::new(j as u32),
        ));
    }
    let mut cal = TargetCalibration::new();
    for &(u, v) in &edges {
        cal.set_tuple("cx", [u, v], TupleCalibration::new().with_error(eps_2q));
        cal.set_tuple("cx", [v, u], TupleCalibration::new().with_error(eps_2q));
    }
    Target::builder("uniform_ring", n)
        .add_operation(
            TargetOperationBuilder::new("rz", 1)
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

fn build_calibrated_line_target(n: usize) -> Target {
    let mut edges = Vec::new();
    for i in 0..n.saturating_sub(1) {
        edges.push((
            PhysicalQubitId::new(i as u32),
            PhysicalQubitId::new((i + 1) as u32),
        ));
    }
    let prov = Provenance::new("synthetic_rb").with_timestamp("2026-12-19T06:00:00Z");
    let mut cal = TargetCalibration::new();
    for q in 0..n as u32 {
        let p = PhysicalQubitId::new(q);
        cal.set_qubit(
            p,
            QubitCalibration {
                t1: Some(150.0),
                t2: Some(100.0), // 100 us = 100_000 ns
                readout_error: Some(0.01),
                readout_duration: Some(500.0),
                frequency: Some(5.1),
                provenance: Some(prov.clone()),
                metric_kind: Some(MetricKind::Measured),
            },
        );
        cal.set_tuple(
            "rz",
            [p],
            TupleCalibration::new()
                .with_duration(0.0)
                .with_error(0.0)
                .with_provenance(prov.clone())
                .with_metric_kind(MetricKind::Measured),
        );
        cal.set_tuple(
            "sx",
            [p],
            TupleCalibration::new()
                .with_duration(40.0)
                .with_error(0.0005)
                .with_provenance(prov.clone())
                .with_metric_kind(MetricKind::Measured),
        );
        cal.set_tuple(
            "measure",
            [p],
            TupleCalibration::new()
                .with_duration(500.0)
                .with_error(0.01)
                .with_provenance(prov.clone())
                .with_metric_kind(MetricKind::Measured),
        );
    }
    for &(u, v) in &edges {
        cal.set_tuple(
            "cx",
            [u, v],
            TupleCalibration::new()
                .with_duration(300.0)
                .with_error(0.008)
                .with_provenance(prov.clone())
                .with_metric_kind(MetricKind::Measured),
        );
        cal.set_tuple(
            "cx",
            [v, u],
            TupleCalibration::new()
                .with_duration(300.0)
                .with_error(0.008)
                .with_provenance(prov.clone())
                .with_metric_kind(MetricKind::Measured),
        );
    }

    let mut timing = TimingModel::new();
    timing.clock_period_ns = Some(1.0);
    timing.set_default_duration("rz", OperationDuration::known_ns(0.0));
    timing.set_default_duration("sx", OperationDuration::known_ns(40.0));
    timing.set_default_duration("cx", OperationDuration::known_ns(300.0));
    timing.set_default_duration("measure", OperationDuration::known_ns(500.0));

    let mut resources = ResourceModel::new();
    resources.set_default_requirements("rz", vec![]);
    resources.set_default_requirements("sx", vec![]);
    resources.set_default_requirements("cx", vec![]);
    resources.set_default_requirements("measure", vec![]);

    Target::builder("calibrated_line", n)
        .add_operation(
            TargetOperationBuilder::new("rz", 1)
                .add_parameter_domain(qcc::gate_signature::ParameterDomain::Angle4Pi)
                .connectivity(OperationConnectivity::all_single_qubits(n))
                .duration(0.0)
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("sx", 1)
                .connectivity(OperationConnectivity::all_single_qubits(n))
                .duration(40.0)
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("cx", 2)
                .connectivity(OperationConnectivity::undirected_two_qubit(edges))
                .duration(300.0)
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("measure", 1)
                .connectivity(OperationConnectivity::all_single_qubits(n))
                .duration(500.0)
                .build(),
        )
        .calibration(cal)
        .timing(timing)
        .resources(resources)
        .build()
        .unwrap()
}

#[test]
fn test_uniform_error_proportional_to_bfs_hops() {
    let eps = 0.01_f64;
    let target = build_uniform_ring_target(8, eps);
    let log_mat = LogInfidelityDistanceMatrix::compute(&target).unwrap();
    let bfs_mat = TopologyDistances::from_coupling_graph(&target.combined_coupling_graph());
    let unit_w = -3.0 * (1.0 - eps).ln();

    let mut worst_diff = 0.0_f64;
    for u in 0..8u32 {
        for v in 0..8u32 {
            let pu = PhysicalQubitId::new(u);
            let pv = PhysicalQubitId::new(v);
            let d_bfs = bfs_mat.distance(pu, pv).unwrap() as f64;
            let expected = unit_w * d_bfs;
            let actual = log_mat.distance(pu, pv);
            let diff = (actual - expected).abs();
            worst_diff = worst_diff.max(diff);
            assert!(
                diff < 1e-12,
                "pair ({u}, {v}): expected {expected}, got {actual}, diff={diff:.3e}"
            );
            assert_eq!(log_mat.path_hops(pu, pv), Some(d_bfs as usize));
        }
    }
    println!("[P099] uniform_error_ring8 worst_diff={worst_diff:.3e}");
}

#[test]
fn test_hot_coupler_detour_preferred() {
    let edges = vec![
        (PhysicalQubitId::new(0), PhysicalQubitId::new(1)),
        (PhysicalQubitId::new(0), PhysicalQubitId::new(2)),
        (PhysicalQubitId::new(2), PhysicalQubitId::new(1)),
    ];
    let mut cal = TargetCalibration::new();
    // Direct hot coupler: 8% error
    cal.set_tuple(
        "cx",
        [PhysicalQubitId::new(0), PhysicalQubitId::new(1)],
        TupleCalibration::new().with_error(0.08),
    );
    cal.set_tuple(
        "cx",
        [PhysicalQubitId::new(1), PhysicalQubitId::new(0)],
        TupleCalibration::new().with_error(0.08),
    );
    // Clean 2-hop detour: 0.5% error per hop
    for (u, v) in [(0, 2), (2, 0), (2, 1), (1, 2)] {
        cal.set_tuple(
            "cx",
            [PhysicalQubitId::new(u), PhysicalQubitId::new(v)],
            TupleCalibration::new().with_error(0.005),
        );
    }
    let target = Target::builder("triangle_hot", 3)
        .add_operation(
            TargetOperationBuilder::new("cx", 2)
                .connectivity(OperationConnectivity::undirected_two_qubit(edges))
                .build(),
        )
        .calibration(cal)
        .build()
        .unwrap();

    let mat = LogInfidelityDistanceMatrix::compute(&target).unwrap();
    let d_direct = -3.0 * (1.0_f64 - 0.08).ln();
    let d_detour = -6.0 * (1.0_f64 - 0.005).ln();
    let actual = mat.distance(PhysicalQubitId::new(0), PhysicalQubitId::new(1));
    assert!(d_detour < d_direct);
    assert!((actual - d_detour).abs() < 1e-12);
    assert_eq!(
        mat.path_hops(PhysicalQubitId::new(0), PhysicalQubitId::new(1)),
        Some(2)
    );
    println!(
        "[P099] hot_coupler_detour direct={d_direct:.6} detour={d_detour:.6} chosen={actual:.6} hops=2"
    );
}

#[test]
fn test_unusable_edges_and_uncalibrated_target_fail_closed() {
    // Uncalibrated preset returns MissingCalibration
    let uncal = heavy_hex_156();
    assert!(matches!(
        LogInfidelityDistanceMatrix::compute(&uncal),
        Err(FidelityDistanceError::MissingCalibration { .. })
    ));

    // Edge with eps = 1.0 and missing edge error are unusable (INFINITY)
    let edges = vec![
        (PhysicalQubitId::new(0), PhysicalQubitId::new(1)),
        (PhysicalQubitId::new(1), PhysicalQubitId::new(2)),
    ];
    let mut cal = TargetCalibration::new();
    cal.set_tuple(
        "cx",
        [PhysicalQubitId::new(0), PhysicalQubitId::new(1)],
        TupleCalibration::new().with_error(1.0),
    );
    // (1, 2) intentionally missing
    let target = Target::builder("broken_line", 3)
        .add_operation(
            TargetOperationBuilder::new("cx", 2)
                .connectivity(OperationConnectivity::undirected_two_qubit(edges))
                .build(),
        )
        .calibration(cal)
        .build()
        .unwrap();

    let mat = LogInfidelityDistanceMatrix::compute(&target).unwrap();
    assert_eq!(mat.usable_edges(), 0);
    assert_eq!(mat.unusable_edges(), 2);
    assert!(mat
        .distance(PhysicalQubitId::new(0), PhysicalQubitId::new(1))
        .is_infinite());
    assert_eq!(
        mat.distance_opt(PhysicalQubitId::new(0), PhysicalQubitId::new(2)),
        None
    );
    assert_eq!(
        mat.path_hops(PhysicalQubitId::new(1), PhysicalQubitId::new(2)),
        None
    );
    assert_eq!(
        mat.distance(PhysicalQubitId::new(0), PhysicalQubitId::new(0)),
        0.0
    );
}

#[test]
fn test_analytical_fidelity_exact_and_missing_propagation() {
    let target = build_calibrated_line_target(2);
    let mut circuit = Circuit::new("bell_meas");
    circuit.add_quantum_register("q", 2).unwrap();
    circuit.add_classical_register("c", 2).unwrap();
    circuit
        .add_operation(Operation::custom_gate("sx", vec![QubitId(0)], vec![]))
        .unwrap();
    circuit
        .add_operation(Operation::gate(&Gate::CX, vec![QubitId(0), QubitId(1)]))
        .unwrap();
    circuit
        .add_operation(Operation::measure(QubitId(0), ClassicalBitId(0)))
        .unwrap();
    circuit
        .add_operation(Operation::measure(QubitId(1), ClassicalBitId(1)))
        .unwrap();

    let sched = AsapScheduler::new().schedule(&circuit, &target).unwrap();
    let est = AnalyticalFidelityEstimator::estimate(&circuit, &target, Some(&sched));

    // Hand-calculated:
    // sx(q0): dur=40ns, err=0.0005
    // cx(q0,q1): dur=300ns, err=0.008 (starts at 40ns, ends at 340ns)
    // measure(q0), measure(q1): dur=500ns, ro_err=0.01 each (starts at 340ns, ends at 840ns)
    // makespan = 840ns; busy(q0)=840ns (idle=0ns); busy(q1)=800ns (idle=40ns)
    // T2 = 100 us = 100_000 ns
    let expected_gate = (1.0 - 0.0005) * (1.0 - 0.008);
    let expected_ro = (1.0 - 0.01) * (1.0 - 0.01);
    let expected_dec = (-40.0_f64 / 100_000.0).exp();
    let expected_total = expected_gate * expected_ro * expected_dec;

    assert!(est.is_measured_only);
    assert!(est.missing_reasons.is_empty());
    assert!((est.gate_fidelity.unwrap() - expected_gate).abs() < 1e-12);
    assert!((est.readout_fidelity.unwrap() - expected_ro).abs() < 1e-12);
    assert!((est.decoherence_fidelity.unwrap() - expected_dec).abs() < 1e-12);
    let total_diff = (est.total.unwrap() - expected_total).abs();
    assert!(total_diff < 1e-12, "diff={total_diff:.3e}");
    println!(
        "[P099] analytical_f_est expected={expected_total:.12} actual={:.12} diff={total_diff:.3e}",
        est.total.unwrap()
    );

    // Without schedule -> decoherence and total must be None (never 1.0)
    let est_no_sched = AnalyticalFidelityEstimator::estimate(&circuit, &target, None);
    assert_eq!(est_no_sched.decoherence_fidelity, None);
    assert_eq!(est_no_sched.total, None);
    assert!(!est_no_sched.missing_reasons.is_empty());

    // Uncalibrated target -> all None with non-empty missing_reasons
    let uncal = heavy_hex_156();
    let est_uncal = AnalyticalFidelityEstimator::estimate(&circuit, &uncal, None);
    assert_eq!(est_uncal.total, None);
    assert_eq!(est_uncal.gate_fidelity, None);
    assert!(!est_uncal.missing_reasons.is_empty());
}

#[test]
fn test_pipeline_and_manifest_propagate_estimated_fidelity() {
    let mut circuit = Circuit::new("cal_manifest");
    circuit.add_quantum_register("q", 2).unwrap();
    circuit.add_classical_register("c", 2).unwrap();
    circuit
        .add_operation(Operation::custom_gate("sx", vec![QubitId(0)], vec![]))
        .unwrap();
    circuit
        .add_operation(Operation::gate(&Gate::CX, vec![QubitId(0), QubitId(1)]))
        .unwrap();
    circuit
        .add_operation(Operation::measure(QubitId(0), ClassicalBitId(0)))
        .unwrap();
    circuit
        .add_operation(Operation::measure(QubitId(1), ClassicalBitId(1)))
        .unwrap();

    let cal_target = build_calibrated_line_target(2);
    let mut config = CompilerConfig {
        router: RouterChoice::Baseline(BaselineRouterConfig {
            verify_equivalence: false,
            ..Default::default()
        }),
        scheduler: SchedulerChoice::Asap(ScheduleConfig::default()),
        ..Default::default()
    };
    config.verification.enabled = false;
    let res = CompilerPipeline::new(config.clone())
        .compile(&circuit, &cal_target)
        .unwrap();
    let f = res
        .estimated_fidelity()
        .expect("calibrated scheduled compile must populate estimated_fidelity");
    assert!(f > 0.0 && f <= 1.0);
    assert_eq!(res.report.metrics.estimated_fidelity, Some(f));
    assert_eq!(res.report.routing.metrics.estimated_fidelity, Some(f));

    let ctx = ManifestBuildContext {
        input_kind: ManifestInputKind::Stdin,
        input_path: None,
        cli_target_spec: Some("calibrated_line".to_string()),
        format: ManifestOutputFormat::OpenQasm,
        output_destination: ManifestOutputDestination::Stdout,
        output_path: None,
        emitted_text: "OPENQASM 3.0;\n",
        global_phase_policy: GlobalPhasePolicy::default(),
        measurement_syntax: MeasurementSyntax::default(),
        parameter_bindings: BTreeMap::new(),
    };
    let manifest = CompilationManifest::from_compilation_result(&res, &ctx);
    assert_eq!(manifest.estimated_fidelity, Some(f));
    let json = manifest.to_json().unwrap();
    assert!(json.contains("\"estimated_fidelity\""));

    // Uncalibrated target must stay None and omit field from manifest JSON
    let mut uncal_target = build_calibrated_line_target(2);
    uncal_target.calibration = None;
    let mut uncal_cfg = CompilerConfig {
        router: RouterChoice::Baseline(BaselineRouterConfig {
            verify_equivalence: false,
            ..Default::default()
        }),
        ..Default::default()
    };
    uncal_cfg.verification.enabled = false;
    let uncal_res = CompilerPipeline::new(uncal_cfg)
        .compile(&circuit, &uncal_target)
        .unwrap();
    assert_eq!(uncal_res.estimated_fidelity(), None);
    let uncal_manifest = CompilationManifest::from_compilation_result(&uncal_res, &ctx);
    assert_eq!(uncal_manifest.estimated_fidelity, None);
    let uncal_json = uncal_manifest.to_json().unwrap();
    assert!(!uncal_json.contains("\"estimated_fidelity\""));
}

#[test]
fn test_heavy_hex_156_log_infidelity_dijkstra_speed() {
    let coupling = heavy_hex_156_coupling();
    let n = coupling.num_qubits;
    assert_eq!(n, 156);
    let mut cal = TargetCalibration::new();
    for (idx, &(u, v)) in coupling.edges.iter().enumerate() {
        let eps = 0.002 + ((idx % 17) as f64) * 0.0004;
        cal.set_tuple("cz", [u, v], TupleCalibration::new().with_error(eps));
        cal.set_tuple("cz", [v, u], TupleCalibration::new().with_error(eps));
    }
    let target = Target::builder("heavy_hex_156_cal", n)
        .add_operation(
            TargetOperationBuilder::new("cz", 2)
                .connectivity(OperationConnectivity::undirected_two_qubit(
                    coupling.edges.clone(),
                ))
                .build(),
        )
        .calibration(cal)
        .build()
        .unwrap();

    // Warmup
    let mat = LogInfidelityDistanceMatrix::compute(&target).unwrap();
    // heavy_hex_156_coupling() stores 176 undirected edges as 352 directed pairs
    assert_eq!(mat.usable_edges(), 176);
    assert_eq!(mat.unusable_edges(), 0);
    assert!(mat
        .distance(PhysicalQubitId::new(0), PhysicalQubitId::new(155))
        .is_finite());

    let trials = 20;
    let mut times_ms = Vec::with_capacity(trials);
    for _ in 0..trials {
        let t0 = Instant::now();
        let m = LogInfidelityDistanceMatrix::compute(&target).unwrap();
        let dt = t0.elapsed().as_secs_f64() * 1000.0;
        std::hint::black_box(m.distance(PhysicalQubitId::new(0), PhysicalQubitId::new(155)));
        times_ms.push(dt);
    }
    times_ms.sort_by(|a, b| a.total_cmp(b));
    let med_ms = times_ms[trials / 2];
    let min_ms = times_ms[0];
    println!(
        "[P099] heavy_hex_156 all-pairs Dijkstra: min={min_ms:.3} ms ({:.1} us) med={med_ms:.3} ms ({:.1} us) over {trials} trials",
        min_ms * 1000.0,
        med_ms * 1000.0
    );
    #[cfg(not(debug_assertions))]
    assert!(
        med_ms < 1.0,
        "expected < 1.0 ms release Dijkstra on 156q, got med={med_ms:.3} ms (min={min_ms:.3} ms)"
    );
}
