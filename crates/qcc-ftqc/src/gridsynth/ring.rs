//! Exact algebraic rings `Z[sqrt(2)]`, `Z[omega]`, and `D[omega] = Z[omega][1/sqrt(2)]`
//! where `omega = exp(i * pi / 4)` (`omega^4 = -1`, `sqrt(2) = omega - omega^3`).

use std::cmp::Ordering;

use crate::gridsynth::bigint::{BigInt, BigUint};

/// Exact element `a + b * sqrt(2)` in `Z[sqrt(2)]`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct ZRoot2 {
    /// Integer part `a`.
    pub a: BigInt,
    /// `sqrt(2)` coefficient `b`.
    pub b: BigInt,
}

impl ZRoot2 {
    /// Zero element.
    #[inline]
    pub fn zero() -> Self {
        Self {
            a: BigInt::zero(),
            b: BigInt::zero(),
        }
    }

    /// One element.
    #[inline]
    pub fn one() -> Self {
        Self {
            a: BigInt::one(),
            b: BigInt::zero(),
        }
    }

    /// Integer element `n`.
    #[inline]
    pub fn from_int(a: BigInt) -> Self {
        Self {
            a,
            b: BigInt::zero(),
        }
    }

    /// `sqrt(2)`.
    #[inline]
    pub fn root2() -> Self {
        Self {
            a: BigInt::zero(),
            b: BigInt::one(),
        }
    }

    /// Fundamental unit `lambda = 1 + sqrt(2)`.
    #[inline]
    pub fn lambda() -> Self {
        Self {
            a: BigInt::one(),
            b: BigInt::one(),
        }
    }

    /// Inverse fundamental unit `lambda^{-1} = sqrt(2) - 1`.
    #[inline]
    pub fn lambda_inv() -> Self {
        Self {
            a: -BigInt::one(),
            b: BigInt::one(),
        }
    }

    /// Returns `true` iff `self == 0`.
    #[inline]
    pub fn is_zero(&self) -> bool {
        self.a.is_zero() && self.b.is_zero()
    }

    /// Algebraic conjugation `a + b sqrt(2) -> a - b sqrt(2)`.
    #[inline]
    pub fn conj(&self) -> Self {
        Self {
            a: self.a.clone(),
            b: -(&self.b),
        }
    }

    /// Exact algebraic norm `a^2 - 2 b^2`.
    #[inline]
    pub fn norm(&self) -> BigInt {
        let a2 = self.a.mul_ref(&self.a);
        let b2 = self.b.mul_ref(&self.b).shl_bits(1);
        a2.sub_ref(&b2)
    }

    /// Exact addition.
    pub fn add_ref(&self, rhs: &Self) -> Self {
        Self {
            a: self.a.add_ref(&rhs.a),
            b: self.b.add_ref(&rhs.b),
        }
    }

    /// Exact subtraction.
    pub fn sub_ref(&self, rhs: &Self) -> Self {
        Self {
            a: self.a.sub_ref(&rhs.a),
            b: self.b.sub_ref(&rhs.b),
        }
    }

    /// Exact multiplication `(a + b√2)(c + d√2) = (ac + 2bd) + (ad + bc)√2`.
    pub fn mul_ref(&self, rhs: &Self) -> Self {
        let ac = self.a.mul_ref(&rhs.a);
        let bd2 = self.b.mul_ref(&rhs.b).shl_bits(1);
        let ad = self.a.mul_ref(&rhs.b);
        let bc = self.b.mul_ref(&rhs.a);
        Self {
            a: ac.add_ref(&bd2),
            b: ad.add_ref(&bc),
        }
    }

    /// Negation.
    pub fn neg_ref(&self) -> Self {
        Self {
            a: -(&self.a),
            b: -(&self.b),
        }
    }

