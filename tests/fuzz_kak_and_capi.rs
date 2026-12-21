//! Deterministic pure-Rust KAK 4x4 synthesis fuzz stress harness (Stage V4-S09 Phase 136).
//!
//! Offline sanctioned fallback for `cargo-fuzz`/libFuzzer (`ADR-0016`): uses deterministic
//! `SplitMix64` to test >= 2,000 random `U(4)` matrices across `{cx}`, `{cz}`, and bounded
//! `{rzz}` (`0 < theta <= pi/2`) native bases, asserting `< 1e-11` unitary reconstruction up
//! to one common global phase and `<= 3` entanglers.

use std::f64::consts::{FRAC_PI_2, PI};
use std::time::Instant;

use qcc::ir::QubitId;
use qcc::quantum::gate_matrix::{kron_2x2, matrix_cx, matrix_cz, matrix_rx, matrix_ry, matrix_rz};
use qcc::quantum::{Angle, Matrix2x2, Matrix4x4};
use qcc::synthesis::{reconstruct_operations_matrix, KakCxDirection, KakSynthesizer};
use qcc::target::SingleQubitBasis;

struct SplitMix64(u64);

impl SplitMix64 {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn next_angle(&mut self) -> Angle {
        let u = (self.next_u64() as f64) / (u64::MAX as f64);
        Angle::from_radians((u * 2.0 - 1.0) * PI)
    }
}

fn random_1q(rng: &mut SplitMix64) -> Matrix2x2 {
    let a = rng.next_angle();
    let b = rng.next_angle();
    let c = rng.next_angle();
    matrix_rz(c).matmul(&matrix_ry(b)).matmul(&matrix_rz(a))
}

/// Builds a rich random `U(4)` matrix via Cartan product `K2 * exp(-i*(x XX + y YY + z ZZ)) * K1`.
fn random_u4(rng: &mut SplitMix64, mode: usize) -> Matrix4x4 {
    let k1 = kron_2x2(&random_1q(rng), &random_1q(rng));
    let k2 = kron_2x2(&random_1q(rng), &random_1q(rng));
    let ent = match mode % 4 {
        0 => Matrix4x4::identity(),
        1 => matrix_cx(),
        2 => matrix_cz()
            .matmul(&kron_2x2(&random_1q(rng), &random_1q(rng)))
            .matmul(&matrix_cx()),
        _ => {
            let rx0 = kron_2x2(&matrix_rx(rng.next_angle()), &matrix_ry(rng.next_angle()));
            matrix_cx().matmul(&rx0).matmul(&matrix_cz())
        }
    };
    k2.matmul(&ent).matmul(&k1)
}

fn max_err_up_to_global_phase(target: &Matrix4x4, actual: &Matrix4x4) -> f64 {
    let prod = actual.adjoint().matmul(target);
    let tr = prod.trace();
    let tr_norm = tr.norm();
    if tr_norm < 1e-12 {
        return 1.0;
    }
    let phase = tr / tr_norm;
    let scaled = actual.scale(phase);
    target.max_difference(&scaled)
}

#[test]
fn fuzz_kak_4x4_cx_cz_and_rzz_2400_cases() {
    let t0 = Instant::now();
    let mut rng = SplitMix64(0xDEAD_BEEF_0000_0136);
    let cx_synth = KakSynthesizer::new();
    let cz_synth = KakSynthesizer::new().with_one_qubit_basis(SingleQubitBasis::RzSx);
    let rzz_synth = KakSynthesizer::new().with_one_qubit_basis(SingleQubitBasis::RzSx);
    let q0 = QubitId(0);
    let q1 = QubitId(1);

    let cases_per_basis = 800usize; // 800 x 3 = 2,400 total random U(4) cases!
    let mut worst_cx_err = 0.0f64;
    let mut worst_cz_err = 0.0f64;
    let mut worst_rzz_err = 0.0f64;

    for i in 0..cases_per_basis {
        let u = random_u4(&mut rng, i);

        // 1. CX-native basis (<= 3 CX).
        let r_cx = cx_synth
            .synthesize(&u, q0, q1, KakCxDirection::C0T1)
            .unwrap_or_else(|e| panic!("CX KAK failed at iter {i}: {e}"));
        assert!(
            r_cx.cx_count <= 3,
            "CX count {} > 3 at iter {i}",
            r_cx.cx_count
        );
        let m_cx = reconstruct_operations_matrix(&r_cx.operations, q0, q1);
        let e_cx = max_err_up_to_global_phase(&u, &m_cx);
        assert!(e_cx < 1e-11, "CX KAK error {e_cx:.3e} >= 1e-11 at iter {i}");
        worst_cx_err = worst_cx_err.max(e_cx);

        // 2. CZ-native Heron basis (<= 3 CZ).
        let r_cz = cz_synth
            .synthesize_cz(&u, q0, q1)
            .unwrap_or_else(|e| panic!("CZ KAK failed at iter {i}: {e}"));
        assert!(
            r_cz.cz_count <= 3,
            "CZ count {} > 3 at iter {i}",
            r_cz.cz_count
        );
        let m_cz = reconstruct_operations_matrix(&r_cz.operations, q0, q1);
        let e_cz = max_err_up_to_global_phase(&u, &m_cz);
        assert!(e_cz < 1e-11, "CZ KAK error {e_cz:.3e} >= 1e-11 at iter {i}");
        worst_cz_err = worst_cz_err.max(e_cz);

        // 3. Fractional Heron CZ + bounded RZZ(theta in (0, pi/2]).
        let r_rzz = rzz_synth
            .synthesize_cz_rzz(&u, q0, q1, true)
            .unwrap_or_else(|e| panic!("RZZ KAK failed at iter {i}: {e}"));
        assert!(
            r_rzz.cz_count + r_rzz.rzz_count <= 3,
            "CZ+RZZ entangler count {} > 3 at iter {i}",
            r_rzz.cz_count + r_rzz.rzz_count
        );
        for op in &r_rzz.operations {
            if let qcc::ir::Operation::Gate {
                gate_name,
                parameters,
                ..
            } = op
            {
                if gate_name.eq_ignore_ascii_case("rzz") {
                    let theta = parameters[0].as_constant().unwrap();
                    assert!(
                        theta.is_finite() && theta > 0.0 && theta <= FRAC_PI_2 + 1e-12,
                        "out-of-domain rzz({theta}) at iter {i}"
                    );
                }
            }
        }
        let m_rzz = reconstruct_operations_matrix(&r_rzz.operations, q0, q1);
        let e_rzz = max_err_up_to_global_phase(&u, &m_rzz);
        assert!(
            e_rzz < 1e-11,
            "RZZ KAK error {e_rzz:.3e} >= 1e-11 at iter {i}"
        );
        worst_rzz_err = worst_rzz_err.max(e_rzz);
    }

    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    println!(
        "KAK_FUZZ_2400: cx_worst={worst_cx_err:.3e} cz_worst={worst_cz_err:.3e} rzz_worst={worst_rzz_err:.3e} ms={ms:.2}"
    );
}
