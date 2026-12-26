//! Pure-Rust KAK (Cartan) $U(4)$ decomposition and optimal 0/1/2/3-CX two-qubit synthesis.
//!
//! # Mathematical Conventions
//!
//! - **Little-Endian Basis Ordering**: Two-qubit $4 \times 4$ matrices act on computational basis
//!   $\{|00\rangle, |01\rangle, |10\rangle, |11\rangle\}$ corresponding to $|q_1 q_0\rangle$, where
//!   $q_0$ is the least-significant bit (LSB) and $q_1$ is the most-significant bit (MSB).
//!   Tensor products follow `kron_2x2(q1_mat, q0_mat)`.
//! - **Column-Vector Execution Order**: Sequential circuit operations $[O_1, O_2, \dots, O_m]$
//!   (where $O_1$ executes first) multiply on the left: $U = O_m \cdots O_2 \cdot O_1$.
//! - **Canonical Weyl Chamber**: Factorizes any $U \in U(4)$ as
//!   $$U = e^{i\Delta\phi} (A_1 \otimes A_0) \, N(c_x, c_y, c_z) \, (B_1 \otimes B_0)$$
//!   where $N(c_x, c_y, c_z) = \exp\!\big(i(c_x X \otimes X + c_y Y \otimes Y + c_z Z \otimes Z)\big)$
//!   with Weyl coordinates in the principal chamber
//!   $\frac{\pi}{4} \ge c_x \ge c_y \ge |c_z| \ge 0$ (and $c_z \ge 0$ when $c_x = \frac{\pi}{4}$).
//! - **Fail-Closed Equivalence & Global Phase Recovery**: Reconstructs the full $4 \times 4$ matrix
//!   $U_{\text{rec}}$ of the emitted gate sequence, computes $\Delta\phi = \arg(\frac{1}{4}\operatorname{Tr}(U_{\text{rec}}^\dagger U))$,
//!   and verifies $\|U - e^{i\Delta\phi} U_{\text{rec}}\|_{\max} \le \epsilon$.

use std::f64::consts::{FRAC_1_SQRT_2, FRAC_PI_2, FRAC_PI_4, PI};

use num_complex::Complex64;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::gate_signature::ParameterDomain;
use crate::ir::operation::Operation;
use crate::ir::parameter::ParameterExpr;
use crate::ir::wire::QubitId;
use crate::quantum::gate_matrix::{
    kron_2x2, matrix_cx_c0_t1, matrix_cx_c1_t0, matrix_cz, matrix_ecr_c0_t1, matrix_ecr_c1_t0,
    matrix_h, matrix_iswap, matrix_rx, matrix_rxx, matrix_ry, matrix_rz, matrix_rzz, matrix_s,
    matrix_sdg, matrix_sx, matrix_u3, matrix_x, Matrix2x2, Matrix4x4,
};
use crate::quantum::parameter::{Angle, GlobalPhase};
use crate::synthesis::fractional::{fold_rzz_angle, FoldedRzzEntangler};
use crate::synthesis::single_qubit::{
    SingleQubitSynthesis, SingleQubitSynthesizer, SynthesisError,
};
use crate::target::connectivity::OperationConnectivity;
use crate::target::model::Target;
use crate::target::operation::{PhysicalQubitId, TargetOperationBuilder};
use crate::target::synthesis_basis::SingleQubitBasis;
use crate::target::TargetBuilder;

/// Default Frobenius norm unitarity tolerance for input $4 \times 4$ matrices.
pub const DEFAULT_KAK_UNITARY_TOLERANCE: f64 = 1.0e-10;

/// Default Weyl-chamber coordinate threshold for 0-, 1-, and 2-CX reductions.
pub const DEFAULT_KAK_WEYL_TOLERANCE: f64 = 1.0e-12;

/// Default fail-closed max-element reconstruction tolerance.
pub const DEFAULT_KAK_VERIFICATION_TOLERANCE: f64 = 1.0e-11;

/// Allowed physical `CX` orientation on the target two-qubit edge `(q0, q1)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum KakCxDirection {
    /// `CX(q0, q1)` where `q0` (LSB) is control and `q1` (MSB) is target.
    C0T1,
    /// `CX(q1, q0)` where `q1` (MSB) is control and `q0` (LSB) is target.
    C1T0,
}

/// Hardware-native two-qubit entangler family targeted by [`KakSynthesizer`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TwoQubitNativeBasis {
    /// Fixed `CX` entangler with explicit physical control/target orientation.
    Cx(KakCxDirection),
    /// Symmetric fixed `CZ` entangler (`CZ(q0, q1) = CZ(q1, q0)`).
    Cz,
    /// IBM Heron fractional basis: symmetric `CZ` plus bounded `RZZ(θ)` for `θ ∈ (0, π/2]`.
    CzRzz {
        /// When `true`, emit native `CZ` instead of `RZZ(π/2)` at the upper boundary.
        prefer_cz_at_half_pi: bool,
    },
    /// IBM echoed cross-resonance `ECR` entangler with explicit physical control/target orientation.
    Ecr(KakCxDirection),
    /// Symmetric `iSWAP` entangler (`<= 3` `iSWAP`s for any `SU(4)`, `1` for `iSWAP`, `2` for `CX`/`CZ`).
    Iswap,
    /// Standalone continuous `RXX(θ)` Mølmer–Sørensen basis (`<= 3` `RXX`s for any `SU(4)`).
    Rxx,
    /// Standalone continuous `RZZ(θ)` basis without requiring `CZ` (`<= 3` `RZZ`s for any `SU(4)`).
    Rzz,
}

/// Canonical Weyl chamber interaction coordinates $(c_x, c_y, c_z)$ for
/// $N(c_x, c_y, c_z) = \exp(i(c_x X \otimes X + c_y Y \otimes Y + c_z Z \otimes Z))$.
///
/// Coordinates satisfy $\frac{\pi}{4} \ge c_x \ge c_y \ge |c_z| \ge 0$, with $c_z \ge 0$
/// when $c_x = \frac{\pi}{4}$.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WeylCoordinates {
    /// Canonical $X \otimes X$ interaction strength in $[0, \pi/4]$.
    pub cx: f64,
    /// Canonical $Y \otimes Y$ interaction strength in $[0, c_x]$.
    pub cy: f64,
    /// Canonical $Z \otimes Z$ interaction strength with $|c_z| \le c_y$.
    pub cz: f64,
}

impl WeylCoordinates {
    /// Returns the minimal theoretical `CX` count (`0`, `1`, `2`, or `3`) for these Weyl coordinates.
    pub fn minimal_cx_count(&self, tolerance: f64) -> usize {
        if self.cx <= tolerance && self.cy <= tolerance && self.cz.abs() <= tolerance {
            0
        } else if (self.cx - FRAC_PI_4).abs() <= tolerance
            && self.cy <= tolerance
            && self.cz.abs() <= tolerance
        {
            1
        } else if self.cz.abs() <= tolerance {
            2
        } else {
            3
        }
    }

    /// Returns the minimal theoretical fractional `(CZ + RZZ)` entangler count (`0..=3`)
    /// for these Weyl coordinates.
    pub fn minimal_fractional_count(&self, tolerance: f64) -> usize {
        let mut count = 0usize;
        if self.cx.abs() > tolerance {
            count += 1;
        }
        if self.cy.abs() > tolerance {
            count += 1;
        }
        if self.cz.abs() > tolerance {
            count += 1;
        }
        count
    }
}

/// Raw Cartan/KAK factorization of $U \in U(4)$ prior to native gate lowering:
/// $$U = e^{i\alpha} (A_1 \otimes A_0) \, N(c_x, c_y, c_z) \, (B_1 \otimes B_0)$$
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KakDecomposition {
    /// Post-interaction local $SU(2)$ factor on `q1` (MSB).
    pub after_q1: Matrix2x2,
    /// Post-interaction local $SU(2)$ factor on `q0` (LSB).
    pub after_q0: Matrix2x2,
    /// Canonical Weyl interaction coordinates.
    pub weyl: WeylCoordinates,
    /// Pre-interaction local $SU(2)$ factor on `q1` (MSB).
    pub before_q1: Matrix2x2,
    /// Pre-interaction local $SU(2)$ factor on `q0` (LSB).
    pub before_q0: Matrix2x2,
    /// Scalar global phase $e^{i\alpha}$.
    pub global_phase: GlobalPhase,
}

impl KakDecomposition {
    /// Reconstructs the $4 \times 4$ matrix $e^{i\alpha} (A_1 \otimes A_0) N(c_x, c_y, c_z) (B_1 \otimes B_0)$.
    pub fn reconstruct(&self) -> Matrix4x4 {
        let after = kron_2x2(&self.after_q1, &self.after_q0);
        let kernel = canonical_interaction_matrix(self.weyl.cx, self.weyl.cy, self.weyl.cz);
        let before = kron_2x2(&self.before_q1, &self.before_q0);
        after
            .matmul(&kernel)
            .matmul(&before)
            .scale(self.global_phase.factor())
    }
}

/// Errors returned during pure-Rust $U(4)$ KAK decomposition and synthesis.
#[derive(Clone, Debug, PartialEq, Error)]
pub enum KakError {
    /// Input matrix contains NaN or infinite entries.
    #[error("4x4 matrix contains non-finite elements (NaN or infinite values)")]
    NonFiniteElement,

    /// Input matrix fails unitarity check $\|U^\dagger U - I_4\|_F \le \epsilon$.
    #[error("4x4 matrix is not unitary: ||U†U - I||_F = {residual:.6e} exceeds tolerance {tolerance:.6e}")]
    NonUnitaryMatrix {
        /// Measured Frobenius norm residual.
        residual: f64,
        /// Configured unitarity tolerance.
        tolerance: f64,
    },

    /// Attempted to synthesize a two-qubit gate with identical qubit operands.
    #[error("two-qubit KAK synthesis requires distinct qubits, got {qubit} twice")]
    SameQubitOperands {
        /// Repeated qubit operand.
        qubit: QubitId,
    },

