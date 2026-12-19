//! Integration and property-based tests for pure-Rust fractional `RZZ(θ)` + `CZ` Weyl-chamber
//! synthesis and `(0, π/2]` domain folding (Phase 94 / `V4-S02.P094`, ADR-0009).

use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI};
use std::sync::atomic::{AtomicU64, Ordering};

use num_complex::Complex64;
use proptest::prelude::*;
use qcc::gate_signature::ParameterDomain;
use qcc::ir::wire::QubitId;
use qcc::quantum::gate_matrix::{
    kron_2x2, matrix_cx_c0_t1, matrix_rz, matrix_rzz, matrix_u3, Matrix2x2, Matrix4x4,
};
use qcc::quantum::parameter::Angle;
use qcc::synthesis::fractional::{expand_rzz_to_legal_ops, DEFAULT_RZZ_ZERO_TOLERANCE};
use qcc::synthesis::kak::{
    canonical_interaction_matrix, extract_common_global_phase, reconstruct_operations_matrix,
    KakSynthesizer,
};

const STRICT_TOL: f64 = 1.0e-12;

static WORST_U4_ERR_BITS: AtomicU64 = AtomicU64::new(0);
static WORST_QAOA_ERR_BITS: AtomicU64 = AtomicU64::new(0);

fn record_max(slot: &AtomicU64, err: f64) {
    let bits = err.to_bits();
    let mut current = slot.load(Ordering::Relaxed);
    while f64::from_bits(current) < err {
        match slot.compare_exchange_weak(current, bits, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => break,
            Err(next) => current = next,
        }
    }
}

fn random_su2(t: f64, p: f64, l: f64) -> Matrix2x2 {
    matrix_u3(
        Angle::from_radians(t),
        Angle::from_radians(p),
        Angle::from_radians(l),
    )
}

fn matrix_cx_rz_cx(theta: f64) -> Matrix4x4 {
    let cx = matrix_cx_c0_t1();
    let rz_q1 = kron_2x2(
        &matrix_rz(Angle::from_radians(theta)),
        &Matrix2x2::identity(),
    );
    cx.matmul(&rz_q1).matmul(&cx)
}

fn matrix_cp(theta: f64) -> Matrix4x4 {
    let one = Complex64::new(1.0, 0.0);
    let zero = Complex64::new(0.0, 0.0);
    let e_p = Complex64::from_polar(1.0, theta);
    Matrix4x4::from_rows([
        [one, zero, zero, zero],
        [zero, one, zero, zero],
        [zero, zero, one, zero],
        [zero, zero, zero, e_p],
    ])
}

fn matrix_crz(theta: f64) -> Matrix4x4 {
    let one = Complex64::new(1.0, 0.0);
    let zero = Complex64::new(0.0, 0.0);
    let e_neg = Complex64::from_polar(1.0, -0.5 * theta);
    let e_pos = Complex64::from_polar(1.0, 0.5 * theta);
    // Little-endian |q1 q0>, control = q0 (LSB), target = q1 (MSB)
    Matrix4x4::from_rows([
        [one, zero, zero, zero],
        [zero, e_neg, zero, zero],
        [zero, zero, one, zero],
        [zero, zero, zero, e_pos],
    ])
}

fn assert_all_rzz_legal(ops: &[qcc::ir::operation::Operation]) {
    let dom = ParameterDomain::heron_rzz();
    for op in ops {
        assert!(
            matches!(op.name(), "rz" | "sx" | "cz" | "rzz"),
            "unexpected gate '{}' in fractional KAK output",
            op.name()
        );
        if op.name() == "rzz" {
            let theta = op.parameters()[0].as_constant().expect("constant rzz");
            assert!(
                theta > 0.0 && theta <= FRAC_PI_2 + 1e-12,
                "rzz({theta}) out of strict (0, pi/2]"
            );
            assert!(dom.contains(theta), "rzz({theta}) failed heron_rzz()");
        }
    }
}

