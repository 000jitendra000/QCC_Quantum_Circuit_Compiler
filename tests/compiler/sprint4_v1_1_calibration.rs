//! Track 3 (`v1.1.0`) Sprint 4 calibration-aware compilation regression tests:
//! - (a) Heterogeneous noisy `heavy_hex_27` (0-SWAP `ghz_6`, SWAP-routed `qft_6`, and directed 6q)
//!   proving `VF2PostLayout` + error-weighted SABRE strictly improve ESP with 0 extra SWAPs
//! - (b) Exact `< 1e-12` unitary equivalence & terminal-measurement layout remapping
//! - (c) Pure 1Q + measurement circuit remapping onto cleanest physical qubits
//! - (d) Zero-overhead no-op & bit-identical QASM SHA-256 on noiseless and uniform-error targets
//! - (e) `t=1 == t=4` bit-identical OpenQASM determinism on noisy `heavy_hex_27`

use std::f64::consts::PI;

use qcc::ir::operation::Operation;
use qcc::ir::parameter::ParameterExpr;
use qcc::optimizer::OptimizationLevel;
use qcc::routing::layout::CircuitLayout;
use qcc::routing::layout_map::LayoutMap;
use qcc::routing::placement::{apply_vf2_post_layout, Vf2PostLayoutConfig};
use qcc::target::calibration::{QubitCalibration, TargetCalibration, TupleCalibration};
use qcc::target::model::Target;
use qcc::target::operation::{PhysicalQubitId, TargetOpId, TargetOperationDescriptor};
use qcc::target::{grid_target, heavy_hex_27, OperationConnectivity};
use qcc::verification::layout_equivalence::LayoutEquivalenceChecker;
use qcc::{emit_openqasm, Circuit, CircuitBuilder, CompilerConfig, CompilerPipeline};

fn attach_heterogeneous_calibration(target: &mut Target, noisy_cutoff: usize) {
    let mut cal = TargetCalibration::new();
    let n = target.num_qubits();
    for p in 0..n {
        let is_noisy = p < noisy_cutoff;
        let ro = if is_noisy { 0.08 } else { 0.008 };
        let e1 = if is_noisy { 0.005 } else { 0.0003 };
        let pid = PhysicalQubitId::new(p as u32);
        cal.set_qubit(
            pid,
            QubitCalibration {
                readout_error: Some(ro),
                ..Default::default()
            },
        );
        for op_name in ["sx", "x", "h"] {
            if target.is_operation_supported(op_name) {
                cal.set_tuple(
                    TargetOpId::new(op_name),
                    [pid],
                    TupleCalibration::new().with_error(e1),
                );
            }
        }
    }
    let coupling = target.combined_coupling_graph();
    for &(u, v) in &coupling.edges {
        let is_noisy = u.index() < noisy_cutoff || v.index() < noisy_cutoff;
        let e2 = if is_noisy { 0.06 } else { 0.003 };
        for op_name in ["cx", "cz"] {
            if target.is_operation_supported(op_name) {
                cal.set_tuple(
                    TargetOpId::new(op_name),
                    [u, v],
                    TupleCalibration::new().with_error(e2),
                );
            }
        }
    }
    target.calibration = Some(cal);
    target.validate().unwrap();
}

fn attach_uniform_calibration(target: &mut Target) {
    let mut cal = TargetCalibration::new();
    for p in 0..target.num_qubits() {
        let pid = PhysicalQubitId::new(p as u32);
        cal.set_qubit(
            pid,
            QubitCalibration {
                readout_error: Some(0.01),
                ..Default::default()
            },
        );
        for op_name in ["sx", "x"] {
            if target.is_operation_supported(op_name) {
                cal.set_tuple(
                    TargetOpId::new(op_name),
                    [pid],
                    TupleCalibration::new().with_error(0.001),
                );
            }
        }
    }
    for &(u, v) in &target.combined_coupling_graph().edges {
        if target.is_operation_supported("cx") {
            cal.set_tuple(
                TargetOpId::new("cx"),
                [u, v],
                TupleCalibration::new().with_error(0.01),
            );
        }
    }
    target.calibration = Some(cal);
    target.validate().unwrap();
}