    /// Exact sign of `a + b sqrt(2)` without floating-point approximation.
    pub fn cmp_zero(&self) -> Ordering {
        if self.is_zero() {
            return Ordering::Equal;
        }
        match (self.a.is_negative(), self.b.is_negative()) {
            (false, false) => Ordering::Greater,
            (true, true) => Ordering::Less,
            (false, true) => {
                let a2 = self.a.mag.mul_ref(&self.a.mag);
                let b2 = self.b.mag.mul_ref(&self.b.mag).shl_bits(1);
                a2.cmp(&b2)
            }
            (true, false) => {
                let a2 = self.a.mag.mul_ref(&self.a.mag);
                let b2 = self.b.mag.mul_ref(&self.b.mag).shl_bits(1);
                b2.cmp(&a2)
            }
        }
    }

    /// Exact `div_by_sqrt2` iff `a` is even: `(a + b√2)/√2 = b + (a/2)√2`.
    pub fn div_by_sqrt2_exact(&self) -> Option<Self> {
        if self.a.is_even() {
            Some(Self {
                a: self.b.clone(),
                b: self.a.shr_floor(1),
            })
        } else {
            None
        }
    }

    /// Exact division `self / rhs` in `Z[sqrt(2)]`, if divisible.
    pub fn div_exact(&self, rhs: &Self) -> Option<Self> {
        if rhs.is_zero() {
            return None;
        }
        let n = rhs.norm();
        let num = self.mul_ref(&rhs.conj());
        let (qa, ra) = num.a.div_rem_trunc(&n);
        let (qb, rb) = num.b.div_rem_trunc(&n);
        if ra.is_zero() && rb.is_zero() {
            Some(Self { a: qa, b: qb })
        } else {
            None
        }
    }

    /// Multiply by `lambda^k` for any signed `k`.
    pub fn mul_lambda_pow(&self, k: i64) -> Self {
        let mut base = if k >= 0 {
            Self::lambda()
        } else {
            Self::lambda_inv()
        };
        let mut exp = k.unsigned_abs();
        let mut acc = self.clone();
        while exp > 0 {
            if exp & 1 == 1 {
                acc = acc.mul_ref(&base);
            }
            exp >>= 1;
            if exp > 0 {
                base = base.mul_ref(&base);
            }
        }
        acc
    }

    /// Euclidean division rounding quotient to nearest element of `Z[sqrt(2)]`.
    pub fn div_round(&self, rhs: &Self) -> Self {
        let n = rhs.norm();
        let num = self.mul_ref(&rhs.conj());
        Self {
            a: num.a.div_round(&n),
            b: num.b.div_round(&n),
        }
    }

    /// Euclidean GCD in `Z[sqrt(2)]` (norm-Euclidean ring).
    pub fn gcd(mut x: Self, mut y: Self) -> Self {
        while !y.is_zero() {
            let q = x.div_round(&y);
            let r = x.sub_ref(&q.mul_ref(&y));
            x = y;
            y = r;
        }
        x
    }

    /// Approximate `f64` value.
    pub fn to_f64(&self) -> f64 {
        self.a.to_f64() + self.b.to_f64() * std::f64::consts::SQRT_2
    }
}

/// Exact element `a * omega^3 + b * omega^2 + c * omega + d` in `Z[omega]`.
///
/// With `omega = exp(i pi / 4)`:
/// - `Re(z) = d + (c - a) / sqrt(2)`
/// - `Im(z) = b + (c + a) / sqrt(2)`
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct ZOmega {
    /// Coefficient of `omega^3`.
    pub a: BigInt,
    /// Coefficient of `omega^2 = i`.
    pub b: BigInt,
    /// Coefficient of `omega`.
    pub c: BigInt,
    /// Constant coefficient `1`.
    pub d: BigInt,
}

impl ZOmega {
    /// Zero element.
    #[inline]
    pub fn zero() -> Self {
        Self::default()
    }

    /// One element.
    #[inline]
    pub fn one() -> Self {
        Self {
            a: BigInt::zero(),
            b: BigInt::zero(),
            c: BigInt::zero(),
            d: BigInt::one(),
        }
    }

