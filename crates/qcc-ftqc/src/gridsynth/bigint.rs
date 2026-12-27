//! Minimal pure-safe-Rust arbitrary-precision integer arithmetic (`BigUint` / `BigInt`)
//! for Ross–Selinger / Gridsynth synthesis (`ADR-0015`, zero `unsafe`, zero external crates).

use std::cmp::Ordering;
use std::fmt;
use std::ops::{Add, Div, Mul, Neg, Rem, Sub};

/// Arbitrary-precision unsigned integer stored as little-endian base-`2^32` limbs.
/// Invariant: no trailing zero limbs (zero is represented by an empty `Vec`).
#[derive(Clone, PartialEq, Eq, Hash, Default)]
pub struct BigUint {
    limbs: Vec<u32>,
}

impl BigUint {
    /// Zero constant.
    #[inline]
    pub fn zero() -> Self {
        Self { limbs: Vec::new() }
    }

    /// One constant.
    #[inline]
    pub fn one() -> Self {
        Self { limbs: vec![1] }
    }

    /// Construct from `u64`.
    #[inline]
    pub fn from_u64(v: u64) -> Self {
        if v == 0 {
            return Self::zero();
        }
        let lo = v as u32;
        let hi = (v >> 32) as u32;
        if hi == 0 {
            Self { limbs: vec![lo] }
        } else {
            Self {
                limbs: vec![lo, hi],
            }
        }
    }

    /// Construct from `u128`.
    pub fn from_u128(mut v: u128) -> Self {
        let mut limbs = Vec::new();
        while v != 0 {
            limbs.push(v as u32);
            v >>= 32;
        }
        Self { limbs }
    }

    fn from_limbs(mut limbs: Vec<u32>) -> Self {
        while limbs.last() == Some(&0) {
            limbs.pop();
        }
        Self { limbs }
    }

    /// Returns `true` iff `self == 0`.
    #[inline]
    pub fn is_zero(&self) -> bool {
        self.limbs.is_empty()
    }

    /// Returns `true` iff `self == 1`.
    #[inline]
    pub fn is_one(&self) -> bool {
        self.limbs.len() == 1 && self.limbs[0] == 1
    }

    /// Returns `true` iff `self` is even.
    #[inline]
    pub fn is_even(&self) -> bool {
        self.limbs.first().map_or(true, |&l| (l & 1) == 0)
    }

    /// Returns `true` iff `self` is odd.
    #[inline]
    pub fn is_odd(&self) -> bool {
        !self.is_even()
    }

    /// Convert to `u64` if it fits.
    pub fn to_u64(&self) -> Option<u64> {
        match self.limbs.len() {
            0 => Some(0),
            1 => Some(self.limbs[0] as u64),
            2 => Some((self.limbs[0] as u64) | ((self.limbs[1] as u64) << 32)),
            _ => None,
        }
    }

    /// Convert to `u128` if it fits.
    pub fn to_u128(&self) -> Option<u128> {
        if self.limbs.len() > 4 {
            return None;
        }
        let mut out = 0u128;
        for &l in self.limbs.iter().rev() {
            out = (out << 32) | (l as u128);
        }
        Some(out)
    }

    /// Approximate conversion to `f64`.
    pub fn to_f64(&self) -> f64 {
        let n = self.limbs.len();
        if n == 0 {
            return 0.0;
        }
        let start = n.saturating_sub(4);
        let mut acc = 0.0f64;
        for &l in self.limbs[start..].iter().rev() {
            acc = acc * 4_294_967_296.0 + (l as f64);
        }
        if start > 0 {
            acc *= (2.0f64).powi((start * 32) as i32);
        }
        acc
    }

    /// Number of significant bits (`0` for zero).
    pub fn bit_len(&self) -> usize {
        match self.limbs.last() {
            None => 0,
            Some(&top) => (self.limbs.len() - 1) * 32 + (32 - top.leading_zeros() as usize),
        }
    }