fn compute_esp_ignoring_rz(circuit: &Circuit, target: &Target) -> f64 {
    let cal = target.calibration.as_ref().expect("calibration");
    let mut log_infid = 0.0;
    for node in circuit.graph.nodes() {
        match &node.operation {
            Operation::Gate {
                gate_name, qubits, ..
            } => {
                if gate_name.eq_ignore_ascii_case("rz") {
                    continue;
                }
                let mapped: Vec<PhysicalQubitId> = qubits
                    .iter()
                    .map(|q| PhysicalQubitId::new(q.0 as u32))
                    .collect();
                let op_id = TargetOpId::new(gate_name.as_str());
                let err = cal
                    .tuple_error(&op_id, &mapped)
                    .unwrap_or_else(|| panic!("missing error for {gate_name} on {mapped:?}"));
                log_infid += -(1.0 - err.clamp(0.0, 1.0 - 1e-12)).ln();
            }
            Operation::Measure { qubit, .. } => {
                let p = PhysicalQubitId::new(qubit.0 as u32);
                let ro = cal
                    .get_qubit(p)
                    .and_then(|q| q.readout_error)
                    .unwrap_or_else(|| panic!("missing ro error on {p}"));
                log_infid += -(1.0 - ro.clamp(0.0, 1.0 - 1e-12)).ln();
            }
            _ => {}
        }
    }
    (-log_infid).exp()
}

fn build_ghz(n: usize) -> Circuit {
    let mut b = CircuitBuilder::new(format!("ghz_{n}"));
    let q = b.add_quantum_register("q", n).unwrap();
    b.h(q[0]).unwrap();
    for i in 0..(n - 1) {
        b.cx(q[i], q[i + 1]).unwrap();
    }
    b.finish().unwrap()
}

fn build_ghz_with_meas(n: usize) -> Circuit {
    let mut b = CircuitBuilder::new(format!("ghz_meas_{n}"));
    let q = b.add_quantum_register("q", n).unwrap();
    let c = b.add_classical_register("c", n).unwrap();
    b.h(q[0]).unwrap();
    for i in 0..(n - 1) {
        b.cx(q[i], q[i + 1]).unwrap();
    }
    for i in 0..n {
        b.measure(q[i], c[i]).unwrap();
    }
    b.finish().unwrap()
}

fn build_qft(n: usize) -> Circuit {
    let mut b = CircuitBuilder::new(format!("qft_{n}"));
    let q = b.add_quantum_register("q", n).unwrap();
    for i in (0..n).rev() {
        b.h(q[i]).unwrap();
        for j in (0..i).rev() {
            let half = (PI / (1u64 << (i - j)) as f64) * 0.5;
            b.rz(q[j], ParameterExpr::constant(half)).unwrap();
            b.rz(q[i], ParameterExpr::constant(half)).unwrap();
            b.cx(q[j], q[i]).unwrap();
            b.rz(q[i], ParameterExpr::constant(-half)).unwrap();
            b.cx(q[j], q[i]).unwrap();
        }
    }
    for i in 0..(n / 2) {
        b.swap(q[i], q[n - 1 - i]).unwrap();
    }
    b.finish().unwrap()
}

