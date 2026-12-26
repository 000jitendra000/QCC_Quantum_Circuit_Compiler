//! Fast easy-factoring norm equation solver for `t† * t = xi` in `Z[omega]`
//! (`xi in Z[sqrt(2)]`, totally positive: `xi >= 0` and `xi• >= 0`).
//!
//! Uses small-prime trial division, deterministic Miller–Rabin, bounded Pollard's rho,
//! Tonelli–Shanks modular square roots, Cornacchia splitting, and Euclidean GCD in
//! `Z[sqrt(2)]` and `Z[omega]`. Zero `unsafe`, zero external crates.

use std::cmp::Ordering;

use crate::gridsynth::bigint::{BigInt, BigUint};
use crate::gridsynth::ring::{ZOmega, ZRoot2};

/// Deterministic prime factorization entry `(prime, exponent)`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct PrimePow {
    p: BigUint,
    e: u32,
}

/// Computes the Legendre symbol `(a / p)` for odd prime `p`.
fn legendre(a: &BigUint, p: &BigUint) -> i32 {
    let rem = a.div_rem(p).1;
    if rem.is_zero() {
        return 0;
    }
    let exp = p.sub_ref(&BigUint::one()).shr_bits(1);
    let r = rem.pow_mod(&exp, p);
    if r.is_one() {
        1
    } else {
        -1
    }
}

/// Tonelli–Shanks: computes `r` with `r^2 ≡ n (mod p)` for odd prime `p`.
pub fn tonelli_shanks(n: &BigUint, p: &BigUint) -> Option<BigUint> {
    let n = n.div_rem(p).1;
    if n.is_zero() {
        return Some(BigUint::zero());
    }
    if p.to_u64() == Some(2) {
        return Some(n);
    }
    if legendre(&n, p) != 1 {
        return None;
    }
    let one = BigUint::one();
    let p_minus_1 = p.sub_ref(&one);
    if p.rem_u32(4) == 3 {
        let exp = p.add_ref(&one).shr_bits(2);
        return Some(n.pow_mod(&exp, p));
    }

    let s = p_minus_1.trailing_zeros().unwrap_or(0);
    let q = p_minus_1.shr_bits(s);

    // Find deterministic quadratic non-residue `z`.
    let mut z = BigUint::from_u64(2);
    while legendre(&z, p) != -1 {
        z = z.add_ref(&one);
    }

    let mut m = s;
    let mut c = z.pow_mod(&q, p);
    let mut t = n.pow_mod(&q, p);
    let mut r = n.pow_mod(&q.add_ref(&one).shr_bits(1), p);

    loop {
        if t.is_one() {
            return Some(r);
        }
        let mut i = 1usize;
        let mut tmp = t.mul_ref(&t).div_rem(p).1;
        while i < m && !tmp.is_one() {
            tmp = tmp.mul_ref(&tmp).div_rem(p).1;
            i += 1;
        }
        if i >= m {
            return None;
        }
        let mut b = c.clone();
        for _ in 0..(m - i - 1) {
            b = b.mul_ref(&b).div_rem(p).1;
        }
        m = i;
        c = b.mul_ref(&b).div_rem(p).1;
        t = t.mul_ref(&c).div_rem(p).1;
        r = r.mul_ref(&b).div_rem(p).1;
    }
}

/// Solves `x^2 + d * y^2 = p` for prime `p` and `d in {1, 2}` using Cornacchia's algorithm.
fn cornacchia(p: &BigUint, d: u64) -> Option<(BigInt, BigInt)> {
    let neg_d = p.sub_ref(&BigUint::from_u64(d % p.to_u64().unwrap_or(u64::MAX)));
    let neg_d_full = if p.to_u64().is_some() {
        neg_d
    } else {
        p.sub_ref(&BigUint::from_u64(d))
    };
    let mut r0 = tonelli_shanks(&neg_d_full, p)?;
    if r0.shl_bits(1) < *p {
        r0 = p.sub_ref(&r0);
    }
    let limit = p.isqrt();
    let mut a = p.clone();
    let mut b = r0;
    while b > limit {
        let r = a.div_rem(&b).1;
        a = b;
        b = r;
    }
    let b2 = b.mul_ref(&b);
    if b2 > *p {
        return None;
    }
    let rem = p.sub_ref(&b2);
    let (y2, r) = rem.div_rem(&BigUint::from_u64(d));
    if !r.is_zero() {
        return None;
    }
    let y = y2.isqrt();
    if y.mul_ref(&y) != y2 {
        return None;
    }
    Some((BigInt::from_unsigned(b), BigInt::from_unsigned(y)))
}