    /// Single-qubit synthesis failed for a local factor.
    #[error("single-qubit synthesis failed during KAK lowering: {0}")]
    SingleQubitSynthesis(#[from] SynthesisError),

    /// Numerical decomposition step failed to converge or lost orthogonality.
    #[error("KAK numerical decomposition failed: {reason}")]
    NumericalFailure {
        /// Diagnostic reason.
        reason: String,
    },

    /// Fail-closed $4 \times 4$ reconstruction verification failed.
    #[error("KAK reconstruction discrepancy {max_diff:.6e} exceeds tolerance {tolerance:.6e}")]
    VerificationFailed {
        /// Measured max-element difference up to common global phase.
        max_diff: f64,
        /// Configured fail-closed tolerance.
        tolerance: f64,
    },
}

/// Output of KAK resynthesis on a two-qubit unitary block.
#[derive(Clone, Debug, PartialEq)]
pub struct KakSynthesisResult {
    /// Synthesized native gate sequence in sequential execution order (first executes first).
    pub operations: Vec<Operation>,
    /// Extracted global phase $\Delta\phi$ such that $U_{\text{target}} = e^{i\Delta\phi} U_{\text{ops}}$.
    pub global_phase: GlobalPhase,
    /// Number of physical `cx` gates in `operations` (`0`, `1`, `2`, or `3`).
    pub cx_count: usize,
    /// Number of physical `cz` gates in `operations` (`0`, `1`, `2`, or `3`).
    pub cz_count: usize,
    /// Number of physical fractional `rzz` gates in `operations` (`0`, `1`, `2`, or `3`).
    pub rzz_count: usize,
    /// Number of physical `rxx` gates in `operations` (`0`, `1`, `2`, or `3`).
    pub rxx_count: usize,
    /// Number of physical `iswap` gates in `operations` (`0`, `1`, `2`, or `3`).
    pub iswap_count: usize,
    /// Number of physical `ecr` gates in `operations` (`0`, `1`, `2`, or `3`).
    pub ecr_count: usize,
    /// Canonical Weyl coordinates of the synthesized unitary.
    pub weyl_coords: WeylCoordinates,
    /// Verified max-element reconstruction error $\|U_{\text{target}} - e^{i\Delta\phi} U_{\text{ops}}\|_{\max}$.
    pub max_reconstruction_error: f64,
}

impl KakSynthesisResult {
    /// Returns the total number of native two-qubit entangling gates emitted.
    #[inline]
    pub fn two_qubit_gate_count(&self) -> usize {
        self.cx_count
            + self.cz_count
            + self.rzz_count
            + self.rxx_count
            + self.iswap_count
            + self.ecr_count
    }

    /// Reconstructs the full $4 \times 4$ unitary matrix of `operations` (with `global_phase`)
    /// under little-endian basis $|q_1 q_0\rangle$.
    pub fn reconstruct_matrix(&self, q0: QubitId, q1: QubitId) -> Matrix4x4 {
        reconstruct_operations_matrix(&self.operations, q0, q1).scale(self.global_phase.factor())
    }
}

/// Pure-Rust $U(4)$ KAK (Cartan) decomposer and optimal 0/1/2/3-CX synthesizer.
#[derive(Clone, Copy, Debug)]
pub struct KakSynthesizer {
    unitary_tolerance: f64,
    weyl_tolerance: f64,
    verification_tolerance: f64,
    one_qubit_basis: SingleQubitBasis,
    has_native_x: bool,
}

impl Default for KakSynthesizer {
    fn default() -> Self {
        Self::new()
    }
}

impl KakSynthesizer {
    /// Creates a [`KakSynthesizer`] targeting `{rz, sx, cx}` with standard strict tolerances.
    pub fn new() -> Self {
        Self {
            unitary_tolerance: DEFAULT_KAK_UNITARY_TOLERANCE,
            weyl_tolerance: DEFAULT_KAK_WEYL_TOLERANCE,
            verification_tolerance: DEFAULT_KAK_VERIFICATION_TOLERANCE,
            one_qubit_basis: SingleQubitBasis::RzSx,
            has_native_x: true,
        }
    }

    /// Sets the input $4 \times 4$ unitarity check tolerance.
    pub fn with_unitary_tolerance(mut self, tol: f64) -> Self {
        self.unitary_tolerance = tol;
        self
    }

    /// Sets the Weyl-coordinate threshold for 0/1/2/3-CX classification.
    pub fn with_weyl_tolerance(mut self, tol: f64) -> Self {
        self.weyl_tolerance = tol;
        self
    }

    /// Sets the fail-closed max-element reconstruction verification tolerance.
    pub fn with_verification_tolerance(mut self, tol: f64) -> Self {
        self.verification_tolerance = tol;
        self
    }

    /// Sets the single-qubit synthesis basis used for local $U(2)$ factors.
    pub fn with_one_qubit_basis(mut self, basis: SingleQubitBasis) -> Self {
        self.one_qubit_basis = basis;
        self
    }

    /// Controls whether `SingleQubitBasis::RzSxRx` may emit native `x` gates for $\theta \approx \pi$
    /// (when `false`, emits `rx(pi)` instead).
    pub fn with_native_x(mut self, has_native_x: bool) -> Self {
        self.has_native_x = has_native_x;
        self
    }

    /// Computes the canonical KAK (Cartan) decomposition of an arbitrary $4 \times 4$ unitary matrix.
    pub fn decompose_u4(&self, matrix: &Matrix4x4) -> Result<KakDecomposition, KakError> {
        if !matrix.is_finite() {
            return Err(KakError::NonFiniteElement);
        }

        let unitarity_residual = matrix
            .adjoint()
            .matmul(matrix)
            .sub(&Matrix4x4::identity())
            .frobenius_norm();
        if unitarity_residual > self.unitary_tolerance {
            return Err(KakError::NonUnitaryMatrix {
                residual: unitarity_residual,
                tolerance: self.unitary_tolerance,
            });
        }

        // Step A: U(4) -> SU(4) normalization: det(U) = e^{i * Phi}, U_su = e^{-i * Phi / 4} U.
        let det = matrix.det();
        let phi = det.im.atan2(det.re);
        let alpha_u4 = phi / 4.0;
        let u_su = matrix.scale(Complex64::from_polar(1.0, -alpha_u4));

        // Step B: Magic/Bell basis transformation M = Q† U_su Q and G = M^T M = A + iB.
        let q_magic = magic_basis_matrix();
        let q_dag = q_magic.adjoint();
        let m = q_dag.matmul(&u_su).matmul(&q_magic);
        let g = m.transpose().matmul(&m);

        let mut a_real = [[0.0f64; 4]; 4];
        let mut b_imag = [[0.0f64; 4]; 4];
        for r in 0..4 {
            for c in 0..4 {
                a_real[r][c] = 0.5 * (g.0[r][c].re + g.0[c][r].re);
                b_imag[r][c] = 0.5 * (g.0[r][c].im + g.0[c][r].im);
            }
        }

        let v = joint_real_symmetric_jacobi(&a_real, &b_imag)?;

        // Compute diagonal D^2 = V^T G V and extract eigenvalues e^{2i * theta_k}.
        let v_c = real_mat4_to_complex(&v);
        let d2 = v_c.transpose().matmul(&g).matmul(&v_c);

        let mut thetas = [0.0f64; 4];
        let mut d_inv_diag = [[Complex64::new(0.0, 0.0); 4]; 4];
        for k in 0..4 {
            let lam = d2.0[k][k];
            let th = 0.5 * lam.im.atan2(lam.re);
            thetas[k] = th;
            d_inv_diag[k][k] = Complex64::from_polar(1.0, -th);
        }

        // K_L = Re(M V D†). By unitarity and M^T M V = V D^2, Im(M V D†) = 0 identically.
        let k_l_complex = m.matmul(&v_c).matmul(&Matrix4x4(d_inv_diag));
        let mut k_l = [[0.0f64; 4]; 4];
        let mut max_imag = 0.0f64;
        for (r, kl_row) in k_l.iter_mut().enumerate() {
            for (c, kl_cell) in kl_row.iter_mut().enumerate() {
                *kl_cell = k_l_complex.0[r][c].re;
                let im_abs = k_l_complex.0[r][c].im.abs();
                if im_abs > max_imag {
                    max_imag = im_abs;
                }
            }
        }
        if max_imag > 1.0e-6 {
            return Err(KakError::NumericalFailure {
                reason: format!("K_L imaginary residual {max_imag:.3e} exceeded 1e-6"),
            });
        }

        if real_det_4x4(&k_l) < 0.0 {
            for row in &mut k_l {
                row[0] = -row[0];
            }
            thetas[0] += PI;
        }

        // Enforce sum(thetas) == 0 exactly (shift theta_0 by 2*pi*m, leaving e^{i*theta_0} invariant).
        let theta_sum: f64 = thetas.iter().sum();
        let m_wrap = (theta_sum / (2.0 * PI)).round();
        thetas[0] -= m_wrap * 2.0 * PI;

        let k_l_c = real_mat4_to_complex(&k_l);
        let k_r_c = v_c.transpose();

        let w_left = q_magic.matmul(&k_l_c).matmul(&q_dag);
        let w_right = q_magic.matmul(&k_r_c).matmul(&q_dag);

        let (mut after_q1, mut after_q0) = factor_kronecker_su2(&w_left)?;
        let (mut before_q1, mut before_q0) = factor_kronecker_su2(&w_right)?;

        // Extract raw Weyl coordinates from D = exp(i * (cx XX + cy YY + cz ZZ)).
        let cx_raw = 0.5 * (thetas[0] + thetas[1]);
        let cy_raw = 0.5 * (thetas[1] + thetas[3]);
        let cz_raw = 0.5 * (thetas[0] + thetas[3]);

        // Step C: Canonicalize into principal Weyl chamber:
        // pi/4 >= cx >= cy >= |cz| >= 0 (and if cx == pi/4, cz >= 0).
        let (weyl, _extra_phase) = canonicalize_weyl_coordinates(
            cx_raw,
            cy_raw,
            cz_raw,
            &mut after_q1,
            &mut after_q0,
            &mut before_q1,
            &mut before_q0,
            self.weyl_tolerance,
        );

        // Exact global phase recovery against the input matrix.
        let rec_unitary = kron_2x2(&after_q1, &after_q0)
            .matmul(&canonical_interaction_matrix(weyl.cx, weyl.cy, weyl.cz))
            .matmul(&kron_2x2(&before_q1, &before_q0));
        let delta_phase = extract_common_global_phase(matrix, &rec_unitary)?;

        Ok(KakDecomposition {
            after_q1,
            after_q0,
            weyl,
            before_q1,
            before_q0,
            global_phase: GlobalPhase::from_angle(Angle::from_radians(delta_phase).normalize()),
        })
    }

    /// Decomposes and synthesizes a $4 \times 4$ unitary matrix into optimal 0, 1, 2, or 3 `CX` gates
    /// using only the requested physical `CX` orientation and target single-qubit basis.
    ///
    /// Qubit `q0` is the LSB qubit and `q1` is the MSB qubit of `matrix` (`|q1 q0>`).
    pub fn synthesize(
        &self,
        matrix: &Matrix4x4,
        q0: QubitId,
        q1: QubitId,
        direction: KakCxDirection,
    ) -> Result<KakSynthesisResult, KakError> {
        self.synthesize_with_basis(matrix, q0, q1, TwoQubitNativeBasis::Cx(direction))
    }

    /// Decomposes and synthesizes a $4 \times 4$ unitary matrix into optimal 0, 1, 2, or 3 `CZ` gates
    /// in the configured single-qubit basis with all basis-change Hadamards absorbed into flanking
    /// single-qubit factors (zero extraneous `H` gates).
    ///
    /// Qubit `q0` is the LSB qubit and `q1` is the MSB qubit of `matrix` (`|q1 q0>`).
    pub fn synthesize_cz(
        &self,
        matrix: &Matrix4x4,
        q0: QubitId,
        q1: QubitId,
    ) -> Result<KakSynthesisResult, KakError> {
        self.synthesize_with_basis(matrix, q0, q1, TwoQubitNativeBasis::Cz)
    }

