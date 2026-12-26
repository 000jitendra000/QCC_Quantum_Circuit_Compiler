use std::f64::consts::FRAC_1_SQRT_2;
use std::fmt;

use num_complex::Complex64;

use crate::quantum::parameter::Angle;

/// A $2 \times 2$ complex matrix for single-qubit unitary operators.
#[derive(Clone, Copy, PartialEq)]
pub struct Matrix2x2(pub [[Complex64; 2]; 2]);

impl Matrix2x2 {
    /// Identity matrix $I_2$.
    #[inline]
    pub const fn identity() -> Self {
        Self([
            [Complex64::new(1.0, 0.0), Complex64::new(0.0, 0.0)],
            [Complex64::new(0.0, 0.0), Complex64::new(1.0, 0.0)],
        ])
    }

    /// Creates a new matrix from 4 elements in row-major order: `[[m00, m01], [m10, m11]]`.
    #[inline]
    pub const fn from_rows(rows: [[Complex64; 2]; 2]) -> Self {
        Self(rows)
    }

    /// Returns element at `(row, col)`.
    #[inline]
    pub fn get(&self, row: usize, col: usize) -> Complex64 {
        self.0[row][col]
    }

    /// Matrix product $A \cdot B$.
    pub fn matmul(&self, other: &Self) -> Self {
        let mut res = [[Complex64::new(0.0, 0.0); 2]; 2];
        for (r, row) in res.iter_mut().enumerate() {
            for (c, cell) in row.iter_mut().enumerate() {
                for k in 0..2 {
                    *cell += self.0[r][k] * other.0[k][c];
                }
            }
        }
        Self(res)
    }

    /// Conjugate transpose (Hermitian adjoint) $U^\dagger = (U^*)^T$.
    pub fn adjoint(&self) -> Self {
        Self([
            [self.0[0][0].conj(), self.0[1][0].conj()],
            [self.0[0][1].conj(), self.0[1][1].conj()],
        ])
    }

    /// Trace of the matrix: $\text{Tr}(M) = \sum M_{ii}$.
    pub fn trace(&self) -> Complex64 {
        self.0[0][0] + self.0[1][1]
    }

    /// Frobenius norm: $\|M\|_F = \sqrt{\sum |M_{ij}|^2}$.
    pub fn frobenius_norm(&self) -> f64 {
        let mut sum = 0.0;
        for row in &self.0 {
            for elem in row {
                sum += elem.norm_sqr();
            }
        }
        sum.sqrt()
    }

    /// Returns `true` if all elements equal `other` within the specified tolerance.
    pub fn approx_eq(&self, other: &Self, tolerance: f64) -> bool {
        self.max_difference(other) <= tolerance
    }

    /// Computes the maximum absolute element-wise difference: $\max_{i, j} |A_{ij} - B_{ij}|$.
    pub fn max_difference(&self, other: &Self) -> f64 {
        let mut max_diff = 0.0f64;
        for r in 0..2 {
            for c in 0..2 {
                let diff = (self.0[r][c] - other.0[r][c]).norm();
                if diff > max_diff {
                    max_diff = diff;
                }
            }
        }
        max_diff
    }

    /// Verifies that the matrix is unitary: $U^\dagger U = I$ within tolerance.
    pub fn is_unitary(&self, tolerance: f64) -> bool {
        let prod = self.adjoint().matmul(self);
        prod.approx_eq(&Self::identity(), tolerance)
    }

    /// Determinant of the $2 \times 2$ matrix: $\det(M) = M_{00} M_{11} - M_{01} M_{10}$.
    #[inline]
    pub fn det(&self) -> Complex64 {
        self.0[0][0] * self.0[1][1] - self.0[0][1] * self.0[1][0]
    }

    /// Multiplies all matrix elements by a complex scalar.
    pub fn scale(&self, factor: Complex64) -> Self {
        Self([
            [self.0[0][0] * factor, self.0[0][1] * factor],
            [self.0[1][0] * factor, self.0[1][1] * factor],
        ])
    }

    /// Matrix difference $A - B$.
    pub fn sub(&self, other: &Self) -> Self {
        Self([
            [self.0[0][0] - other.0[0][0], self.0[0][1] - other.0[0][1]],
            [self.0[1][0] - other.0[1][0], self.0[1][1] - other.0[1][1]],
        ])
    }

    /// Returns `true` if all elements are finite (not NaN and not infinite).
    pub fn is_finite(&self) -> bool {
        self.0.iter().all(|row| {
            row.iter()
                .all(|elem| elem.re.is_finite() && elem.im.is_finite())
        })
    }

    /// Returns the unitarity residual $\| U^\dagger U - I \|_F$, measuring deviation from unitarity.
    pub fn unitarity_residual(&self) -> f64 {
        let prod = self.adjoint().matmul(self);
        prod.sub(&Self::identity()).frobenius_norm()
    }
}