    /// Trailing zero bits (`None` for zero).
    pub fn trailing_zeros(&self) -> Option<usize> {
        for (i, &l) in self.limbs.iter().enumerate() {
            if l != 0 {
                return Some(i * 32 + l.trailing_zeros() as usize);
            }
        }
        None
    }

    /// Returns bit at `idx` (0 = LSB).
    #[inline]
    pub fn get_bit(&self, idx: usize) -> bool {
        let limb_idx = idx / 32;
        let bit_idx = idx % 32;
        self.limbs
            .get(limb_idx)
            .is_some_and(|&l| ((l >> bit_idx) & 1) == 1)
    }

    /// Returns `1 << shift`.
    pub fn pow2(shift: usize) -> Self {
        let full = shift / 32;
        let rem = shift % 32;
        let mut limbs = vec![0u32; full + 1];
        limbs[full] = 1u32 << rem;
        Self { limbs }
    }

    /// Left shift by `shift` bits.
    pub fn shl_bits(&self, shift: usize) -> Self {
        if self.is_zero() || shift == 0 {
            return self.clone();
        }
        let full = shift / 32;
        let rem = shift % 32;
        if rem == 0 {
            let mut limbs = vec![0u32; full];
            limbs.extend_from_slice(&self.limbs);
            return Self { limbs };
        }
        let mut limbs = vec![0u32; full + self.limbs.len() + 1];
        let mut carry = 0u64;
        for (i, &l) in self.limbs.iter().enumerate() {
            let val = ((l as u64) << rem) | carry;
            limbs[full + i] = val as u32;
            carry = val >> 32;
        }
        limbs[full + self.limbs.len()] = carry as u32;
        Self::from_limbs(limbs)
    }

    /// Right shift by `shift` bits.
    pub fn shr_bits(&self, shift: usize) -> Self {
        if shift == 0 || self.is_zero() {
            return self.clone();
        }
        let full = shift / 32;
        if full >= self.limbs.len() {
            return Self::zero();
        }
        let rem = shift % 32;
        if rem == 0 {
            return Self::from_limbs(self.limbs[full..].to_vec());
        }
        let out_len = self.limbs.len() - full;
        let mut limbs = Vec::with_capacity(out_len);
        for i in 0..out_len {
            let lo = self.limbs[full + i] >> rem;
            let hi = self
                .limbs
                .get(full + i + 1)
                .map_or(0, |&next| next << (32 - rem));
            limbs.push(lo | hi);
        }
        Self::from_limbs(limbs)
    }

    /// Exact unsigned addition.
    pub fn add_ref(&self, other: &Self) -> Self {
        let max_len = self.limbs.len().max(other.limbs.len());
        let mut limbs = Vec::with_capacity(max_len + 1);
        let mut carry = 0u64;
        for i in 0..max_len {
            let a = self.limbs.get(i).copied().unwrap_or(0) as u64;
            let b = other.limbs.get(i).copied().unwrap_or(0) as u64;
            let sum = a + b + carry;
            limbs.push(sum as u32);
            carry = sum >> 32;
        }
        if carry != 0 {
            limbs.push(carry as u32);
        }
        Self { limbs }
    }

    /// Exact unsigned subtraction (`self >= other` required).
    pub fn sub_ref(&self, other: &Self) -> Self {
        debug_assert!(self >= other, "BigUint underflow");
        let mut limbs = Vec::with_capacity(self.limbs.len());
        let mut borrow = 0i64;
        for (i, &limb) in self.limbs.iter().enumerate() {
            let a = limb as i64;
            let b = other.limbs.get(i).copied().unwrap_or(0) as i64;
            let mut diff = a - b - borrow;
            if diff < 0 {
                diff += 1i64 << 32;
                borrow = 1;
            } else {
                borrow = 0;
            }
            limbs.push(diff as u32);
        }
        Self::from_limbs(limbs)
    }