    /// Decomposes and synthesizes a $4 \times 4$ unitary matrix into optimal 0, 1, 2, or 3
    /// fractional Heron entanglers (`CZ` + bounded `RZZ(θ)` for `0 < θ <= π/2`) with all
    /// basis-change gates absorbed into flanking local single-qubit factors.
    pub fn synthesize_cz_rzz(
        &self,
        matrix: &Matrix4x4,
        q0: QubitId,
        q1: QubitId,
        prefer_cz_at_half_pi: bool,
    ) -> Result<KakSynthesisResult, KakError> {
        self.synthesize_with_basis(
            matrix,
            q0,
            q1,
            TwoQubitNativeBasis::CzRzz {
                prefer_cz_at_half_pi,
            },
        )
    }

    /// Decomposes and synthesizes a $4 \times 4$ unitary matrix into optimal 0, 1, 2, or 3 native
    /// two-qubit entangling gates (`CX` with fixed direction, symmetric `CZ`, or Heron `CZ + RZZ`).
    ///
    /// Qubit `q0` is the LSB qubit and `q1` is the MSB qubit of `matrix` (`|q1 q0>`).
    pub fn synthesize_with_basis(
        &self,
        matrix: &Matrix4x4,
        q0: QubitId,
        q1: QubitId,
        basis: TwoQubitNativeBasis,
    ) -> Result<KakSynthesisResult, KakError> {
        if q0 == q1 {
            return Err(KakError::SameQubitOperands { qubit: q0 });
        }

        let decomp = self.decompose_u4(matrix)?;
        let synth_target = cached_local_synthesis_target(self.one_qubit_basis, self.has_native_x);
        let one_q_synth = SingleQubitSynthesizer::new().with_tolerance(self.unitary_tolerance);

        let initial_tier = match basis {
            TwoQubitNativeBasis::Cx(_) | TwoQubitNativeBasis::Cz | TwoQubitNativeBasis::Ecr(_) => {
                decomp.weyl.minimal_cx_count(self.weyl_tolerance)
            }
            TwoQubitNativeBasis::Iswap => {
                if decomp.weyl.cx.abs() <= self.weyl_tolerance
                    && decomp.weyl.cy.abs() <= self.weyl_tolerance
                    && decomp.weyl.cz.abs() <= self.weyl_tolerance
                {
                    0
                } else if (decomp.weyl.cx - FRAC_PI_4).abs() <= self.weyl_tolerance
                    && (decomp.weyl.cy - FRAC_PI_4).abs() <= self.weyl_tolerance
                    && decomp.weyl.cz.abs() <= self.weyl_tolerance
                {
                    1
                } else if decomp.weyl.cz.abs() <= self.weyl_tolerance {
                    2
                } else {
                    3
                }
            }
            TwoQubitNativeBasis::CzRzz { .. }
            | TwoQubitNativeBasis::Rxx
            | TwoQubitNativeBasis::Rzz => decomp.weyl.minimal_fractional_count(self.weyl_tolerance),
        };

        // Try the minimal predicted entangler tier first; if boundary rounding exceeds
        // verification_tolerance, fall back up through higher tiers (up to 3) before failing closed.
        let candidate_tiers: &[usize] = match initial_tier {
            0 => &[0, 1, 2, 3],
            1 => &[1, 2, 3],
            2 => &[2, 3],
            _ => &[3],
        };

        let mut last_err = None;
        for &tier in candidate_tiers {
            let ops = match basis {
                TwoQubitNativeBasis::Cx(direction) => self.build_operations_for_tier(
                    &decomp,
                    tier,
                    q0,
                    q1,
                    direction,
                    synth_target,
                    &one_q_synth,
                )?,
                TwoQubitNativeBasis::Cz => self.build_cz_operations_for_tier(
                    &decomp,
                    tier,
                    q0,
                    q1,
                    synth_target,
                    &one_q_synth,
                )?,
                TwoQubitNativeBasis::CzRzz {
                    prefer_cz_at_half_pi,
                } => self.build_cz_rzz_operations_for_tier(
                    &decomp,
                    tier,
                    q0,
                    q1,
                    prefer_cz_at_half_pi,
                    synth_target,
                    &one_q_synth,
                )?,
                TwoQubitNativeBasis::Ecr(direction) => self.build_ecr_operations_for_tier(
                    &decomp,
                    tier,
                    q0,
                    q1,
                    direction,
                    synth_target,
                    &one_q_synth,
                )?,
                TwoQubitNativeBasis::Iswap => self.build_iswap_operations_for_tier(
                    &decomp,
                    tier,
                    q0,
                    q1,
                    synth_target,
                    &one_q_synth,
                )?,
                TwoQubitNativeBasis::Rxx => self.build_rxx_operations_for_tier(
                    &decomp,
                    tier,
                    q0,
                    q1,
                    synth_target,
                    &one_q_synth,
                )?,
                TwoQubitNativeBasis::Rzz => self.build_rzz_operations_for_tier(
                    &decomp,
                    tier,
                    q0,
                    q1,
                    synth_target,
                    &one_q_synth,
                )?,
            };

            let rec = reconstruct_operations_matrix(&ops, q0, q1);
            let phase_rad = extract_common_global_phase(matrix, &rec)?;
            let phase = GlobalPhase::from_angle(Angle::from_radians(phase_rad).normalize());
            let rec_phased = rec.scale(phase.factor());
            let max_diff = matrix.max_difference(&rec_phased);

            if max_diff <= self.verification_tolerance {
                let cx_count = ops.iter().filter(|op| op.name() == "cx").count();
                let cz_count = ops.iter().filter(|op| op.name() == "cz").count();
                let rzz_count = ops.iter().filter(|op| op.name() == "rzz").count();
                let rxx_count = ops.iter().filter(|op| op.name() == "rxx").count();
                let iswap_count = ops.iter().filter(|op| op.name() == "iswap").count();
                let ecr_count = ops.iter().filter(|op| op.name() == "ecr").count();
                return Ok(KakSynthesisResult {
                    operations: ops,
                    global_phase: phase,
                    cx_count,
                    cz_count,
                    rzz_count,
                    rxx_count,
                    iswap_count,
                    ecr_count,
                    weyl_coords: decomp.weyl,
                    max_reconstruction_error: max_diff,
                });
            }
            last_err = Some(max_diff);
        }

        Err(KakError::VerificationFailed {
            max_diff: last_err.unwrap_or(f64::INFINITY),
            tolerance: self.verification_tolerance,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn build_operations_for_tier(
        &self,
        decomp: &KakDecomposition,
        tier: usize,
        q0: QubitId,
        q1: QubitId,
        direction: KakCxDirection,
        synth_target: &Target,
        one_q_synth: &SingleQubitSynthesizer,
    ) -> Result<Vec<Operation>, KakError> {
        let a1 = decomp.after_q1;
        let a0 = decomp.after_q0;
        let b1 = decomp.before_q1;
        let b0 = decomp.before_q0;
        let cx_val = decomp.weyl.cx;
        let cy_val = decomp.weyl.cy;
        let cz_val = decomp.weyl.cz;

        let mut ops = Vec::new();
        let emit_cx = |ops: &mut Vec<Operation>| match direction {
            KakCxDirection::C0T1 => ops.push(Operation::custom_gate("cx", vec![q0, q1], vec![])),
            KakCxDirection::C1T0 => ops.push(Operation::custom_gate("cx", vec![q1, q0], vec![])),
        };

        let push_1q =
            |ops: &mut Vec<Operation>, mat: &Matrix2x2, qubit: QubitId| -> Result<(), KakError> {
                let lowered = self.lower_1q_matrix(mat, qubit, synth_target, one_q_synth)?;
                ops.extend(lowered);
                Ok(())
            };

        match tier {
            0 => {
                // U = e^{i alpha} (A1 * B1) ⊗ (A0 * B0)
                let u1 = a1.matmul(&b1);
                let u0 = a0.matmul(&b0);
                push_1q(&mut ops, &u0, q0)?;
                push_1q(&mut ops, &u1, q1)?;
            }
            1 => {
                // 1-CX: N(pi/4, 0, 0)
                // C0T1: (Rx(-pi/2) ⊗ (Ry(pi/2) Rz(-pi/2))) · CX(q0,q1) · (I ⊗ Ry(-pi/2))
                // C1T0: swap q0 <-> q1
                let m_rx_neg = matrix_rx(Angle::from_radians(-FRAC_PI_2));
                let m_ry_pos = matrix_ry(Angle::from_radians(FRAC_PI_2));
                let m_ry_neg = matrix_ry(Angle::from_radians(-FRAC_PI_2));
                let m_rz_neg = matrix_rz(Angle::from_radians(-FRAC_PI_2));

                match direction {
                    KakCxDirection::C0T1 => {
                        push_1q(&mut ops, &m_ry_neg.matmul(&b0), q0)?;
                        push_1q(&mut ops, &b1, q1)?;
                        emit_cx(&mut ops);
                        push_1q(&mut ops, &a0.matmul(&m_ry_pos).matmul(&m_rz_neg), q0)?;
                        push_1q(&mut ops, &a1.matmul(&m_rx_neg), q1)?;
                    }
                    KakCxDirection::C1T0 => {
                        push_1q(&mut ops, &b0, q0)?;
                        push_1q(&mut ops, &m_ry_neg.matmul(&b1), q1)?;
                        emit_cx(&mut ops);
                        push_1q(&mut ops, &a0.matmul(&m_rx_neg), q0)?;
                        push_1q(&mut ops, &a1.matmul(&m_ry_pos).matmul(&m_rz_neg), q1)?;
                    }
                }
            }
            2 => {
                // 2-CX: N(cx, cy, 0)
                // C0T1: (Rx(pi/2) ⊗ Rx(pi/2)) CX01 (Rz(-2*cy) ⊗ Rx(-2*cx)) CX01 (Rx(-pi/2) ⊗ Rx(-pi/2))
                // C1T0: swap q0 <-> q1
                let rx_pos = matrix_rx(Angle::from_radians(FRAC_PI_2));
                let rx_neg = matrix_rx(Angle::from_radians(-FRAC_PI_2));

                push_1q(&mut ops, &rx_neg.matmul(&b0), q0)?;
                push_1q(&mut ops, &rx_neg.matmul(&b1), q1)?;
                emit_cx(&mut ops);
                match direction {
                    KakCxDirection::C0T1 => {
                        push_1q(&mut ops, &matrix_rx(Angle::from_radians(-2.0 * cx_val)), q0)?;
                        push_1q(&mut ops, &matrix_rz(Angle::from_radians(-2.0 * cy_val)), q1)?;
                    }
                    KakCxDirection::C1T0 => {
                        push_1q(&mut ops, &matrix_rz(Angle::from_radians(-2.0 * cy_val)), q0)?;
                        push_1q(&mut ops, &matrix_rx(Angle::from_radians(-2.0 * cx_val)), q1)?;
                    }
                }
                emit_cx(&mut ops);
                push_1q(&mut ops, &a0.matmul(&rx_pos), q0)?;
                push_1q(&mut ops, &a1.matmul(&rx_pos), q1)?;
            }
            _ => {
                // 3-CX: General Vatan-Williams construction with all 3 CX in the same direction
                let h = matrix_h();
                let rz_pos = matrix_rz(Angle::from_radians(FRAC_PI_2));
                let rz_neg = matrix_rz(Angle::from_radians(-FRAC_PI_2));
                let mid1_ry = matrix_ry(Angle::from_radians(FRAC_PI_2 - 2.0 * cy_val));
                let mid2_ry = matrix_ry(Angle::from_radians(2.0 * cx_val - FRAC_PI_2));
                let mid2_rz = matrix_rz(Angle::from_radians(FRAC_PI_2 - 2.0 * cz_val));

                match direction {
                    KakCxDirection::C0T1 => {
                        // Layer 0 (before CX1): (Rz(-pi/2) B1) ⊗ B0
                        push_1q(&mut ops, &b0, q0)?;
                        push_1q(&mut ops, &rz_neg.matmul(&b1), q1)?;
                        emit_cx(&mut ops);
                        // Layer 1 (between CX1 & CX2): H ⊗ (H * Ry(pi/2 - 2*cy))
                        push_1q(&mut ops, &h.matmul(&mid1_ry), q0)?;
                        push_1q(&mut ops, &h, q1)?;
                        emit_cx(&mut ops);
                        // Layer 2 (between CX2 & CX3): (Rz(pi/2 - 2*cz) * H) ⊗ (Ry(2*cx - pi/2) * H)
                        push_1q(&mut ops, &mid2_ry.matmul(&h), q0)?;
                        push_1q(&mut ops, &mid2_rz.matmul(&h), q1)?;
                        emit_cx(&mut ops);
                        // Layer 3 (after CX3): A1 ⊗ (A0 * Rz(pi/2))
                        push_1q(&mut ops, &a0.matmul(&rz_pos), q0)?;
                        push_1q(&mut ops, &a1, q1)?;
                    }
                    KakCxDirection::C1T0 => {
                        // Symmetric swap q0 <-> q1
                        push_1q(&mut ops, &rz_neg.matmul(&b0), q0)?;
                        push_1q(&mut ops, &b1, q1)?;
                        emit_cx(&mut ops);
                        push_1q(&mut ops, &h, q0)?;
                        push_1q(&mut ops, &h.matmul(&mid1_ry), q1)?;
                        emit_cx(&mut ops);
                        push_1q(&mut ops, &mid2_rz.matmul(&h), q0)?;
                        push_1q(&mut ops, &mid2_ry.matmul(&h), q1)?;
                        emit_cx(&mut ops);
                        push_1q(&mut ops, &a0, q0)?;
                        push_1q(&mut ops, &a1.matmul(&rz_pos), q1)?;
                    }
                }
            }
        }

        Ok(ops)
    }

    /// Synthesizes a decomposed $U(4)$ directly into `0`, `1`, `2`, or `3` symmetric `CZ(q0, q1)`
    /// gates by absorbing every basis-change Hadamard from
    /// $CX(q_0, q_1) = (H_{q_1} \otimes I_{q_0})\,CZ(q_0, q_1)\,(H_{q_1} \otimes I_{q_0})$
    /// directly into the adjacent local $2 \times 2$ factors prior to single-qubit lowering.
    #[allow(clippy::too_many_arguments)]
    fn build_cz_operations_for_tier(
        &self,
        decomp: &KakDecomposition,
        tier: usize,
        q0: QubitId,
        q1: QubitId,
        synth_target: &Target,
        one_q_synth: &SingleQubitSynthesizer,
    ) -> Result<Vec<Operation>, KakError> {
        let a1 = decomp.after_q1;
        let a0 = decomp.after_q0;
        let b1 = decomp.before_q1;
        let b0 = decomp.before_q0;
        let cx_val = decomp.weyl.cx;
        let cy_val = decomp.weyl.cy;
        let cz_val = decomp.weyl.cz;
        let h = matrix_h();

        let mut ops = Vec::new();
        let emit_cz = |ops: &mut Vec<Operation>| {
            ops.push(Operation::custom_gate("cz", vec![q0, q1], vec![]));
        };
        let push_1q =
            |ops: &mut Vec<Operation>, mat: &Matrix2x2, qubit: QubitId| -> Result<(), KakError> {
                let lowered = self.lower_1q_matrix(mat, qubit, synth_target, one_q_synth)?;
                ops.extend(lowered);
                Ok(())
            };

        match tier {
            0 => {
                // 0-CZ: U = e^{i alpha} (A1 * B1) ⊗ (A0 * B0)
                push_1q(&mut ops, &a0.matmul(&b0), q0)?;
                push_1q(&mut ops, &a1.matmul(&b1), q1)?;
            }
            1 => {
                // 1-CZ: absorb (H ⊗ I) flanking CX(q0, q1) into q1's pre/post factors.
                let m_rx_neg = matrix_rx(Angle::from_radians(-FRAC_PI_2));
                let m_ry_pos = matrix_ry(Angle::from_radians(FRAC_PI_2));
                let m_ry_neg = matrix_ry(Angle::from_radians(-FRAC_PI_2));
                let m_rz_neg = matrix_rz(Angle::from_radians(-FRAC_PI_2));

                push_1q(&mut ops, &m_ry_neg.matmul(&b0), q0)?;
                push_1q(&mut ops, &h.matmul(&b1), q1)?;
                emit_cz(&mut ops);
                push_1q(&mut ops, &a0.matmul(&m_ry_pos).matmul(&m_rz_neg), q0)?;
                push_1q(&mut ops, &a1.matmul(&m_rx_neg).matmul(&h), q1)?;
            }
            2 => {
                // 2-CZ: N(cx, cy, 0) with H absorbed into q1 pre/mid/post factors.
                // Note H * Rz(-2*cy) * H = Rx(-2*cy), eliminating wrapper Hadamards.
                let rx_pos = matrix_rx(Angle::from_radians(FRAC_PI_2));
                let rx_neg = matrix_rx(Angle::from_radians(-FRAC_PI_2));

                push_1q(&mut ops, &rx_neg.matmul(&b0), q0)?;
                push_1q(&mut ops, &h.matmul(&rx_neg).matmul(&b1), q1)?;
                emit_cz(&mut ops);
                push_1q(&mut ops, &matrix_rx(Angle::from_radians(-2.0 * cx_val)), q0)?;
                push_1q(&mut ops, &matrix_rx(Angle::from_radians(-2.0 * cy_val)), q1)?;
                emit_cz(&mut ops);
                push_1q(&mut ops, &a0.matmul(&rx_pos), q0)?;
                push_1q(&mut ops, &a1.matmul(&rx_pos).matmul(&h), q1)?;
            }
            _ => {
                // 3-CZ: Vatan-Williams with every CX(q0, q1) replaced by (H ⊗ I) CZ (H ⊗ I)
                // and all internal H*H pairs analytically cancelled.
                let rz_pos = matrix_rz(Angle::from_radians(FRAC_PI_2));
                let rz_neg = matrix_rz(Angle::from_radians(-FRAC_PI_2));
                let mid1_ry = matrix_ry(Angle::from_radians(FRAC_PI_2 - 2.0 * cy_val));
                let mid2_ry = matrix_ry(Angle::from_radians(2.0 * cx_val - FRAC_PI_2));
                let mid2_rz = matrix_rz(Angle::from_radians(FRAC_PI_2 - 2.0 * cz_val));

                // Layer 0 (before CZ1): q0 = B0, q1 = H * Rz(-pi/2) * B1
                push_1q(&mut ops, &b0, q0)?;
                push_1q(&mut ops, &h.matmul(&rz_neg).matmul(&b1), q1)?;
                emit_cz(&mut ops);
                // Layer 1 (between CZ1 & CZ2): q0 = H * Ry(pi/2 - 2*cy), q1 = H * H * H = H
                push_1q(&mut ops, &h.matmul(&mid1_ry), q0)?;
                push_1q(&mut ops, &h, q1)?;
                emit_cz(&mut ops);
                // Layer 2 (between CZ2 & CZ3): q0 = Ry(2*cx - pi/2) * H, q1 = H * Rz(pi/2 - 2*cz) * H * H = H * Rz(pi/2 - 2*cz)
                push_1q(&mut ops, &mid2_ry.matmul(&h), q0)?;
                push_1q(&mut ops, &h.matmul(&mid2_rz), q1)?;
                emit_cz(&mut ops);
                // Layer 3 (after CZ3): q0 = A0 * Rz(pi/2), q1 = A1 * H
                push_1q(&mut ops, &a0.matmul(&rz_pos), q0)?;
                push_1q(&mut ops, &a1.matmul(&h), q1)?;
            }
        }

        Ok(ops)
    }

    /// Synthesizes a decomposed $U(4)$ directly into `0`, `1`, `2`, or `3` fractional Heron
    /// entanglers (`CZ` + bounded `RZZ(θ)` for `0 < θ <= π/2`) exploiting pairwise commutativity
    /// of $X\otimes X$, $Y\otimes Y$, and $Z\otimes Z$ (ADR-0009).
    #[allow(clippy::too_many_arguments)]
    fn build_cz_rzz_operations_for_tier(
        &self,
        decomp: &KakDecomposition,
        tier: usize,
        q0: QubitId,
        q1: QubitId,
        prefer_cz_at_half_pi: bool,
        synth_target: &Target,
        one_q_synth: &SingleQubitSynthesizer,
    ) -> Result<Vec<Operation>, KakError> {
        let mut ops = Vec::new();
        let push_1q =
            |ops: &mut Vec<Operation>, mat: &Matrix2x2, qubit: QubitId| -> Result<(), KakError> {
                let lowered = self.lower_1q_matrix(mat, qubit, synth_target, one_q_synth)?;
                ops.extend(lowered);
                Ok(())
            };

        if tier == 0 {
            push_1q(&mut ops, &decomp.after_q0.matmul(&decomp.before_q0), q0)?;
            push_1q(&mut ops, &decomp.after_q1.matmul(&decomp.before_q1), q1)?;
            return Ok(ops);
        }

        let h = matrix_h();
        let s = matrix_s();
        let sdg = matrix_sdg();
        let sh = s.matmul(&h); // (S H) Z (H S†) = Y
        let h_sdg = h.matmul(&sdg);
        let id2 = Matrix2x2::identity();

        // Build commuting Pauli-pair exponentials in order [X⊗X, Y⊗Y, Z⊗Z]:
        // exp(+i c_k P_k ⊗ P_k) = (u_post ⊗ u_post) · RZZ(-2 c_k) · (u_pre ⊗ u_pre)
        let mut pending_q0 = decomp.before_q0;
        let mut pending_q1 = decomp.before_q1;

        let factors: [(f64, Matrix2x2, Matrix2x2); 3] = [
            (decomp.weyl.cx, h, h),
            (decomp.weyl.cy, h_sdg, sh),
            (decomp.weyl.cz, id2, id2),
        ];

        for (idx, (coord, u_pre, u_post)) in factors.into_iter().enumerate() {
            if idx >= tier {
                break;
            }
            if coord.abs() <= self.weyl_tolerance {
                continue;
            }
            let folded = fold_rzz_angle(-2.0 * coord, self.weyl_tolerance, prefer_cz_at_half_pi);
            let pre0 = folded.pre_q0.matmul(&u_pre).matmul(&pending_q0);
            let pre1 = folded.pre_q1.matmul(&u_pre).matmul(&pending_q1);
            let post0 = u_post.matmul(&folded.post_q0);
            let post1 = u_post.matmul(&folded.post_q1);

            match folded.entangler {
                FoldedRzzEntangler::Identity => {
                    // Fold local Paulis directly into pending state without emitting a 2Q gate.
                    pending_q0 = post0.matmul(&pre0);
                    pending_q1 = post1.matmul(&pre1);
                }
                FoldedRzzEntangler::Cz => {
                    push_1q(&mut ops, &pre0, q0)?;
                    push_1q(&mut ops, &pre1, q1)?;
                    ops.push(Operation::custom_gate("cz", vec![q0, q1], vec![]));
                    pending_q0 = post0;
                    pending_q1 = post1;
                }
                FoldedRzzEntangler::Rzz(theta) => {
                    push_1q(&mut ops, &pre0, q0)?;
                    push_1q(&mut ops, &pre1, q1)?;
                    ops.push(Operation::custom_gate(
                        "rzz",
                        vec![q0, q1],
                        vec![ParameterExpr::constant(theta)],
                    ));
                    pending_q0 = post0;
                    pending_q1 = post1;
                }
            }
        }

        push_1q(&mut ops, &decomp.after_q0.matmul(&pending_q0), q0)?;
        push_1q(&mut ops, &decomp.after_q1.matmul(&pending_q1), q1)?;
        Ok(ops)
    }

    /// Synthesizes a decomposed $U(4)$ into `0`, `1`, `2`, or `3` IBM `ECR` gates with explicit
    /// physical direction by absorbing `CX(c, t) = X(c) · ECR(c, t) · RX(-π/2)_t · Sdg(c)` into
    /// adjacent single-qubit factors.
    #[allow(clippy::too_many_arguments)]
    fn build_ecr_operations_for_tier(
        &self,
        decomp: &KakDecomposition,
        tier: usize,
        q0: QubitId,
        q1: QubitId,
        direction: KakCxDirection,
        synth_target: &Target,
        one_q_synth: &SingleQubitSynthesizer,
    ) -> Result<Vec<Operation>, KakError> {
        // Synthesize raw CX sequence with exact local 2x2 absorption: walk CX ops in order and
        // fold the exact 1Q pre/post wrappers of CX = X_c · ECR · RX(-pi/2)_t · Sdg_c.
        let cx_ops = self.build_operations_for_tier(
            decomp,
            tier,
            q0,
            q1,
            direction,
            synth_target,
            one_q_synth,
        )?;
        let mut ops = Vec::with_capacity(cx_ops.len() + 6);
        let mut pending_0 = Matrix2x2::identity();
        let mut pending_1 = Matrix2x2::identity();
        let sdg = matrix_sdg();
        let rx_neg = matrix_rx(Angle::from_radians(-FRAC_PI_2));
        let x = matrix_x();
        let push_1q =
            |ops: &mut Vec<Operation>, mat: &Matrix2x2, qubit: QubitId| -> Result<(), KakError> {
                ops.extend(self.lower_1q_matrix(mat, qubit, synth_target, one_q_synth)?);
                Ok(())
            };

        for op in cx_ops {
            match op.name() {
                "cx" => {
                    let qs = op.qubits();
                    let (ctrl_is_0, ecr_qs) = if qs[0] == q0 {
                        (true, vec![q0, q1])
                    } else {
                        (false, vec![q1, q0])
                    };
                    if ctrl_is_0 {
                        pending_0 = sdg.matmul(&pending_0);
                        pending_1 = rx_neg.matmul(&pending_1);
                    } else {
                        pending_1 = sdg.matmul(&pending_1);
                        pending_0 = rx_neg.matmul(&pending_0);
                    }
                    push_1q(&mut ops, &pending_0, q0)?;
                    push_1q(&mut ops, &pending_1, q1)?;
                    ops.push(Operation::custom_gate("ecr", ecr_qs, vec![]));
                    if ctrl_is_0 {
                        pending_0 = x;
                        pending_1 = Matrix2x2::identity();
                    } else {
                        pending_1 = x;
                        pending_0 = Matrix2x2::identity();
                    }
                }
                name => {
                    let m = matrix_1q_from_op(&op).unwrap_or_else(|| {
                        panic!("unexpected 1Q op '{name}' during ECR KAK absorption")
                    });
                    if op.qubits()[0] == q0 {
                        pending_0 = m.matmul(&pending_0);
                    } else {
                        pending_1 = m.matmul(&pending_1);
                    }
                }
            }
        }
        push_1q(&mut ops, &pending_0, q0)?;
        push_1q(&mut ops, &pending_1, q1)?;
        Ok(ops)
    }

    /// Synthesizes a decomposed $U(4)$ directly into `0`, `1`, `2`, or `3` symmetric `iSWAP` gates.
    #[allow(clippy::too_many_arguments)]
    fn build_iswap_operations_for_tier(
        &self,
        decomp: &KakDecomposition,
        tier: usize,
        q0: QubitId,
        q1: QubitId,
        synth_target: &Target,
        one_q_synth: &SingleQubitSynthesizer,
    ) -> Result<Vec<Operation>, KakError> {
        let a0 = decomp.after_q0;
        let a1 = decomp.after_q1;
        let b0 = decomp.before_q0;
        let b1 = decomp.before_q1;
        let cx = decomp.weyl.cx;
        let cy = decomp.weyl.cy;
        let cz = decomp.weyl.cz;
        let hpi = FRAC_PI_2;
        let u = |th: f64, ph: f64, la: f64| {
            matrix_u3(
                Angle::from_radians(th),
                Angle::from_radians(ph),
                Angle::from_radians(la),
            )
        };
        let mut ops = Vec::new();
        let emit_iswap = |ops: &mut Vec<Operation>| {
            ops.push(Operation::custom_gate("iswap", vec![q0, q1], vec![]));
        };
        let push_1q =
            |ops: &mut Vec<Operation>, mat: &Matrix2x2, qubit: QubitId| -> Result<(), KakError> {
                ops.extend(self.lower_1q_matrix(mat, qubit, synth_target, one_q_synth)?);
                Ok(())
            };

        match tier {
            0 => {
                push_1q(&mut ops, &a0.matmul(&b0), q0)?;
                push_1q(&mut ops, &a1.matmul(&b1), q1)?;
            }
            1 => {
                // N(pi/4, pi/4, 0) = iSWAP(q0, q1) exactly.
                push_1q(&mut ops, &b0, q0)?;
                push_1q(&mut ops, &b1, q1)?;
                emit_iswap(&mut ops);
                push_1q(&mut ops, &a0, q0)?;
                push_1q(&mut ops, &a1, q1)?;
            }
            2 => {
                // Exact 2-iSWAP decomposition of N(cx, cy, 0) = exp(i(cx XX + cy YY)).
                push_1q(&mut ops, &u(hpi, -PI, -hpi).matmul(&b0), q0)?;
                push_1q(&mut ops, &u(hpi, hpi, -PI).matmul(&b1), q1)?;
                emit_iswap(&mut ops);
                push_1q(&mut ops, &u(PI - 2.0 * cy, -hpi, -PI), q0)?;
                push_1q(&mut ops, &u(PI - 2.0 * cx, -PI, -hpi), q1)?;
                emit_iswap(&mut ops);
                push_1q(&mut ops, &a0.matmul(&u(hpi, hpi, hpi)), q0)?;
                push_1q(&mut ops, &a1.matmul(&u(hpi, -PI, -PI)), q1)?;
            }
            _ => {
                // Exact 3-iSWAP decomposition of arbitrary N(cx, cy, cz) (verified < 1e-15).
                push_1q(&mut ops, &u(hpi, 0.0, hpi).matmul(&b0), q0)?;
                push_1q(&mut ops, &u(hpi, -hpi, -PI).matmul(&b1), q1)?;
                emit_iswap(&mut ops);
                push_1q(&mut ops, &u(hpi, hpi - 2.0 * cy, -hpi), q0)?;
                push_1q(&mut ops, &u(hpi - 2.0 * cx, hpi, -hpi), q1)?;
                emit_iswap(&mut ops);
                push_1q(&mut ops, &u(hpi + 2.0 * cz, hpi, -PI), q0)?;
                push_1q(&mut ops, &u(hpi, hpi, -PI), q1)?;
                emit_iswap(&mut ops);
                push_1q(&mut ops, &a0.matmul(&u(0.0, 0.0, hpi)), q0)?;
                push_1q(&mut ops, &a1.matmul(&u(hpi, -hpi, hpi)), q1)?;
            }
        }
        Ok(ops)
    }

    /// Synthesizes a decomposed $U(4)$ directly into `0`, `1`, `2`, or `3` continuous `RXX(θ)` gates.
    #[allow(clippy::too_many_arguments)]
    fn build_rxx_operations_for_tier(
        &self,
        decomp: &KakDecomposition,
        tier: usize,
        q0: QubitId,
        q1: QubitId,
        synth_target: &Target,
        one_q_synth: &SingleQubitSynthesizer,
    ) -> Result<Vec<Operation>, KakError> {
        let mut ops = Vec::new();
        let push_1q =
            |ops: &mut Vec<Operation>, mat: &Matrix2x2, qubit: QubitId| -> Result<(), KakError> {
                ops.extend(self.lower_1q_matrix(mat, qubit, synth_target, one_q_synth)?);
                Ok(())
            };
        if tier == 0 {
            push_1q(&mut ops, &decomp.after_q0.matmul(&decomp.before_q0), q0)?;
            push_1q(&mut ops, &decomp.after_q1.matmul(&decomp.before_q1), q1)?;
            return Ok(ops);
        }

        let id2 = Matrix2x2::identity();
        let s = matrix_s();
        let sdg = matrix_sdg();
        let h = matrix_h();

        // Commuting factors [X⊗X, Y⊗Y, Z⊗Z]:
        // exp(+i c XX) = RXX(-2c)
        // exp(+i c YY) = (S† ⊗ S†) RXX(-2c) (S ⊗ S)
        // exp(+i c ZZ) = (H ⊗ H) RXX(-2c) (H ⊗ H)
        let mut pending_q0 = decomp.before_q0;
        let mut pending_q1 = decomp.before_q1;
        let factors: [(f64, Matrix2x2, Matrix2x2); 3] = [
            (decomp.weyl.cx, id2, id2),
            (decomp.weyl.cy, s, sdg),
            (decomp.weyl.cz, h, h),
        ];

        for (idx, (coord, u_pre, u_post)) in factors.into_iter().enumerate() {
            if idx >= tier {
                break;
            }
            if coord.abs() <= self.weyl_tolerance {
                continue;
            }
            let pre0 = u_pre.matmul(&pending_q0);
            let pre1 = u_pre.matmul(&pending_q1);
            push_1q(&mut ops, &pre0, q0)?;
            push_1q(&mut ops, &pre1, q1)?;
            ops.push(Operation::custom_gate(
                "rxx",
                vec![q0, q1],
                vec![ParameterExpr::constant(-2.0 * coord)],
            ));
            pending_q0 = u_post;
            pending_q1 = u_post;
        }
        push_1q(&mut ops, &decomp.after_q0.matmul(&pending_q0), q0)?;
        push_1q(&mut ops, &decomp.after_q1.matmul(&pending_q1), q1)?;
        Ok(ops)
    }

    /// Synthesizes a decomposed $U(4)$ directly into `0`, `1`, `2`, or `3` standalone continuous
    /// `RZZ(θ)` gates (no `CZ` required).
    #[allow(clippy::too_many_arguments)]
    fn build_rzz_operations_for_tier(
        &self,
        decomp: &KakDecomposition,
        tier: usize,
        q0: QubitId,
        q1: QubitId,
        synth_target: &Target,
        one_q_synth: &SingleQubitSynthesizer,
    ) -> Result<Vec<Operation>, KakError> {
        let mut ops = Vec::new();
        let push_1q =
            |ops: &mut Vec<Operation>, mat: &Matrix2x2, qubit: QubitId| -> Result<(), KakError> {
                ops.extend(self.lower_1q_matrix(mat, qubit, synth_target, one_q_synth)?);
                Ok(())
            };
        if tier == 0 {
            push_1q(&mut ops, &decomp.after_q0.matmul(&decomp.before_q0), q0)?;
            push_1q(&mut ops, &decomp.after_q1.matmul(&decomp.before_q1), q1)?;
            return Ok(ops);
        }

        let id2 = Matrix2x2::identity();
        let s = matrix_s();
        let sdg = matrix_sdg();
        let h = matrix_h();
        let sh = s.matmul(&h);
        let h_sdg = h.matmul(&sdg);

        let mut pending_q0 = decomp.before_q0;
        let mut pending_q1 = decomp.before_q1;
        let factors: [(f64, Matrix2x2, Matrix2x2); 3] = [
            (decomp.weyl.cx, h, h),
            (decomp.weyl.cy, h_sdg, sh),
            (decomp.weyl.cz, id2, id2),
        ];

        for (idx, (coord, u_pre, u_post)) in factors.into_iter().enumerate() {
            if idx >= tier {
                break;
            }
            if coord.abs() <= self.weyl_tolerance {
                continue;
            }
            let pre0 = u_pre.matmul(&pending_q0);
            let pre1 = u_pre.matmul(&pending_q1);
            push_1q(&mut ops, &pre0, q0)?;
            push_1q(&mut ops, &pre1, q1)?;
            ops.push(Operation::custom_gate(
                "rzz",
                vec![q0, q1],
                vec![ParameterExpr::constant(-2.0 * coord)],
            ));
            pending_q0 = u_post;
            pending_q1 = u_post;
        }
        push_1q(&mut ops, &decomp.after_q0.matmul(&pending_q0), q0)?;
        push_1q(&mut ops, &decomp.after_q1.matmul(&pending_q1), q1)?;
        Ok(ops)
    }

    fn lower_1q_matrix(
        &self,
        matrix: &Matrix2x2,
        qubit: QubitId,
        synth_target: &Target,
        one_q_synth: &SingleQubitSynthesizer,
    ) -> Result<Vec<Operation>, KakError> {
        // Fast path 1: scalar identity up to global phase (U = e^{i phi} I) -> 0 gates.
        let det = matrix.det();
        let half_phi = 0.5 * det.im.atan2(det.re);
        let su = matrix.scale(Complex64::from_polar(1.0, -half_phi));
        let su_pos_diff = su.max_difference(&Matrix2x2::identity());
        let su_neg_diff =
            su.max_difference(&Matrix2x2::identity().scale(Complex64::new(-1.0, 0.0)));
        if su_pos_diff.min(su_neg_diff) <= self.weyl_tolerance {
            return Ok(Vec::new());
        }

        // Fast path 2: pure Z-rotation (diagonal matrix, |u01| and |u10| ~ 0) -> single `rz`.
        if su.0[0][1].norm() <= self.weyl_tolerance && su.0[1][0].norm() <= self.weyl_tolerance {
            // Rz(theta) = diag(e^{-i theta/2}, e^{i theta/2})
            let ratio = su.0[1][1] * su.0[0][0].conj();
            let theta = Angle::from_radians(ratio.im.atan2(ratio.re))
                .normalize()
                .radians();
            if theta <= self.weyl_tolerance || (2.0 * PI - theta).abs() <= self.weyl_tolerance {
                return Ok(Vec::new());
            }
            return Ok(vec![Operation::custom_gate(
                "rz",
                vec![qubit],
                vec![ParameterExpr::constant(theta)],
            )]);
        }

        // Lower general 1Q unitary through QCC's SingleQubitSynthesizer.
        let phys_q = PhysicalQubitId(0);
        let seq = one_q_synth.synthesize_single_qubit_with_basis(
            matrix,
            phys_q,
            synth_target,
            self.one_qubit_basis,
        )?;

        let mut ops = Vec::with_capacity(seq.len());
        for op in seq.operations() {
            // Map temporary physical qubit 0 back to target circuit qubit, pruning zero-angle rz(0).
            if op.name() == "rz" {
                let rad = op.parameters()[0].as_constant().unwrap_or(0.0);
                let rem = rad.rem_euclid(4.0 * PI);
                if rem <= self.weyl_tolerance || (4.0 * PI - rem) <= self.weyl_tolerance {
                    continue;
                }
            }
            ops.push(Operation::custom_gate(
                op.name(),
                vec![qubit],
                op.parameters().to_vec(),
            ));
        }

        Ok(ops)
    }
}

use std::sync::OnceLock;

/// Returns a cached canonical 1-qubit [`Target`] enabling `SingleQubitSynthesizer` lowering for `basis`.
fn cached_local_synthesis_target(basis: SingleQubitBasis, has_native_x: bool) -> &'static Target {
    static RZ_SX: OnceLock<Target> = OnceLock::new();
    static RZ_SX_RX_NO_X: OnceLock<Target> = OnceLock::new();
    static RZ_SX_RX_X: OnceLock<Target> = OnceLock::new();
    static ZYZ: OnceLock<Target> = OnceLock::new();
    static ZXZ: OnceLock<Target> = OnceLock::new();
    static U3: OnceLock<Target> = OnceLock::new();

    let cell = match (basis, has_native_x) {
        (SingleQubitBasis::RzSx, _) => &RZ_SX,
        (SingleQubitBasis::RzSxRx, false) => &RZ_SX_RX_NO_X,
        (SingleQubitBasis::RzSxRx, true) => &RZ_SX_RX_X,
        (SingleQubitBasis::Zyz, _) => &ZYZ,
        (SingleQubitBasis::Zxz, _) => &ZXZ,
        (SingleQubitBasis::U3, _) => &U3,
    };
    cell.get_or_init(|| build_local_synthesis_target(basis, has_native_x))
}

/// Builds a canonical 1-qubit [`Target`] enabling `SingleQubitSynthesizer` lowering for `basis`.
fn build_local_synthesis_target(basis: SingleQubitBasis, has_native_x: bool) -> Target {
    let mut builder = TargetBuilder::new("kak_local_1q_target", 1);
    let conn = OperationConnectivity::all_single_qubits(1);
    builder = builder.add_operation(
        TargetOperationBuilder::new("rz", 1)
            .add_parameter_domain(ParameterDomain::Angle4Pi)
            .connectivity(conn.clone())
            .build(),
    );
    match basis {
        SingleQubitBasis::RzSx => {
            builder = builder.add_operation(
                TargetOperationBuilder::new("sx", 1)
                    .connectivity(conn)
                    .build(),
            );
        }
        SingleQubitBasis::RzSxRx => {
            builder = builder
                .add_operation(
                    TargetOperationBuilder::new("sx", 1)
                        .connectivity(conn.clone())
                        .build(),
                )
                .add_operation(
                    TargetOperationBuilder::new("rx", 1)
                        .add_parameter_domain(ParameterDomain::Angle4Pi)
                        .connectivity(conn.clone())
                        .build(),
                );
            if has_native_x {
                builder = builder.add_operation(
                    TargetOperationBuilder::new("x", 1)
                        .connectivity(conn)
                        .build(),
                );
            }
        }
        SingleQubitBasis::Zyz => {
            builder = builder.add_operation(
                TargetOperationBuilder::new("ry", 1)
                    .add_parameter_domain(ParameterDomain::Angle4Pi)
                    .connectivity(conn)
                    .build(),
            );
        }
        SingleQubitBasis::Zxz => {
            builder = builder.add_operation(
                TargetOperationBuilder::new("rx", 1)
                    .add_parameter_domain(ParameterDomain::Angle4Pi)
                    .connectivity(conn)
                    .build(),
            );
        }
        SingleQubitBasis::U3 => {
            builder = builder.add_operation(
                TargetOperationBuilder::new("u3", 1)
                    .add_parameter_domain(ParameterDomain::Angle4Pi)
                    .add_parameter_domain(ParameterDomain::Angle4Pi)
                    .add_parameter_domain(ParameterDomain::Angle4Pi)
                    .connectivity(conn)
                    .build(),
            );
        }
    }
    builder.build().expect("valid local 1Q synthesis target")
}

/// Evaluates a single-qubit operation emitted by `SingleQubitSynthesizer` into its `2x2` matrix.
fn matrix_1q_from_op(op: &Operation) -> Option<Matrix2x2> {
    let p0 = op.parameters().first().and_then(|p| p.as_constant());
    match op.name() {
        "rz" => Some(matrix_rz(Angle::from_radians(p0.unwrap_or(0.0)))),
        "rx" => Some(matrix_rx(Angle::from_radians(p0.unwrap_or(0.0)))),
        "ry" => Some(matrix_ry(Angle::from_radians(p0.unwrap_or(0.0)))),
        "sx" => Some(matrix_sx()),
        "x" => Some(matrix_x()),
        "h" => Some(matrix_h()),
        "u3" | "u" => Some(matrix_u3(
            Angle::from_radians(op.parameters()[0].as_constant().unwrap_or(0.0)),
            Angle::from_radians(op.parameters()[1].as_constant().unwrap_or(0.0)),
            Angle::from_radians(op.parameters()[2].as_constant().unwrap_or(0.0)),
        )),
        _ => None,
    }
}

/// Reconstructs the $4 \times 4$ matrix of an operation sequence on `(q0, q1)` in little-endian
/// basis `|q1 q0>` under left-multiplication order.
pub fn reconstruct_operations_matrix(
    operations: &[Operation],
    q0: QubitId,
    q1: QubitId,
) -> Matrix4x4 {
    let mut acc = Matrix4x4::identity();
    for op in operations {
        let mat = match op.name() {
            "cx" => {
                let qs = op.qubits();
                if qs == [q0, q1] {
                    matrix_cx_c0_t1()
                } else if qs == [q1, q0] {
                    matrix_cx_c1_t0()
                } else {
                    panic!("unexpected CX operands {:?} for ({}, {})", qs, q0, q1);
                }
            }
            "cz" => {
                let qs = op.qubits();
                if (qs == [q0, q1]) || (qs == [q1, q0]) {
                    matrix_cz()
                } else {
                    panic!("unexpected CZ operands {:?} for ({}, {})", qs, q0, q1);
                }
            }
            "rzz" => {
                let qs = op.qubits();
                if (qs == [q0, q1]) || (qs == [q1, q0]) {
                    let theta = op.parameters()[0].as_constant().unwrap_or(0.0);
                    matrix_rzz(theta)
                } else {
                    panic!("unexpected RZZ operands {:?} for ({}, {})", qs, q0, q1);
                }
            }
            "rxx" => {
                let qs = op.qubits();
                if (qs == [q0, q1]) || (qs == [q1, q0]) {
                    let theta = op.parameters()[0].as_constant().unwrap_or(0.0);
                    matrix_rxx(theta)
                } else {
                    panic!("unexpected RXX operands {:?} for ({}, {})", qs, q0, q1);
                }
            }
            "iswap" => {
                let qs = op.qubits();
                if (qs == [q0, q1]) || (qs == [q1, q0]) {
                    matrix_iswap()
                } else {
                    panic!("unexpected iSWAP operands {:?} for ({}, {})", qs, q0, q1);
                }
            }
            "ecr" => {
                let qs = op.qubits();
                if qs == [q0, q1] {
                    matrix_ecr_c0_t1()
                } else if qs == [q1, q0] {
                    matrix_ecr_c1_t0()
                } else {
                    panic!("unexpected ECR operands {:?} for ({}, {})", qs, q0, q1);
                }
            }
            "rz" | "rx" | "ry" | "sx" | "x" | "h" | "u3" | "u" => {
                let q = op.qubits()[0];
                let m2 = match op.name() {
                    "rz" => matrix_rz(Angle::from_radians(
                        op.parameters()[0].as_constant().unwrap_or(0.0),
                    )),
                    "rx" => matrix_rx(Angle::from_radians(
                        op.parameters()[0].as_constant().unwrap_or(0.0),
                    )),
                    "ry" => matrix_ry(Angle::from_radians(
                        op.parameters()[0].as_constant().unwrap_or(0.0),
                    )),
                    "sx" => matrix_sx(),
                    "x" => matrix_x(),
                    "h" => matrix_h(),
                    "u3" | "u" => matrix_u3(
                        Angle::from_radians(op.parameters()[0].as_constant().unwrap_or(0.0)),
                        Angle::from_radians(op.parameters()[1].as_constant().unwrap_or(0.0)),
                        Angle::from_radians(op.parameters()[2].as_constant().unwrap_or(0.0)),
                    ),
                    _ => unreachable!(),
                };
                if q == q0 {
                    kron_2x2(&Matrix2x2::identity(), &m2)
                } else if q == q1 {
                    kron_2x2(&m2, &Matrix2x2::identity())
                } else {
                    panic!("unexpected 1Q operand {} for ({}, {})", q, q0, q1);
                }
            }
            other => panic!("unsupported gate '{other}' in KAK matrix reconstruction"),
        };
        acc = mat.matmul(&acc);
    }
    acc
}

/// Computes the common global phase $\Delta\phi = \arg(\frac{1}{4} \operatorname{Tr}(U_{\text{rec}}^\dagger U_{\text{target}}))$.
pub fn extract_common_global_phase(
    target: &Matrix4x4,
    reconstructed: &Matrix4x4,
) -> Result<f64, KakError> {
    let overlap = reconstructed.adjoint().matmul(target).trace();
    if overlap.norm() <= 1.0e-12 {
        return Err(KakError::VerificationFailed {
            max_diff: target.max_difference(reconstructed),
            tolerance: DEFAULT_KAK_VERIFICATION_TOLERANCE,
        });
    }
    Ok(overlap.im.atan2(overlap.re))
}

/// Standard unitary Magic/Bell basis matrix $Q$:
/// $$Q = \frac{1}{\sqrt{2}} \begin{pmatrix} 1 & 0 & 0 & i \\ 0 & i & 1 & 0 \\ 0 & i & -1 & 0 \\ 1 & 0 & 0 & -i \end{pmatrix}$$
fn magic_basis_matrix() -> Matrix4x4 {
    let s = FRAC_1_SQRT_2;
    let zero = Complex64::new(0.0, 0.0);
    Matrix4x4::from_rows([
        [Complex64::new(s, 0.0), zero, zero, Complex64::new(0.0, s)],
        [zero, Complex64::new(0.0, s), Complex64::new(s, 0.0), zero],
        [zero, Complex64::new(0.0, s), Complex64::new(-s, 0.0), zero],
        [Complex64::new(s, 0.0), zero, zero, Complex64::new(0.0, -s)],
    ])
}

/// Computes $N(c_x, c_y, c_z) = \exp(i(c_x X \otimes X + c_y Y \otimes Y + c_z Z \otimes Z))$
/// directly in the computational basis via $Q \operatorname{diag}(e^{i\gamma_0}, e^{i\gamma_1}, e^{i\gamma_2}, e^{i\gamma_3}) Q^\dagger$.
pub fn canonical_interaction_matrix(cx: f64, cy: f64, cz: f64) -> Matrix4x4 {
    let g0 = cx - cy + cz;
    let g1 = cx + cy - cz;
    let g2 = -cx - cy - cz;
    let g3 = -cx + cy + cz;
    let mut diag = [[Complex64::new(0.0, 0.0); 4]; 4];
    diag[0][0] = Complex64::from_polar(1.0, g0);
    diag[1][1] = Complex64::from_polar(1.0, g1);
    diag[2][2] = Complex64::from_polar(1.0, g2);
    diag[3][3] = Complex64::from_polar(1.0, g3);

    let q_magic = magic_basis_matrix();
    q_magic.matmul(&Matrix4x4(diag)).matmul(&q_magic.adjoint())
}

/// Deterministic $4 \times 4$ real symmetric Jacobi joint diagonalizer (JADE-style Givens sweeps).
///
/// Simultaneously diagonalizes commuting real symmetric matrices $A = \operatorname{Re}(M^T M)$
/// and $B = \operatorname{Im}(M^T M)$, returning $V \in SO(4)$ such that
/// $V^T A V$ and $V^T B V$ are diagonal and $\det(V) = +1$.
///
/// Handles degenerate eigenspaces naturally because each Givens rotation minimizes the joint
/// off-diagonal energy $A_{pq}^2 + B_{pq}^2$ across both matrices (with a single-matrix fallback
/// whenever the joint gradient vanishes).
fn joint_real_symmetric_jacobi(
    a_in: &[[f64; 4]; 4],
    b_in: &[[f64; 4]; 4],
) -> Result<[[f64; 4]; 4], KakError> {
    let mut a = *a_in;
    let mut b = *b_in;
    let mut v = [[0.0f64; 4]; 4];
    for (i, row) in v.iter_mut().enumerate() {
        row[i] = 1.0;
    }

    const MAX_SWEEPS: usize = 64;
    for _ in 0..MAX_SWEEPS {
        let mut off_sq = 0.0f64;
        for p in 0..4 {
            for q in (p + 1)..4 {
                off_sq += a[p][q] * a[p][q] + b[p][q] * b[p][q];
            }
        }
        if off_sq <= 1.0e-30 {
            break;
        }

        for p in 0..4 {
            for q in (p + 1)..4 {
                let apq = a[p][q];
                let bpq = b[p][q];
                if apq * apq + bpq * bpq <= 1.0e-32 {
                    continue;
                }

                let da = a[q][q] - a[p][p];
                let db = b[q][q] - b[p][p];
                let c_term = 0.5 * (apq * apq + bpq * bpq - 0.25 * (da * da + db * db));
                let s_term = -0.5 * (da * apq + db * bpq);

                let theta = if c_term * c_term + s_term * s_term > 1.0e-32 {
                    0.25 * (-s_term).atan2(-c_term)
                } else if apq.abs() >= bpq.abs() {
                    let tau = da / (2.0 * apq);
                    let t = if tau == 0.0 {
                        1.0
                    } else {
                        tau.signum() / (tau.abs() + (1.0 + tau * tau).sqrt())
                    };
                    t.atan()
                } else {
                    let tau = db / (2.0 * bpq);
                    let t = if tau == 0.0 {
                        1.0
                    } else {
                        tau.signum() / (tau.abs() + (1.0 + tau * tau).sqrt())
                    };
                    t.atan()
                };

                let (sin_t, cos_t) = theta.sin_cos();
                apply_jacobi_similarity(&mut a, p, q, cos_t, sin_t);
                apply_jacobi_similarity(&mut b, p, q, cos_t, sin_t);
                apply_jacobi_right(&mut v, p, q, cos_t, sin_t);
            }
        }
    }

    let mut final_off = 0.0f64;
    for p in 0..4 {
        for q in (p + 1)..4 {
            final_off = final_off.max(a[p][q].abs()).max(b[p][q].abs());
        }
    }
    if final_off > 1.0e-8 {
        return Err(KakError::NumericalFailure {
            reason: format!("4x4 Jacobi joint diagonalizer residual {final_off:.3e} exceeded 1e-8"),
        });
    }

    if real_det_4x4(&v) < 0.0 {
        for row in &mut v {
            row[0] = -row[0];
        }
    }

    Ok(v)
}

/// Applies $M \leftarrow G(p, q, \theta)^T M G(p, q, \theta)$ in place on symmetric $4 \times 4$ matrix `m`,
/// where $G_{pp} = G_{qq} = c$, $G_{pq} = s$, $G_{qp} = -s$.
fn apply_jacobi_similarity(m: &mut [[f64; 4]; 4], p: usize, q: usize, c: f64, s: f64) {
    let app = m[p][p];
    let aqq = m[q][q];
    let apq = m[p][q];

    m[p][p] = c * c * app - 2.0 * c * s * apq + s * s * aqq;
    m[q][q] = s * s * app + 2.0 * c * s * apq + c * c * aqq;
    let new_pq = (c * c - s * s) * apq + c * s * (app - aqq);
    m[p][q] = new_pq;
    m[q][p] = new_pq;

    for (r, row) in m.iter_mut().enumerate() {
        if r == p || r == q {
            continue;
        }
        let mrp = row[p];
        let mrq = row[q];
        let new_rp = c * mrp - s * mrq;
        let new_rq = s * mrp + c * mrq;
        row[p] = new_rp;
        row[q] = new_rq;
    }
    let (col_p, col_q) = {
        let mut cp = [0.0; 4];
        let mut cq = [0.0; 4];
        for r in 0..4 {
            cp[r] = m[r][p];
            cq[r] = m[r][q];
        }
        (cp, cq)
    };
    m[p][..4].copy_from_slice(&col_p);
    m[q][..4].copy_from_slice(&col_q);
}

/// Applies $V \leftarrow V G(p, q, \theta)$ in place.
fn apply_jacobi_right(v: &mut [[f64; 4]; 4], p: usize, q: usize, c: f64, s: f64) {
    for row in v.iter_mut() {
        let vrp = row[p];
        let vrq = row[q];
        row[p] = c * vrp - s * vrq;
        row[q] = s * vrp + c * vrq;
    }
}

fn real_mat4_to_complex(m: &[[f64; 4]; 4]) -> Matrix4x4 {
    let mut out = [[Complex64::new(0.0, 0.0); 4]; 4];
    for r in 0..4 {
        for c in 0..4 {
            out[r][c] = Complex64::new(m[r][c], 0.0);
        }
    }
    Matrix4x4(out)
}

fn real_det_4x4(m: &[[f64; 4]; 4]) -> f64 {
    let mut total = 0.0f64;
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

/// Factors $W = A_1 \otimes A_0 \in SU(2) \otimes SU(2)$ using maximum-Frobenius-norm block extraction.
fn factor_kronecker_su2(w: &Matrix4x4) -> Result<(Matrix2x2, Matrix2x2), KakError> {
    let block = |br: usize, bc: usize| -> Matrix2x2 {
        Matrix2x2::from_rows([
            [w.0[2 * br][2 * bc], w.0[2 * br][2 * bc + 1]],
            [w.0[2 * br + 1][2 * bc], w.0[2 * br + 1][2 * bc + 1]],
        ])
    };

    let mut best_block = block(0, 0);
    let mut best_norm = best_block.frobenius_norm();
    for br in 0..2 {
        for bc in 0..2 {
            if br == 0 && bc == 0 {
                continue;
            }
            let cand = block(br, bc);
            let n = cand.frobenius_norm();
            if n > best_norm {
                best_norm = n;
                best_block = cand;
            }
        }
    }

    let det_best = best_block.det();
    if det_best.norm() <= 1.0e-12 {
        return Err(KakError::NumericalFailure {
            reason: "degenerate Kronecker block determinant during SU(2) factorization".to_string(),
        });
    }

    let sqrt_det = det_best.sqrt();
    let a0 = project_to_su2(&best_block.scale(Complex64::new(1.0, 0.0) / sqrt_det));
    let a0_adj = a0.adjoint();

    let mut a1_rows = [[Complex64::new(0.0, 0.0); 2]; 2];
    for (br, row) in a1_rows.iter_mut().enumerate() {
        for (bc, cell) in row.iter_mut().enumerate() {
            let b = block(br, bc);
            *cell = a0_adj.matmul(&b).trace() * 0.5;
        }
    }
    let mut a1 = project_to_su2(&Matrix2x2::from_rows(a1_rows));

    let err_pos = kron_2x2(&a1, &a0).max_difference(w);
    let neg_a1 = a1.scale(Complex64::new(-1.0, 0.0));
    let err_neg = kron_2x2(&neg_a1, &a0).max_difference(w);
    if err_neg < err_pos {
        a1 = neg_a1;
    }

    let final_err = kron_2x2(&a1, &a0).max_difference(w);
    if final_err > 1.0e-6 {
        return Err(KakError::NumericalFailure {
            reason: format!("Kronecker SU(2) factorization residual {final_err:.3e} exceeded 1e-6"),
        });
    }

    Ok((a1, a0))
}

/// Projects a near-$SU(2)$ matrix onto exact $SU(2)$ form `[[a, b], [-b*, a*]]`.
fn project_to_su2(u: &Matrix2x2) -> Matrix2x2 {
    let det = u.det();
    let phi = 0.5 * det.im.atan2(det.re);
    let v = u.scale(Complex64::from_polar(1.0, -phi));
    let a = (v.0[0][0] + v.0[1][1].conj()) * 0.5;
    let b = (v.0[0][1] - v.0[1][0].conj()) * 0.5;
    let norm = (a.norm_sqr() + b.norm_sqr()).sqrt();
    if norm > 0.0 {
        let a = a / norm;
        let b = b / norm;
        Matrix2x2::from_rows([[a, b], [-b.conj(), a.conj()]])
    } else {
        Matrix2x2::identity()
    }
}

/// Maps arbitrary Weyl coordinates $(c_x, c_y, c_z)$ into the principal Weyl chamber
/// $\frac{\pi}{4} \ge c_x \ge c_y \ge |c_z| \ge 0$ (and $c_z \ge 0$ when $c_x = \frac{\pi}{4}$),
/// absorbing all Weyl reflections and $\pi/2$ shifts into `(after_q1, after_q0, before_q1, before_q0)`.
#[allow(clippy::too_many_arguments)]
fn canonicalize_weyl_coordinates(
    cx_in: f64,
    cy_in: f64,
    cz_in: f64,
    after_q1: &mut Matrix2x2,
    after_q0: &mut Matrix2x2,
    before_q1: &mut Matrix2x2,
    before_q0: &mut Matrix2x2,
    tol: f64,
) -> (WeylCoordinates, f64) {
    let wrap_pi = |x: f64| -> f64 { (x + FRAC_PI_2).rem_euclid(PI) - FRAC_PI_2 };
    let mut cx = wrap_pi(cx_in);
    let mut cy = wrap_pi(cy_in);
    let mut cz = wrap_pi(cz_in);
    let mut phase = 0.0f64;

    let i = Complex64::new(0.0, 1.0);
    let zero = Complex64::new(0.0, 0.0);
    // W_k = i * sigma_k in SU(2)
    let wx = Matrix2x2::from_rows([[zero, i], [i, zero]]);
    let wy = Matrix2x2::from_rows([
        [zero, Complex64::new(1.0, 0.0)],
        [Complex64::new(-1.0, 0.0), zero],
    ]);
    let wz = Matrix2x2::from_rows([[i, zero], [zero, -i]]);

    // Shift |c_k| > pi/4 into [-pi/4, pi/4]:
    // exp(i * s * pi/2 * P_k ⊗ P_k) = (-i * s) * (W_k ⊗ W_k)
    if cx > FRAC_PI_4 {
        cx -= FRAC_PI_2;
        *after_q1 = after_q1.matmul(&wx);
        *after_q0 = after_q0.matmul(&wx);
        phase -= FRAC_PI_2;
    } else if cx < -FRAC_PI_4 {
        cx += FRAC_PI_2;
        *after_q1 = after_q1.matmul(&wx);
        *after_q0 = after_q0.matmul(&wx);
        phase += FRAC_PI_2;
    }
    if cy > FRAC_PI_4 {
        cy -= FRAC_PI_2;
        *after_q1 = after_q1.matmul(&wy);
        *after_q0 = after_q0.matmul(&wy);
        phase -= FRAC_PI_2;
    } else if cy < -FRAC_PI_4 {
        cy += FRAC_PI_2;
        *after_q1 = after_q1.matmul(&wy);
        *after_q0 = after_q0.matmul(&wy);
        phase += FRAC_PI_2;
    }
    if cz > FRAC_PI_4 {
        cz -= FRAC_PI_2;
        *after_q1 = after_q1.matmul(&wz);
        *after_q0 = after_q0.matmul(&wz);
        phase -= FRAC_PI_2;
    } else if cz < -FRAC_PI_4 {
        cz += FRAC_PI_2;
        *after_q1 = after_q1.matmul(&wz);
        *after_q0 = after_q0.matmul(&wz);
        phase += FRAC_PI_2;
    }

    // Sort |cx| >= |cy| >= |cz| via R_k(pi/2) ⊗ R_k(pi/2) conjugations (swap with zero sign flip).
    let rz_pos = matrix_rz(Angle::from_radians(FRAC_PI_2));
    let rz_neg = matrix_rz(Angle::from_radians(-FRAC_PI_2));
    let rx_pos = matrix_rx(Angle::from_radians(FRAC_PI_2));
    let rx_neg = matrix_rx(Angle::from_radians(-FRAC_PI_2));

    if cx.abs() < cy.abs() {
        std::mem::swap(&mut cx, &mut cy);
        *after_q1 = after_q1.matmul(&rz_neg);
        *after_q0 = after_q0.matmul(&rz_neg);
        *before_q1 = rz_pos.matmul(before_q1);
        *before_q0 = rz_pos.matmul(before_q0);
    }
    if cy.abs() < cz.abs() {
        std::mem::swap(&mut cy, &mut cz);
        *after_q1 = after_q1.matmul(&rx_neg);
        *after_q0 = after_q0.matmul(&rx_neg);
        *before_q1 = rx_pos.matmul(before_q1);
        *before_q0 = rx_pos.matmul(before_q0);
    }
    if cx.abs() < cy.abs() {
        std::mem::swap(&mut cx, &mut cy);
        *after_q1 = after_q1.matmul(&rz_neg);
        *after_q0 = after_q0.matmul(&rz_neg);
        *before_q1 = rz_pos.matmul(before_q1);
        *before_q0 = rz_pos.matmul(before_q0);
    }

    // Make cx >= 0 and cy >= 0 via pairwise sign-flip conjugations (W_k ⊗ I).
    if cx < 0.0 && cy < 0.0 {
        cx = -cx;
        cy = -cy;
        *after_q1 = after_q1.matmul(&wz.adjoint());
        *before_q1 = wz.matmul(before_q1);
    } else if cx < 0.0 {
        cx = -cx;
        cz = -cz;
        *after_q1 = after_q1.matmul(&wy.adjoint());
        *before_q1 = wy.matmul(before_q1);
    } else if cy < 0.0 {
        cy = -cy;
        cz = -cz;
        *after_q1 = after_q1.matmul(&wx.adjoint());
        *before_q1 = wx.matmul(before_q1);
    }

    // Boundary equivalence at cx == pi/4: reflect (pi/4, cy, cz) -> (pi/4, cy, -cz) when cz < 0.
    if cx >= FRAC_PI_4 - tol && cz < -tol {
        cx -= FRAC_PI_2;
        *after_q1 = after_q1.matmul(&wx);
        *after_q0 = after_q0.matmul(&wx);
        phase -= FRAC_PI_2;

        cx = -cx;
        cz = -cz;
        *after_q1 = after_q1.matmul(&wy.adjoint());
        *before_q1 = wy.matmul(before_q1);
    }

    // Clean up signed zeros/sub-tolerance noise.
    if cx.abs() <= tol {
        cx = 0.0;
    }
    if cy.abs() <= tol {
        cy = 0.0;
    }
    if cz.abs() <= tol {
        cz = 0.0;
    }
    if (cx - FRAC_PI_4).abs() <= tol {
        cx = FRAC_PI_4;
    }
    if (cy - FRAC_PI_4).abs() <= tol {
        cy = FRAC_PI_4;
    }
    if (cz - FRAC_PI_4).abs() <= tol {
        cz = FRAC_PI_4;
    }

    (WeylCoordinates { cx, cy, cz }, phase)
}
