//! Integration and property-based tests for pure-Rust $U(4)$ `CZ`-native KAK synthesis
//! (`0/1/2/3-CZ` in `{rz, sx, cz}` with absorbed Hadamards, Phase 93 / `V4-S02.P093`).

use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, FRAC_PI_8, PI};
use std::sync::atomic::{AtomicU64, Ordering};

use num_complex::Complex64;
use proptest::prelude::*;
use qcc::gate_signature::ParameterDomain;
use qcc::ir::operation::Operation;
use qcc::ir::wire::QubitId;
use qcc::quantum::gate_matrix::{
    kron_2x2, matrix_cx_c0_t1, matrix_cz, matrix_h, matrix_rx, matrix_ry, matrix_rz, matrix_rzz,
    matrix_swap, matrix_u3, matrix_y, Matrix2x2, Matrix4x4,
};
use qcc::quantum::parameter::Angle;
use qcc::synthesis::kak::{
    canonical_interaction_matrix, extract_common_global_phase, reconstruct_operations_matrix,
    KakCxDirection, KakSynthesizer, TwoQubitNativeBasis,
};
use qcc::synthesis::{SingleQubitSynthesis, SingleQubitSynthesizer};
use qcc::target::{
    OperationConnectivity, PhysicalQubitId, SingleQubitBasis, Target, TargetBuilder,
    TargetOperationBuilder,
};

const STRICT_TOL: f64 = 1.0e-12;

static WORST_RANDOM_ERR_BITS: AtomicU64 = AtomicU64::new(0);

fn record_max_err(err: f64) {
    let bits = err.to_bits();
    let mut current = WORST_RANDOM_ERR_BITS.load(Ordering::Relaxed);
    while f64::from_bits(current) < err {
        match WORST_RANDOM_ERR_BITS.compare_exchange_weak(
            current,
            bits,
            Ordering::Relaxed,
            Ordering::Relaxed,
        ) {
            Ok(_) => break,
            Err(next) => current = next,
        }
    }
}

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

fn matrix_dcx() -> Matrix4x4 {
    // DCX = CX(q1, q0) * CX(q0, q1)
    let cx01 = matrix_cx_c0_t1();
    let cx10 = qcc::quantum::gate_matrix::matrix_cx_c1_t0();
    cx10.matmul(&cx01)
}

fn matrix_cy_c0_t1() -> Matrix4x4 {
    let y = matrix_y();
    let one = Complex64::new(1.0, 0.0);
    let zero = Complex64::new(0.0, 0.0);
    // Little-endian |q1 q0>, control = q0 (LSB), target = q1 (MSB)
    Matrix4x4::from_rows([
        [one, zero, zero, zero],
        [zero, y.0[0][0], zero, y.0[0][1]],
        [zero, zero, one, zero],
        [zero, y.0[1][0], zero, y.0[1][1]],
    ])
}

fn matrix_b_gate() -> Matrix4x4 {
    // Zhang-Vala-Sastry-Whaley B gate: N(pi/4, pi/8, 0)
    canonical_interaction_matrix(FRAC_PI_4, FRAC_PI_8, 0.0)
}

fn random_su2(t: f64, p: f64, l: f64) -> Matrix2x2 {
    matrix_u3(
        Angle::from_radians(t),
        Angle::from_radians(p),
        Angle::from_radians(l),
    )
}