    /// Exact unsigned multiplication (schoolbook `O(n*m)` in base `2^32`).
    pub fn mul_ref(&self, other: &Self) -> Self {
        if self.is_zero() || other.is_zero() {
            return Self::zero();
        }
        let mut limbs = vec![0u32; self.limbs.len() + other.limbs.len()];
        for (i, &a) in self.limbs.iter().enumerate() {
            let a64 = a as u64;
            let mut carry = 0u64;
            for (j, &b) in other.limbs.iter().enumerate() {
                let prod = a64 * (b as u64) + (limbs[i + j] as u64) + carry;
                limbs[i + j] = prod as u32;
                carry = prod >> 32;
            }
            let mut k = i + other.limbs.len();
            while carry != 0 {
                let sum = (limbs[k] as u64) + carry;
                limbs[k] = sum as u32;
                carry = sum >> 32;
                k += 1;
            }
        }
        Self::from_limbs(limbs)
    }

    /// Exact division and remainder by a single `u32` divisor.
    pub fn div_rem_u32(&self, d: u32) -> (Self, u32) {
        assert!(d != 0, "division by zero");
        if self.is_zero() {
            return (Self::zero(), 0);
        }
        let d64 = d as u64;
        let mut q = vec![0u32; self.limbs.len()];
        let mut rem = 0u64;
        for i in (0..self.limbs.len()).rev() {
            let cur = (rem << 32) | (self.limbs[i] as u64);
            q[i] = (cur / d64) as u32;
            rem = cur % d64;
        }
        (Self::from_limbs(q), rem as u32)
    }

    /// Fast remainder modulo `u32`.
    pub fn rem_u32(&self, d: u32) -> u32 {
        assert!(d != 0, "modulo by zero");
        let d64 = d as u64;
        let mut rem = 0u64;
        for &l in self.limbs.iter().rev() {
            rem = ((rem << 32) | (l as u64)) % d64;
        }
        rem as u32
    }

    /// Exact division and remainder (`(quotient, remainder)`).
    pub fn div_rem(&self, divisor: &Self) -> (Self, Self) {
        assert!(!divisor.is_zero(), "BigUint division by zero");
        if self < divisor {
            return (Self::zero(), self.clone());
        }
        if divisor.limbs.len() == 1 {
            let (q, r) = self.div_rem_u32(divisor.limbs[0]);
            return (q, Self::from_u64(r as u64));
        }
        if self.limbs.len() <= 4 && divisor.limbs.len() <= 4 {
            let a = self.to_u128().expect("fits u128");
            let b = divisor.to_u128().expect("fits u128");
            return (Self::from_u128(a / b), Self::from_u128(a % b));
        }
        // Shift-subtract binary long division using pre-aligned limb shifts.
        let mut rem = self.clone();
        let mut q = vec![0u32; self.limbs.len()];
        let d_bits = divisor.bit_len();
        while rem >= *divisor {
            let r_bits = rem.bit_len();
            let mut shift = r_bits - d_bits;
            let mut shifted = divisor.shl_bits(shift);
            if shifted > rem {
                shift -= 1;
                shifted = divisor.shl_bits(shift);
            }
            rem = rem.sub_ref(&shifted);
            q[shift / 32] |= 1u32 << (shift % 32);
        }
        (Self::from_limbs(q), rem)
    }

    /// Greatest common divisor via binary Stein's algorithm.
    pub fn gcd(&self, other: &Self) -> Self {
        if self.is_zero() {
            return other.clone();
        }
        if other.is_zero() {
            return self.clone();
        }
        let tz_a = self.trailing_zeros().unwrap_or(0);
        let tz_b = other.trailing_zeros().unwrap_or(0);
        let shift = tz_a.min(tz_b);
        let mut a = self.shr_bits(tz_a);
        let mut b = other.shr_bits(tz_b);
        while !b.is_zero() {
            b = b.shr_bits(b.trailing_zeros().unwrap_or(0));
            if a > b {
                std::mem::swap(&mut a, &mut b);
            }
            b = b.sub_ref(&a);
        }
        a.shl_bits(shift)
    }