impl fmt::Debug for Matrix2x2 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "[[{:.4}+{:.4}i, {:.4}+{:.4}i], [{:.4}+{:.4}i, {:.4}+{:.4}i]]",
            self.0[0][0].re,
            self.0[0][0].im,
            self.0[0][1].re,
            self.0[0][1].im,
            self.0[1][0].re,
            self.0[1][0].im,
            self.0[1][0].re,
            self.0[1][0].im,
        )
    }
}

/// A $4 \times 4$ complex matrix for two-qubit unitary operators.
#[derive(Clone, Copy, PartialEq)]
pub struct Matrix4x4(pub [[Complex64; 4]; 4]);

impl Matrix4x4 {
    /// Identity matrix $I_4$.
    #[inline]
    pub const fn identity() -> Self {
        Self([
            [
                Complex64::new(1.0, 0.0),
                Complex64::new(0.0, 0.0),
                Complex64::new(0.0, 0.0),
                Complex64::new(0.0, 0.0),
            ],
            [
                Complex64::new(0.0, 0.0),
                Complex64::new(1.0, 0.0),
                Complex64::new(0.0, 0.0),
                Complex64::new(0.0, 0.0),
            ],
            [
                Complex64::new(0.0, 0.0),
                Complex64::new(0.0, 0.0),
                Complex64::new(1.0, 0.0),
                Complex64::new(0.0, 0.0),
            ],
            [
                Complex64::new(0.0, 0.0),
                Complex64::new(0.0, 0.0),
                Complex64::new(0.0, 0.0),
                Complex64::new(1.0, 0.0),
            ],
        ])
    }

    /// Creates a matrix from rows.
    #[inline]
    pub const fn from_rows(rows: [[Complex64; 4]; 4]) -> Self {
        Self(rows)
    }

    /// Returns element at `(row, col)`.
    #[inline]
    pub fn get(&self, row: usize, col: usize) -> Complex64 {
        self.0[row][col]
    }

    /// Matrix product $A \cdot B$.
    pub fn matmul(&self, other: &Self) -> Self {
        let mut res = [[Complex64::new(0.0, 0.0); 4]; 4];
        for (r, row) in res.iter_mut().enumerate() {
            for (c, cell) in row.iter_mut().enumerate() {
                for k in 0..4 {
                    *cell += self.0[r][k] * other.0[k][c];
                }
            }
        }
        Self(res)
    }

    /// Conjugate transpose (Hermitian adjoint) $U^\dagger = (U^*)^T$.
    pub fn adjoint(&self) -> Self {
        let mut res = [[Complex64::new(0.0, 0.0); 4]; 4];
        for (r, row) in res.iter_mut().enumerate() {
            for (c, cell) in row.iter_mut().enumerate() {
                *cell = self.0[c][r].conj();
            }
        }
        Self(res)
    }

    /// Trace of the matrix: $\text{Tr}(M) = \sum M_{ii}$.
    pub fn trace(&self) -> Complex64 {
        self.0[0][0] + self.0[1][1] + self.0[2][2] + self.0[3][3]
    }

    /// Frobenius norm: $\|M\|_F = \sqrt{\sum |M_{ij}|^2}$.
    pub fn frobenius_norm(&self) -> f64 {
        let mut sum = 0.0;
        for row in &self.0 {
            for elem in row {
                sum += elem.norm_sqr();
            }
        }
        sum.sqrt()
    }

    /// Returns `true` if all elements equal `other` within the specified tolerance.
    pub fn approx_eq(&self, other: &Self, tolerance: f64) -> bool {
        self.max_difference(other) <= tolerance
    }

    /// Computes the maximum absolute element-wise difference: $\max_{i, j} |A_{ij} - B_{ij}|$.
    pub fn max_difference(&self, other: &Self) -> f64 {
        let mut max_diff = 0.0f64;
        for r in 0..4 {
            for c in 0..4 {
                let diff = (self.0[r][c] - other.0[r][c]).norm();
                if diff > max_diff {
                    max_diff = diff;
                }
            }
        }
        max_diff
    }

    /// Verifies that the matrix is unitary: $U^\dagger U = I$ within tolerance.
    pub fn is_unitary(&self, tolerance: f64) -> bool {
        let prod = self.adjoint().matmul(self);
        prod.approx_eq(&Self::identity(), tolerance)
    }

    /// Transpose $M^T$ (without conjugation).
    pub fn transpose(&self) -> Self {
        let mut res = [[Complex64::new(0.0, 0.0); 4]; 4];
        for (r, row) in res.iter_mut().enumerate() {
            for (c, cell) in row.iter_mut().enumerate() {
                *cell = self.0[c][r];
            }
        }
        Self(res)
    }

    /// Multiplies all matrix elements by a complex scalar.
    pub fn scale(&self, factor: Complex64) -> Self {
        let mut res = [[Complex64::new(0.0, 0.0); 4]; 4];
        for (r, row) in res.iter_mut().enumerate() {
            for (c, cell) in row.iter_mut().enumerate() {
                *cell = self.0[r][c] * factor;
            }
        }
        Self(res)
    }

