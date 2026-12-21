//! Exact single-qubit Clifford and dihedral / `k * pi/4` fast paths (`ADR-0015`, `V4-S08.P129.T02`).
//!
//! Lowering exact gates directly avoids Solovay–Kitaev recursion noise and yields
//! `< 1e-14` matrix error up to global phase with `0` or `1` `T` gates.

use std::f64::consts::PI;

use crate::solovay_kitaev::base_set::{BasicApproximationNet, CliffordTGate};
use crate::solovay_kitaev::commutator::Su2Quat;

/// Exact `rz(k * pi/4)` lowering for `k` normalized modulo 8 into `{H, S, Sdg, T, Tdg}`.
pub fn exact_rz_k_pi_4(k_mod_8: u8) -> Vec<CliffordTGate> {
    match k_mod_8 % 8 {
        0 => Vec::new(),
        1 => vec![CliffordTGate::T],
        2 => vec![CliffordTGate::S],
        3 => vec![CliffordTGate::S, CliffordTGate::T],
        4 => vec![CliffordTGate::S, CliffordTGate::S],
        5 => vec![CliffordTGate::S, CliffordTGate::S, CliffordTGate::T],
        6 => vec![CliffordTGate::Sdg],
        7 => vec![CliffordTGate::Tdg],
        _ => unreachable!(),
    }
}

/// Checks whether `angle_rad` equals `k * pi/4` within `tol` and returns `k mod 8`.
#[inline]
pub fn match_k_pi_4(angle_rad: f64, tol: f64) -> Option<u8> {
    let quarter_pi = PI * 0.25;
    let scaled = angle_rad / quarter_pi;
    let nearest = scaled.round();
    if (scaled - nearest).abs() <= tol / quarter_pi.max(1e-12) {
        Some((nearest as i64).rem_euclid(8) as u8)
    } else {
        None
    }
}

/// Exact fast path for `rz(angle_rad)` when `angle_rad ≈ k * pi/4`.
pub fn try_exact_rz(angle_rad: f64, tol: f64) -> Option<Vec<CliffordTGate>> {
    match_k_pi_4(angle_rad, tol).map(exact_rz_k_pi_4)
}

/// Exact fast path for `rx(angle_rad)` via `R_x(theta) = H * R_z(theta) * H`.
pub fn try_exact_rx(angle_rad: f64, tol: f64) -> Option<Vec<CliffordTGate>> {
    let k = match_k_pi_4(angle_rad, tol)?;
    if k == 0 {
        return Some(Vec::new());
    }
    let mid = exact_rz_k_pi_4(k);
    let mut seq = Vec::with_capacity(mid.len() + 2);
    seq.push(CliffordTGate::H);
    seq.extend_from_slice(&mid);
    seq.push(CliffordTGate::H);
    Some(seq)
}

/// Exact fast path for `ry(angle_rad)` via `R_y(theta) = S * H * R_z(theta) * H * S†`.
///
/// In QCC execution order (left multiplication): `[Sdg, H, ...rz..., H, S]`.
pub fn try_exact_ry(angle_rad: f64, tol: f64) -> Option<Vec<CliffordTGate>> {
    let k = match_k_pi_4(angle_rad, tol)?;
    if k == 0 {
        return Some(Vec::new());
    }
    let mid = exact_rz_k_pi_4(k);
    let mut seq = Vec::with_capacity(mid.len() + 4);
    seq.push(CliffordTGate::Sdg);
    seq.push(CliffordTGate::H);
    seq.extend_from_slice(&mid);
    seq.push(CliffordTGate::H);
    seq.push(CliffordTGate::S);
    Some(seq)
}

/// Exact fast-path lookup for any `SU(2)` matrix matching either:
/// - any of the 24 single-qubit Cliffords (`0` `T`), or
/// - any of the 72 single-`T` Clifford coset elements `C1 * T * C2` (`1` `T`).
pub fn try_exact_unitary(
    target: Su2Quat,
    net: &BasicApproximationNet,
    tol: f64,
) -> Option<(Vec<CliffordTGate>, f64)> {
    // 1. Check all 24 exact Cliffords first (0 T gates).
    let mut best_c: Option<(usize, f64)> = None;
    for (idx, c) in net.cliffords().iter().enumerate() {
        let d = target.phase_invariant_dist(c.quat);
        if d <= tol {
            match best_c {
                None => best_c = Some((idx, d)),
                Some((bi, bd)) => {
                    let cur_len = net.cliffords()[bi].gates.len();
                    if c.gates.len() < cur_len || (c.gates.len() == cur_len && d < bd) {
                        best_c = Some((idx, d));
                    }
                }
            }
        }
    }
    if let Some((idx, d)) = best_c {
        return Some((net.cliffords()[idx].gates.clone(), d));
    }

    // 2. Check all 72 single-T dihedral/Clifford-coset elements (1 T gate).
    let mut best_t: Option<(usize, f64)> = None;
    for (idx, st) in net.single_t_coset().iter().enumerate() {
        let d = target.phase_invariant_dist(st.quat);
        if d <= tol {
            match best_t {
                None => best_t = Some((idx, d)),
                Some((bi, bd)) => {
                    let cur_len = net.single_t_coset()[bi].gates.len();
                    if st.gates.len() < cur_len || (st.gates.len() == cur_len && d < bd) {
                        best_t = Some((idx, d));
                    }
                }
            }
        }
    }
    best_t.map(|(idx, d)| (net.single_t_coset()[idx].gates.clone(), d))
}