    /// Integer exponentiation `self^exp`.
    pub fn pow_u32(&self, mut exp: u32) -> Self {
        let mut base = self.clone();
        let mut acc = Self::one();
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

    /// Modular exponentiation `self^exp mod modulus`.
    pub fn pow_mod(&self, exp: &Self, modulus: &Self) -> Self {
        assert!(!modulus.is_zero(), "modulus cannot be zero");
        if modulus.is_one() {
            return Self::zero();
        }
        let mut base = self.div_rem(modulus).1;
        let mut result = Self::one();
        let bits = exp.bit_len();
        for i in 0..bits {
            if exp.get_bit(i) {
                result = result.mul_ref(&base).div_rem(modulus).1;
            }
            if i + 1 < bits {
                base = base.mul_ref(&base).div_rem(modulus).1;
            }
        }
        result
    }

    /// Modular inverse `self^{-1} mod modulus` if coprime.
    pub fn mod_inv(&self, modulus: &Self) -> Option<Self> {
        let a = BigInt::from_unsigned(self.div_rem(modulus).1);
        let m = BigInt::from_unsigned(modulus.clone());
        let (g, x, _) = BigInt::extended_gcd(&a, &m);
        if g.mag.is_one() && !g.neg {
            Some(x.rem_euclid(&m).mag)
        } else {
            None
        }
    }

    /// Exact integer square root `floor(sqrt(self))`.
    pub fn isqrt(&self) -> Self {
        if self.is_zero() || self.is_one() {
            return self.clone();
        }
        let mut x = Self::pow2(self.bit_len().div_ceil(2));
        loop {
            let next = x.add_ref(&self.div_rem(&x).0).shr_bits(1);
            if next >= x {
                return x;
            }
            x = next;
        }
    }

    /// Miller–Rabin primality test (deterministic for `< 3.317e24`, 12 prime bases).
    pub fn is_probable_prime(&self) -> bool {
        if self.is_zero() || self.is_one() {
            return false;
        }
        const SMALL_PRIMES: [u32; 25] = [
            2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41, 43, 47, 53, 59, 61, 67, 71, 73, 79, 83,
            89, 97,
        ];
        for &p in &SMALL_PRIMES {
            if self.to_u64() == Some(p as u64) {
                return true;
            }
            if self.rem_u32(p) == 0 {
                return false;
            }
        }
        if self.is_even() {
            return false;
        }
        let one = Self::one();
        let n_minus_1 = self.sub_ref(&one);
        let s = n_minus_1.trailing_zeros().unwrap_or(0);
        let d = n_minus_1.shr_bits(s);

        const BASES: [u64; 12] = [2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37];
        for &a_val in &BASES {
            let a = Self::from_u64(a_val);
            if a >= *self {
                continue;
            }
            let mut x = a.pow_mod(&d, self);
            if x == one || x == n_minus_1 {
                continue;
            }
            let mut composite = true;
            for _ in 1..s {
                x = x.mul_ref(&x).div_rem(self).1;
                if x == n_minus_1 {
                    composite = false;
                    break;
                }
            }
            if composite {
                return false;
            }
        }
        true
    }

    /// Format as decimal string (used for debugging).
    pub fn to_decimal(&self) -> String {
        if self.is_zero() {
            return "0".to_string();
        }
        let mut cur = self.clone();
        let mut chunks = Vec::new();
        while !cur.is_zero() {
            let (q, r) = cur.div_rem_u32(1_000_000_000);
            chunks.push(r);
            cur = q;
        }
        let mut s = format!("{}", chunks.pop().unwrap());
        for c in chunks.into_iter().rev() {
            s.push_str(&format!("{c:09}"));
        }
        s
    }
}

impl Ord for BigUint {
    fn cmp(&self, other: &Self) -> Ordering {
        match self.limbs.len().cmp(&other.limbs.len()) {
            Ordering::Equal => {
                for (a, b) in self.limbs.iter().rev().zip(other.limbs.iter().rev()) {
                    match a.cmp(b) {
                        Ordering::Equal => continue,
                        ord => return ord,
                    }
                }
                Ordering::Equal
            }
            ord => ord,
        }
    }
}

impl PartialOrd for BigUint {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Debug for BigUint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_decimal())
    }
}