    /// Matrix difference $A - B$.
    pub fn sub(&self, other: &Self) -> Self {
        let mut res = [[Complex64::new(0.0, 0.0); 4]; 4];
        for (r, row) in res.iter_mut().enumerate() {
            for (c, cell) in row.iter_mut().enumerate() {
                *cell = self.0[r][c] - other.0[r][c];
            }
        }
        Self(res)
    }

    /// Returns `true` if all elements are finite (not NaN and not infinite).
    pub fn is_finite(&self) -> bool {
        self.0.iter().all(|row| {
            row.iter()
                .all(|elem| elem.re.is_finite() && elem.im.is_finite())
        })
    }

    /// Exact determinant of the $4 \times 4$ matrix via cofactor expansion along row 0.
    pub fn det(&self) -> Complex64 {
        let m = &self.0;
        let mut total = Complex64::new(0.0, 0.0);
        for c in 0..4 {
            let mut cols = [0usize; 3];
            let mut idx = 0;
            for k in 0..4 {
                if k != c {
                    cols[idx] = k;
                    idx += 1;
                }
            }
            let (c0, c1, c2) = (cols[0], cols[1], cols[2]);
            let det3 = m[1][c0] * (m[2][c1] * m[3][c2] - m[2][c2] * m[3][c1])
                - m[1][c1] * (m[2][c0] * m[3][c2] - m[2][c2] * m[3][c0])
                + m[1][c2] * (m[2][c0] * m[3][c1] - m[2][c1] * m[3][c0]);
            if c % 2 == 0 {
                total += m[0][c] * det3;
            } else {
                total -= m[0][c] * det3;
            }
        }
        total
    }
}

impl fmt::Debug for Matrix4x4 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "[")?;
        for row in &self.0 {
            write!(f, "  [")?;
            for elem in row {
                write!(f, "{:.4}+{:.4}i, ", elem.re, elem.im)?;
            }
            writeln!(f, "],")?;
        }
        write!(f, "]")
    }
}

/// Computes the Kronecker tensor product $A \otimes B$ of two $2 \times 2$ matrices.
///
/// In standard matrix Kronecker product ordering:
/// $$(A \otimes B)_{2i+k, 2j+l} = A_{i,j} \cdot B_{k,l}$$
///
/// Under little-endian statevector indexing where computational basis vectors are $|q_1 q_0\rangle$:
/// - $q_0$ (LSB) corresponds to the second (inner) tensor factor.
/// - $q_1$ (MSB) corresponds to the first (outer) tensor factor.
///
/// Thus, if operator $U_0$ acts on $q_0$ and $U_1$ acts on $q_1$, the composite matrix on basis
/// $\{|00\rangle, |01\rangle, |10\rangle, |11\rangle\}$ is $U_1 \otimes U_0$.
pub fn kron_2x2(a: &Matrix2x2, b: &Matrix2x2) -> Matrix4x4 {
    let mut res = [[Complex64::new(0.0, 0.0); 4]; 4];
    for r1 in 0..2 {
        for c1 in 0..2 {
            let a_elem = a.get(r1, c1);
            for r2 in 0..2 {
                for c2 in 0..2 {
                    let b_elem = b.get(r2, c2);
                    res[2 * r1 + r2][2 * c1 + c2] = a_elem * b_elem;
                }
            }
        }
    }
    Matrix4x4(res)
}

// ============================================================================
// Single-Qubit Gate Matrices
// ============================================================================

/// Single-qubit identity gate matrix: $\begin{pmatrix} 1 & 0 \\ 0 & 1 \end{pmatrix}$.
#[inline]
pub fn matrix_id() -> Matrix2x2 {
    Matrix2x2::identity()
}

/// Pauli X gate matrix: $\begin{pmatrix} 0 & 1 \\ 1 & 0 \end{pmatrix}$.
#[inline]
pub fn matrix_x() -> Matrix2x2 {
    Matrix2x2([
        [Complex64::new(0.0, 0.0), Complex64::new(1.0, 0.0)],
        [Complex64::new(1.0, 0.0), Complex64::new(0.0, 0.0)],
    ])
}

/// Pauli Y gate matrix: $\begin{pmatrix} 0 & -i \\ i & 0 \end{pmatrix}$.
#[inline]
pub fn matrix_y() -> Matrix2x2 {
    Matrix2x2([
        [Complex64::new(0.0, 0.0), Complex64::new(0.0, -1.0)],
        [Complex64::new(0.0, 1.0), Complex64::new(0.0, 0.0)],
    ])
}

/// Pauli Z gate matrix: $\begin{pmatrix} 1 & 0 \\ 0 & -1 \end{pmatrix}$.
#[inline]
pub fn matrix_z() -> Matrix2x2 {
    Matrix2x2([
        [Complex64::new(1.0, 0.0), Complex64::new(0.0, 0.0)],
        [Complex64::new(0.0, 0.0), Complex64::new(-1.0, 0.0)],
    ])
}