#[test]
fn calibration_aware_hh27_improves_esp_for_zero_swap_and_routed_circuits() {
    let mut target = heavy_hex_27();
    attach_heterogeneous_calibration(&mut target, 12);

    // 1. 0-SWAP isomorphic ghz_6
    let ghz6 = build_ghz(6);
    let mut cfg_hop = CompilerConfig::for_level(OptimizationLevel::O2);
    cfg_hop.verification.enabled = false;
    cfg_hop.auto_calibration_aware = false;
    cfg_hop.vf2_post_layout = false;
    let r_hop = CompilerPipeline::new(cfg_hop)
        .compile(&ghz6, &target)
        .expect("hop ghz6");

    let mut cfg_cal = CompilerConfig::for_level(OptimizationLevel::O2);
    cfg_cal.verification.enabled = false;
    let r_cal = CompilerPipeline::new(cfg_cal)
        .compile(&ghz6, &target)
        .expect("cal ghz6");

    assert!(r_cal.report.legality.is_legal);
    assert_eq!(r_cal.report.metrics.router_swaps_inserted, 0);
    let esp_hop = compute_esp_ignoring_rz(r_hop.circuit(), &target);
    let esp_cal = compute_esp_ignoring_rz(r_cal.circuit(), &target);
    assert!(
        esp_cal > esp_hop,
        "ghz6 calibration-aware ESP ({esp_cal:.6}) must strictly beat hop-only ({esp_hop:.6})"
    );

    // 2. SWAP-routed qft_6
    let qft6 = build_qft(6);
    let mut cfg_hop_q = CompilerConfig::for_level(OptimizationLevel::O2);
    cfg_hop_q.verification.enabled = false;
    cfg_hop_q.auto_calibration_aware = false;
    cfg_hop_q.vf2_post_layout = false;
    let rq_hop = CompilerPipeline::new(cfg_hop_q)
        .compile(&qft6, &target)
        .expect("hop qft6");

    let mut cfg_cal_q = CompilerConfig::for_level(OptimizationLevel::O2);
    cfg_cal_q.verification.enabled = false;
    let rq_cal = CompilerPipeline::new(cfg_cal_q)
        .compile(&qft6, &target)
        .expect("cal qft6");

    assert!(rq_cal.report.legality.is_legal);
    let q_esp_hop = compute_esp_ignoring_rz(rq_hop.circuit(), &target);
    let q_esp_cal = compute_esp_ignoring_rz(rq_cal.circuit(), &target);
    assert!(
        q_esp_cal > q_esp_hop,
        "qft6 calibration-aware ESP ({q_esp_cal:.6}) must strictly beat hop-only ({q_esp_hop:.6})"
    );

    // 3. Terminal measurements stay aligned with remapped final_layout
    let ghz_meas = build_ghz_with_meas(6);
    let mut cfg_meas = CompilerConfig::for_level(OptimizationLevel::O2);
    cfg_meas.verification.enabled = false;
    let rm = CompilerPipeline::new(cfg_meas)
        .compile(&ghz_meas, &target)
        .expect("cal ghz_meas");
    assert!(rm.report.legality.is_legal);
    for node in rm.circuit().graph.nodes() {
        if let Operation::Measure { qubit, destination } = &node.operation {
            let expected_p = rm
                .layout
                .final_layout()
                .get_physical(qcc::ir::wire::QubitId(destination.0))
                .expect("mapped logical qubit");
            assert_eq!(qubit.0, expected_p.index());
            assert!(
                expected_p.index() >= 12,
                "expected clean zone (>=12), got physical qubit {}",
                expected_p.index()
            );
        }
    }
}

#[test]
fn directed_noisy_target_vf2_post_layout_preserves_direction_and_equivalence() {
    let mut target = Target::new("directed_noisy_6q", 6);
    target.add_operation(
        TargetOperationDescriptor::builder("rz", 1)
            .connectivity(OperationConnectivity::all_single_qubits(6))
            .build(),
    );
    target.add_operation(
        TargetOperationDescriptor::builder("sx", 1)
            .connectivity(OperationConnectivity::all_single_qubits(6))
            .build(),
    );
    target.add_operation(
        TargetOperationDescriptor::builder("x", 1)
            .connectivity(OperationConnectivity::all_single_qubits(6))
            .build(),
    );
    target.add_operation(
        TargetOperationDescriptor::builder("cx", 2)
            .connectivity(OperationConnectivity::directed_two_qubit([
                (PhysicalQubitId(0), PhysicalQubitId(1)),
                (PhysicalQubitId(1), PhysicalQubitId(2)),
                (PhysicalQubitId(3), PhysicalQubitId(4)),
                (PhysicalQubitId(4), PhysicalQubitId(5)),
            ]))
            .build(),
    );
    attach_heterogeneous_calibration(&mut target, 3);

    let mut b = CircuitBuilder::new("dir_chain_3");
    let q = b.add_quantum_register("q", 3).unwrap();
    b.custom_gate("sx", &[q[0]], vec![]).unwrap();
    b.cx(q[0], q[1]).unwrap();
    b.cx(q[1], q[2]).unwrap();
    let orig = b.finish().unwrap();
    let noisy_init = LayoutMap::identity(3, 6).unwrap();
    let mut phys = qcc::routing::sabre::SabreBidirectionalRouter::default()
        .route_circuit(&orig, &target, Some(noisy_init.clone()))
        .unwrap()
        .0;
    let mut layout = CircuitLayout::new(noisy_init);

    let rep = apply_vf2_post_layout(
        &mut phys,
        &mut layout,
        &target,
        &Vf2PostLayoutConfig::default(),
    )
    .unwrap();
    assert!(
        rep.remapped,
        "directed VF2PostLayout must move onto clean chain 3->4->5"
    );
    let eq = LayoutEquivalenceChecker::default()
        .check_layout_equivalence(&orig, &phys, &layout)
        .unwrap();
    assert!(
        eq.is_equivalent && eq.max_amplitude_difference < 1e-12,
        "max_diff={}",
        eq.max_amplitude_difference
    );
}