impl fmt::Display for BigUint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_decimal())
    }
}

/// Signed arbitrary-precision integer (`neg == true` only when `!mag.is_zero()`).
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct BigInt {
    /// Sign flag (`true` = strictly negative).
    pub neg: bool,
    /// Non-negative magnitude.
    pub mag: BigUint,
}

impl Default for BigInt {
    fn default() -> Self {
        Self::zero()
    }
}

impl BigInt {
    /// Zero constant.
    #[inline]
    pub fn zero() -> Self {
        Self {
            neg: false,
            mag: BigUint::zero(),
        }
    }

    /// One constant.
    #[inline]
    pub fn one() -> Self {
        Self {
            neg: false,
            mag: BigUint::one(),
        }
    }

    /// Construct from unsigned magnitude.
    #[inline]
    pub fn from_unsigned(mag: BigUint) -> Self {
        Self { neg: false, mag }
    }

    /// Construct from `i64`.
    #[inline]
    pub fn from_i64(v: i64) -> Self {
        if v < 0 {
            Self {
                neg: true,
                mag: BigUint::from_u64(v.unsigned_abs()),
            }
        } else {
            Self {
                neg: false,
                mag: BigUint::from_u64(v as u64),
            }
        }
    }

    /// Construct from `i128`.
    #[inline]
    pub fn from_i128(v: i128) -> Self {
        if v < 0 {
            Self {
                neg: true,
                mag: BigUint::from_u128(v.unsigned_abs()),
            }
        } else {
            Self {
                neg: false,
                mag: BigUint::from_u128(v as u128),
            }
        }
    }

    /// Construct from `u64`.
    #[inline]
    pub fn from_u64(v: u64) -> Self {
        Self {
            neg: false,
            mag: BigUint::from_u64(v),
        }
    }

    /// Construct from `u128`.
    #[inline]
    pub fn from_u128(v: u128) -> Self {
        Self {
            neg: false,
            mag: BigUint::from_u128(v),
        }
    }

    /// `true` iff `self == 0`.
    #[inline]
    pub fn is_zero(&self) -> bool {
        self.mag.is_zero()
    }

    /// `true` iff `self < 0`.
    #[inline]
    pub fn is_negative(&self) -> bool {
        self.neg && !self.mag.is_zero()
    }

    /// `true` iff `self > 0`.
    #[inline]
    pub fn is_positive(&self) -> bool {
        !self.neg && !self.mag.is_zero()
    }

    /// `true` iff `self` is even.
    #[inline]
    pub fn is_even(&self) -> bool {
        self.mag.is_even()
    }

    /// Absolute value.
    #[inline]
    pub fn abs(&self) -> Self {
        Self {
            neg: false,
            mag: self.mag.clone(),
        }
    }

    /// Convert to `i64` if it fits.
    pub fn to_i64(&self) -> Option<i64> {
        let m = self.mag.to_u64()?;
        if self.neg {
            if m == (i64::MAX as u64) + 1 {
                Some(i64::MIN)
            } else if m <= i64::MAX as u64 {
                Some(-(m as i64))
            } else {
                None
            }
        } else if m <= i64::MAX as u64 {
            Some(m as i64)
        } else {
            None
        }
    }

    /// Approximate conversion to `f64`.
    #[inline]
    pub fn to_f64(&self) -> f64 {
        let v = self.mag.to_f64();
        if self.neg {
            -v
        } else {
            v
        }
    }

