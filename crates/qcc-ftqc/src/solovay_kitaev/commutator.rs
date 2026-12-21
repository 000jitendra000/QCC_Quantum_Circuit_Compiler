//! $SU(2)$ quaternion algebra, phase-invariant spectral distance, and Dawson–Nielsen
//! balanced group-commutator factorization (`ADR-0015`, `V4-S08.P129.T03`).
//!
//! Zero external crates beyond `qcc::quantum::gate_matrix::Matrix2x2` and zero `unsafe`.

use std::f64::consts::PI;

use qcc::quantum::gate_matrix::{matrix_s, Matrix2x2};

use crate::error::FtqcError;

/// Default unitarity residual tolerance (`||U†U - I||_F`) for incoming 2x2 matrices.
pub const DEFAULT_UNITARITY_TOL: f64 = 1e-9;

/// Unit quaternion `(c, x, y, z)` representing `c*I - i*(x*X + y*Y + z*Z)` in `SU(2)`.
///
/// Satisfies `c^2 + x^2 + y^2 + z^2 == 1` and matches QCC's rotation convention:
/// `R_n(theta) = cos(theta/2)*I - i*sin(theta/2)*(n . sigma)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Su2Quat {
    /// Scalar part `cos(theta/2)`.
    pub c: f64,
    /// `X`-axis component `sin(theta/2) * n_x`.
    pub x: f64,
    /// `Y`-axis component `sin(theta/2) * n_y`.
    pub y: f64,
    /// `Z`-axis component `sin(theta/2) * n_z`.
    pub z: f64,
}

impl Su2Quat {
    /// Identity quaternion `I`.
    #[inline]
    pub const fn identity() -> Self {
        Self {
            c: 1.0,
            x: 0.0,
            y: 0.0,
            z: 0.0,
        }
    }

    /// Rotation quaternion `R_axis(angle)` for a unit 3-vector `axis`.
    pub fn from_axis_angle(axis: [f64; 3], angle: f64) -> Self {
        let half = 0.5 * angle;
        let (s, c) = half.sin_cos();
        Self {
            c,
            x: s * axis[0],
            y: s * axis[1],
            z: s * axis[2],
        }
    }

    /// Extracts `(c, x, y, z)` from a matrix already normalized to `SU(2)`.
    #[inline]
    pub fn from_su2_matrix(m: &Matrix2x2) -> Self {
        let m00 = m.get(0, 0);
        let m01 = m.get(0, 1);
        let q = Self {
            c: m00.re,
            x: -m01.im,
            y: -m01.re,
            z: -m00.im,
        };
        q.renormalize()
    }

    /// Converts back to a `Matrix2x2` in `SU(2)`.
    #[inline]
    pub fn to_matrix(self) -> Matrix2x2 {
        let one = Matrix2x2::identity().get(0, 0);
        let imag = matrix_s().get(1, 1);
        let m00 = one * self.c + imag * (-self.z);
        let m01 = one * (-self.y) + imag * (-self.x);
        let m10 = one * self.y + imag * (-self.x);
        let m11 = one * self.c + imag * self.z;
        Matrix2x2::from_rows([[m00, m01], [m10, m11]])
    }

    /// Renormalizes to unit length.
    #[inline]
    pub fn renormalize(self) -> Self {
        let n = (self.c * self.c + self.x * self.x + self.y * self.y + self.z * self.z).sqrt();
        if n == 0.0 || !n.is_finite() {
            Self::identity()
        } else {
            let inv = 1.0 / n;
            Self {
                c: self.c * inv,
                x: self.x * inv,
                y: self.y * inv,
                z: self.z * inv,
            }
        }
    }

    /// Canonicalizes the double-cover sign so the first nonzero coordinate is positive.
    #[inline]
    pub fn canonical_sign(self) -> Self {
        let eps = 1e-12;
        let flip = if self.c.abs() > eps {
            self.c < 0.0
        } else if self.x.abs() > eps {
            self.x < 0.0
        } else if self.y.abs() > eps {
            self.y < 0.0
        } else {
            self.z < 0.0
        };
        if flip {
            self.negated()
        } else {
            self
        }
    }

    /// Negates all quaternion components (`-U`, identical in `PSU(2)`).
    #[inline]
    pub fn negated(self) -> Self {
        Self {
            c: -self.c,
            x: -self.x,
            y: -self.y,
            z: -self.z,
        }
    }

    /// Conjugate / inverse `U†`.
    #[inline]
    pub fn conj(self) -> Self {
        Self {
            c: self.c,
            x: -self.x,
            y: -self.y,
            z: -self.z,
        }
    }

