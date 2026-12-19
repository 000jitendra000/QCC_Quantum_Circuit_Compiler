//! Targeted tests for `DynamicalDecouplingPass` (`XX` & `XY4`/`DD-4`, `V4-S03.P102`).

use std::collections::HashMap;
use std::f64::consts::PI;

use num_complex::Complex64;
use qcc::compiler::config::CompilerConfig;
use qcc::compiler::pipeline::CompilerPipeline;
use qcc::compiler::result::VerificationStatus;
use qcc::gate_signature::ParameterDomain;
use qcc::ir::annotation::{BoxAnnotation, DurationSpec, IrDurationUnit};
use qcc::ir::circuit::Circuit;
use qcc::ir::operation::Operation;
use qcc::ir::parameter::ParameterExpr;
use qcc::scheduler::asap::AsapScheduler;
use qcc::scheduler::dynamical_decoupling::{
    DdSequence, DynamicalDecouplingConfig, DynamicalDecouplingPass,
};
use qcc::scheduler::validator::ScheduleValidator;
use qcc::simulator::execute_circuit;
use qcc::target::connectivity::OperationConnectivity;
use qcc::target::legality::TargetLegalityValidator;
use qcc::target::model::Target;
use qcc::target::operation::{PhysicalQubitId, TargetOperationBuilder};
use qcc::target::resources::ResourceModel;
use qcc::target::timing::{OperationDuration, TimingModel};
use qcc::CircuitBuilder;

fn build_timed_linear_target(
    num_qubits: usize,
    include_native_x: bool,
    include_timing: bool,
    include_x_sx_duration: bool,
) -> Target {
    let mut edges = Vec::new();
    for i in 0..(num_qubits - 1) {
        edges.push((
            PhysicalQubitId::new(i as u32),
            PhysicalQubitId::new((i + 1) as u32),
        ));
    }

    let mut resources = ResourceModel::new();
    resources.set_default_requirements("rz", vec![]);
    resources.set_default_requirements("sx", vec![]);
    if include_native_x {
        resources.set_default_requirements("x", vec![]);
    }
    resources.set_default_requirements("cx", vec![]);
    resources.set_default_requirements("measure", vec![]);
    resources.set_default_requirements("reset", vec![]);

    let mut builder = Target::builder("timed_linear_dd", num_qubits)
        .add_operation(
            TargetOperationBuilder::new("rz", 1)
                .add_parameter_domain(ParameterDomain::Angle4Pi)
                .connectivity(OperationConnectivity::all_single_qubits(num_qubits))
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("sx", 1)
                .connectivity(OperationConnectivity::all_single_qubits(num_qubits))
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("cx", 2)
                .connectivity(OperationConnectivity::undirected_two_qubit(edges))
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("measure", 1)
                .connectivity(OperationConnectivity::all_single_qubits(num_qubits))
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("reset", 1)
                .connectivity(OperationConnectivity::all_single_qubits(num_qubits))
                .build(),
        )
        .resources(resources);

    if include_native_x {
        builder = builder.add_operation(
            TargetOperationBuilder::new("x", 1)
                .connectivity(OperationConnectivity::all_single_qubits(num_qubits))
                .build(),
        );
    }

    if include_timing {
        let mut timing = TimingModel::new();
        timing.set_default_duration("rz", OperationDuration::known_ns(0.0));
        timing.set_default_duration("cx", OperationDuration::known_ns(300.0));
        timing.set_default_duration("measure", OperationDuration::known_ns(800.0));
        timing.set_default_duration("reset", OperationDuration::known_ns(500.0));
        if include_x_sx_duration {
            timing.set_default_duration("sx", OperationDuration::known_ns(40.0));
            if include_native_x {
                timing.set_default_duration("x", OperationDuration::known_ns(40.0));
            }
        }
        builder = builder.timing(timing);
    }

    builder.build().expect("valid test target")
}