/// Deterministic bounded Pollard's rho factorization returning a non-trivial factor if found.
fn pollard_rho_bounded(n: &BigUint, max_steps: usize) -> Option<BigUint> {
    if n.is_even() {
        return Some(BigUint::from_u64(2));
    }
    let one = BigUint::one();
    for c_val in [1u64, 3, 5, 7, 11] {
        let c = BigUint::from_u64(c_val);
        let mut x = BigUint::from_u64(2);
        let mut y = BigUint::from_u64(2);
        let mut steps = 0usize;
        while steps < max_steps {
            x = x.mul_ref(&x).add_ref(&c).div_rem(n).1;
            y = y.mul_ref(&y).add_ref(&c).div_rem(n).1;
            y = y.mul_ref(&y).add_ref(&c).div_rem(n).1;
            let diff = if x >= y { x.sub_ref(&y) } else { y.sub_ref(&x) };
            let d = diff.gcd(n);
            if d > one && d < *n {
                return Some(d);
            }
            if d == *n {
                break;
            }
            steps += 1;
        }
    }
    None
}

/// Attempts bounded deterministic prime factorization of `n >= 1`.
/// Returns `None` if a hard composite factor exceeds `max_factor_steps` (easy-factoring skip).
fn try_factor_easy(n: &BigUint, max_factor_steps: usize) -> Option<Vec<PrimePow>> {
    let mut rem = n.clone();
    let mut factors: Vec<PrimePow> = Vec::new();
    let mut push_factor = |p: BigUint, e: u32| {
        if let Some(entry) = factors.iter_mut().find(|f| f.p == p) {
            entry.e += e;
        } else {
            factors.push(PrimePow { p, e });
        }
    };

    // 1. Factor out 2.
    if let Some(tz) = rem.trailing_zeros() {
        if tz > 0 {
            push_factor(BigUint::from_u64(2), tz as u32);
            rem = rem.shr_bits(tz);
        }
    }

    // 2. Trial division by odd integers up to a tight bound for fast easy rejection.
    let trial_cap = max_factor_steps.clamp(256, 2000) as u32;
    let mut d = 3u32;
    while d <= trial_cap && !rem.is_one() {
        if (d as u64) * (d as u64) > rem.to_u64().unwrap_or(u64::MAX) {
            break;
        }
        let mut cnt = 0u32;
        while rem.rem_u32(d) == 0 {
            rem = rem.div_rem_u32(d).0;
            cnt += 1;
        }
        if cnt > 0 {
            push_factor(BigUint::from_u64(d as u64), cnt);
        }
        d += 2;
    }

    if rem.is_one() {
        factors.sort_by(|a, b| a.p.cmp(&b.p));
        return Some(factors);
    }

    // 3. Recursive primality + bounded Pollard's rho stack.
    let mut stack = vec![rem];
    let rho_steps = max_factor_steps.clamp(64, 4000);
    let mut splits = 0usize;
    while let Some(cur) = stack.pop() {
        if cur.is_one() {
            continue;
        }
        if cur.is_probable_prime() {
            push_factor(cur, 1);
            continue;
        }
        splits += 1;
        if splits > 12 {
            return None;
        }
        let f = pollard_rho_bounded(&cur, rho_steps)?;
        let other = cur.div_rem(&f).0;
        stack.push(f);
        stack.push(other);
    }

    factors.sort_by(|a, b| a.p.cmp(&b.p));
    Some(factors)
}

/// Normalizes a `Z[sqrt(2)]` element to be doubly positive (`>= 0` and `conj >= 0`) by
/// multiplying by `±1` or `±lambda`, returning `(normalized, unit_pow_lambda)`.
fn make_positive_up_to_lambda(xi: &ZRoot2) -> Option<(ZRoot2, bool)> {
    // Try signs and single lambda factor to make norm sign match.
    let candidates = [
        (xi.clone(), false),
        (xi.neg_ref(), false),
        (xi.mul_ref(&ZRoot2::lambda()), true),
        (xi.mul_ref(&ZRoot2::lambda()).neg_ref(), true),
    ];
    for (c, used_lam) in candidates {
        if c.cmp_zero() == Ordering::Greater && c.conj().cmp_zero() == Ordering::Greater {
            return Some((c, used_lam));
        }
    }
    None
}