/// Hadamard gate matrix: $\frac{1}{\sqrt{2}} \begin{pmatrix} 1 & 1 \\ 1 & -1 \end{pmatrix}$.
#[inline]
pub fn matrix_h() -> Matrix2x2 {
    Matrix2x2([
        [
            Complex64::new(FRAC_1_SQRT_2, 0.0),
            Complex64::new(FRAC_1_SQRT_2, 0.0),
        ],
        [
            Complex64::new(FRAC_1_SQRT_2, 0.0),
            Complex64::new(-FRAC_1_SQRT_2, 0.0),
        ],
    ])
}

/// Phase S gate matrix: $\begin{pmatrix} 1 & 0 \\ 0 & i \end{pmatrix}$.
#[inline]
pub fn matrix_s() -> Matrix2x2 {
    Matrix2x2([
        [Complex64::new(1.0, 0.0), Complex64::new(0.0, 0.0)],
        [Complex64::new(0.0, 0.0), Complex64::new(0.0, 1.0)],
    ])
}

/// Phase Sdg ($S^\dagger$) gate matrix: $\begin{pmatrix} 1 & 0 \\ 0 & -i \end{pmatrix}$.
#[inline]
pub fn matrix_sdg() -> Matrix2x2 {
    Matrix2x2([
        [Complex64::new(1.0, 0.0), Complex64::new(0.0, 0.0)],
        [Complex64::new(0.0, 0.0), Complex64::new(0.0, -1.0)],
    ])
}

/// T gate matrix: $\begin{pmatrix} 1 & 0 \\ 0 & e^{i\pi/4} \end{pmatrix} = \begin{pmatrix} 1 & 0 \\ 0 & \frac{1+i}{\sqrt{2}} \end{pmatrix}$.
#[inline]
pub fn matrix_t() -> Matrix2x2 {
    Matrix2x2([
        [Complex64::new(1.0, 0.0), Complex64::new(0.0, 0.0)],
        [
            Complex64::new(0.0, 0.0),
            Complex64::new(FRAC_1_SQRT_2, FRAC_1_SQRT_2),
        ],
    ])
}

/// Tdg ($T^\dagger$) gate matrix: $\begin{pmatrix} 1 & 0 \\ 0 & e^{-i\pi/4} \end{pmatrix} = \begin{pmatrix} 1 & 0 \\ 0 & \frac{1-i}{\sqrt{2}} \end{pmatrix}$.
#[inline]
pub fn matrix_tdg() -> Matrix2x2 {
    Matrix2x2([
        [Complex64::new(1.0, 0.0), Complex64::new(0.0, 0.0)],
        [
            Complex64::new(0.0, 0.0),
            Complex64::new(FRAC_1_SQRT_2, -FRAC_1_SQRT_2),
        ],
    ])
}

/// Rotation around X-axis:
/// $$R_x(\theta) = \exp\left(-i \frac{\theta}{2} X\right) = \begin{pmatrix} \cos(\theta/2) & -i \sin(\theta/2) \\ -i \sin(\theta/2) & \cos(\theta/2) \end{pmatrix}$$
pub fn matrix_rx(theta: Angle) -> Matrix2x2 {
    let half = theta.radians() / 2.0;
    let cos_half = half.cos();
    let sin_half = half.sin();
    Matrix2x2([
        [
            Complex64::new(cos_half, 0.0),
            Complex64::new(0.0, -sin_half),
        ],
        [
            Complex64::new(0.0, -sin_half),
            Complex64::new(cos_half, 0.0),
        ],
    ])
}

/// Rotation around Y-axis:
/// $$R_y(\theta) = \exp\left(-i \frac{\theta}{2} Y\right) = \begin{pmatrix} \cos(\theta/2) & -\sin(\theta/2) \\ \sin(\theta/2) & \cos(\theta/2) \end{pmatrix}$$
pub fn matrix_ry(theta: Angle) -> Matrix2x2 {
    let half = theta.radians() / 2.0;
    let cos_half = half.cos();
    let sin_half = half.sin();
    Matrix2x2([
        [
            Complex64::new(cos_half, 0.0),
            Complex64::new(-sin_half, 0.0),
        ],
        [Complex64::new(sin_half, 0.0), Complex64::new(cos_half, 0.0)],
    ])
}

/// Rotation around Z-axis:
/// $$R_z(\theta) = \exp\left(-i \frac{\theta}{2} Z\right) = \begin{pmatrix} e^{-i \theta/2} & 0 \\ 0 & e^{i \theta/2} \end{pmatrix}$$
pub fn matrix_rz(theta: Angle) -> Matrix2x2 {
    let half = theta.radians() / 2.0;
    let cos_half = half.cos();
    let sin_half = half.sin();
    Matrix2x2([
        [
            Complex64::new(cos_half, -sin_half),
            Complex64::new(0.0, 0.0),
        ],
        [Complex64::new(0.0, 0.0), Complex64::new(cos_half, sin_half)],
    ])
}

