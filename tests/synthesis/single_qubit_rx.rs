//! Integration and property-based tests for compact native `RX(θ)` single-qubit synthesis
//! (`SingleQubitBasis::RzSxRx`, Phase 95 / `V4-S02.P095`, ADR-0009).

use std::f64::consts::{FRAC_PI_2, PI};
use std::sync::atomic::{AtomicU64, Ordering};

use num_complex::Complex64;
use proptest::prelude::*;
use qcc::gate_signature::ParameterDomain;
use qcc::quantum::gate_matrix::{
    matrix_h, matrix_rx, matrix_ry, matrix_rz, matrix_s, matrix_sx, matrix_t, matrix_u3, matrix_x,
    matrix_z, Matrix2x2,
};
use qcc::quantum::parameter::Angle;
use qcc::synthesis::{SingleQubitSynthesis, SingleQubitSynthesizer};
use qcc::target::{
    OperationConnectivity, PhysicalQubitId, SingleQubitBasis, Target, TargetBuilder,
    TargetOperationBuilder,
};

const STRICT_TOL: f64 = 1.0e-12;
static WORST_U2_ERR_BITS: AtomicU64 = AtomicU64::new(0);

fn record_max(err: f64) {
    let bits = err.to_bits();
    let mut cur = WORST_U2_ERR_BITS.load(Ordering::Relaxed);
    while f64::from_bits(cur) < err {
        match WORST_U2_ERR_BITS.compare_exchange_weak(
            cur,
            bits,
            Ordering::Relaxed,
            Ordering::Relaxed,
        ) {
            Ok(_) => break,
            Err(next) => cur = next,
        }
    }
}

fn make_heron_1q_target(has_x: bool, bounded_rx: bool) -> Target {
    let conn = OperationConnectivity::all_single_qubits(1);
    let rx_domain = if bounded_rx {
        ParameterDomain::Interval {
            min: 0.0,
            max: PI,
            min_inclusive: true,
            max_inclusive: true,
            tolerance: 1e-12,
        }
    } else {
        ParameterDomain::Angle4Pi
    };
    let mut builder = TargetBuilder::new("heron_1q", 1)
        .add_operation(
            TargetOperationBuilder::new("rz", 1)
                .add_parameter_domain(ParameterDomain::Angle4Pi)
                .connectivity(conn.clone())
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("sx", 1)
                .connectivity(conn.clone())
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("rx", 1)
                .add_parameter_domain(rx_domain)
                .connectivity(conn.clone())
                .build(),
        );
    if has_x {
        builder = builder.add_operation(
            TargetOperationBuilder::new("x", 1)
                .connectivity(conn)
                .build(),
        );
    }
    builder.build().unwrap()
}

fn make_rz_sx_only_target() -> Target {
    let conn = OperationConnectivity::all_single_qubits(1);
    TargetBuilder::new("rz_sx_only", 1)
        .add_operation(
            TargetOperationBuilder::new("rz", 1)
                .add_parameter_domain(ParameterDomain::Angle4Pi)
                .connectivity(conn.clone())
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("sx", 1)
                .connectivity(conn)
                .build(),
        )
        .build()
        .unwrap()
}

fn count_non_rz_pulses(ops: &[qcc::ir::operation::Operation]) -> usize {
    ops.iter()
        .filter(|op| !op.name().eq_ignore_ascii_case("rz"))
        .count()
}

