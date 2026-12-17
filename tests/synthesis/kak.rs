//! Integration and property-based tests for pure-Rust $U(4)$ KAK decomposition
//! and optimal 0/1/2/3-CX two-qubit synthesis.

use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, FRAC_PI_8, PI};

use num_complex::Complex64;
use proptest::prelude::*;
use qcc::ir::wire::QubitId;
use qcc::quantum::gate_matrix::{
    kron_2x2, matrix_cx_c0_t1, matrix_cx_c1_t0, matrix_cz, matrix_h, matrix_rx, matrix_ry,
    matrix_rz, matrix_s, matrix_swap, matrix_t, matrix_u3, Matrix2x2, Matrix4x4,
};
use qcc::quantum::parameter::Angle;
use qcc::synthesis::kak::{canonical_interaction_matrix, KakCxDirection, KakError, KakSynthesizer};
use qcc::target::SingleQubitBasis;

const STRICT_TOL: f64 = 1.0e-11;

fn matrix_iswap() -> Matrix4x4 {
    let i = Complex64::new(0.0, 1.0);
    let one = Complex64::new(1.0, 0.0);
    let zero = Complex64::new(0.0, 0.0);
    Matrix4x4::from_rows([
        [one, zero, zero, zero],
        [zero, zero, i, zero],
        [zero, i, zero, zero],
        [zero, zero, zero, one],
    ])
}

fn matrix_sqrt_swap() -> Matrix4x4 {
    let one = Complex64::new(1.0, 0.0);
    let zero = Complex64::new(0.0, 0.0);
    let p = Complex64::new(0.5, 0.5);
    let m = Complex64::new(0.5, -0.5);
    Matrix4x4::from_rows([
        [one, zero, zero, zero],
        [zero, p, m, zero],
        [zero, m, p, zero],
        [zero, zero, zero, one],
    ])
}

fn matrix_fsim(theta: f64, phi: f64) -> Matrix4x4 {
    let one = Complex64::new(1.0, 0.0);
    let zero = Complex64::new(0.0, 0.0);
    let c = Complex64::new(theta.cos(), 0.0);
    let is = Complex64::new(0.0, -theta.sin());
    let e_phi = Complex64::from_polar(1.0, -phi);
    Matrix4x4::from_rows([
        [one, zero, zero, zero],
        [zero, c, is, zero],
        [zero, is, c, zero],
        [zero, zero, zero, e_phi],
    ])
}

fn matrix_controlled_rz(theta: f64) -> Matrix4x4 {
    // Control = q0 (LSB), Target = q1 (MSB): applies Rz(theta) to q1 when q0 == 1.
    let rz = matrix_rz(Angle::from_radians(theta));
    let one = Complex64::new(1.0, 0.0);
    let zero = Complex64::new(0.0, 0.0);
    Matrix4x4::from_rows([
        [one, zero, zero, zero],
        [zero, rz.0[0][0], zero, rz.0[0][1]],
        [zero, zero, one, zero],
        [zero, rz.0[1][0], zero, rz.0[1][1]],
    ])
}

fn matrix_controlled_ry(theta: f64) -> Matrix4x4 {
    // Control = q0 (LSB), Target = q1 (MSB): applies Ry(theta) to q1 when q0 == 1.
    let ry = matrix_ry(Angle::from_radians(theta));
    let one = Complex64::new(1.0, 0.0);
    let zero = Complex64::new(0.0, 0.0);
    Matrix4x4::from_rows([
        [one, zero, zero, zero],
        [zero, ry.0[0][0], zero, ry.0[0][1]],
        [zero, zero, one, zero],
        [zero, ry.0[1][0], zero, ry.0[1][1]],
    ])
}

