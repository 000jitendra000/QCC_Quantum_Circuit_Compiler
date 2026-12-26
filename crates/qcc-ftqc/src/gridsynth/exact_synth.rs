//! Exact Kliuchnikov–Maslov–Mosca (`KMM`) synthesis mapping any unitary column
//! `(u, t) in D[omega]^2` (`|u|^2 + |t|^2 == 1`) into `{H, S, Sdg, T, Tdg}` with
//! `T`-count `<= sde(|u|^2)`. Zero `unsafe`, zero external crates.

use crate::error::FtqcError;
use crate::gridsynth::ring::{DOmega, ZOmega};
use crate::solovay_kitaev::{peephole_simplify, CliffordTGate};

/// Extracts `p mod 8` if `z == omega^p`, else `None`.
fn match_omega_power(z: &ZOmega) -> Option<u8> {
    if z.is_zero() {
        return None;
    }
    let abs2 = z.abs_sq();
    if !abs2.b.is_zero() || abs2.a != crate::gridsynth::bigint::BigInt::one() {
        return None;
    }
    (0u8..8).find(|&p| *z == ZOmega::omega_pow(p as i64))
}

/// Appends the exact `H`-free diagonal Clifford+T sequence for `T^p` (`p mod 8`).
fn push_t_pow(gates: &mut Vec<CliffordTGate>, p: u8) {
    match p % 8 {
        0 => {}
        1 => gates.push(CliffordTGate::T),
        2 => gates.push(CliffordTGate::S),
        3 => {
            gates.push(CliffordTGate::S);
            gates.push(CliffordTGate::T);
        }
        4 => {
            gates.push(CliffordTGate::S);
            gates.push(CliffordTGate::S);
        }
        5 => {
            gates.push(CliffordTGate::S);
            gates.push(CliffordTGate::S);
            gates.push(CliffordTGate::T);
        }
        6 => gates.push(CliffordTGate::Sdg),
        7 => gates.push(CliffordTGate::Tdg),
        _ => unreachable!(),
    }
}