/// Finds `t in Z[omega]` with `|t|^2 == pi` (up to `lambda^m` adjustment), where `pi` is an
/// irreducible element of `Z[sqrt(2)]` above a prime `p ≡ 1 (mod 8)`.
fn split_prime_1_mod_8(pi: &ZRoot2, p: &BigUint) -> Option<ZOmega> {
    let one = BigUint::one();
    // Find primitive 8th root of unity mod p: first `i` with `i^2 ≡ -1 (mod p)`, then `z8^2 ≡ i`.
    let neg_one = p.sub_ref(&one);
    let i_mod_p = tonelli_shanks(&neg_one, p)?;
    let z8 = tonelli_shanks(&i_mod_p, p).or_else(|| tonelli_shanks(&p.sub_ref(&i_mod_p), p))?;

    // Check `z8^4 ≡ -1 (mod p)`.
    let z8_4 = z8.pow_mod(&BigUint::from_u64(4), p);
    if z8_4 != neg_one {
        return None;
    }

    // Try both `z8` and `-z8` and `z8^3` so `gcd(pi, omega - z)` hits the factor matching `pi`.
    let z_powers = [
        z8.clone(),
        z8.pow_mod(&BigUint::from_u64(3), p),
        z8.pow_mod(&BigUint::from_u64(5), p),
        z8.pow_mod(&BigUint::from_u64(7), p),
    ];
    let pi_omega = ZOmega::from_zroot2(pi);
    for z_val in z_powers {
        let g = ZOmega::gcd(
            pi_omega.clone(),
            ZOmega {
                a: BigInt::zero(),
                b: BigInt::zero(),
                c: BigInt::one(),
                d: -BigInt::from_unsigned(z_val),
            },
        );
        let mag2 = g.abs_sq();
        // Check if `mag2` associates with `pi` (`mag2 / pi` is a unit `±lambda^m`).
        if mag2.div_exact(pi).is_some() {
            let n_g = mag2.norm().abs();
            if n_g == p.into_bigint() {
                return Some(g);
            }
        }
    }
    None
}

trait IntoBigInt {
    fn into_bigint(self) -> BigInt;
}
impl IntoBigInt for &BigUint {
    fn into_bigint(self) -> BigInt {
        BigInt::from_unsigned(self.clone())
    }
}

/// Adjusts `t` by a power of `lambda` so that `|t|^2` equals `xi` exactly (when `xi / |t|^2`
/// is a totally positive unit `lambda^{2m}`).
fn adjust_unit_power(mut t: ZOmega, xi: &ZRoot2) -> Option<ZOmega> {
    let mut mag2 = t.abs_sq();
    if mag2 == *xi {
        return Some(t);
    }
    let ratio = xi.div_exact(&mag2)?;
    if ratio.norm() != BigInt::one() || ratio.cmp_zero() != Ordering::Greater {
        return None;
    }
    let lam2 = ZRoot2::lambda().mul_ref(&ZRoot2::lambda());
    let lam2_inv = ZRoot2::lambda_inv().mul_ref(&ZRoot2::lambda_inv());
    let lam_om = ZOmega::from_zroot2(&ZRoot2::lambda());
    let lam_inv_om = ZOmega::from_zroot2(&ZRoot2::lambda_inv());

    let mut cur = ratio;
    for _ in 0..256 {
        if cur == ZRoot2::one() {
            debug_assert_eq!(t.abs_sq(), *xi);
            return Some(t);
        }
        if cur.a.is_positive() && cur.b.is_positive() {
            cur = cur.mul_ref(&lam2_inv);
            t = t.mul_ref(&lam_om);
        } else if cur.a.is_positive() && cur.b.is_negative() {
            cur = cur.mul_ref(&lam2);
            t = t.mul_ref(&lam_inv_om);
        } else {
            break;
        }
    }
    mag2 = t.abs_sq();
    if mag2 == *xi {
        Some(t)
    } else {
        None
    }
}