fn assert_kak_synthesizes(
    name: &str,
    u: &Matrix4x4,
    expected_cx: usize,
    direction: KakCxDirection,
) -> f64 {
    let synth = KakSynthesizer::new();
    let q0 = QubitId(0);
    let q1 = QubitId(1);
    let res = synth
        .synthesize(u, q0, q1, direction)
        .unwrap_or_else(|e| panic!("{name} failed KAK synthesis: {e}"));

    assert_eq!(
        res.cx_count, expected_cx,
        "{name} ({direction:?}): expected {expected_cx} CX, got {} (weyl = {:?})",
        res.cx_count, res.weyl_coords
    );

    for op in &res.operations {
        assert!(
            matches!(op.name(), "rz" | "sx" | "cx"),
            "{name}: emitted non-native gate '{}'",
            op.name()
        );
        if op.name() == "cx" {
            match direction {
                KakCxDirection::C0T1 => assert_eq!(op.qubits(), &[q0, q1]),
                KakCxDirection::C1T0 => assert_eq!(op.qubits(), &[q1, q0]),
            }
        }
    }

    let rec = res.reconstruct_matrix(q0, q1);
    let max_err = u.max_difference(&rec);
    println!(
        "KAK_BOUNDARY name={name} dir={direction:?} cx={} max_err={max_err:.3e}",
        res.cx_count
    );
    assert!(
        max_err < STRICT_TOL,
        "{name} ({direction:?}): reconstruction error {max_err:.3e} >= {STRICT_TOL:.3e}"
    );
    max_err
}

#[test]
fn test_kak_zero_cx_product_and_global_phase_class() {
    let u_id = Matrix4x4::identity();
    let u_phased = Matrix4x4::identity().scale(Complex64::from_polar(1.0, 1.23));
    let u_prod = kron_2x2(
        &matrix_u3(
            Angle::from_radians(1.1),
            Angle::from_radians(0.4),
            Angle::from_radians(-0.7),
        ),
        &matrix_u3(
            Angle::from_radians(2.2),
            Angle::from_radians(-1.3),
            Angle::from_radians(0.8),
        ),
    )
    .scale(Complex64::from_polar(1.0, -0.55));

    for dir in [KakCxDirection::C0T1, KakCxDirection::C1T0] {
        let e1 = assert_kak_synthesizes("identity", &u_id, 0, dir);
        let e2 = assert_kak_synthesizes("phased_identity", &u_phased, 0, dir);
        let e3 = assert_kak_synthesizes("random_product", &u_prod, 0, dir);
        assert!(e1.max(e2).max(e3) < STRICT_TOL);
    }

    let synth = KakSynthesizer::new();
    let res = synth
        .synthesize(&u_phased, QubitId(0), QubitId(1), KakCxDirection::C0T1)
        .unwrap();
    assert!(
        res.operations.is_empty(),
        "phased identity should emit 0 gates"
    );
    assert!(res
        .global_phase
        .angle()
        .approx_eq(&Angle::from_radians(1.23), 1e-12));
}

#[test]
fn test_kak_one_cx_class_and_02_cx_both_directions_block() {
    let cx01 = matrix_cx_c0_t1();
    let cx10 = matrix_cx_c1_t0();
    let cz = matrix_cz();

    // Sandwiched CX(0,1) with arbitrary 1Q rotations before and after
    let pre = kron_2x2(
        &matrix_u3(
            Angle::from_radians(0.7),
            Angle::from_radians(1.2),
            Angle::from_radians(-0.3),
        ),
        &matrix_u3(
            Angle::from_radians(1.9),
            Angle::from_radians(-0.8),
            Angle::from_radians(2.1),
        ),
    );
    let post = kron_2x2(
        &matrix_u3(
            Angle::from_radians(2.4),
            Angle::from_radians(0.1),
            Angle::from_radians(1.5),
        ),
        &matrix_u3(
            Angle::from_radians(0.5),
            Angle::from_radians(2.7),
            Angle::from_radians(-1.1),
        ),
    );
    let sandwiched_cx = post.matmul(&cx01).matmul(&pre);

    // Exact circuit from tools/independent_oracle/cases/02_cx_both_directions.json:
    //   rz(pi/3) q[0]; rx(pi/2) q[1]; cx q[0], q[1]; h q[0]; rz(-pi/4) q[1]; cx q[1], q[0]; s q[0];
    let ops_02 = [
        kron_2x2(
            &Matrix2x2::identity(),
            &matrix_rz(Angle::from_radians(PI / 3.0)),
        ),
        kron_2x2(
            &matrix_rx(Angle::from_radians(FRAC_PI_2)),
            &Matrix2x2::identity(),
        ),
        cx01,
        kron_2x2(&Matrix2x2::identity(), &matrix_h()),
        kron_2x2(
            &matrix_rz(Angle::from_radians(-FRAC_PI_4)),
            &Matrix2x2::identity(),
        ),
        cx10,
        kron_2x2(&Matrix2x2::identity(), &matrix_s()),
    ];
    let mut u_02 = Matrix4x4::identity();
    for m in &ops_02 {
        u_02 = m.matmul(&u_02);
    }

    for dir in [KakCxDirection::C0T1, KakCxDirection::C1T0] {
        assert_kak_synthesizes("CX(0,1)", &cx01, 1, dir);
        assert_kak_synthesizes("CX(1,0)", &cx10, 1, dir);
        assert_kak_synthesizes("CZ", &cz, 1, dir);
        assert_kak_synthesizes("sandwiched_CX", &sandwiched_cx, 1, dir);
        assert_kak_synthesizes("02_cx_both_directions", &u_02, 1, dir);
    }
}

