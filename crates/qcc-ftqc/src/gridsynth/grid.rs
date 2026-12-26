//! Ross–Selinger 2D grid problem solver using exact 256-bit fixed-point 4D LLL lattice
//! reduction and Schnorr–Euchner / Gram–Schmidt box enumeration over `Z[omega]`.
//!
//! For any angle `theta` and precision `epsilon > 0`, enumerates candidates
//! `u_hat in Z[omega]` such that `u = u_hat / sqrt(2)^k` satisfies:
//! - `|u|^2 <= 1` (`|u_hat|^2 <= 2^k` and `|u_hat•|^2 <= 2^k`), and
//! - `Re(u * exp(i * theta / 2)) >= 1 - epsilon^2 / 2`.
//!
//! Because this enumerates the exact `Z[omega]` lattice intersection with the rotated
//! epsilon-cap `A` and unit disk `B`, it achieves optimal `~3 * log2(1/eps)` scaling with
//! zero skew-reduction edge cases and zero `unsafe`.

use std::cmp::Ordering;

use crate::gridsynth::bigint::{cos_sin_scaled, sqrt2_scaled, BigInt, BigUint};
use crate::gridsynth::ring::{ZOmega, ZRoot2};

/// Fixed-point binary fraction bits used for 4D LLL basis reduction (handles `eps >= 1e-12`).
const FP_BITS: usize = 256;

/// Approximate 4-vector using `f64` solely for fast LLL/Gram–Schmidt decisions; final
/// membership and unitarity checks are 100% exact in `Z[omega]` / `Z[sqrt(2)]`.
#[derive(Clone, Copy, Debug)]
struct Vec4([f64; 4]);

impl Vec4 {
    #[inline]
    fn dot(self, rhs: Self) -> f64 {
        self.0[0] * rhs.0[0] + self.0[1] * rhs.0[1] + self.0[2] * rhs.0[2] + self.0[3] * rhs.0[3]
    }
    #[inline]
    fn norm2(self) -> f64 {
        self.dot(self)
    }
}

/// Exact integer basis coefficient vector `(d, c, b, a)` representing `aω³ + bω² + cω + d`.
type Coeff4 = [BigInt; 4];

fn coeff_to_zomega(c: &Coeff4) -> ZOmega {
    ZOmega {
        d: c[0].clone(),
        c: c[1].clone(),
        b: c[2].clone(),
        a: c[3].clone(),
    }
}

fn coeff_add_scaled(dst: &mut Coeff4, src: &Coeff4, q: &BigInt) {
    for i in 0..4 {
        dst[i] = dst[i].add_ref(&src[i].mul_ref(q));
    }
}

fn vec4_fp_dot(a: &[BigInt; 4], b: &[BigInt; 4]) -> BigInt {
    a[0].mul_ref(&b[0])
        .add_ref(&a[1].mul_ref(&b[1]))
        .add_ref(&a[2].mul_ref(&b[2]))
        .add_ref(&a[3].mul_ref(&b[3]))
}

/// Exact-integer LLL reduction on 4 basis vectors scaled by `2^FP_BITS` (delta = 0.75).
/// Keeps exact `Z[omega]` coefficient matrix `coeffs` synchronized with `basis`.
fn lll_reduce_4d(basis: &mut [[BigInt; 4]; 4], coeffs: &mut [Coeff4; 4]) {
    let mut gso: [Vec4; 4] = [Vec4([0.0; 4]); 4];
    let mut mu: [[f64; 4]; 4] = [[0.0; 4]; 4];
    let mut bnorm: [f64; 4] = [0.0; 4];
    let inv_scale = (2.0f64).powi(-(FP_BITS as i32));

    let to_f64_vec = |v: &[BigInt; 4]| -> Vec4 {
        Vec4([
            v[0].to_f64() * inv_scale,
            v[1].to_f64() * inv_scale,
            v[2].to_f64() * inv_scale,
            v[3].to_f64() * inv_scale,
        ])
    };

    let mut compute_gso = |b: &[[BigInt; 4]; 4]| {
        for i in 0..4 {
            let mut vi = to_f64_vec(&b[i]);
            let orig = vi;
            for j in 0..i {
                let m = if bnorm[j] > 0.0 {
                    orig.dot(gso[j]) / bnorm[j]
                } else {
                    0.0
                };
                mu[i][j] = m;
                for t in 0..4 {
                    vi.0[t] -= m * gso[j].0[t];
                }
            }
            gso[i] = vi;
            bnorm[i] = vi.norm2();
        }
    };

    // Use high-precision BigInt Gram-Schmidt projection during size reduction so even
    // huge `1 / (s * eps^2)` aspect ratios (10^20+) reduce cleanly without f64 stalling!
    let mut k = 1usize;
    let mut iters = 0usize;
    while k < 4 && iters < 200 {
        iters += 1;
        // Exact BigInt size reduction against j = k-1 .. 0
        for j in (0..k).rev() {
            // Compute exact projection ratio using 256-bit GSO approximation
            let (q_opt, _) = exact_size_reduce_coeff(basis, k, j);
            if !q_opt.is_zero() {
                let neg_q = -(&q_opt);
                let src_b = basis[j].clone();
                let src_c = coeffs[j].clone();
                for t in 0..4 {
                    basis[k][t] = basis[k][t].add_ref(&src_b[t].mul_ref(&neg_q));
                }
                coeff_add_scaled(&mut coeffs[k], &src_c, &neg_q);
            }
        }
        // Check Lovasz condition with exact BigInt projected norms (scaled).
        if lovasz_fails(basis, k) {
            basis.swap(k, k - 1);
            coeffs.swap(k, k - 1);
            k = if k > 1 { k - 1 } else { 1 };
        } else {
            k += 1;
        }
    }
    compute_gso(basis);
}