    /// Construct from `a*ω³ + b*ω² + c*ω + d` using `i64` coefficients.
    pub fn from_i64(a: i64, b: i64, c: i64, d: i64) -> Self {
        Self {
            a: BigInt::from_i64(a),
            b: BigInt::from_i64(b),
            c: BigInt::from_i64(c),
            d: BigInt::from_i64(d),
        }
    }

    /// Embed `x + y * sqrt(2) in Z[sqrt(2)]` into `Z[omega]` (`sqrt(2) = omega - omega^3`).
    #[inline]
    pub fn from_zroot2(r: &ZRoot2) -> Self {
        Self {
            a: -(&r.b),
            b: BigInt::zero(),
            c: r.b.clone(),
            d: r.a.clone(),
        }
    }

    /// `omega^k` for any `k` (mod 8).
    pub fn omega_pow(k: i64) -> Self {
        match k.rem_euclid(8) {
            0 => Self::from_i64(0, 0, 0, 1),
            1 => Self::from_i64(0, 0, 1, 0),
            2 => Self::from_i64(0, 1, 0, 0),
            3 => Self::from_i64(1, 0, 0, 0),
            4 => Self::from_i64(0, 0, 0, -1),
            5 => Self::from_i64(0, 0, -1, 0),
            6 => Self::from_i64(0, -1, 0, 0),
            _ => Self::from_i64(-1, 0, 0, 0),
        }
    }

    /// Returns `true` iff `self == 0`.
    #[inline]
    pub fn is_zero(&self) -> bool {
        self.a.is_zero() && self.b.is_zero() && self.c.is_zero() && self.d.is_zero()
    }

    /// Complex conjugation `z†`: `a ω³ + b ω² + c ω + d -> -c ω³ - b ω² - a ω + d`.
    #[inline]
    pub fn conj(&self) -> Self {
        Self {
            a: -(&self.c),
            b: -(&self.b),
            c: -(&self.a),
            d: self.d.clone(),
        }
    }

    /// Algebraic conjugation `z•` sending `sqrt(2) -> -sqrt(2)` (fixing `i`):
    /// `a ω³ + b ω² + c ω + d -> -a ω³ + b ω² - c ω + d`.
    #[inline]
    pub fn conj_bullet(&self) -> Self {
        Self {
            a: -(&self.a),
            b: self.b.clone(),
            c: -(&self.c),
            d: self.d.clone(),
        }
    }

    /// Negation.
    #[inline]
    pub fn neg_ref(&self) -> Self {
        Self {
            a: -(&self.a),
            b: -(&self.b),
            c: -(&self.c),
            d: -(&self.d),
        }
    }

    /// Exact addition.
    pub fn add_ref(&self, rhs: &Self) -> Self {
        Self {
            a: self.a.add_ref(&rhs.a),
            b: self.b.add_ref(&rhs.b),
            c: self.c.add_ref(&rhs.c),
            d: self.d.add_ref(&rhs.d),
        }
    }

    /// Exact subtraction.
    pub fn sub_ref(&self, rhs: &Self) -> Self {
        Self {
            a: self.a.sub_ref(&rhs.a),
            b: self.b.sub_ref(&rhs.b),
            c: self.c.sub_ref(&rhs.c),
            d: self.d.sub_ref(&rhs.d),
        }
    }

    /// Exact multiplication in `Z[omega]` (`omega^4 = -1`).
    pub fn mul_ref(&self, rhs: &Self) -> Self {
        // Degree-3 polynomial product mod (ω^4 + 1)
        let d = self
            .d
            .mul_ref(&rhs.d)
            .sub_ref(&self.c.mul_ref(&rhs.a))
            .sub_ref(&self.b.mul_ref(&rhs.b))
            .sub_ref(&self.a.mul_ref(&rhs.c));
        let c = self
            .d
            .mul_ref(&rhs.c)
            .add_ref(&self.c.mul_ref(&rhs.d))
            .sub_ref(&self.b.mul_ref(&rhs.a))
            .sub_ref(&self.a.mul_ref(&rhs.b));
        let b = self
            .d
            .mul_ref(&rhs.b)
            .add_ref(&self.c.mul_ref(&rhs.c))
            .add_ref(&self.b.mul_ref(&rhs.d))
            .sub_ref(&self.a.mul_ref(&rhs.a));
        let a = self
            .d
            .mul_ref(&rhs.a)
            .add_ref(&self.c.mul_ref(&rhs.b))
            .add_ref(&self.b.mul_ref(&rhs.c))
            .add_ref(&self.a.mul_ref(&rhs.d));
        Self { a, b, c, d }
    }