#[test]
fn test_rzz_domain_folding_edge_cases_and_exact_phase() {
    let synth = KakSynthesizer::new().with_verification_tolerance(STRICT_TOL);
    let q0 = QubitId(0);
    let q1 = QubitId(1);

    // 1. Tiny noise angle rzz(1e-15) snaps to 0 entanglers (never emits rzz(0))
    let tiny = synth
        .synthesize_cz_rzz(&matrix_rzz(1e-15), q0, q1, true)
        .unwrap();
    assert_eq!(tiny.two_qubit_gate_count(), 0);
    assert_eq!(tiny.rzz_count, 0);
    assert!(tiny.max_reconstruction_error < STRICT_TOL);

    // 2. Negative angle rzz(-0.4) folds cleanly to 1 rzz(0.4)
    let neg = synth
        .synthesize_cz_rzz(&matrix_rzz(-0.4), q0, q1, true)
        .unwrap();
    assert_eq!(neg.rzz_count, 1);
    assert_eq!(neg.cz_count, 0);
    assert_all_rzz_legal(&neg.operations);
    let neg_theta = neg
        .operations
        .iter()
        .find(|op| op.name() == "rzz")
        .unwrap()
        .parameters()[0]
        .as_constant()
        .unwrap();
    assert!((neg_theta - 0.4).abs() < 1e-12, "got rzz({neg_theta})");
    assert!(neg.max_reconstruction_error < STRICT_TOL);

    // 3. Obtuse angle rzz(2.3) folds cleanly to 1 rzz(pi - 2.3) with exact phase
    let obtuse = synth
        .synthesize_cz_rzz(&matrix_rzz(2.3), q0, q1, true)
        .unwrap();
    assert_eq!(obtuse.rzz_count, 1);
    assert_eq!(obtuse.cz_count, 0);
    assert_all_rzz_legal(&obtuse.operations);
    let obs_theta = obtuse
        .operations
        .iter()
        .find(|op| op.name() == "rzz")
        .unwrap()
        .parameters()[0]
        .as_constant()
        .unwrap();
    assert!(
        (obs_theta - (PI - 2.3)).abs() < 1e-12,
        "expected pi - 2.3, got {obs_theta}"
    );
    assert!(obtuse.max_reconstruction_error < STRICT_TOL);

    // 4. Boundary angle rzz(pi/2) emits 1 CZ (when prefer_cz_at_half_pi = true)
    let half_pi = synth
        .synthesize_cz_rzz(&matrix_rzz(FRAC_PI_2), q0, q1, true)
        .unwrap();
    assert_eq!(half_pi.cz_count, 1);
    assert_eq!(half_pi.rzz_count, 0);
    assert_all_rzz_legal(&half_pi.operations);
    assert!(half_pi.max_reconstruction_error < STRICT_TOL);

    // 5. Verify expand_rzz_to_legal_ops exact matrix + global phase across all quadrants
    for &angle in &[
        0.0,
        1e-15,
        -1e-15,
        0.37,
        -0.4,
        FRAC_PI_4,
        FRAC_PI_2,
        -FRAC_PI_2,
        2.3,
        -2.3,
        PI,
        -PI,
        PI + 0.5,
        2.0 * PI,
        2.0 * PI + 0.4,
        3.5 * PI,
        -3.7 * PI,
    ] {
        let (ops, phase_delta) =
            expand_rzz_to_legal_ops(angle, q0, q1, DEFAULT_RZZ_ZERO_TOLERANCE, true);
        let dom = ParameterDomain::heron_rzz();
        for op in &ops {
            if op.name() == "rzz" {
                let t = op.parameters()[0].as_constant().unwrap();
                assert!(dom.contains(t), "angle {angle} folded to illegal rzz({t})");
            }
        }
        let rec = reconstruct_operations_matrix(&ops, q0, q1)
            .scale(Complex64::from_polar(1.0, phase_delta));
        let err = matrix_rzz(angle).max_difference(&rec);
        assert!(
            err < STRICT_TOL,
            "expand_rzz_to_legal_ops({angle}) max error {err:.3e}"
        );
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 1000,
        failure_persistence: None,
        .. ProptestConfig::default()
    })]

    #[test]
    fn prop_kak_rzz_1000_random_u4_exact_and_in_domain(
        cx in 0.0f64..FRAC_PI_4,
        cy_frac in 0.0f64..1.0,
        cz_frac in -1.0f64..1.0,
        at0 in 0.0f64..PI, ap0 in -PI..PI, al0 in -PI..PI,
        at1 in 0.0f64..PI, ap1 in -PI..PI, al1 in -PI..PI,
        bt0 in 0.0f64..PI, bp0 in -PI..PI, bl0 in -PI..PI,
        bt1 in 0.0f64..PI, bp1 in -PI..PI, bl1 in -PI..PI,
        gphase in -PI..PI,
    ) {
        let cy = cx * cy_frac;
        let cz = cy * cz_frac;
        let after = kron_2x2(&random_su2(at1, ap1, al1), &random_su2(at0, ap0, al0));
        let before = kron_2x2(&random_su2(bt1, bp1, bl1), &random_su2(bt0, bp0, bl0));
        let u = after
            .matmul(&canonical_interaction_matrix(cx, cy, cz))
            .matmul(&before)
            .scale(Complex64::from_polar(1.0, gphase));

        let synth = KakSynthesizer::new().with_verification_tolerance(STRICT_TOL);
        let res = synth
            .synthesize_cz_rzz(&u, QubitId(0), QubitId(1), true)
            .expect("fractional CZ+RZZ KAK must succeed for all random U(4)");

        prop_assert_eq!(res.cx_count, 0);
        prop_assert!(res.two_qubit_gate_count() <= 3);
        assert_all_rzz_legal(&res.operations);

        let rec = res.reconstruct_matrix(QubitId(0), QubitId(1));
        let err = u.max_difference(&rec);
        record_max(&WORST_U4_ERR_BITS, err);
        prop_assert!(err < STRICT_TOL, "max err {err:.3e} >= {STRICT_TOL:.3e}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 500,
        failure_persistence: None,
        .. ProptestConfig::default()
    })]

    #[test]
    fn prop_kak_rzz_500_qaoa_ising_crz_one_entangler_optimal(
        kind in 0u8..4,
        theta in (-4.0 * PI)..(4.0 * PI),
    ) {
        let (u, effective_angle) = match kind {
            0 => (matrix_rzz(theta), theta),
            1 => (matrix_cx_rz_cx(theta), theta),
            2 => (matrix_cp(theta), 0.5 * theta),
            _ => (matrix_crz(theta), 0.5 * theta),
        };

        let synth = KakSynthesizer::new().with_verification_tolerance(STRICT_TOL);
        let res = synth
            .synthesize_cz_rzz(&u, QubitId(0), QubitId(1), true)
            .expect("fractional 1-entangler synthesis must succeed");

        prop_assert_eq!(res.cx_count, 0);
        prop_assert!(
            res.two_qubit_gate_count() <= 1,
            "kind={kind}, theta={theta}: expected <= 1 entangler, got {} (cz={}, rzz={})",
            res.two_qubit_gate_count(),
            res.cz_count,
            res.rzz_count
        );
        assert_all_rzz_legal(&res.operations);

        // Verify exact optimality class mod pi
        let rem = effective_angle.rem_euclid(PI);
        let dist_0 = rem.min(PI - rem);
        let dist_half_pi = (rem - FRAC_PI_2).abs();
        if dist_0 <= 1e-11 {
            prop_assert_eq!(res.two_qubit_gate_count(), 0);
        } else if dist_half_pi <= 1e-11 {
            prop_assert_eq!(res.cz_count, 1);
            prop_assert_eq!(res.rzz_count, 0);
        } else {
            prop_assert_eq!(res.rzz_count, 1);
            prop_assert_eq!(res.cz_count, 0);
        }

        let rec_no_phase = reconstruct_operations_matrix(&res.operations, QubitId(0), QubitId(1));
        let phase = extract_common_global_phase(&u, &rec_no_phase).unwrap();
        let err = u.max_difference(&rec_no_phase.scale(Complex64::from_polar(1.0, phase)));
        record_max(&WORST_QAOA_ERR_BITS, err);
        prop_assert!(err < STRICT_TOL);
    }
}

#[test]
fn test_report_worst_random_rzz_errors() {
    let w_u4 = f64::from_bits(WORST_U4_ERR_BITS.load(Ordering::Relaxed));
    let w_qaoa = f64::from_bits(WORST_QAOA_ERR_BITS.load(Ordering::Relaxed));
    println!(
        "Fractional CZ+RZZ observed worst errors: random U(4)={w_u4:.6e}, QAOA/Ising/CRZ={w_qaoa:.6e}"
    );
    assert!(w_u4 < STRICT_TOL && w_qaoa < STRICT_TOL);
}