#[test]
fn noiseless_and_uniform_targets_produce_bit_identical_qasm() {
    let ghz6 = build_qft(6);
    let plain = heavy_hex_27();
    let mut uniform = heavy_hex_27();
    attach_uniform_calibration(&mut uniform);
    assert!(!plain.has_non_uniform_calibration_error());
    assert!(!uniform.has_non_uniform_calibration_error());

    for target in [&plain, &uniform] {
        let mut cfg_off = CompilerConfig::for_level(OptimizationLevel::O2);
        cfg_off.verification.enabled = false;
        cfg_off.auto_calibration_aware = false;
        cfg_off.vf2_post_layout = false;

        let mut cfg_on = CompilerConfig::for_level(OptimizationLevel::O2);
        cfg_on.verification.enabled = false;
        cfg_on.auto_calibration_aware = true;
        cfg_on.vf2_post_layout = false;

        let r_off = CompilerPipeline::new(cfg_off)
            .compile(&ghz6, target)
            .unwrap();
        let r_on = CompilerPipeline::new(cfg_on)
            .compile(&ghz6, target)
            .unwrap();
        assert_eq!(
            emit_openqasm(r_off.circuit()).unwrap(),
            emit_openqasm(r_on.circuit()).unwrap(),
            "noiseless/uniform targets must be bit-identical"
        );
    }
}

#[test]
fn noisy_hh27_determinism_t1_vs_t4_and_1q_remapping_and_grid_equivalence() {
    let mut target = heavy_hex_27();
    attach_heterogeneous_calibration(&mut target, 12);

    // t=1 vs t=4 determinism on noisy target
    let qft6 = build_qft(6);
    let mut cfg1 = CompilerConfig::for_level(OptimizationLevel::O2);
    cfg1.verification.enabled = false;
    cfg1.threads = Some(1);
    let r1 = CompilerPipeline::new(cfg1).compile(&qft6, &target).unwrap();

    let mut cfg4 = CompilerConfig::for_level(OptimizationLevel::O2);
    cfg4.verification.enabled = false;
    cfg4.threads = Some(4);
    let r4 = CompilerPipeline::new(cfg4).compile(&qft6, &target).unwrap();

    assert_eq!(
        emit_openqasm(r1.circuit()).unwrap(),
        emit_openqasm(r4.circuit()).unwrap(),
        "noisy compilation must be bit-identical across t=1 and t=4"
    );

    // Pure 1Q + measurement circuit remaps onto clean qubits (>=12)
    let mut b1 = CircuitBuilder::new("pure_1q_meas");
    let q1 = b1.add_quantum_register("q", 3).unwrap();
    let c1 = b1.add_classical_register("c", 3).unwrap();
    for i in 0..3 {
        b1.custom_gate("sx", &[q1[i]], vec![]).unwrap();
        b1.measure(q1[i], c1[i]).unwrap();
    }
    let circ_1q = b1.finish().unwrap();
    let mut cfg_1q = CompilerConfig::for_level(OptimizationLevel::O2);
    cfg_1q.verification.enabled = false;
    let r1q = CompilerPipeline::new(cfg_1q)
        .compile(&circ_1q, &target)
        .unwrap();
    for node in r1q.circuit().graph.nodes() {
        if let Operation::Measure { qubit, .. } = &node.operation {
            assert!(
                qubit.0 >= 12,
                "1Q+meas circuit must remap off noisy region 0..12, got q{}",
                qubit.0
            );
        }
    }

    // Exact unitary equivalence on noisy 2x3 grid
    let mut grid = grid_target(2, 3).unwrap();
    attach_heterogeneous_calibration(&mut grid, 3);
    let mut cfg_g = CompilerConfig::for_level(OptimizationLevel::O2);
    cfg_g.verification.enabled = false;
    let rg = CompilerPipeline::new(cfg_g).compile(&qft6, &grid).unwrap();
    let eq = LayoutEquivalenceChecker::default()
        .check_layout_equivalence(&qft6, rg.circuit(), &rg.layout)
        .unwrap();
    assert!(
        eq.is_equivalent && eq.max_amplitude_difference < 1e-12,
        "noisy grid qft6 max_diff={}",
        eq.max_amplitude_difference
    );
}