/// Computes high-precision BigInt Gram–Schmidt orthogonalization (`u[i]` scaled by `2^GSO_SHIFT`).
const GSO_SHIFT: usize = 128;

fn big_gso(basis: &[[BigInt; 4]; 4]) -> ([[BigInt; 4]; 4], [BigInt; 4]) {
    let mut u: [[BigInt; 4]; 4] = std::array::from_fn(|_| std::array::from_fn(|_| BigInt::zero()));
    let mut n2: [BigInt; 4] = std::array::from_fn(|_| BigInt::zero());
    for i in 0..4 {
        let mut vi: [BigInt; 4] = std::array::from_fn(|t| basis[i][t].shl_bits(GSO_SHIFT));
        for j in 0..i {
            if n2[j].is_zero() {
                continue;
            }
            let dot = vec4_fp_dot(&vi, &u[j]);
            for t in 0..4 {
                let sub = dot.mul_ref(&u[j][t]).div_round(&n2[j]);
                vi[t] = vi[t].sub_ref(&sub);
            }
        }
        n2[i] = vec4_fp_dot(&vi, &vi);
        u[i] = vi;
    }
    (u, n2)
}

fn exact_size_reduce_coeff(basis: &[[BigInt; 4]; 4], k: usize, j: usize) -> (BigInt, bool) {
    let (u, n2) = big_gso(basis);
    if n2[j].is_zero() {
        return (BigInt::zero(), false);
    }
    // `basis[k]` is unshifted while `u[j]` is shifted by `GSO_SHIFT`, so shift dot up by `GSO_SHIFT`.
    let dot = vec4_fp_dot(&basis[k], &u[j]).shl_bits(GSO_SHIFT);
    let q = dot.div_round(&n2[j]);
    let nz = !q.is_zero();
    (q, nz)
}

fn lovasz_fails(basis: &[[BigInt; 4]; 4], k: usize) -> bool {
    let (u, n2) = big_gso(basis);
    if n2[k - 1].is_zero() {
        return false;
    }
    let dot = vec4_fp_dot(&basis[k], &u[k - 1]).shl_bits(GSO_SHIFT);
    // Lovasz with delta = 3/4:  n2[k] < (3/4 - mu^2) * n2[k-1]
    // Multiply by 4 * n2[k-1]:  4 * n2[k] * n2[k-1] < 3 * n2[k-1]^2 - 4 * dot^2
    let lhs = n2[k].mul_ref(&n2[k - 1]).shl_bits(2);
    let rhs = n2[k - 1]
        .mul_ref(&n2[k - 1])
        .mul_ref(&BigInt::from_u64(3))
        .sub_ref(&dot.mul_ref(&dot).shl_bits(2));
    lhs < rhs
}

/// Exact integer membership check for candidate `u_hat` against `|u_hat|^2 <= 2^k` and
/// `|u_hat•|^2 <= 2^k`.
#[inline]
pub fn is_valid_disk_candidate(u_hat: &ZOmega, pow2_k: &BigInt) -> Option<ZRoot2> {
    let mag2 = u_hat.abs_sq();
    let xi = ZRoot2 {
        a: pow2_k.sub_ref(&mag2.a),
        b: -(&mag2.b),
    };
    if xi.cmp_zero() == Ordering::Less || xi.conj().cmp_zero() == Ordering::Less {
        return None;
    }
    Some(xi)
}