#[test]
fn test_kak_two_cx_class() {
    let iswap = matrix_iswap();
    let crz = matrix_controlled_rz(0.73);
    let cry = matrix_controlled_ry(-1.17);
    let zz_xx = canonical_interaction_matrix(0.51, 0.0, 0.29);
    let b_gate = canonical_interaction_matrix(FRAC_PI_4, FRAC_PI_8, 0.0);

    for dir in [KakCxDirection::C0T1, KakCxDirection::C1T0] {
        assert_kak_synthesizes("iSWAP", &iswap, 2, dir);
        assert_kak_synthesizes("CRz(0.73)", &crz, 2, dir);
        assert_kak_synthesizes("CRy(-1.17)", &cry, 2, dir);
        assert_kak_synthesizes("ZZ+XX", &zz_xx, 2, dir);
        assert_kak_synthesizes("B-gate", &b_gate, 2, dir);
    }
}

#[test]
fn test_kak_three_cx_class_and_dense_compression() {
    let swap = matrix_swap();
    let sqrt_swap = matrix_sqrt_swap();
    let fsim = matrix_fsim(0.62, 0.91);

    for dir in [KakCxDirection::C0T1, KakCxDirection::C1T0] {
        assert_kak_synthesizes("SWAP", &swap, 3, dir);
        assert_kak_synthesizes("sqrt(SWAP)", &sqrt_swap, 3, dir);
        assert_kak_synthesizes("fSim", &fsim, 3, dir);
    }

    // Build dense 5-CX block and verify compression to <= 3 CX
    let layers = [
        kron_2x2(&matrix_h(), &matrix_rz(Angle::from_radians(0.41))),
        matrix_cx_c0_t1(),
        kron_2x2(
            &matrix_ry(Angle::from_radians(0.77)),
            &matrix_rx(Angle::from_radians(-0.63)),
        ),
        matrix_cx_c1_t0(),
        kron_2x2(&matrix_t(), &matrix_s()),
        matrix_cx_c0_t1(),
        kron_2x2(&matrix_rx(Angle::from_radians(1.12)), &matrix_h()),
        matrix_cx_c1_t0(),
        kron_2x2(
            &matrix_rz(Angle::from_radians(-0.85)),
            &matrix_ry(Angle::from_radians(0.39)),
        ),
        matrix_cx_c0_t1(),
    ];
    let mut dense = Matrix4x4::identity();
    for m in &layers {
        dense = m.matmul(&dense);
    }

    let synth = KakSynthesizer::new();
    for dir in [KakCxDirection::C0T1, KakCxDirection::C1T0] {
        let res = synth
            .synthesize(&dense, QubitId(2), QubitId(5), dir)
            .unwrap();
        assert!(res.cx_count <= 3);
        let rec = res.reconstruct_matrix(QubitId(2), QubitId(5));
        assert!(dense.max_difference(&rec) < STRICT_TOL);
    }
}

#[test]
fn test_kak_zyz_basis_and_error_guards() {
    let synth_zyz = KakSynthesizer::new().with_one_qubit_basis(SingleQubitBasis::Zyz);
    let res = synth_zyz
        .synthesize(
            &matrix_sqrt_swap(),
            QubitId(0),
            QubitId(1),
            KakCxDirection::C0T1,
        )
        .unwrap();
    assert_eq!(res.cx_count, 3);
    for op in &res.operations {
        assert!(matches!(op.name(), "rz" | "ry" | "cx"));
    }
    assert!(
        matrix_sqrt_swap().max_difference(&res.reconstruct_matrix(QubitId(0), QubitId(1)))
            < STRICT_TOL
    );

    // Same qubit operands rejected
    let err_same = synth_zyz
        .synthesize(
            &matrix_cx_c0_t1(),
            QubitId(1),
            QubitId(1),
            KakCxDirection::C0T1,
        )
        .unwrap_err();
    assert!(matches!(err_same, KakError::SameQubitOperands { .. }));

    // Non-finite rejected
    let nan_mat = Matrix4x4::identity().scale(Complex64::new(f64::NAN, 0.0));
    assert!(matches!(
        synth_zyz.decompose_u4(&nan_mat).unwrap_err(),
        KakError::NonFiniteElement
    ));

    // Non-unitary rejected
    let mut bad = Matrix4x4::identity();
    bad.0[0][0] = Complex64::new(2.0, 0.0);
    assert!(matches!(
        synth_zyz.decompose_u4(&bad).unwrap_err(),
        KakError::NonUnitaryMatrix { .. }
    ));
}