    /// Left shift by `shift` bits.
    pub fn shl_bits(&self, shift: usize) -> Self {
        if self.is_zero() {
            return Self::zero();
        }
        Self {
            neg: self.neg,
            mag: self.mag.shl_bits(shift),
        }
    }

    /// Arithmetic floor right shift by `shift` bits (`floor(self / 2^shift)`).
    pub fn shr_floor(&self, shift: usize) -> Self {
        if shift == 0 || self.is_zero() {
            return self.clone();
        }
        if !self.neg {
            return Self {
                neg: false,
                mag: self.mag.shr_bits(shift),
            };
        }
        let tz = self.mag.trailing_zeros().unwrap_or(0);
        let q = self.mag.shr_bits(shift);
        if tz >= shift {
            Self {
                neg: !q.is_zero(),
                mag: q,
            }
        } else {
            let q1 = q.add_ref(&BigUint::one());
            Self { neg: true, mag: q1 }
        }
    }

    /// Truncated division `(q, r)` with `self == q * d + r` and `|r| < |d|`.
    pub fn div_rem_trunc(&self, other: &Self) -> (Self, Self) {
        let (qm, rm) = self.mag.div_rem(&other.mag);
        let q_neg = (self.neg ^ other.neg) && !qm.is_zero();
        let r_neg = self.neg && !rm.is_zero();
        (
            Self {
                neg: q_neg,
                mag: qm,
            },
            Self {
                neg: r_neg,
                mag: rm,
            },
        )
    }

    /// Euclidean division matching Rust's `i64::div_euclid`.
    pub fn div_euclid(&self, other: &Self) -> Self {
        let (mut q, r) = self.div_rem_trunc(other);
        if r.is_negative() {
            if other.is_negative() {
                q = q.add_ref(&Self::one());
            } else {
                q = q.sub_ref(&Self::one());
            }
        }
        q
    }

    /// Euclidean remainder matching Rust's `i64::rem_euclid` (`0 <= r < |other|`).
    pub fn rem_euclid(&self, other: &Self) -> Self {
        let (_, mut r) = self.div_rem_trunc(other);
        if r.is_negative() {
            r = r.add_ref(&other.abs());
        }
        r
    }

    /// Floor division `floor(self / other)` (`other > 0` or `other < 0`).
    pub fn div_floor(&self, other: &Self) -> Self {
        let (mut q, r) = self.div_rem_trunc(other);
        if !r.is_zero() && (self.neg ^ other.neg) {
            q = q.sub_ref(&Self::one());
        }
        q
    }

    /// Ceiling division `ceil(self / other)`.
    pub fn div_ceil(&self, other: &Self) -> Self {
        let (mut q, r) = self.div_rem_trunc(other);
        if !r.is_zero() && !(self.neg ^ other.neg) {
            q = q.add_ref(&Self::one());
        }
        q
    }

    /// Divide and round to nearest integer (ties away from zero).
    pub fn div_round(&self, other: &Self) -> Self {
        assert!(!other.is_zero(), "division by zero");
        let (qm, rm) = self.mag.div_rem(&other.mag);
        let round_up = rm.shl_bits(1) >= other.mag;
        let mag = if round_up {
            qm.add_ref(&BigUint::one())
        } else {
            qm
        };
        let neg = (self.neg ^ other.neg) && !mag.is_zero();
        Self { neg, mag }
    }

    /// Greatest common divisor (always non-negative).
    pub fn gcd(&self, other: &Self) -> Self {
        Self {
            neg: false,
            mag: self.mag.gcd(&other.mag),
        }
    }