/// Arbitrary single-qubit phase rotation gate matrix:
/// $$P(\lambda) = \begin{pmatrix} 1 & 0 \\ 0 & e^{i\lambda} \end{pmatrix}$$
pub fn matrix_p(lambda: Angle) -> Matrix2x2 {
    let rad = lambda.radians();
    Matrix2x2([
        [Complex64::new(1.0, 0.0), Complex64::new(0.0, 0.0)],
        [Complex64::new(0.0, 0.0), Complex64::from_polar(1.0, rad)],
    ])
}

/// Single-qubit $\sqrt{X}$ (SX) gate matrix:
/// $$SX = \frac{1}{2} \begin{pmatrix} 1+i & 1-i \\ 1-i & 1+i \end{pmatrix} = e^{i\pi/4} R_x(\pi/2)$$
pub fn matrix_sx() -> Matrix2x2 {
    let half = 0.5;
    Matrix2x2([
        [Complex64::new(half, half), Complex64::new(half, -half)],
        [Complex64::new(half, -half), Complex64::new(half, half)],
    ])
}

/// Generic OpenQASM 3 single-qubit $U_3(\theta, \phi, \lambda)$ unitary matrix:
/// $$U_3(\theta, \phi, \lambda) = \begin{pmatrix} \cos(\theta/2) & -e^{i\lambda}\sin(\theta/2) \\ e^{i\phi}\sin(\theta/2) & e^{i(\phi+\lambda)}\cos(\theta/2) \end{pmatrix}$$
pub fn matrix_u3(theta: Angle, phi: Angle, lambda: Angle) -> Matrix2x2 {
    let t = theta.radians();
    let p = phi.radians();
    let l = lambda.radians();

    let half_t = t / 2.0;
    let cos_half = half_t.cos();
    let sin_half = half_t.sin();

    Matrix2x2([
        [
            Complex64::new(cos_half, 0.0),
            -Complex64::from_polar(sin_half, l),
        ],
        [
            Complex64::from_polar(sin_half, p),
            Complex64::from_polar(cos_half, p + l),
        ],
    ])
}

// ============================================================================
// Two-Qubit Gate Matrices (Basis: {|00>, |01>, |10>, |11>} where q0 is LSB)
// ============================================================================

/// Controlled-NOT ($CX$) matrix where $q_0$ is control and $q_1$ is target:
/// - $|00\rangle \to |00\rangle$ (row 0: 1)
/// - $|01\rangle \to |11\rangle$ (row 3: 1)
/// - $|10\rangle \to |10\rangle$ (row 2: 1)
/// - $|11\rangle \to |01\rangle$ (row 1: 1)
///
/// $$\begin{pmatrix} 1 & 0 & 0 & 0 \\ 0 & 0 & 0 & 1 \\ 0 & 0 & 1 & 0 \\ 0 & 1 & 0 & 0 \end{pmatrix}$$
pub fn matrix_cx_c0_t1() -> Matrix4x4 {
    Matrix4x4([
        [
            Complex64::new(1.0, 0.0),
            Complex64::new(0.0, 0.0),
            Complex64::new(0.0, 0.0),
            Complex64::new(0.0, 0.0),
        ],
        [
            Complex64::new(0.0, 0.0),
            Complex64::new(0.0, 0.0),
            Complex64::new(0.0, 0.0),
            Complex64::new(1.0, 0.0),
        ],
        [
            Complex64::new(0.0, 0.0),
            Complex64::new(0.0, 0.0),
            Complex64::new(1.0, 0.0),
            Complex64::new(0.0, 0.0),
        ],
        [
            Complex64::new(0.0, 0.0),
            Complex64::new(1.0, 0.0),
            Complex64::new(0.0, 0.0),
            Complex64::new(0.0, 0.0),
        ],
    ])
}

/// Controlled-NOT ($CX$) matrix where $q_1$ is control and $q_0$ is target:
/// - $|00\rangle \to |00\rangle$
/// - $|01\rangle \to |01\rangle$
/// - $|10\rangle \to |11\rangle$
/// - $|11\rangle \to |10\rangle$
///
/// $$\begin{pmatrix} 1 & 0 & 0 & 0 \\ 0 & 1 & 0 & 0 \\ 0 & 0 & 0 & 1 \\ 0 & 0 & 1 & 0 \end{pmatrix}$$
pub fn matrix_cx_c1_t0() -> Matrix4x4 {
    Matrix4x4([
        [
            Complex64::new(1.0, 0.0),
            Complex64::new(0.0, 0.0),
            Complex64::new(0.0, 0.0),
            Complex64::new(0.0, 0.0),
        ],
        [
            Complex64::new(0.0, 0.0),
            Complex64::new(1.0, 0.0),
            Complex64::new(0.0, 0.0),
            Complex64::new(0.0, 0.0),
        ],
        [
            Complex64::new(0.0, 0.0),
            Complex64::new(0.0, 0.0),
            Complex64::new(0.0, 0.0),
            Complex64::new(1.0, 0.0),
        ],
        [
            Complex64::new(0.0, 0.0),
            Complex64::new(0.0, 0.0),
            Complex64::new(1.0, 0.0),
            Complex64::new(0.0, 0.0),
        ],
    ])
}