#[test]
fn test_rz_sx_rx_special_cases_and_target_selection() {
    let p0 = PhysicalQubitId(0);
    let t_with_x = make_heron_1q_target(true, true);
    let t_no_x = make_heron_1q_target(false, true);
    let t_rz_sx = make_rz_sx_only_target();

    assert_eq!(
        t_with_x.preferred_single_qubit_basis(p0),
        Some(SingleQubitBasis::RzSxRx)
    );
    assert_eq!(
        t_rz_sx.preferred_single_qubit_basis(p0),
        Some(SingleQubitBasis::RzSx)
    );

    let synth = SingleQubitSynthesizer::new().with_tolerance(STRICT_TOL);

    // Identity -> 0 gates
    let id_seq = synth
        .synthesize_single_qubit(&Matrix2x2::identity(), p0, &t_with_x)
        .unwrap();
    assert_eq!(id_seq.len(), 0);
    id_seq
        .verify_equivalence(&Matrix2x2::identity(), STRICT_TOL)
        .unwrap();

    // Diagonal Z, S, T, Rz(0.9) -> 1 rz, 0 physical pulses
    for mat in [
        matrix_z(),
        matrix_s(),
        matrix_t(),
        matrix_rz(Angle::from_radians(0.9)),
    ] {
        let seq = synth.synthesize_single_qubit(&mat, p0, &t_with_x).unwrap();
        assert_eq!(seq.len(), 1);
        assert_eq!(seq.operations()[0].name(), "rz");
        assert_eq!(count_non_rz_pulses(seq.operations()), 0);
        seq.verify_equivalence(&mat, STRICT_TOL).unwrap();
    }

    // SX and Rx(pi/2) -> 1 sx, 0 rz
    for mat in [matrix_sx(), matrix_rx(Angle::from_radians(FRAC_PI_2))] {
        let seq = synth.synthesize_single_qubit(&mat, p0, &t_with_x).unwrap();
        assert_eq!(seq.len(), 1);
        assert_eq!(seq.operations()[0].name(), "sx");
        seq.verify_equivalence(&mat, STRICT_TOL).unwrap();
    }

    // H -> 1 sx, <= 3 gates
    let h_seq = synth
        .synthesize_single_qubit(&matrix_h(), p0, &t_with_x)
        .unwrap();
    assert!(h_seq.len() <= 3);
    assert_eq!(count_non_rz_pulses(h_seq.operations()), 1);
    assert!(h_seq.operations().iter().any(|op| op.name() == "sx"));
    h_seq.verify_equivalence(&matrix_h(), STRICT_TOL).unwrap();

    // X -> 1 x when target has x; 1 rx(pi) when target lacks x
    let x_seq = synth
        .synthesize_single_qubit(&matrix_x(), p0, &t_with_x)
        .unwrap();
    assert_eq!(x_seq.len(), 1);
    assert_eq!(x_seq.operations()[0].name(), "x");
    x_seq.verify_equivalence(&matrix_x(), STRICT_TOL).unwrap();

    let x_no_x = synth
        .synthesize_single_qubit(&matrix_x(), p0, &t_no_x)
        .unwrap();
    assert_eq!(x_no_x.len(), 1);
    assert_eq!(x_no_x.operations()[0].name(), "rx");
    let ang = x_no_x.operations()[0].parameters()[0]
        .as_constant()
        .unwrap();
    assert!((ang - PI).abs() < 1e-12);
    x_no_x.verify_equivalence(&matrix_x(), STRICT_TOL).unwrap();

    // Ry(0.7) -> <= 3 gates, 1 rx pulse in (0, pi)
    let ry_mat = matrix_ry(Angle::from_radians(0.7));
    let ry_seq = synth
        .synthesize_single_qubit(&ry_mat, p0, &t_with_x)
        .unwrap();
    assert!(ry_seq.len() <= 3);
    assert_eq!(count_non_rz_pulses(ry_seq.operations()), 1);
    let rx_op = ry_seq
        .operations()
        .iter()
        .find(|op| op.name() == "rx")
        .expect("Ry(0.7) should use native rx");
    let rx_ang = rx_op.parameters()[0].as_constant().unwrap();
    assert!(rx_ang > 0.0 && rx_ang < PI);
    ry_seq.verify_equivalence(&ry_mat, STRICT_TOL).unwrap();

    // {rz, sx} target must NEVER emit rx
    let rzsx_seq = synth
        .synthesize_single_qubit(&ry_mat, p0, &t_rz_sx)
        .unwrap();
    assert!(rzsx_seq.operations().iter().all(|op| op.name() != "rx"));
    rzsx_seq.verify_equivalence(&ry_mat, STRICT_TOL).unwrap();
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 500,
        failure_persistence: None,
        .. ProptestConfig::default()
    })]

    #[test]
    fn prop_rz_sx_rx_500_random_u2_compact_and_bounded(
        theta in 0.0f64..PI,
        phi in -PI..PI,
        lambda in -PI..PI,
        gphase in -PI..PI,
    ) {
        let target = make_heron_1q_target(true, true);
        let synth = SingleQubitSynthesizer::new().with_tolerance(STRICT_TOL);
        let u = matrix_u3(
            Angle::from_radians(theta),
            Angle::from_radians(phi),
            Angle::from_radians(lambda),
        )
        .scale(Complex64::from_polar(1.0, gphase));

        let seq = synth
            .synthesize_single_qubit(&u, PhysicalQubitId(0), &target)
            .expect("RzSxRx synthesis must succeed and pass bounded [0, pi] legality");

        prop_assert_eq!(seq.basis(), SingleQubitBasis::RzSxRx);
        prop_assert!(seq.len() <= 3, "expected <= 3 gates, got {}", seq.len());
        prop_assert!(
            count_non_rz_pulses(seq.operations()) <= 1,
            "expected <= 1 physical non-rz pulse"
        );
        for op in seq.operations() {
            prop_assert!(matches!(op.name(), "rz" | "sx" | "x" | "rx"));
            if op.name() == "rx" {
                let rad = op.parameters()[0].as_constant().unwrap();
                prop_assert!(rad > 0.0 && rad < PI, "rx({rad}) outside strict (0, pi)");
            }
        }
        let err = seq.reconstruct_matrix().max_difference(&u);
        record_max(err);
        prop_assert!(err < STRICT_TOL, "max err {err:.3e} >= {STRICT_TOL:.3e}");
    }
}

#[test]
fn test_report_worst_rz_sx_rx_error() {
    let worst = f64::from_bits(WORST_U2_ERR_BITS.load(Ordering::Relaxed));
    println!("RzSxRx observed worst random U(2) error: {worst:.6e}");
    assert!(worst < STRICT_TOL);
}