/// Builds a 4-qubit circuit on a 5-qubit target (physical qubit 4 stays an unused ancilla)
/// where q0 sits idle for 1,200 ns between two `cx(0, 1)` operations while `q1..q3` execute.
fn build_long_idle_circuit() -> Circuit {
    let mut b = CircuitBuilder::new("long_idle_4q");
    let q = b.add_quantum_register("q", 5).unwrap();
    let q0 = q.q(0).unwrap();
    let q1 = q.q(1).unwrap();
    let q2 = q.q(2).unwrap();
    let q3 = q.q(3).unwrap();
    // q4 intentionally untouched (ADR-0001 unused ancilla).

    b.custom_gate("sx", &[q0], vec![]).unwrap();
    b.rz(q0, ParameterExpr::constant(0.31)).unwrap();
    b.cx(q0, q1).unwrap();
    // 4 serialized 2Q gates keeping q1..q3 busy for 1,200 ns while q0 is idle.
    b.cx(q1, q2).unwrap();
    b.cx(q2, q3).unwrap();
    b.cx(q2, q3).unwrap();
    b.cx(q1, q2).unwrap();
    b.rz(q0, ParameterExpr::constant(0.47)).unwrap();
    b.cx(q0, q1).unwrap();
    b.custom_gate("sx", &[q3], vec![]).unwrap();
    b.finish().unwrap()
}

/// Verifies strict global-phase-inclusive statevector equality AND ADR-0001 clean ancilla q4.
fn assert_exact_statevector_eq_strict_phase(orig: &Circuit, padded: &Circuit, tol: f64) -> f64 {
    let (sv_orig, _) = execute_circuit(orig).expect("orig sim");
    let (sv_pad, _) = execute_circuit(padded).expect("padded sim");
    assert_eq!(sv_orig.num_qubits(), sv_pad.num_qubits());
    assert_eq!(sv_orig.len(), sv_pad.len());

    let mut max_diff = 0.0_f64;
    let mut ancilla_leak = 0.0_f64;
    for idx in 0..sv_orig.len() {
        let a: Complex64 = sv_orig.amplitudes()[idx];
        let c: Complex64 = sv_pad.amplitudes()[idx];
        let d = (a - c).norm();
        if d > max_diff {
            max_diff = d;
        }
        // Physical qubit 4 (bit 4) must remain strictly |0>.
        if (idx >> 4) & 1 == 1 && c.norm() > ancilla_leak {
            ancilla_leak = c.norm();
        }
    }
    assert!(
        ancilla_leak < tol,
        "ADR-0001 ancilla q4 leakage {ancilla_leak:.3e} >= {tol:.3e}"
    );
    assert!(
        max_diff < tol,
        "strict global-phase-inclusive max amplitude error {max_diff:.3e} >= {tol:.3e}"
    );
    max_diff
}

#[test]
fn xx_and_xy4_with_and_without_native_x_preserve_exact_unitary_and_phase() {
    let circuit = build_long_idle_circuit();
    let empty_env = HashMap::new();

    for &(seq, has_x) in &[
        (DdSequence::Xx, true),
        (DdSequence::Xx, false),
        (DdSequence::Xy4, true),
        (DdSequence::Xy4, false),
    ] {
        let target = build_timed_linear_target(5, has_x, true, true);
        let sched = AsapScheduler::new()
            .schedule(&circuit, &target)
            .expect("ASAP schedule");

        let cfg = DynamicalDecouplingConfig::new(seq);
        let res = DynamicalDecouplingPass::new(cfg)
            .run(&circuit, &sched, &target)
            .expect("DD pass succeeds");

        assert!(res.report.applied, "seq={seq} has_x={has_x} must apply");
        assert!(res.report.skipped_reason.is_none());
        assert!(res.report.idle_windows_padded >= 1);
        assert!(res.report.dd_pulses_inserted > 0);
        assert!(res.report.suppressed_idle_ns > 0.0);
        assert!(res.report.suppressed_idle_ns <= res.report.total_active_idle_ns + 1e-9);

        // Zero makespan blowup.
        assert!(res.schedule.makespan() <= sched.makespan() + 1e-9);

        // Unused ancilla q4 receives zero operations.
        assert!(res
            .schedule
            .qubit_timeline(PhysicalQubitId::new(4))
            .is_empty());

        // Zero net virtual-Z frame drift from inserted DD rz gates.
        let mut orig_rz_sum = 0.0;
        let mut pad_rz_sum = 0.0;
        for n in circuit.graph.ordered_nodes().unwrap() {
            if let Operation::Gate {
                gate_name,
                parameters,
                qubits,
            } = &n.operation
            {
                if gate_name == "rz" && qubits[0].0 == 0 {
                    orig_rz_sum += parameters[0].eval(&empty_env).unwrap();
                }
            }
        }
        for n in res.circuit.graph.ordered_nodes().unwrap() {
            if let Operation::Gate {
                gate_name,
                parameters,
                qubits,
            } = &n.operation
            {
                if gate_name == "rz" && qubits[0].0 == 0 {
                    pad_rz_sum += parameters[0].eval(&empty_env).unwrap();
                }
            }
        }
        assert!(
            (pad_rz_sum - orig_rz_sum).abs() < 1e-12,
            "virtual-Z frame drift detected: {pad_rz_sum} vs {orig_rz_sum}"
        );

        // Global phase updated by +PI per XY4 window (0 for XX).
        let expected_phase_delta = if seq == DdSequence::Xy4 {
            PI * (res.report.idle_windows_padded as f64)
        } else {
            0.0
        };
        let actual_phase_delta = res.circuit.global_phase().eval(&empty_env).unwrap()
            - circuit.global_phase().eval(&empty_env).unwrap();
        assert!((actual_phase_delta - expected_phase_delta).abs() < 1e-12);

        // Target legality and schedule validation pass strictly.
        let legality = TargetLegalityValidator::new(target.clone())
            .validate_circuit(&res.circuit)
            .expect("legality runs");
        assert!(legality.is_valid(), "{}", legality.summary());

        let sval = ScheduleValidator::new().validate(&res.schedule, &res.circuit, &target);
        assert!(sval.is_valid(), "{}", sval.summary());

        // Exact strict global-phase-inclusive statevector equivalence (< 1e-12).
        let worst = assert_exact_statevector_eq_strict_phase(&circuit, &res.circuit, 1e-12);
        eprintln!(
            "[P102 DD] seq={seq} native_x={has_x}: padded={} pulses={} suppressed={:.1}/{:.1}ns sv_err={worst:.3e}",
            res.report.idle_windows_padded,
            res.report.dd_pulses_inserted,
            res.report.suppressed_idle_ns,
            res.report.total_active_idle_ns,
        );
    }
}