#[derive(Clone, Debug)]
enum RandomGate {
    Cx01,
    Cx10,
    Rx(usize, f64),
    Ry(usize, f64),
    Rz(usize, f64),
    H(usize),
    S(usize),
    T(usize),
}

fn random_u4_strategy() -> impl Strategy<Value = (f64, Vec<RandomGate>, bool)> {
    let gate_strat = prop_oneof![
        Just(RandomGate::Cx01),
        Just(RandomGate::Cx10),
        (0usize..2, -2.0 * PI..2.0 * PI).prop_map(|(q, a)| RandomGate::Rx(q, a)),
        (0usize..2, -2.0 * PI..2.0 * PI).prop_map(|(q, a)| RandomGate::Ry(q, a)),
        (0usize..2, -2.0 * PI..2.0 * PI).prop_map(|(q, a)| RandomGate::Rz(q, a)),
        (0usize..2).prop_map(RandomGate::H),
        (0usize..2).prop_map(RandomGate::S),
        (0usize..2).prop_map(RandomGate::T),
    ];

    (
        0.0f64..2.0 * PI,
        prop::collection::vec(gate_strat, 0..24),
        any::<bool>(),
    )
}

fn build_random_u4(global_phase: f64, gates: &[RandomGate]) -> (Matrix4x4, usize) {
    let mut u = Matrix4x4::identity();
    let mut cx_seen = 0usize;
    for g in gates {
        let m = match *g {
            RandomGate::Cx01 => {
                if cx_seen >= 8 {
                    continue;
                }
                cx_seen += 1;
                matrix_cx_c0_t1()
            }
            RandomGate::Cx10 => {
                if cx_seen >= 8 {
                    continue;
                }
                cx_seen += 1;
                matrix_cx_c1_t0()
            }
            RandomGate::Rx(q, a) => {
                let m2 = matrix_rx(Angle::from_radians(a));
                if q == 0 {
                    kron_2x2(&Matrix2x2::identity(), &m2)
                } else {
                    kron_2x2(&m2, &Matrix2x2::identity())
                }
            }
            RandomGate::Ry(q, a) => {
                let m2 = matrix_ry(Angle::from_radians(a));
                if q == 0 {
                    kron_2x2(&Matrix2x2::identity(), &m2)
                } else {
                    kron_2x2(&m2, &Matrix2x2::identity())
                }
            }
            RandomGate::Rz(q, a) => {
                let m2 = matrix_rz(Angle::from_radians(a));
                if q == 0 {
                    kron_2x2(&Matrix2x2::identity(), &m2)
                } else {
                    kron_2x2(&m2, &Matrix2x2::identity())
                }
            }
            RandomGate::H(q) => {
                if q == 0 {
                    kron_2x2(&Matrix2x2::identity(), &matrix_h())
                } else {
                    kron_2x2(&matrix_h(), &Matrix2x2::identity())
                }
            }
            RandomGate::S(q) => {
                if q == 0 {
                    kron_2x2(&Matrix2x2::identity(), &matrix_s())
                } else {
                    kron_2x2(&matrix_s(), &Matrix2x2::identity())
                }
            }
            RandomGate::T(q) => {
                if q == 0 {
                    kron_2x2(&Matrix2x2::identity(), &matrix_t())
                } else {
                    kron_2x2(&matrix_t(), &Matrix2x2::identity())
                }
            }
        };
        u = m.matmul(&u);
    }
    (u.scale(Complex64::from_polar(1.0, global_phase)), cx_seen)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(600))]

    #[test]
    fn proptest_kak_random_u4_circuits((global_phase, gates, use_c1t0) in random_u4_strategy()) {
        let (u, _cx_in) = build_random_u4(global_phase, &gates);
        let direction = if use_c1t0 {
            KakCxDirection::C1T0
        } else {
            KakCxDirection::C0T1
        };
        let q0 = QubitId(0);
        let q1 = QubitId(1);
        let synth = KakSynthesizer::new();

        let res = synth
            .synthesize(&u, q0, q1, direction)
            .expect("KAK synthesis must succeed on every valid U(4)");

        prop_assert!(res.cx_count <= 3);
        for op in &res.operations {
            prop_assert!(matches!(op.name(), "rz" | "sx" | "cx"));
            if op.name() == "cx" {
                match direction {
                    KakCxDirection::C0T1 => prop_assert_eq!(op.qubits(), &[q0, q1]),
                    KakCxDirection::C1T0 => prop_assert_eq!(op.qubits(), &[q1, q0]),
                }
            }
        }

        let rec = res.reconstruct_matrix(q0, q1);
        let max_err = u.max_difference(&rec);
        prop_assert!(max_err < STRICT_TOL, "max_err = {:e}", max_err);
    }
}