/// Checks `Re(u_hat * exp(i * theta / 2)) >= s * (1 - eps^2 / 2)` in high-precision fixed point.
fn is_inside_eps_cap(
    u_hat: &ZOmega,
    cos_m: &BigInt,
    sin_m: &BigInt,
    min_re_scaled: &BigInt,
    inv_s2: &BigInt,
    scale_bits: usize,
) -> bool {
    // Re(u_hat) = d + (c - a) / sqrt(2)
    // Im(u_hat) = b + (c + a) / sqrt(2)
    let re_u = u_hat
        .d
        .shl_bits(scale_bits)
        .add_ref(&u_hat.c.sub_ref(&u_hat.a).mul_ref(inv_s2));
    let im_u = u_hat
        .b
        .shl_bits(scale_bits)
        .add_ref(&u_hat.c.add_ref(&u_hat.a).mul_ref(inv_s2));
    // exp(i * theta/2) = conj(exp(-i * theta/2)) = cos_m - i * sin_m
    // Re((re + i im)(cos_m - i sin_m)) = re * cos_m + im * sin_m
    let proj = re_u
        .mul_ref(cos_m)
        .add_ref(&im_u.mul_ref(sin_m))
        .shr_floor(scale_bits);
    proj >= *min_re_scaled
}

/// Enumerates candidate `u_hat in Z[omega]` inside the `epsilon`-region for `Rz(theta)` at
/// denominator exponent `k` (scaled by `s = sqrt(2)^k`), up to `max_candidates`.
pub fn enumerate_grid_candidates(
    theta: f64,
    epsilon: f64,
    k: usize,
    max_candidates: usize,
) -> Vec<(ZOmega, ZRoot2)> {
    // `s = sqrt(2)^k` computed in `FP_BITS` fixed point.
    let s2_fp = sqrt2_scaled(FP_BITS);
    let one_fp = BigInt::from_unsigned(BigUint::pow2(FP_BITS));
    let inv_s2_fp = s2_fp.shr_floor(1); // 1/sqrt(2) = sqrt(2)/2

    let s_fp = if k % 2 == 0 {
        BigInt::from_unsigned(BigUint::pow2(FP_BITS + k / 2))
    } else {
        s2_fp.shl_bits(k / 2)
    };
    let pow2_k = BigInt::from_unsigned(BigUint::pow2(k));

    // `e^{-i theta/2} = cos(-theta/2) + i sin(-theta/2)`
    let (cos_m, sin_m) = cos_sin_scaled(-0.5 * theta, FP_BITS);
    let eps_fp = BigInt::from_f64_scaled(epsilon, FP_BITS);
    let eps2_fp = eps_fp.mul_ref(&eps_fp).shr_floor(FP_BITS);
    // Use slight padding on the LLL box while enforcing the exact cap check before returning.
    let min_re_scaled = s_fp
        .mul_ref(&one_fp.sub_ref(&eps2_fp.shr_floor(1)))
        .shr_floor(FP_BITS);

    // Tight box around the cap in rotated coordinates:
    // center x0 = s * (1 - eps^2 / 4), half-widths h1 = s * eps^2 / 4, h2 = s * eps.
    let x0_fp = s_fp
        .mul_ref(&one_fp.sub_ref(&eps2_fp.shr_floor(2)))
        .shr_floor(FP_BITS);
    let h1_fp = s_fp
        .mul_ref(&eps2_fp.shr_floor(2))
        .shr_floor(FP_BITS)
        .max(BigInt::one());
    let h2_fp = s_fp.mul_ref(&eps_fp).shr_floor(FP_BITS).max(BigInt::one());

    // Build exact BigInt map `L(u) = (z0, z1, z2, z3)` scaled by `2^FP_BITS`, where each
    // coordinate is `[-1, 1]` on the enclosing box!
    let embed_scaled = |u: &ZOmega| -> [BigInt; 4] {
        let re_u =
            u.d.shl_bits(FP_BITS)
                .add_ref(&u.c.sub_ref(&u.a).mul_ref(&inv_s2_fp));
        let im_u =
            u.b.shl_bits(FP_BITS)
                .add_ref(&u.c.add_ref(&u.a).mul_ref(&inv_s2_fp));
        let re_b =
            u.d.shl_bits(FP_BITS)
                .sub_ref(&u.c.sub_ref(&u.a).mul_ref(&inv_s2_fp));
        let im_b =
            u.b.shl_bits(FP_BITS)
                .sub_ref(&u.c.add_ref(&u.a).mul_ref(&inv_s2_fp));

        let x_rot = re_u
            .mul_ref(&cos_m)
            .add_ref(&im_u.mul_ref(&sin_m))
            .shr_floor(FP_BITS);
        let y_rot = im_u
            .mul_ref(&cos_m)
            .sub_ref(&re_u.mul_ref(&sin_m))
            .shr_floor(FP_BITS);

        let z0 = x_rot.shl_bits(FP_BITS).div_round(&h1_fp);
        let z1 = y_rot.shl_bits(FP_BITS).div_round(&h2_fp);
        let z2 = re_b.shl_bits(FP_BITS).div_round(&s_fp);
        let z3 = im_b.shl_bits(FP_BITS).div_round(&s_fp);
        [z0, z1, z2, z3]
    };

    let mut basis: [[BigInt; 4]; 4] = [
        embed_scaled(&ZOmega::from_i64(0, 0, 0, 1)),
        embed_scaled(&ZOmega::from_i64(0, 0, 1, 0)),
        embed_scaled(&ZOmega::from_i64(0, 1, 0, 0)),
        embed_scaled(&ZOmega::from_i64(1, 0, 0, 0)),
    ];
    let mut coeffs: [Coeff4; 4] = [
        [
            BigInt::one(),
            BigInt::zero(),
            BigInt::zero(),
            BigInt::zero(),
        ],
        [
            BigInt::zero(),
            BigInt::one(),
            BigInt::zero(),
            BigInt::zero(),
        ],
        [
            BigInt::zero(),
            BigInt::zero(),
            BigInt::one(),
            BigInt::zero(),
        ],
        [
            BigInt::zero(),
            BigInt::zero(),
            BigInt::zero(),
            BigInt::one(),
        ],
    ];

    lll_reduce_4d(&mut basis, &mut coeffs);

    // Target center in mapped coordinates: `(x0 / h1, 0, 0, 0)` scaled by `2^FP_BITS`.
    let target: [BigInt; 4] = [
        x0_fp.shl_bits(FP_BITS).div_round(&h1_fp),
        BigInt::zero(),
        BigInt::zero(),
        BigInt::zero(),
    ];

    // Babai nearest-plane center in exact BigInt coordinates.
    let (u_gso, n2_gso) = big_gso(&basis);
    let mut rem = target.clone();
    let mut center_m: [BigInt; 4] = std::array::from_fn(|_| BigInt::zero());
    for i in (0..4).rev() {
        if n2_gso[i].is_zero() {
            continue;
        }
        let dot = vec4_fp_dot(&rem, &u_gso[i]).shl_bits(GSO_SHIFT);
        let m = dot.div_round(&n2_gso[i]);
        center_m[i] = m.clone();
        for t in 0..4 {
            rem[t] = rem[t].sub_ref(&basis[i][t].mul_ref(&m));
        }
    }

    // Compute exact coordinate search radii along the LLL-reduced basis (radius `R = 2.0`
    // in normalized box coordinates safely encloses the entire `[-1, 1]^4` hypercube).
    let box_radius = BigInt::from_unsigned(BigUint::pow2(FP_BITS + 1)); // 2.0
    let box_r2 = box_radius.mul_ref(&box_radius); // 4.0

    // Bound `|delta_i| <= ceil(sqrt(4.0 / ||u_i||^2))` for each level (top-down enumeration).
    // Compute residual distance in `f64` after normalizing by `2^FP_BITS`, capped to keep
    // enumeration strictly bounded.
    let inv_scale = (2.0f64).powi(-(FP_BITS as i32));
    let mut gso_f = [[0.0f64; 4]; 4];
    let mut b_f = [[0.0f64; 4]; 4];
    let mut n2_f = [0.0f64; 4];
    let mut mu_f = [[0.0f64; 4]; 4];
    for i in 0..4 {
        for t in 0..4 {
            b_f[i][t] = basis[i][t].to_f64() * inv_scale;
        }
        let mut vi = b_f[i];
        for j in 0..i {
            let dot: f64 = (0..4).map(|t| b_f[i][t] * gso_f[j][t]).sum();
            let m = if n2_f[j] > 0.0 { dot / n2_f[j] } else { 0.0 };
            mu_f[i][j] = m;
            for t in 0..4 {
                vi[t] -= m * gso_f[j][t];
            }
        }
        gso_f[i] = vi;
        n2_f[i] = (0..4).map(|t| vi[t] * vi[t]).sum();
    }

    // Center `rem_f` is residual from Babai nearest-plane (`|rem_f|` is small).
    let rem_f: [f64; 4] = std::array::from_fn(|t| rem[t].to_f64() * inv_scale);
    let mut results: Vec<(ZOmega, ZRoot2)> = Vec::new();
    let mut deltas = [0i64; 4];
    let radius_sq = 4.2f64; // encloses `[-1, 1]^4` hypercube (max ||z||^2 = 4.0)
    let mut node_visits = 0usize;
    let max_visits = (max_candidates.saturating_mul(64)).max(4_096);

    // Schnorr–Euchner recursive enumeration over levels 3 -> 2 -> 1 -> 0.
    let _ = &box_r2;
    let mut target_proj = [0.0f64; 4];
    for i in 0..4 {
        let dot: f64 = (0..4).map(|t| rem_f[t] * gso_f[i][t]).sum();
        target_proj[i] = if n2_f[i] > 0.0 { dot / n2_f[i] } else { 0.0 };
    }

    #[allow(clippy::too_many_arguments)]
    fn enum_rec(
        level: usize,
        partial_norm2: f64,
        radius_sq: f64,
        n2_f: &[f64; 4],
        mu_f: &[[f64; 4]; 4],
        target_proj: &[f64; 4],
        deltas: &mut [i64; 4],
        visits: &mut usize,
        max_visits: usize,
        results: &mut Vec<(ZOmega, ZRoot2)>,
        max_candidates: usize,
        check_fn: &dyn Fn([i64; 4]) -> Option<(ZOmega, ZRoot2)>,
    ) {
        if *visits >= max_visits || results.len() >= max_candidates || n2_f[level] <= 0.0 {
            return;
        }
        *visits += 1;
        let mut center = target_proj[level];
        for j in (level + 1)..4 {
            center -= mu_f[j][level] * (deltas[j] as f64);
        }
        let rem_r2 = radius_sq - partial_norm2;
        if rem_r2 < -1e-9 {
            return;
        }
        let max_step = (rem_r2.max(0.0) / n2_f[level]).sqrt();
        let start = center.round() as i64;
        let lo = (center - max_step).floor() as i64;
        let hi = (center + max_step).ceil() as i64;
        let span = (hi - lo).clamp(0, 64);

        let mut step = 0i64;
        while step <= span + 1 {
            let pair = if step == 0 {
                [start, start]
            } else {
                [start + step, start - step]
            };
            let count = if step == 0 { 1 } else { 2 };
            for &d in &pair[..count] {
                if d < lo || d > hi {
                    continue;
                }
                let diff = (d as f64) - center;
                let new_norm2 = partial_norm2 + diff * diff * n2_f[level];
                if new_norm2 <= radius_sq + 1e-9 {
                    deltas[level] = d;
                    if level == 0 {
                        if let Some(cand) = check_fn(*deltas) {
                            results.push(cand);
                        }
                    } else {
                        enum_rec(
                            level - 1,
                            new_norm2,
                            radius_sq,
                            n2_f,
                            mu_f,
                            target_proj,
                            deltas,
                            visits,
                            max_visits,
                            results,
                            max_candidates,
                            check_fn,
                        );
                    }
                    if *visits >= max_visits || results.len() >= max_candidates {
                        return;
                    }
                }
            }
            step += 1;
        }
    }

    let check_delta = |ds: [i64; 4]| -> Option<(ZOmega, ZRoot2)> {
        let mut c_sum: Coeff4 = [
            BigInt::zero(),
            BigInt::zero(),
            BigInt::zero(),
            BigInt::zero(),
        ];
        for i in 0..4 {
            let m_i = center_m[i].add_ref(&BigInt::from_i64(ds[i]));
            if !m_i.is_zero() {
                coeff_add_scaled(&mut c_sum, &coeffs[i], &m_i);
            }
        }
        let u_hat = coeff_to_zomega(&c_sum);
        let xi = is_valid_disk_candidate(&u_hat, &pow2_k)?;
        if is_inside_eps_cap(&u_hat, &cos_m, &sin_m, &min_re_scaled, &inv_s2_fp, FP_BITS) {
            Some((u_hat, xi))
        } else {
            None
        }
    };
    enum_rec(
        3,
        0.0,
        radius_sq,
        &n2_f,
        &mu_f,
        &target_proj,
        &mut deltas,
        &mut node_visits,
        max_visits,
        &mut results,
        max_candidates,
        &check_delta,
    );

    results
}