    /// Hamilton product matching `A * B` matrix multiplication with `(-i sigma)` convention.
    #[inline]
    pub fn compose(self, other: Self) -> Self {
        Self {
            c: self.c * other.c - self.x * other.x - self.y * other.y - self.z * other.z,
            x: self.c * other.x + self.x * other.c + (self.y * other.z - self.z * other.y),
            y: self.c * other.y + self.y * other.c + (self.z * other.x - self.x * other.z),
            z: self.c * other.z + self.z * other.c + (self.x * other.y - self.y * other.x),
        }
    }

    /// Inner product `sum_i a_i * b_i`.
    #[inline]
    pub fn dot(self, other: Self) -> f64 {
        self.c * other.c + self.x * other.x + self.y * other.y + self.z * other.z
    }

    /// Exact phase-invariant spectral operator distance `min_phi ||U - e^{i phi} V||_2`.
    #[inline]
    pub fn phase_invariant_dist(self, other: Self) -> f64 {
        let mut rel = self.conj().compose(other);
        if rel.c < 0.0 {
            rel = rel.negated();
        }
        let s = (rel.x * rel.x + rel.y * rel.y + rel.z * rel.z).sqrt();
        let half_angle = s.atan2(rel.c); // in [0, pi/2]
        2.0 * (0.5 * half_angle).sin()
    }

    /// Exact rotation angle `theta` in `[0, pi]` after quotienting by `±I`.
    #[inline]
    pub fn angle_mod_sign(self) -> f64 {
        let q = if self.c < 0.0 { self.negated() } else { self };
        let s = (q.x * q.x + q.y * q.y + q.z * q.z).sqrt();
        2.0 * s.atan2(q.c)
    }

    /// Quantized canonical key for deterministic deduplication modulo global phase.
    #[inline]
    pub fn canonical_key(self, scale: f64) -> [i64; 4] {
        let q = self.canonical_sign();
        let quant = |v: f64| -> i64 {
            let r = (v * scale).round();
            if r == 0.0 {
                0
            } else {
                r as i64
            }
        };
        [quant(q.c), quant(q.x), quant(q.y), quant(q.z)]
    }
}

/// Validates finiteness and unitarity of `u` and normalizes it to `SU(2)` (`det = 1`),
/// returning `(u_su2, global_phase_rad)` such that `u == exp(i * global_phase_rad) * u_su2`.
pub fn normalize_to_su2(u: &Matrix2x2, context: &str) -> Result<(Matrix2x2, f64), FtqcError> {
    if !u.is_finite() {
        return Err(FtqcError::NonUnitaryMatrix {
            context: context.to_string(),
            residual: f64::NAN,
        });
    }
    let residual = u.unitarity_residual();
    if !residual.is_finite() || residual > DEFAULT_UNITARITY_TOL {
        return Err(FtqcError::NonUnitaryMatrix {
            context: context.to_string(),
            residual,
        });
    }
    let det = u.det();
    let phi = 0.5 * det.arg();
    let (s, c) = (-phi).sin_cos();
    let one = Matrix2x2::identity().get(0, 0);
    let imag = matrix_s().get(1, 1);
    let phase_inv = one * c + imag * s;
    let normalized = u.scale(phase_inv);
    Ok((normalized, phi))
}

/// Exact spectral operator norm `||M||_2` (largest singular value) of a `2x2` complex matrix.
pub fn spectral_norm_2x2(m: &Matrix2x2) -> f64 {
    let frob2 = m.frobenius_norm().powi(2);
    let det_mag = m.det().norm();
    let disc = (frob2 * frob2 - 4.0 * det_mag * det_mag).max(0.0).sqrt();
    (0.5 * (frob2 + disc)).max(0.0).sqrt()
}

/// Exact phase-invariant spectral operator distance `min_phi ||U - e^{i phi} V||_2`
/// and the minimizing phase `phi` such that `U ≈ e^{i phi} V`.
pub fn phase_invariant_distance_with_phase(u: &Matrix2x2, v: &Matrix2x2) -> (f64, f64) {
    let det_u = u.det();
    let det_v = v.det();
    let phi_u = 0.5 * det_u.arg();
    let phi_v = 0.5 * det_v.arg();

    let (su, cu) = (-phi_u).sin_cos();
    let (sv, cv) = (-phi_v).sin_cos();
    let one = Matrix2x2::identity().get(0, 0);
    let imag = matrix_s().get(1, 1);
    let u_su2 = u.scale(one * cu + imag * su);
    let v_su2 = v.scale(one * cv + imag * sv);

    let qu = Su2Quat::from_su2_matrix(&u_su2);
    let qv = Su2Quat::from_su2_matrix(&v_su2);
    let mut rel = qv.conj().compose(qu);
    let mut phi = phi_u - phi_v;
    if rel.c < 0.0 {
        rel = rel.negated();
        phi += PI;
    }
    let s = (rel.x * rel.x + rel.y * rel.y + rel.z * rel.z).sqrt();
    let half_angle = s.atan2(rel.c);
    let dist = 2.0 * (0.5 * half_angle).sin();
    // Wrap phase into (-pi, pi]
    let phi_wrapped = (phi + PI).rem_euclid(2.0 * PI) - PI;
    (dist, if phi_wrapped == 0.0 { 0.0 } else { phi_wrapped })
}