#[test]
fn test_kak_deterministic_600_u4_worst_case_report() {
    use qcc::simulator::sampling::SplitMix64;
    use qcc::simulator::SeededRng;
    let mut rng = SplitMix64::new(0x51C0_FFEE_2026_1217);
    let synth = KakSynthesizer::new();
    let q0 = QubitId(0);
    let q1 = QubitId(1);

    let mut worst_err = 0.0f64;
    for case_idx in 0..600 {
        let num_cx = (rng.next_u64() % 9) as usize; // 0..=8 CX
        let mut u = Matrix4x4::identity();
        for _ in 0..(num_cx * 3 + 4) {
            let kind = rng.next_u64() % 8;
            let q = (rng.next_u64() % 2) as usize;
            let ang = ((rng.next_u64() % 10_000) as f64 / 10_000.0) * 4.0 * PI - 2.0 * PI;
            let m = match kind {
                0 => matrix_cx_c0_t1(),
                1 => matrix_cx_c1_t0(),
                2 => {
                    let m2 = matrix_rx(Angle::from_radians(ang));
                    if q == 0 {
                        kron_2x2(&Matrix2x2::identity(), &m2)
                    } else {
                        kron_2x2(&m2, &Matrix2x2::identity())
                    }
                }
                3 => {
                    let m2 = matrix_ry(Angle::from_radians(ang));
                    if q == 0 {
                        kron_2x2(&Matrix2x2::identity(), &m2)
                    } else {
                        kron_2x2(&m2, &Matrix2x2::identity())
                    }
                }
                4 => {
                    let m2 = matrix_rz(Angle::from_radians(ang));
                    if q == 0 {
                        kron_2x2(&Matrix2x2::identity(), &m2)
                    } else {
                        kron_2x2(&m2, &Matrix2x2::identity())
                    }
                }
                5 => {
                    if q == 0 {
                        kron_2x2(&Matrix2x2::identity(), &matrix_h())
                    } else {
                        kron_2x2(&matrix_h(), &Matrix2x2::identity())
                    }
                }
                6 => {
                    if q == 0 {
                        kron_2x2(&Matrix2x2::identity(), &matrix_s())
                    } else {
                        kron_2x2(&matrix_s(), &Matrix2x2::identity())
                    }
                }
                _ => {
                    if q == 0 {
                        kron_2x2(&Matrix2x2::identity(), &matrix_t())
                    } else {
                        kron_2x2(&matrix_t(), &Matrix2x2::identity())
                    }
                }
            };
            u = m.matmul(&u);
        }
        let gph = ((rng.next_u64() % 10_000) as f64 / 10_000.0) * 2.0 * PI;
        u = u.scale(Complex64::from_polar(1.0, gph));

        let dir = if case_idx % 2 == 0 {
            KakCxDirection::C0T1
        } else {
            KakCxDirection::C1T0
        };
        let res = synth.synthesize(&u, q0, q1, dir).unwrap();
        assert!(res.cx_count <= 3);
        let rec = res.reconstruct_matrix(q0, q1);
        let err = u.max_difference(&rec);
        assert!(err < STRICT_TOL, "case {case_idx} err {err:e}");
        if err > worst_err {
            worst_err = err;
        }
    }
    println!("KAK_600_U4_WORST_MAX_ELEMENT_ERROR={worst_err:.6e}");
    assert!(worst_err < STRICT_TOL);
}