/// Default canonical Controlled-NOT ($CX$) matrix where operand 0 ($q_0$) is control
/// and operand 1 ($q_1$) is target.
#[inline]
pub fn matrix_cx() -> Matrix4x4 {
    matrix_cx_c0_t1()
}

/// Controlled-Z ($CZ$) gate matrix: $\text{diag}(1, 1, 1, -1)$.
///
/// Symmetric under operand interchange: $CZ(q_0, q_1) = CZ(q_1, q_0)$.
pub fn matrix_cz() -> Matrix4x4 {
    Matrix4x4([
        [
            Complex64::new(1.0, 0.0),
            Complex64::new(0.0, 0.0),
            Complex64::new(0.0, 0.0),
            Complex64::new(0.0, 0.0),
        ],
        [
            Complex64::new(0.0, 0.0),
            Complex64::new(1.0, 0.0),
            Complex64::new(0.0, 0.0),
            Complex64::new(0.0, 0.0),
        ],
        [
            Complex64::new(0.0, 0.0),
            Complex64::new(0.0, 0.0),
            Complex64::new(1.0, 0.0),
            Complex64::new(0.0, 0.0),
        ],
        [
            Complex64::new(0.0, 0.0),
            Complex64::new(0.0, 0.0),
            Complex64::new(0.0, 0.0),
            Complex64::new(-1.0, 0.0),
        ],
    ])
}

/// Two-qubit $R_{ZZ}(\theta) = \exp(-i \frac{\theta}{2} Z \otimes Z)$ gate matrix:
/// $$\operatorname{diag}\!\left(e^{-i\theta/2},\; e^{+i\theta/2},\; e^{+i\theta/2},\; e^{-i\theta/2}\right)$$
///
/// Matches OpenQASM 3 `stdgates.inc` and Qiskit `RZZGate(theta)` (ADR-0009).
/// Symmetric under operand interchange: $R_{ZZ}(\theta)(q_0, q_1) = R_{ZZ}(\theta)(q_1, q_0)$.
pub fn matrix_rzz(theta: f64) -> Matrix4x4 {
    let half = 0.5 * theta;
    let (sin_h, cos_h) = half.sin_cos();
    let e_neg = Complex64::new(cos_h, -sin_h);
    let e_pos = Complex64::new(cos_h, sin_h);
    let zero = Complex64::new(0.0, 0.0);
    Matrix4x4([
        [e_neg, zero, zero, zero],
        [zero, e_pos, zero, zero],
        [zero, zero, e_pos, zero],
        [zero, zero, zero, e_neg],
    ])
}

/// Controlled-Phase gate matrix $CP(\theta) = \operatorname{diag}(1, 1, 1, e^{i\theta})$.
///
/// Symmetric under operand interchange: $CP(\theta)(q_0, q_1) = CP(\theta)(q_1, q_0)$.
pub fn matrix_cp(theta: f64) -> Matrix4x4 {
    let (sin_t, cos_t) = theta.sin_cos();
    let one = Complex64::new(1.0, 0.0);
    let zero = Complex64::new(0.0, 0.0);
    let phase = Complex64::new(cos_t, sin_t);
    Matrix4x4([
        [one, zero, zero, zero],
        [zero, one, zero, zero],
        [zero, zero, one, zero],
        [zero, zero, zero, phase],
    ])
}

/// Controlled-$R_Z(\theta)$ gate matrix where operand 0 ($q_0$, LSB) is control and
/// operand 1 ($q_1$, MSB) is target: $\operatorname{diag}(1, e^{-i\theta/2}, 1, e^{+i\theta/2})$.
pub fn matrix_crz_c0_t1(theta: f64) -> Matrix4x4 {
    let half = 0.5 * theta;
    let (sin_h, cos_h) = half.sin_cos();
    let one = Complex64::new(1.0, 0.0);
    let zero = Complex64::new(0.0, 0.0);
    let e_neg = Complex64::new(cos_h, -sin_h);
    let e_pos = Complex64::new(cos_h, sin_h);
    Matrix4x4([
        [one, zero, zero, zero],
        [zero, e_neg, zero, zero],
        [zero, zero, one, zero],
        [zero, zero, zero, e_pos],
    ])
}

/// Controlled-$R_Z(\theta)$ gate matrix where operand 1 ($q_1$, MSB) is control and
/// operand 0 ($q_0$, LSB) is target: $\operatorname{diag}(1, 1, e^{-i\theta/2}, e^{+i\theta/2})$.
pub fn matrix_crz_c1_t0(theta: f64) -> Matrix4x4 {
    let half = 0.5 * theta;
    let (sin_h, cos_h) = half.sin_cos();
    let one = Complex64::new(1.0, 0.0);
    let zero = Complex64::new(0.0, 0.0);
    let e_neg = Complex64::new(cos_h, -sin_h);
    let e_pos = Complex64::new(cos_h, sin_h);
    Matrix4x4([
        [one, zero, zero, zero],
        [zero, one, zero, zero],
        [zero, zero, e_neg, zero],
        [zero, zero, zero, e_pos],
    ])
}