    /// Extended Euclidean algorithm returning `(g, x, y)` with `g >= 0` and `a*x + b*y = g`.
    pub fn extended_gcd(a: &Self, b: &Self) -> (Self, Self, Self) {
        let (mut old_r, mut r) = (a.clone(), b.clone());
        let (mut old_s, mut s) = (Self::one(), Self::zero());
        let (mut old_t, mut t) = (Self::zero(), Self::one());
        while !r.is_zero() {
            let (q, _) = old_r.div_rem_trunc(&r);
            let new_r = old_r.sub_ref(&q.mul_ref(&r));
            old_r = r;
            r = new_r;
            let new_s = old_s.sub_ref(&q.mul_ref(&s));
            old_s = s;
            s = new_s;
            let new_t = old_t.sub_ref(&q.mul_ref(&t));
            old_t = t;
            t = new_t;
        }
        if old_r.is_negative() {
            (old_r.neg(), old_s.neg(), old_t.neg())
        } else {
            (old_r, old_s, old_t)
        }
    }

    /// Exact signed addition.
    pub fn add_ref(&self, other: &Self) -> Self {
        if self.neg == other.neg {
            let mag = self.mag.add_ref(&other.mag);
            Self {
                neg: self.neg && !mag.is_zero(),
                mag,
            }
        } else {
            match self.mag.cmp(&other.mag) {
                Ordering::Equal => Self::zero(),
                Ordering::Greater => Self {
                    neg: self.neg,
                    mag: self.mag.sub_ref(&other.mag),
                },
                Ordering::Less => Self {
                    neg: other.neg,
                    mag: other.mag.sub_ref(&self.mag),
                },
            }
        }
    }

    /// Exact signed subtraction.
    pub fn sub_ref(&self, other: &Self) -> Self {
        if other.is_zero() {
            return self.clone();
        }
        let neg_other = Self {
            neg: !other.neg,
            mag: other.mag.clone(),
        };
        self.add_ref(&neg_other)
    }

    /// Exact signed multiplication.
    pub fn mul_ref(&self, other: &Self) -> Self {
        let mag = self.mag.mul_ref(&other.mag);
        Self {
            neg: (self.neg ^ other.neg) && !mag.is_zero(),
            mag,
        }
    }

    /// Exact `self` rounded from an exact `f64` multiplied by `2^scale_bits`.
    pub fn from_f64_scaled(x: f64, scale_bits: usize) -> Self {
        assert!(x.is_finite(), "non-finite f64 in from_f64_scaled");
        if x == 0.0 {
            return Self::zero();
        }
        let neg = x < 0.0;
        let bits = x.abs().to_bits();
        let raw_exp = ((bits >> 52) & 0x7ff) as i32;
        let frac = bits & ((1u64 << 52) - 1);
        let (mant, exp) = if raw_exp == 0 {
            (frac, -1022 - 52)
        } else {
            ((1u64 << 52) | frac, raw_exp - 1023 - 52)
        };
        let total_shift = exp + (scale_bits as i32);
        let mag = if total_shift >= 0 {
            BigUint::from_u64(mant).shl_bits(total_shift as usize)
        } else {
            let rsh = (-total_shift) as usize;
            let u = BigUint::from_u64(mant);
            if rsh >= u.bit_len() {
                BigUint::zero()
            } else {
                u.shr_bits(rsh)
            }
        };
        Self {
            neg: neg && !mag.is_zero(),
            mag,
        }
    }
}

impl Ord for BigInt {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self.is_negative(), other.is_negative()) {
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            (false, false) => self.mag.cmp(&other.mag),
            (true, true) => other.mag.cmp(&self.mag),
        }
    }
}