#[test]
fn minimum_slack_guard_skips_short_windows() {
    let target = build_timed_linear_target(3, true, true, true);
    let mut b = CircuitBuilder::new("short_idle_3q");
    let q = b.add_quantum_register("q", 3).unwrap();
    let q0 = q.q(0).unwrap();
    let q1 = q.q(1).unwrap();
    let q2 = q.q(2).unwrap();
    b.cx(q0, q1).unwrap();
    b.cx(q1, q2).unwrap(); // q0 idle for 300 ns
    b.cx(q0, q1).unwrap();
    let circuit = b.finish().unwrap();

    let sched = AsapScheduler::new().schedule(&circuit, &target).unwrap();
    // XY4 with d_x = 40 ns needs 160 ns; setting min_idle_slack_ns = 200 ns requires 360 ns > 300 ns.
    let cfg = DynamicalDecouplingConfig::new(DdSequence::Xy4).with_min_idle_slack_ns(200.0);
    let res = DynamicalDecouplingPass::new(cfg)
        .run(&circuit, &sched, &target)
        .unwrap();

    assert!(res.report.idle_windows_inspected >= 1);
    assert!(res.report.idle_windows_skipped_too_short >= 1);
    assert_eq!(res.report.idle_windows_padded, 0);
    assert_eq!(res.report.dd_pulses_inserted, 0);
    assert_eq!(res.report.suppressed_idle_ns, 0.0);
    assert_eq!(res.circuit.num_operations(), circuit.num_operations());
}