/// Solves `t† * t = xi` in `Z[omega]` for totally positive `xi in Z[sqrt(2)]`.
/// Returns `Ok(None)` if `xi` is unsolvable or too hard to factor within `max_factor_steps`.
pub fn solve_norm_equation(xi: &ZRoot2, max_factor_steps: usize) -> Option<ZOmega> {
    if xi.is_zero() {
        return Some(ZOmega::zero());
    }
    if xi.cmp_zero() != Ordering::Greater || xi.conj().cmp_zero() != Ordering::Greater {
        return None;
    }
    if *xi == ZRoot2::one() {
        return Some(ZOmega::one());
    }

    let norm_bi = xi.norm();
    if norm_bi.is_negative() || norm_bi.is_zero() {
        return None;
    }
    let factors = try_factor_easy(&norm_bi.mag, max_factor_steps)?;

    let mut rem = xi.clone();
    let mut t_acc = ZOmega::one();
    let s2_z2 = ZRoot2::root2();
    let t_two_plus_s2 = ZOmega::from_i64(0, 0, 1, 1); // |1 + ω|^2 = 2 + √2
    let t_s2 = ZOmega::from_zroot2(&s2_z2); // |√2|^2 = 2

    for pf in factors {
        let p = &pf.p;
        if p.to_u64() == Some(2) {
            // Divide out all factors of `sqrt(2)` from `rem`.
            let mut s2_count = 0u32;
            while let Some(q) = rem.div_by_sqrt2_exact() {
                rem = q;
                s2_count += 1;
            }
            let pairs = s2_count / 2;
            for _ in 0..pairs {
                t_acc = t_acc.mul_ref(&t_s2);
            }
            if s2_count % 2 == 1 {
                t_acc = t_acc.mul_ref(&t_two_plus_s2);
            }
            continue;
        }

        let mod8 = p.rem_u32(8);
        match mod8 {
            3 => {
                let p_bi = BigInt::from_unsigned(p.clone());
                let p_z2 = ZRoot2::from_int(p_bi);
                let mut mult = 0u32;
                while let Some(q) = rem.div_exact(&p_z2) {
                    rem = q;
                    mult += 1;
                }
                if mult == 0 {
                    continue;
                }
                if mult % 2 == 1 {
                    let (x, y) = cornacchia(p, 2)?;
                    // |x + y(ω + ω³)|^2 = x^2 + 2 y^2 = p (since ω + ω³ = i√2)
                    let tp = ZOmega {
                        a: y.clone(),
                        b: BigInt::zero(),
                        c: y,
                        d: x,
                    };
                    for _ in 0..(mult / 2) {
                        t_acc = t_acc.mul_ref(&ZOmega::from_zroot2(&p_z2));
                    }
                    t_acc = t_acc.mul_ref(&tp);
                } else {
                    for _ in 0..(mult / 2) {
                        t_acc = t_acc.mul_ref(&ZOmega::from_zroot2(&p_z2));
                    }
                }
            }
            5 => {
                let p_bi = BigInt::from_unsigned(p.clone());
                let p_z2 = ZRoot2::from_int(p_bi);
                let mut mult = 0u32;
                while let Some(q) = rem.div_exact(&p_z2) {
                    rem = q;
                    mult += 1;
                }
                if mult == 0 {
                    continue;
                }
                if mult % 2 == 1 {
                    let (x, y) = cornacchia(p, 1)?;
                    // |x + yω²|^2 = x^2 + y^2 = p
                    let tp = ZOmega {
                        a: BigInt::zero(),
                        b: y,
                        c: BigInt::zero(),
                        d: x,
                    };
                    for _ in 0..(mult / 2) {
                        t_acc = t_acc.mul_ref(&ZOmega::from_zroot2(&p_z2));
                    }
                    t_acc = t_acc.mul_ref(&tp);
                } else {
                    for _ in 0..(mult / 2) {
                        t_acc = t_acc.mul_ref(&ZOmega::from_zroot2(&p_z2));
                    }
                }
            }
            7 => {
                // `p` splits in Z[sqrt(2)] into `(pi1, pi2)`, both inert in Z[omega]/Z[sqrt(2)].
                // Solvable iff each prime's multiplicity in `rem` is even!
                let r = tonelli_shanks(&BigUint::from_u64(2), p)?;
                let p_z2 = ZRoot2::from_int(BigInt::from_unsigned(p.clone()));
                let pi1 = ZRoot2::gcd(
                    p_z2.clone(),
                    ZRoot2 {
                        a: BigInt::from_unsigned(r),
                        b: BigInt::one(),
                    },
                );
                let pi2 = pi1.conj();
                for pi in [pi1, pi2] {
                    let mut mult = 0u32;
                    while let Some(q) = rem.div_exact(&pi) {
                        rem = q;
                        mult += 1;
                    }
                    if mult % 2 != 0 {
                        return None;
                    }
                    let pi_om = ZOmega::from_zroot2(&pi);
                    for _ in 0..(mult / 2) {
                        t_acc = t_acc.mul_ref(&pi_om);
                    }
                }
            }
            1 => {
                // `p` splits in Z[sqrt(2)] into `(pi1, pi2)`, each splitting further in Z[omega].
                let r = tonelli_shanks(&BigUint::from_u64(2), p)?;
                let p_z2 = ZRoot2::from_int(BigInt::from_unsigned(p.clone()));
                let pi1 = ZRoot2::gcd(
                    p_z2,
                    ZRoot2 {
                        a: BigInt::from_unsigned(r),
                        b: BigInt::one(),
                    },
                );
                let pi2 = pi1.conj();
                for pi in [pi1, pi2] {
                    let mut mult = 0u32;
                    while let Some(q) = rem.div_exact(&pi) {
                        rem = q;
                        mult += 1;
                    }
                    if mult == 0 {
                        continue;
                    }
                    let (pi_pos, _) = make_positive_up_to_lambda(&pi)?;
                    let tp = split_prime_1_mod_8(&pi_pos, p)?;
                    for _ in 0..mult {
                        t_acc = t_acc.mul_ref(&tp);
                    }
                }
            }
            _ => return None,
        }
    }

    adjust_unit_power(t_acc, xi)
}