fn make_rz_sx_1q_target() -> Target {
    let conn = OperationConnectivity::all_single_qubits(1);
    TargetBuilder::new("rz_sx_1q", 1)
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

fn assert_cz_kak_exact(name: &str, u: &Matrix4x4, max_expected_cz: usize) -> (usize, f64) {
    let synth = KakSynthesizer::new().with_verification_tolerance(STRICT_TOL);
    let q0 = QubitId(0);
    let q1 = QubitId(1);
    let res = synth
        .synthesize_cz(u, q0, q1)
        .unwrap_or_else(|e| panic!("{name}: CZ KAK synthesis failed: {e}"));

    assert_eq!(res.cx_count, 0, "{name}: must emit 0 cx gates");
    assert!(
        res.cz_count <= max_expected_cz,
        "{name}: expected <= {max_expected_cz} cz gates, got {}",
        res.cz_count
    );
    assert_eq!(res.two_qubit_gate_count(), res.cz_count);

    for op in &res.operations {
        assert!(
            matches!(op.name(), "rz" | "sx" | "cz"),
            "{name}: unexpected gate '{}' in CZ-native output (must be only rz/sx/cz)",
            op.name()
        );
    }

    let rec_no_phase = reconstruct_operations_matrix(&res.operations, q0, q1);
    let phase = res.global_phase.factor();
    let rec_phased = rec_no_phase.scale(phase);
    let err = u.max_difference(&rec_phased);
    assert!(
        err < STRICT_TOL,
        "{name}: reconstructed matrix max error {err:.3e} >= {STRICT_TOL:.3e}"
    );
    // Sanity check phase recovery matches independent extraction
    let ind_phase = extract_common_global_phase(u, &rec_no_phase).unwrap();
    let ind_err = u.max_difference(&rec_no_phase.scale(Complex64::from_polar(1.0, ind_phase)));
    assert!(ind_err < STRICT_TOL);

    (res.cz_count, err)
}

#[test]
fn test_kak_cz_special_case_optimality_and_global_phase() {
    let q0_local =
        matrix_rx(Angle::from_radians(0.73)).matmul(&matrix_rz(Angle::from_radians(-1.1)));
    let q1_local = matrix_ry(Angle::from_radians(-0.42));
    let product = kron_2x2(&q1_local, &q0_local).scale(Complex64::from_polar(1.0, 1.37));
    assert_cz_kak_exact("product_with_phase", &product, 0);

    // 1-CZ class: CZ, CX, CY
    let (cz_n, _) = assert_cz_kak_exact("cz", &matrix_cz(), 1);
    assert_eq!(cz_n, 1);
    let (cx_n, _) = assert_cz_kak_exact("cx", &matrix_cx_c0_t1(), 1);
    assert_eq!(cx_n, 1);
    let (cy_n, _) = assert_cz_kak_exact("cy", &matrix_cy_c0_t1(), 1);
    assert_eq!(cy_n, 1);

    // <= 2-CZ class: iSWAP, DCX, B-gate, RZZ(theta)
    let (iswap_n, _) = assert_cz_kak_exact("iswap", &matrix_iswap(), 2);
    assert_eq!(iswap_n, 2);
    let (dcx_n, _) = assert_cz_kak_exact("dcx", &matrix_dcx(), 2);
    assert_eq!(dcx_n, 2);
    let (b_n, _) = assert_cz_kak_exact("b_gate", &matrix_b_gate(), 2);
    assert_eq!(b_n, 2);
    for &theta in &[0.19, FRAC_PI_4, FRAC_PI_2, -0.83, 1.91] {
        assert_cz_kak_exact(&format!("rzz_{theta:.3}"), &matrix_rzz(theta), 2);
    }

    // 3-CZ class: SWAP
    let (swap_n, _) = assert_cz_kak_exact("swap", &matrix_swap(), 3);
    assert_eq!(swap_n, 3);

    // Verify TwoQubitNativeBasis::Cz routes identically to synthesize_cz
    let synth = KakSynthesizer::new().with_verification_tolerance(STRICT_TOL);
    let direct = synth
        .synthesize_cz(&matrix_swap(), QubitId(0), QubitId(1))
        .unwrap();
    let via_enum = synth
        .synthesize_with_basis(
            &matrix_swap(),
            QubitId(0),
            QubitId(1),
            TwoQubitNativeBasis::Cz,
        )
        .unwrap();
    assert_eq!(direct.operations, via_enum.operations);
    assert_eq!(direct.global_phase, via_enum.global_phase);
}

#[test]
fn test_kak_cz_absorbs_hadamards_vs_cx_then_h_cz_h() {
    let synth = KakSynthesizer::new().with_verification_tolerance(STRICT_TOL);
    let one_q_target = make_rz_sx_1q_target();
    let one_q_synth = SingleQubitSynthesizer::new();
    let h_ops = one_q_synth
        .synthesize_single_qubit_with_basis(
            &matrix_h(),
            PhysicalQubitId(0),
            &one_q_target,
            SingleQubitBasis::RzSx,
        )
        .unwrap();
    let h_1q_gates = h_ops
        .operations()
        .iter()
        .filter(|op| {
            if op.name() == "rz" {
                let rad = op.parameters()[0].as_constant().unwrap_or(0.0);
                let rem = rad.rem_euclid(4.0 * PI);
                rem > 1e-12 && (4.0 * PI - rem) > 1e-12
            } else {
                true
            }
        })
        .count();

    let blocks: [(&str, Matrix4x4); 5] = [
        ("cx_block", matrix_cx_c0_t1()),
        ("iswap", matrix_iswap()),
        ("dcx", matrix_dcx()),
        ("b_gate", matrix_b_gate()),
        ("swap", matrix_swap()),
    ];

    let mut total_cz_native_1q = 0usize;
    let mut total_translated_1q = 0usize;

    for (name, mat) in blocks {
        let cx_res = synth
            .synthesize(&mat, QubitId(0), QubitId(1), KakCxDirection::C0T1)
            .unwrap();
        let cz_res = synth.synthesize_cz(&mat, QubitId(0), QubitId(1)).unwrap();

        let cx_1q = cx_res
            .operations
            .iter()
            .filter(|op| op.qubits().len() == 1)
            .count();
        let translated_1q = cx_1q + 2 * cx_res.cx_count * h_1q_gates;
        let cz_native_1q = cz_res
            .operations
            .iter()
            .filter(|op| op.qubits().len() == 1)
            .count();

        println!(
            "{name}: CZ-native 1Q = {cz_native_1q}, CX-KAK + (H-CZ-H) 1Q = {translated_1q} (cz={}, h_len={h_1q_gates})",
            cz_res.cz_count
        );
        assert!(
            cz_native_1q < translated_1q,
            "{name}: expected CZ-native 1Q ({cz_native_1q}) < CX->H-CZ-H 1Q ({translated_1q})"
        );
        total_cz_native_1q += cz_native_1q;
        total_translated_1q += translated_1q;
    }

    println!(
        "TOTAL 1Q across 5 representative blocks: CZ-native={total_cz_native_1q} vs CX->H-CZ-H={total_translated_1q} (saved {} 1Q gates)",
        total_translated_1q - total_cz_native_1q
    );
    assert!(total_cz_native_1q < total_translated_1q);
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 1000,
        failure_persistence: None,
        .. ProptestConfig::default()
    })]

    #[test]
    fn prop_kak_cz_1000_random_u4_exact_with_global_phase(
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
        let kernel = canonical_interaction_matrix(cx, cy, cz);
        let u = after
            .matmul(&kernel)
            .matmul(&before)
            .scale(Complex64::from_polar(1.0, gphase));

        let synth = KakSynthesizer::new().with_verification_tolerance(STRICT_TOL);
        let res = synth
            .synthesize_cz(&u, QubitId(0), QubitId(1))
            .expect("CZ KAK synthesis must succeed for all random U(4)");

        prop_assert_eq!(res.cx_count, 0);
        prop_assert!(res.cz_count <= 3);
        for op in &res.operations {
            let valid_name = matches!(op.name(), "rz" | "sx" | "cz");
            prop_assert!(valid_name, "unexpected gate '{}' in CZ KAK output", op.name());
            if let Operation::Gate { qubits, .. } = op {
                prop_assert!(qubits.len() == 1 || qubits.len() == 2);
            }
        }

        let rec = res.reconstruct_matrix(QubitId(0), QubitId(1));
        let err = u.max_difference(&rec);
        record_max_err(err);
        prop_assert!(err < STRICT_TOL, "max error {err:.3e} >= {STRICT_TOL:.3e}");
    }
}

#[test]
fn test_report_worst_random_cz_error() {
    // Runs independently as a quick report; also run proptest explicitly via --nocapture to populate.
    let worst = f64::from_bits(WORST_RANDOM_ERR_BITS.load(Ordering::Relaxed));
    println!("CZ KAK observed worst random U(4) error (so far): {worst:.6e}");
    assert!(worst < STRICT_TOL);
}