/// Exact synthesis of `U = [[u, -t†], [t, u†]] in SU_2(D[omega])` into a `Vec<CliffordTGate>`
/// in QCC execution order (`gates[0]` applied first) up to exact global phase `omega^r`.
///
/// Guarantees `T`-count `<= sde(|u|^2)` before peephole simplification.
pub fn synthesize_exact_domega(
    u_in: &DOmega,
    t_in: &DOmega,
) -> Result<Vec<CliffordTGate>, FtqcError> {
    if !DOmega::is_unit_column(u_in, t_in) {
        return Err(FtqcError::GridsynthError(
            "exact_synth received non-unit D[omega] column".to_string(),
        ));
    }

    let mut u = u_in.clone();
    let mut t = t_in.clone();
    u.reduce();
    t.reduce();

    // We apply left-multiplications `G_r ... G_1 U = C` (where `C` is a trivial Clifford)
    // so `U = G_1† ... G_r† C`. Store `(G_i†)` in reverse execution order and prepend `C`.
    let mut left_inverses: Vec<CliffordTGate> = Vec::new();
    let max_iters = u.sde_abs_sq().max(t.sde_abs_sq()) * 2 + 16;

    for _ in 0..max_iters {
        let cur_sde = u.sde_abs_sq().max(t.sde_abs_sq());
        if cur_sde == 0 {
            break;
        }

        // Prefer 0-T shifts (`p=0 -> I`, `p=2 -> S`) before 1-T shifts (`p=1 -> T`, `p=3 -> ST`).
        const P_ORDER: [u8; 4] = [0, 2, 1, 3];
        let mut chosen: Option<(Vec<u8>, DOmega, DOmega)> = None;
        for p in P_ORDER {
            let neg_p = (8 - p) % 8;
            let tp = t.mul_omega_pow(neg_p);
            let nu = u.add_ref(&tp).div_sqrt2();
            let nt = u.sub_ref(&tp).div_sqrt2();
            let new_sde = nu.sde_abs_sq().max(nt.sde_abs_sq());
            if new_sde < cur_sde {
                chosen = Some((vec![p], nu, nt));
                break;
            }
        }

        // 2. If `(u, t)` sits in the `(W1, W3)` parity coset, a 2-step `H * T^{-q} * H * T^{-p}`
        //    bridges through `(W2, W2)` and strictly lowers `sde` by 1 (Ross–Selinger Lemma 6.2).
        //    Search in increasing `T`-cost order (`0 -> 1 -> 2`).
        if chosen.is_none() {
            let mut best: Option<(u8, Vec<u8>, DOmega, DOmega)> = None;
            for p in P_ORDER {
                let neg_p = (8 - p) % 8;
                let tp = t.mul_omega_pow(neg_p);
                let u1 = u.add_ref(&tp).div_sqrt2();
                let t1 = u.sub_ref(&tp).div_sqrt2();
                if u1.sde_abs_sq().max(t1.sde_abs_sq()) > cur_sde {
                    continue;
                }
                let cp = p % 2;
                for q in P_ORDER {
                    let cost = cp + (q % 2);
                    if best.as_ref().is_some_and(|(bc, _, _, _)| cost >= *bc) {
                        continue;
                    }
                    let neg_q = (8 - q) % 8;
                    let tq = t1.mul_omega_pow(neg_q);
                    let u2 = u1.add_ref(&tq).div_sqrt2();
                    let t2 = u1.sub_ref(&tq).div_sqrt2();
                    if u2.sde_abs_sq().max(t2.sde_abs_sq()) < cur_sde {
                        best = Some((cost, vec![p, q], u2, t2));
                        if cost == 0 {
                            break;
                        }
                    }
                }
                if best.as_ref().is_some_and(|(bc, _, _, _)| *bc == 0) {
                    break;
                }
            }
            if let Some((_, ps, nu, nt)) = best {
                chosen = Some((ps, nu, nt));
            }
        }

        // 3. Fallback 3-step bridge for rare low-`sde` Clifford-coset boundaries (`sde <= 4`).
        if chosen.is_none() && cur_sde <= 4 {
            'outer3: for p in 0u8..4 {
                let neg_p = (8 - p) % 8;
                let tp = t.mul_omega_pow(neg_p);
                let u1 = u.add_ref(&tp).div_sqrt2();
                let t1 = u.sub_ref(&tp).div_sqrt2();
                if u1.sde_abs_sq().max(t1.sde_abs_sq()) > cur_sde {
                    continue;
                }
                for q in 0u8..4 {
                    let neg_q = (8 - q) % 8;
                    let tq = t1.mul_omega_pow(neg_q);
                    let u2 = u1.add_ref(&tq).div_sqrt2();
                    let t2 = u1.sub_ref(&tq).div_sqrt2();
                    if u2.sde_abs_sq().max(t2.sde_abs_sq()) > cur_sde {
                        continue;
                    }
                    for r in 0u8..4 {
                        let neg_r = (8 - r) % 8;
                        let tr = t2.mul_omega_pow(neg_r);
                        let u3 = u2.add_ref(&tr).div_sqrt2();
                        let t3 = u2.sub_ref(&tr).div_sqrt2();
                        if u3.sde_abs_sq().max(t3.sde_abs_sq()) < cur_sde {
                            chosen = Some((vec![p, q, r], u3, t3));
                            break 'outer3;
                        }
                    }
                }
            }
        }

        let Some((ps, nu, nt)) = chosen else {
            return Err(FtqcError::GridsynthError(format!(
                "KMM stalled at sde={cur_sde} (u.k={}, t.k={})",
                u.k, t.k
            )));
        };

        // We applied `H * T^{-p}` in order `p_0, p_1, ...` on the left; record their inverses
        // `T^{p_i} * H` in reverse execution order (reversed when appended after terminal `C`).
        for p in ps {
            let mut tp_gates = Vec::new();
            push_t_pow(&mut tp_gates, p);
            for g in tp_gates.into_iter().rev() {
                left_inverses.push(g);
            }
            left_inverses.push(CliffordTGate::H);
        }

        u = nu;
        t = nt;
    }

    // Now `sde == 0`, so `(u, t)` is either `(omega^a, 0)` or `(0, omega^b)`.
    let mut seq: Vec<CliffordTGate> = Vec::new();
    if t.z.is_zero() {
        let p_u = match_omega_power(&u.z).ok_or_else(|| {
            FtqcError::GridsynthError("terminal u is not a power of omega".to_string())
        })?;
        // Matrix `diag(omega^a, omega^{-a}) = e^{i a pi/4} * diag(1, omega^{-2a}) = e^{...} * T^{-2a}`.
        let z_pow = (8 - ((2 * p_u) % 8)) % 8;
        push_t_pow(&mut seq, z_pow);
    } else if u.z.is_zero() {
        let p_t = match_omega_power(&t.z).ok_or_else(|| {
            FtqcError::GridsynthError("terminal t is not a power of omega".to_string())
        })?;
        // Matrix `[[0, -omega^{-b}], [omega^b, 0]] = e^{...} * T^{-2b} * X`.
        // Execution order for `T^{-2b} * X`: `[X, T^{-2b}]`, where `X = H * S * S * H`.
        seq.push(CliffordTGate::H);
        seq.push(CliffordTGate::S);
        seq.push(CliffordTGate::S);
        seq.push(CliffordTGate::H);
        let z_pow = (8 - ((2 * p_t) % 8)) % 8;
        push_t_pow(&mut seq, z_pow);
    } else {
        return Err(FtqcError::GridsynthError(
            "KMM synthesis did not reach a terminal Clifford matrix".to_string(),
        ));
    }

    // Append `left_inverses` in reverse so execution order is `[C, G_r†, ..., G_1†]`,
    // yielding combined matrix `G_1† * ... * G_r† * C = U`.
    seq.extend(left_inverses.into_iter().rev());
    Ok(peephole_simplify(&seq))
}