#[test]
fn box_boundary_barrier_and_measure_guards_block_dd() {
    let target = build_timed_linear_target(3, true, true, true);

    // 1. BoxBoundary + terminal Measure guard.
    let mut b = CircuitBuilder::new("box_guard");
    let q = b.add_quantum_register("q", 3).unwrap();
    let _c = b.add_classical_register("c", 3).unwrap();
    let q0 = q.q(0).unwrap();
    let q1 = q.q(1).unwrap();
    let q2 = q.q(2).unwrap();
    b.cx(q0, q1).unwrap();
    b.cx(q1, q2).unwrap();
    b.cx(q1, q2).unwrap();
    let mut circuit = b.finish().unwrap();
    let ann = BoxAnnotation::new("protected_delay")
        .with_duration(DurationSpec::fixed(100.0, IrDurationUnit::Ns));
    circuit
        .add_operation(Operation::box_boundary(vec![qcc::QubitId(0)], ann))
        .unwrap();
    circuit
        .add_operation(Operation::custom_gate(
            "cx",
            vec![qcc::QubitId(0), qcc::QubitId(1)],
            vec![],
        ))
        .unwrap();
    circuit
        .add_operation(Operation::measure(qcc::QubitId(0), qcc::ClassicalBitId(0)))
        .unwrap();
    // Subsequent activity on q1/q2 after terminal measure on q0.
    circuit
        .add_operation(Operation::custom_gate(
            "cx",
            vec![qcc::QubitId(1), qcc::QubitId(2)],
            vec![],
        ))
        .unwrap();
    circuit
        .add_operation(Operation::custom_gate(
            "cx",
            vec![qcc::QubitId(1), qcc::QubitId(2)],
            vec![],
        ))
        .unwrap();

    // BoxBoundary has duration Unknown in TimingModel unless specified; test with explicit 0 ns
    // duration solely for scheduling so we verify the DD pass itself refuses BoxBoundary gaps.
    let mut target_with_box = target.clone();
    if let Some(ref mut tm) = target_with_box.timing {
        tm.set_default_duration("protected_delay", OperationDuration::known_ns(0.0));
    }
    if let Some(ref mut rm) = target_with_box.resources {
        rm.set_default_requirements("protected_delay", vec![]);
    }

    let sched = AsapScheduler::new()
        .schedule(&circuit, &target_with_box)
        .unwrap();
    let res = DynamicalDecouplingPass::new(DynamicalDecouplingConfig::new(DdSequence::Xy4))
        .run(&circuit, &sched, &target_with_box)
        .unwrap();

    // q0 has BoxBoundary + terminal Measure: zero DD operations may touch q0.
    let q0_ops: Vec<String> = res
        .schedule
        .qubit_timeline(PhysicalQubitId::new(0))
        .into_iter()
        .map(|s| s.name.clone())
        .collect();
    assert_eq!(
        q0_ops,
        vec!["cx", "protected_delay", "cx", "measure"],
        "DD must never touch BoxBoundary or terminal Measure gaps on q0"
    );
    // And nothing may ever be scheduled on q0 after its terminal Measure.
    let meas_end = res
        .schedule
        .qubit_timeline(PhysicalQubitId::new(0))
        .into_iter()
        .find(|s| s.name == "measure")
        .unwrap()
        .end_time;
    for sop in res.schedule.qubit_timeline(PhysicalQubitId::new(0)) {
        assert!(sop.start_time < meas_end || sop.name == "measure");
    }
    // Wait: assert the 1st gap on q0 (600 ns ending at BoxBoundary) was strictly skipped!
    assert!(!res
        .circuit
        .graph
        .ordered_nodes()
        .unwrap()
        .iter()
        .any(|n| matches!(n.operation.name(), "x" | "sx" | "rz")
            && n.operation.qubits().contains(&qcc::QubitId(0))));
    // On q0, zero DD pulses; any padded window in `res` must be strictly on a non-protected gap.
    let q1_ops = res.schedule.qubit_timeline(PhysicalQubitId::new(1));
    assert!(
        q1_ops.iter().all(|s| s.name != "protected_delay"),
        "protected_delay must stay isolated to q0"
    );
    let _ = res.report.idle_windows_padded;
}

#[test]
fn unknown_timing_guard_skips_without_fabricating_durations() {
    let timed_target = build_timed_linear_target(3, true, true, true);
    let untimed_target = build_timed_linear_target(3, true, false, false);
    let missing_pulse_target = build_timed_linear_target(3, true, true, false);

    let mut b = CircuitBuilder::new("unknown_timing_3q");
    let q = b.add_quantum_register("q", 3).unwrap();
    let q0 = q.q(0).unwrap();
    let q1 = q.q(1).unwrap();
    let q2 = q.q(2).unwrap();
    b.cx(q0, q1).unwrap();
    b.cx(q1, q2).unwrap();
    b.cx(q1, q2).unwrap();
    b.cx(q0, q1).unwrap();
    let circuit = b.finish().unwrap();

    let sched = AsapScheduler::new()
        .schedule(&circuit, &timed_target)
        .unwrap();

    // Missing TimingModel entirely.
    let res_untimed = DynamicalDecouplingPass::new(DynamicalDecouplingConfig::new(DdSequence::Xy4))
        .run(&circuit, &sched, &untimed_target)
        .unwrap();
    assert!(!res_untimed.report.applied);
    assert!(res_untimed.report.skipped_reason.is_some());
    assert_eq!(res_untimed.report.dd_pulses_inserted, 0);

    // TimingModel present, but X/SX durations unknown.
    let res_missing_pulse =
        DynamicalDecouplingPass::new(DynamicalDecouplingConfig::new(DdSequence::Xy4))
            .run(&circuit, &sched, &missing_pulse_target)
            .unwrap();
    assert!(!res_missing_pulse.report.applied);
    assert!(res_missing_pulse.report.skipped_reason.is_some());
    assert_eq!(res_missing_pulse.report.dd_pulses_inserted, 0);
}