/// Exact phase-invariant spectral operator distance `min_phi ||U - e^{i phi} V||_2`.
#[inline]
pub fn phase_invariant_distance(u: &Matrix2x2, v: &Matrix2x2) -> f64 {
    phase_invariant_distance_with_phase(u, v).0
}

/// Computes the shortest-arc `SU(2)` quaternion `S` whose `SO(3)` action maps unit vector
/// `from` onto unit vector `to`.
fn shortest_arc_su2(from: [f64; 3], to: [f64; 3]) -> Su2Quat {
    let dot = from[0] * to[0] + from[1] * to[1] + from[2] * to[2];
    if dot > 1.0 - 1e-14 {
        return Su2Quat::identity();
    }
    if dot < -1.0 + 1e-14 {
        // Pick an arbitrary unit vector orthogonal to `from`.
        let ref_v = if from[0].abs() < 0.9 {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        let cx = from[1] * ref_v[2] - from[2] * ref_v[1];
        let cy = from[2] * ref_v[0] - from[0] * ref_v[2];
        let cz = from[0] * ref_v[1] - from[1] * ref_v[0];
        return Su2Quat {
            c: 0.0,
            x: cx,
            y: cy,
            z: cz,
        }
        .renormalize();
    }
    let cross = [
        from[1] * to[2] - from[2] * to[1],
        from[2] * to[0] - from[0] * to[2],
        from[0] * to[1] - from[1] * to[0],
    ];
    Su2Quat {
        c: 1.0 + dot,
        x: cross[0],
        y: cross[1],
        z: cross[2],
    }
    .renormalize()
}

/// Dawson–Nielsen balanced group-commutator decomposition in `SU(2)`:
/// returns `(V, W)` such that `V * W * V† * W† == u_norm`, where `u_norm` is `u` normalized
/// to `SU(2)` with `Re(Tr(u_norm)) >= 0`.
///
/// Matches exact identities:
/// - `sin(phi / 2) = sqrt(sin(theta / 4))`
/// - `V0 = R_x(phi)`, `W0 = R_y(phi)`
/// - `V0 W0 V0† W0†` has axis `(b, -b, a) / sqrt(1 + b^2)` where `a = cos(phi/2), b = sin(phi/2)`.
/// - `S` maps that axis to the target axis `n`, giving `V = S V0 S†`, `W = S W0 S†`.
///
/// Guarantees `||V - I||_2, ||W - I||_2 = O(sqrt(||u_norm - I||_2))` and exact identity `(I, I)`
/// when the rotation angle is below `1e-14`.
pub fn group_commutator_decompose(u: &Matrix2x2) -> Result<(Matrix2x2, Matrix2x2), FtqcError> {
    let (u_su2, _) = normalize_to_su2(u, "group_commutator_decompose")?;
    let mut q = Su2Quat::from_su2_matrix(&u_su2);
    if q.c < 0.0 {
        q = q.negated();
    }
    let vec_norm = (q.x * q.x + q.y * q.y + q.z * q.z).sqrt();
    let theta = 2.0 * vec_norm.atan2(q.c);
    if theta < 1e-14 {
        let id = Matrix2x2::identity();
        return Ok((id, id));
    }

    let target_axis = [q.x / vec_norm, q.y / vec_norm, q.z / vec_norm];
    let b = (0.25 * theta).sin().clamp(0.0, 1.0).sqrt();
    let a = (1.0 - b * b).max(0.0).sqrt();
    let phi = 2.0 * b.atan2(a);

    let v0 = Su2Quat::from_axis_angle([1.0, 0.0, 0.0], phi);
    let w0 = Su2Quat::from_axis_angle([0.0, 1.0, 0.0], phi);

    let u0_norm = (1.0 + b * b).sqrt();
    let u0_axis = [b / u0_norm, -b / u0_norm, a / u0_norm];

    let s = shortest_arc_su2(u0_axis, target_axis);
    let s_conj = s.conj();
    let v = s.compose(v0).compose(s_conj).renormalize();
    let w = s.compose(w0).compose(s_conj).renormalize();
    Ok((v.to_matrix(), w.to_matrix()))
}