    /// Multiply by `omega^k` (mod 8) in `O(1)`.
    pub fn mul_omega_pow(&self, k: u8) -> Self {
        match k % 8 {
            0 => self.clone(),
            1 => Self {
                a: self.b.clone(),
                b: self.c.clone(),
                c: self.d.clone(),
                d: -(&self.a),
            },
            2 => Self {
                a: self.c.clone(),
                b: self.d.clone(),
                c: -(&self.a),
                d: -(&self.b),
            },
            3 => Self {
                a: self.d.clone(),
                b: -(&self.a),
                c: -(&self.b),
                d: -(&self.c),
            },
            4 => self.neg_ref(),
            5 => Self {
                a: -(&self.b),
                b: -(&self.c),
                c: -(&self.d),
                d: self.a.clone(),
            },
            6 => Self {
                a: -(&self.c),
                b: -(&self.d),
                c: self.a.clone(),
                d: self.b.clone(),
            },
            _ => Self {
                a: -(&self.d),
                b: self.a.clone(),
                c: self.b.clone(),
                d: self.c.clone(),
            },
        }
    }

    /// Exact squared magnitude `|z|^2 = z† * z in Z[sqrt(2)]`.
    pub fn abs_sq(&self) -> ZRoot2 {
        let alpha = self
            .a
            .mul_ref(&self.a)
            .add_ref(&self.b.mul_ref(&self.b))
            .add_ref(&self.c.mul_ref(&self.c))
            .add_ref(&self.d.mul_ref(&self.d));
        let beta = self
            .d
            .mul_ref(&self.c.sub_ref(&self.a))
            .add_ref(&self.b.mul_ref(&self.c.add_ref(&self.a)));
        ZRoot2 { a: alpha, b: beta }
    }

    /// Full rational norm `N(z) = norm_{Z[sqrt(2)]}(|z|^2) in Z_{>= 0}`.
    pub fn full_norm(&self) -> BigInt {
        self.abs_sq().norm()
    }

    /// Returns `true` iff `self` is exactly divisible by `sqrt(2)` in `Z[omega]`.
    #[inline]
    pub fn is_div_by_sqrt2(&self) -> bool {
        self.a.sub_ref(&self.c).is_even() && self.b.sub_ref(&self.d).is_even()
    }

    /// Exact division by `sqrt(2)` in `Z[omega]`, if divisible.
    pub fn div_by_sqrt2_exact(&self) -> Option<Self> {
        if !self.is_div_by_sqrt2() {
            return None;
        }
        let b = self.c.add_ref(&self.a).shr_floor(1);
        let d = self.c.sub_ref(&self.a).shr_floor(1);
        let c = self.b.add_ref(&self.d).shr_floor(1);
        let a = self.b.sub_ref(&self.d).shr_floor(1);
        Some(Self { a, b, c, d })
    }

    /// Exact `self` divided by `rhs` in `Z[omega]`, if divisible.
    pub fn div_exact(&self, rhs: &Self) -> Option<Self> {
        if rhs.is_zero() {
            return None;
        }
        let abs2 = rhs.abs_sq();
        let n = abs2.norm();
        // Multiply by rhs† * (|rhs|^2)• / N(rhs)
        let adj = rhs.conj().mul_ref(&Self::from_zroot2(&abs2.conj()));
        let num = self.mul_ref(&adj);
        let (qa, ra) = num.a.div_rem_trunc(&n);
        let (qb, rb) = num.b.div_rem_trunc(&n);
        let (qc, rc) = num.c.div_rem_trunc(&n);
        let (qd, rd) = num.d.div_rem_trunc(&n);
        if ra.is_zero() && rb.is_zero() && rc.is_zero() && rd.is_zero() {
            Some(Self {
                a: qa,
                b: qb,
                c: qc,
                d: qd,
            })
        } else {
            None
        }
    }