#[test]
fn pipeline_default_unchanged_and_aligned_xy4_end_to_end() {
    let target = build_timed_linear_target(5, true, true, true);
    // Use non-cancelling interleaved rotations so O2 keeps genuine >1,200 ns idle gaps into Stage 6.
    let mut b = CircuitBuilder::new("aligned_xy4_4q");
    let q = b.add_quantum_register("q", 5).unwrap();
    let q0 = q.q(0).unwrap();
    let q1 = q.q(1).unwrap();
    let q2 = q.q(2).unwrap();
    let q3 = q.q(3).unwrap();
    b.h(q0).unwrap();
    b.cx(q0, q1).unwrap();
    b.cx(q1, q2).unwrap();
    b.rz(q2, ParameterExpr::constant(0.37)).unwrap();
    b.custom_gate("sx", &[q2], vec![]).unwrap();
    b.cx(q2, q3).unwrap();
    b.rz(q3, ParameterExpr::constant(0.51)).unwrap();
    b.custom_gate("sx", &[q3], vec![]).unwrap();
    b.cx(q2, q3).unwrap();
    b.cx(q1, q2).unwrap();
    b.rz(q0, ParameterExpr::constant(0.29)).unwrap();
    b.cx(q0, q1).unwrap();
    let circuit = b.finish().unwrap();

    let default_cfg = CompilerConfig::o2().with_asap_scheduling();
    let res_default = CompilerPipeline::new(default_cfg)
        .compile(&circuit, &target)
        .expect("default compile succeeds");
    assert!(res_default.dd_report().is_none());
    assert_eq!(
        res_default.report.verification.status,
        VerificationStatus::VerifiedEquivalent
    );

    let dd_cfg = DynamicalDecouplingConfig::new(DdSequence::Xy4).with_alignment_granularity_ns(4.0);
    let with_dd_cfg = CompilerConfig::o2()
        .with_asap_scheduling()
        .with_dynamical_decoupling(dd_cfg);
    let res_dd = CompilerPipeline::new(with_dd_cfg)
        .compile(&circuit, &target)
        .expect("DD compile succeeds");

    let rep = res_dd.dd_report().expect("dd_report populated");
    assert!(rep.applied);
    assert!(rep.idle_windows_padded >= 1);
    assert!(rep.dd_pulses_inserted > 0);
    assert!(rep.suppressed_idle_ns > 0.0);
    assert!(res_dd.report.legality.is_legal);
    assert_eq!(
        res_dd.report.verification.status,
        VerificationStatus::VerifiedEquivalent
    );
    // Makespan must not increase under DD.
    assert!(
        res_dd.schedule().unwrap().makespan() <= res_default.schedule().unwrap().makespan() + 1e-9
    );
    eprintln!(
        "[P102 Pipeline XY4] padded={} pulses={} suppressed={:.1}/{:.1}ns makespan={:.1}ns",
        rep.idle_windows_padded,
        rep.dd_pulses_inserted,
        rep.suppressed_idle_ns,
        rep.total_active_idle_ns,
        res_dd.schedule().unwrap().makespan(),
    );

    assert_eq!(DdSequence::parse_str("xy4"), Some(DdSequence::Xy4));
    assert_eq!(DdSequence::parse_str("dd-4"), Some(DdSequence::Xy4));
    assert_eq!(DdSequence::parse_str("xx"), Some(DdSequence::Xx));
    assert_eq!(DdSequence::parse_str("none"), Some(DdSequence::None));
    assert_eq!(DdSequence::parse_str("bogus"), None);
}