/// Symmetric `iSWAP` gate matrix matching Qiskit `iSwapGate`:
/// $$\begin{pmatrix} 1 & 0 & 0 & 0 \\ 0 & 0 & i & 0 \\ 0 & i & 0 & 0 \\ 0 & 0 & 0 & 1 \end{pmatrix}$$
///
/// Note: `iSWAP` is NOT self-inverse (`iSWAP^2 = Z ⊗ Z`, `iSWAP^† = (Z ⊗ Z) · iSWAP`).
pub fn matrix_iswap() -> Matrix4x4 {
    let one = Complex64::new(1.0, 0.0);
    let zero = Complex64::new(0.0, 0.0);
    let i = Complex64::new(0.0, 1.0);
    Matrix4x4([
        [one, zero, zero, zero],
        [zero, zero, i, zero],
        [zero, i, zero, zero],
        [zero, zero, zero, one],
    ])
}

/// Inverse `iSWAP^† = (Z ⊗ Z) · iSWAP` gate matrix.
pub fn matrix_iswap_dg() -> Matrix4x4 {
    let one = Complex64::new(1.0, 0.0);
    let zero = Complex64::new(0.0, 0.0);
    let neg_i = Complex64::new(0.0, -1.0);
    Matrix4x4([
        [one, zero, zero, zero],
        [zero, zero, neg_i, zero],
        [zero, neg_i, zero, zero],
        [zero, zero, zero, one],
    ])
}

/// Symmetric two-qubit $R_{XX}(\theta) = \exp(-i \frac{\theta}{2} X \otimes X)$ gate matrix
/// matching Qiskit `RXXGate(theta)`.
pub fn matrix_rxx(theta: f64) -> Matrix4x4 {
    let half = 0.5 * theta;
    let (sin_h, cos_h) = half.sin_cos();
    let c = Complex64::new(cos_h, 0.0);
    let neg_is = Complex64::new(0.0, -sin_h);
    let zero = Complex64::new(0.0, 0.0);
    Matrix4x4([
        [c, zero, zero, neg_is],
        [zero, c, neg_is, zero],
        [zero, neg_is, c, zero],
        [neg_is, zero, zero, c],
    ])
}

/// IBM echoed cross-resonance `ECR(q0, q1)` gate matrix matching Qiskit `ECRGate`
/// in little-endian indexing (`q0` = control = LSB, `q1` = target = MSB).
///
/// Self-inverse: `ECR^2 = I`.
/// Exact relation to `CX`: `ECR(0, 1) = X(0) · CX(0, 1) · S(0) · RX(π/2, 1)`.
pub fn matrix_ecr_c0_t1() -> Matrix4x4 {
    let s = std::f64::consts::FRAC_1_SQRT_2;
    let z = Complex64::new(0.0, 0.0);
    let p = Complex64::new(s, 0.0);
    let pi = Complex64::new(0.0, s);
    let ni = Complex64::new(0.0, -s);
    Matrix4x4([[z, p, z, pi], [p, z, ni, z], [z, pi, z, p], [ni, z, p, z]])
}

/// Reversed-orientation `ECR(q1, q0)` gate matrix (`q1` = control = MSB, `q0` = target = LSB).
pub fn matrix_ecr_c1_t0() -> Matrix4x4 {
    let m = matrix_ecr_c0_t1().0;
    let perm = [0usize, 2, 1, 3];
    let mut out = [[Complex64::new(0.0, 0.0); 4]; 4];
    for r in 0..4 {
        for c in 0..4 {
            out[r][c] = m[perm[r]][perm[c]];
        }
    }
    Matrix4x4(out)
}

/// Default canonical `ECR` matrix where operand 0 (`q0`) is control and operand 1 (`q1`) is target.
#[inline]
pub fn matrix_ecr() -> Matrix4x4 {
    matrix_ecr_c0_t1()
}