    /// Euclidean division rounding quotient to nearest element of `Z[omega]`.
    pub fn div_round(&self, rhs: &Self) -> Self {
        let abs2 = rhs.abs_sq();
        let n = abs2.norm();
        let adj = rhs.conj().mul_ref(&Self::from_zroot2(&abs2.conj()));
        let num = self.mul_ref(&adj);
        Self {
            a: num.a.div_round(&n),
            b: num.b.div_round(&n),
            c: num.c.div_round(&n),
            d: num.d.div_round(&n),
        }
    }

    /// Euclidean GCD in `Z[omega]` (norm-Euclidean cyclotomic ring `Z[zeta_8]`).
    pub fn gcd(mut x: Self, mut y: Self) -> Self {
        while !y.is_zero() {
            let q = x.div_round(&y);
            let r = x.sub_ref(&q.mul_ref(&y));
            x = y;
            y = r;
        }
        x
    }

    /// Returns exact `(x, y)` in `Z[sqrt(2)]` representing `sqrt(2) * self = x + i * y`.
    pub fn to_scaled_xy(&self) -> (ZRoot2, ZRoot2) {
        (
            ZRoot2 {
                a: self.c.sub_ref(&self.a),
                b: self.d.clone(),
            },
            ZRoot2 {
                a: self.c.add_ref(&self.a),
                b: self.b.clone(),
            },
        )
    }

    /// Constructs `self` from `(x, y)` representing `sqrt(2) * self = x + i * y`.
    /// Succeeds iff `x.a` and `y.a` have the same parity.
    pub fn from_scaled_xy(x: &ZRoot2, y: &ZRoot2) -> Option<Self> {
        if y.a.sub_ref(&x.a).is_even() {
            Some(Self {
                a: y.a.sub_ref(&x.a).shr_floor(1),
                b: y.b.clone(),
                c: y.a.add_ref(&x.a).shr_floor(1),
                d: x.b.clone(),
            })
        } else {
            None
        }
    }

    /// Approximate complex value `(re, im)`.
    pub fn to_complex_f64(&self) -> (f64, f64) {
        let inv_s2 = std::f64::consts::FRAC_1_SQRT_2;
        let re = self.d.to_f64() + (self.c.to_f64() - self.a.to_f64()) * inv_s2;
        let im = self.b.to_f64() + (self.c.to_f64() + self.a.to_f64()) * inv_s2;
        (re, im)
    }
}

/// Exact element `z / sqrt(2)^k` in the dyadic ring `D[omega] = Z[omega][1/sqrt(2)]`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DOmega {
    /// Numerator in `Z[omega]`.
    pub z: ZOmega,
    /// Denominator exponent `k >= 0` (denotes `1 / sqrt(2)^k`).
    pub k: usize,
}

impl DOmega {
    /// Create and reduce to minimal denominator exponent `sde`.
    pub fn new(z: ZOmega, k: usize) -> Self {
        let mut out = Self { z, k };
        out.reduce();
        out
    }

    /// Divide out common factors of `sqrt(2)` from numerator and denominator.
    pub fn reduce(&mut self) {
        if self.z.is_zero() {
            self.k = 0;
            return;
        }
        while self.k > 0 {
            if let Some(q) = self.z.div_by_sqrt2_exact() {
                self.z = q;
                self.k -= 1;
            } else {
                break;
            }
        }
    }