impl PartialOrd for BigInt {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Neg for BigInt {
    type Output = Self;
    fn neg(self) -> Self {
        if self.is_zero() {
            self
        } else {
            Self {
                neg: !self.neg,
                mag: self.mag,
            }
        }
    }
}

impl Neg for &BigInt {
    type Output = BigInt;
    fn neg(self) -> BigInt {
        if self.is_zero() {
            BigInt::zero()
        } else {
            BigInt {
                neg: !self.neg,
                mag: self.mag.clone(),
            }
        }
    }
}

impl Add for BigInt {
    type Output = Self;
    fn add(self, rhs: Self) -> Self {
        self.add_ref(&rhs)
    }
}

impl Add<&BigInt> for &BigInt {
    type Output = BigInt;
    fn add(self, rhs: &BigInt) -> BigInt {
        self.add_ref(rhs)
    }
}

impl Sub for BigInt {
    type Output = Self;
    fn sub(self, rhs: Self) -> Self {
        self.sub_ref(&rhs)
    }
}

impl Sub<&BigInt> for &BigInt {
    type Output = BigInt;
    fn sub(self, rhs: &BigInt) -> BigInt {
        self.sub_ref(rhs)
    }
}

impl Mul for BigInt {
    type Output = Self;
    fn mul(self, rhs: Self) -> Self {
        self.mul_ref(&rhs)
    }
}

impl Mul<&BigInt> for &BigInt {
    type Output = BigInt;
    fn mul(self, rhs: &BigInt) -> BigInt {
        self.mul_ref(rhs)
    }
}

impl Div for BigInt {
    type Output = Self;
    fn div(self, rhs: Self) -> Self {
        self.div_rem_trunc(&rhs).0
    }
}

impl Rem for BigInt {
    type Output = Self;
    fn rem(self, rhs: Self) -> Self {
        self.div_rem_trunc(&rhs).1
    }
}

impl fmt::Debug for BigInt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_negative() {
            f.write_str("-")?;
        }
        f.write_str(&self.mag.to_decimal())
    }
}

impl fmt::Display for BigInt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_negative() {
            f.write_str("-")?;
        }
        f.write_str(&self.mag.to_decimal())
    }
}

/// Computes `floor(sqrt(2) * 2^scale_bits)` exactly.
pub fn sqrt2_scaled(scale_bits: usize) -> BigInt {
    let two = BigUint::pow2(2 * scale_bits + 1);
    BigInt::from_unsigned(two.isqrt())
}

/// Computes `(cos(theta), sin(theta))` scaled by `2^scale_bits` using high-precision Taylor
/// series on a reduced angle in `[-pi/4, pi/4]`.
pub fn cos_sin_scaled(theta: f64, scale_bits: usize) -> (BigInt, BigInt) {
    use std::f64::consts::PI;
    // Exact range reduction of `theta` into `[-pi/4, pi/4]` using `k * pi/2`.
    let half_pi = PI * 0.5;
    let quad = (theta / half_pi).round() as i64;
    let r = theta - (quad as f64) * half_pi;

    // Evaluate Taylor series in `scale_bits + 32` guard bits.
    let guard = scale_bits + 32;
    let one = BigInt::from_unsigned(BigUint::pow2(guard));
    let x = BigInt::from_f64_scaled(r, guard);
    let x2 = x.mul_ref(&x).shr_floor(guard);

    let mut cos_acc = one.clone();
    let mut sin_acc = x.clone();
    let mut term_c = one;
    let mut term_s = x;

    for k in 1u32..80 {
        let d1 = BigInt::from_u64((2 * k - 1) as u64);
        let d2 = BigInt::from_u64((2 * k) as u64);
        let d3 = BigInt::from_u64((2 * k + 1) as u64);

        term_c = (-term_c.mul_ref(&x2).shr_floor(guard))
            .div_rem_trunc(&d1)
            .0
            .div_rem_trunc(&d2)
            .0;
        cos_acc = cos_acc.add_ref(&term_c);

        term_s = (-term_s.mul_ref(&x2).shr_floor(guard))
            .div_rem_trunc(&d2)
            .0
            .div_rem_trunc(&d3)
            .0;
        sin_acc = sin_acc.add_ref(&term_s);

        if term_c.is_zero() && term_s.is_zero() {
            break;
        }
    }

    let c = cos_acc.shr_floor(32);
    let s = sin_acc.shr_floor(32);
    match quad.rem_euclid(4) {
        0 => (c, s),
        1 => (-s, c),
        2 => (-c, -s),
        _ => (s, -c),
    }
}