/// SWAP gate matrix: exchanges states of two qubits:
/// - $|00\rangle \to |00\rangle$
/// - $|01\rangle \to |10\rangle$
/// - $|10\rangle \to |01\rangle$
/// - $|11\rangle \to |11\rangle$
///
/// $$\begin{pmatrix} 1 & 0 & 0 & 0 \\ 0 & 0 & 1 & 0 \\ 0 & 1 & 0 & 0 \\ 0 & 0 & 0 & 1 \end{pmatrix}$$
pub fn matrix_swap() -> Matrix4x4 {
    Matrix4x4([
        [
            Complex64::new(1.0, 0.0),
            Complex64::new(0.0, 0.0),
            Complex64::new(0.0, 0.0),
            Complex64::new(0.0, 0.0),
        ],
        [
            Complex64::new(0.0, 0.0),
            Complex64::new(0.0, 0.0),
            Complex64::new(1.0, 0.0),
            Complex64::new(0.0, 0.0),
        ],
        [
            Complex64::new(0.0, 0.0),
            Complex64::new(1.0, 0.0),
            Complex64::new(0.0, 0.0),
            Complex64::new(0.0, 0.0),
        ],
        [
            Complex64::new(0.0, 0.0),
            Complex64::new(0.0, 0.0),
            Complex64::new(0.0, 0.0),
            Complex64::new(1.0, 0.0),
        ],
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOLERANCE: f64 = 1e-12;

    #[test]
    fn test_pauli_unitarity() {
        assert!(matrix_x().is_unitary(TOLERANCE));
        assert!(matrix_y().is_unitary(TOLERANCE));
        assert!(matrix_z().is_unitary(TOLERANCE));
    }

    #[test]
    fn test_hadamard_unitarity_and_self_inverse() {
        let h = matrix_h();
        assert!(h.is_unitary(TOLERANCE));
        let h2 = h.matmul(&h);
        assert!(h2.approx_eq(&Matrix2x2::identity(), TOLERANCE));
    }

    #[test]
    fn test_s_sdg_inverse() {
        let s = matrix_s();
        let sdg = matrix_sdg();
        assert!(s.is_unitary(TOLERANCE));
        assert!(sdg.is_unitary(TOLERANCE));
        assert!(s.matmul(&sdg).approx_eq(&Matrix2x2::identity(), TOLERANCE));
        assert!(sdg.matmul(&s).approx_eq(&Matrix2x2::identity(), TOLERANCE));
    }

    #[test]
    fn test_t_tdg_inverse() {
        let t = matrix_t();
        let tdg = matrix_tdg();
        assert!(t.is_unitary(TOLERANCE));
        assert!(tdg.is_unitary(TOLERANCE));
        assert!(t.matmul(&tdg).approx_eq(&Matrix2x2::identity(), TOLERANCE));
        assert!(tdg.matmul(&t).approx_eq(&Matrix2x2::identity(), TOLERANCE));
    }

    #[test]
    fn test_two_qubit_gates_unitarity() {
        assert!(matrix_cx().is_unitary(TOLERANCE));
        assert!(matrix_cx_c1_t0().is_unitary(TOLERANCE));
        assert!(matrix_cz().is_unitary(TOLERANCE));
        assert!(matrix_swap().is_unitary(TOLERANCE));
    }

    #[test]
    fn test_cx_orientation_difference() {
        let cx01 = matrix_cx_c0_t1();
        let cx10 = matrix_cx_c1_t0();
        assert!(!cx01.approx_eq(&cx10, TOLERANCE));
    }

    #[test]
    fn test_swap_cx_decomposition() {
        // SWAP = CX(a, b) * CX(b, a) * CX(a, b) in circuit execution order.
        // In left-multiplication order (B * A for A before B):
        // Op 1: CX(q0, q1) => matrix cx01
        // Op 2: CX(q1, q0) => matrix cx10
        // Op 3: CX(q0, q1) => matrix cx01
        // Combined = Op3 * Op2 * Op1 = cx01 * cx10 * cx01
        let cx01 = matrix_cx_c0_t1();
        let cx10 = matrix_cx_c1_t0();
        let swap_decomp = cx01.matmul(&cx10).matmul(&cx01);
        assert!(swap_decomp.approx_eq(&matrix_swap(), TOLERANCE));
    }

    #[test]
    fn test_kronecker_product_little_endian() {
        // Test U1 on q1 and U0 on q0 => kron(U1, U0)
        let x = matrix_x();
        let z = matrix_z();
        let joint = kron_2x2(&z, &x); // Z on q1, X on q0
        assert!(joint.is_unitary(TOLERANCE));
    }

    #[test]
    fn test_matrix4x4_algebra_helpers() {
        let cx = matrix_cx_c0_t1();
        let cz = matrix_cz();
        let swap = matrix_swap();

        assert!((cx.det() - Complex64::new(-1.0, 0.0)).norm() < TOLERANCE);
        assert!((cz.det() - Complex64::new(-1.0, 0.0)).norm() < TOLERANCE);
        assert!((swap.det() - Complex64::new(-1.0, 0.0)).norm() < TOLERANCE);
        assert!((Matrix4x4::identity().det() - Complex64::new(1.0, 0.0)).norm() < TOLERANCE);

        let scaled = Matrix4x4::identity().scale(Complex64::new(0.0, 1.0));
        assert!((scaled.det() - Complex64::new(1.0, 0.0)).norm() < TOLERANCE);
        assert!(scaled.is_finite());

        let diff = cx.sub(&cx);
        assert!(diff.frobenius_norm() < TOLERANCE);
        assert!(cx.transpose().approx_eq(&cx, TOLERANCE));

        let non_finite = Matrix4x4::identity().scale(Complex64::new(f64::NAN, 0.0));
        assert!(!non_finite.is_finite());
    }
}