    /// Smallest denominator exponent of `|self|^2` in `D[sqrt(2)]` (i.e. KMM `sde`).
    ///
    /// For `|u|^2 = (a + b sqrt(2)) / 2^k` with `u != 0`, this computes the minimal `m`
    /// such that `|u|^2 * 2^m in Z[sqrt(2)]` (equals `2 * k - v_2` when using `1/sqrt(2)`).
    pub fn sde_abs_sq(&self) -> usize {
        if self.z.is_zero() {
            return 0;
        }
        let mut num = self.z.abs_sq();
        let mut exp = self.k; // denominator is (sqrt(2))^k -> |u|^2 has denominator 2^k
        while exp > 0 && num.a.is_even() && num.b.is_even() {
            num.a = num.a.shr_floor(1);
            num.b = num.b.shr_floor(1);
            exp -= 1;
        }
        exp
    }

    /// Exact addition.
    pub fn add_ref(&self, rhs: &Self) -> Self {
        let max_k = self.k.max(rhs.k);
        let a = scale_by_sqrt2_pow(&self.z, max_k - self.k);
        let b = scale_by_sqrt2_pow(&rhs.z, max_k - rhs.k);
        Self::new(a.add_ref(&b), max_k)
    }

    /// Exact subtraction.
    pub fn sub_ref(&self, rhs: &Self) -> Self {
        let max_k = self.k.max(rhs.k);
        let a = scale_by_sqrt2_pow(&self.z, max_k - self.k);
        let b = scale_by_sqrt2_pow(&rhs.z, max_k - rhs.k);
        Self::new(a.sub_ref(&b), max_k)
    }

    /// Divide by `sqrt(2)` (increases `k` by 1 and reduces).
    pub fn div_sqrt2(&self) -> Self {
        if self.z.is_zero() {
            return self.clone();
        }
        Self::new(self.z.clone(), self.k + 1)
    }

    /// Multiply by `omega^p` (mod 8).
    pub fn mul_omega_pow(&self, p: u8) -> Self {
        Self::new(self.z.mul_omega_pow(p), self.k)
    }

    /// Complex conjugate.
    pub fn conj(&self) -> Self {
        Self::new(self.z.conj(), self.k)
    }

    /// Exact `|self|^2 == (a + b sqrt(2)) / 2^k`, returned as `(ZRoot2, k)`.
    pub fn abs_sq(&self) -> (ZRoot2, usize) {
        (self.z.abs_sq(), self.k)
    }

    /// Helper: returns `true` iff `|self|^2 == 1` exactly.
    pub fn is_unit_magnitude(&self) -> bool {
        let (mag2, k) = self.abs_sq();
        mag2.b.is_zero() && mag2.a == BigInt::from_unsigned(BigUint::pow2(k))
    }

    /// Exact check: `|u|^2 + |t|^2 == 1`.
    pub fn is_unit_column(u: &Self, t: &Self) -> bool {
        let (mu, ku) = u.abs_sq();
        let (mt, kt) = t.abs_sq();
        let mk = ku.max(kt);
        let sum_a = mu.a.shl_bits(mk - ku).add_ref(&mt.a.shl_bits(mk - kt));
        let sum_b = mu.b.shl_bits(mk - ku).add_ref(&mt.b.shl_bits(mk - kt));
        sum_b.is_zero() && sum_a == BigInt::from_unsigned(BigUint::pow2(mk))
    }
}

/// Multiplies `z` by `(sqrt(2))^p` cleanly.
pub fn scale_by_sqrt2_pow(z: &ZOmega, p: usize) -> ZOmega {
    if p == 0 || z.is_zero() {
        return z.clone();
    }
    let pairs = p / 2;
    let rem = p % 2;
    let mut out = if pairs > 0 {
        ZOmega {
            a: z.a.shl_bits(pairs),
            b: z.b.shl_bits(pairs),
            c: z.c.shl_bits(pairs),
            d: z.d.shl_bits(pairs),
        }
    } else {
        z.clone()
    };
    if rem == 1 {
        let s2 = ZOmega::from_zroot2(&ZRoot2::root2());
        out = out.mul_ref(&s2);
    }
    out
}
