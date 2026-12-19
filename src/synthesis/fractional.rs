//! Fractional native `RZZ(θ)` angle folding and `(0, π/2]` domain normalization (ADR-0009).
//!
//! All conventions match OpenQASM 3 `stdgates.inc` and Qiskit `RZZGate(theta)`:
//! $$R_{ZZ}(\theta) = \exp\!\left(-i \frac{\theta}{2} Z \otimes Z\right) = \operatorname{diag}\!\left(e^{-i\theta/2},\, e^{+i\theta/2},\, e^{+i\theta/2},\, e^{-i\theta/2}\right)$$
//!
//! Exact verified folding identities:
//! - $R_{ZZ}(\theta + 2\pi) = -R_{ZZ}(\theta)$ (global phase $+\pi$)
//! - $R_{ZZ}(\theta + \pi) = -i\,(Z \otimes Z)\,R_{ZZ}(\theta)$ (global phase $-\pi/2$)
//! - $(X \otimes I)\,R_{ZZ}(\theta)\,(X \otimes I) = R_{ZZ}(-\theta)$ (exact, $\Delta\phi = 0$)
//! - $R_{ZZ}(\pi/2) = e^{-i\pi/4}\,(S \otimes S)\,\mathrm{CZ}$ (exact, $\Delta\phi = -\pi/4$)

use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI};

use crate::ir::operation::Operation;
use crate::ir::parameter::ParameterExpr;
use crate::ir::wire::QubitId;
use crate::quantum::gate_matrix::{matrix_s, matrix_x, matrix_z, Matrix2x2};

/// Default zero-angle snapping threshold for fractional `RZZ(θ)` folding (ADR-0009).
pub const DEFAULT_RZZ_ZERO_TOLERANCE: f64 = 1.0e-12;

/// Native entangler emitted after folding an arbitrary `RZZ(θ)` angle into `(0, π/2]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FoldedRzzEntangler {
    /// Rotation snapped to identity (0 entangling gates); only local Paulis + global phase remain.
    Identity,
    /// Angle equals $\pi/2$ within tolerance and target prefers fixed `CZ`:
    /// $R_{ZZ}(\pi/2) = e^{-i\pi/4}\,(S \otimes S)\,\mathrm{CZ}$.
    Cz,
    /// Strictly bounded fractional entangler `rzz(theta)` with `0 < theta <= π/2`.
    Rzz(f64),
}

/// Complete exact factorization of an arbitrary `RZZ(θ)` into a legal native entangler
/// flanked by local single-qubit matrices and an exact global phase:
/// $$R_{ZZ}(\theta) = e^{i\,\text{global\_phase}} \cdot (\text{post\_q1} \otimes \text{post\_q0}) \cdot E \cdot (\text{pre\_q1} \otimes \text{pre\_q0})$$
/// where `q0` is LSB and `q1` is MSB (`kron_2x2(q1, q0)`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FoldedRzz {
    /// Folded entangling operation (`Identity`, `Cz`, or `Rzz(theta)` with `0 < theta <= π/2`).
    pub entangler: FoldedRzzEntangler,
    /// Pre-entangler local factor on `q0` (LSB).
    pub pre_q0: Matrix2x2,
    /// Pre-entangler local factor on `q1` (MSB).
    pub pre_q1: Matrix2x2,
    /// Post-entangler local factor on `q0` (LSB).
    pub post_q0: Matrix2x2,
    /// Post-entangler local factor on `q1` (MSB).
    pub post_q1: Matrix2x2,
    /// Exact scalar global phase $\Delta\phi$ in radians.
    pub global_phase: f64,
}

impl FoldedRzz {
    /// Returns `true` if folding eliminated the entangling gate (`0` two-qubit ops).
    #[inline]
    pub const fn is_identity(&self) -> bool {
        matches!(self.entangler, FoldedRzzEntangler::Identity)
    }
}

/// Folds any finite `theta` into `(0, π/2]` (or `Identity` when $|\theta \bmod \pi| \le \text{tol}$),
/// returning exact local $2 \times 2$ pre/post matrices and exact global phase (ADR-0009).
///
/// When `prefer_cz_at_half_pi` is `true`, angles within `tol` of $\pm\pi/2 \pmod{\pi}$ emit
/// [`FoldedRzzEntangler::Cz`] using $R_{ZZ}(\pi/2) = e^{-i\pi/4}(S \otimes S)\,\mathrm{CZ}$.
pub fn fold_rzz_angle(theta: f64, tol: f64, prefer_cz_at_half_pi: bool) -> FoldedRzz {
    debug_assert!(theta.is_finite(), "fold_rzz_angle requires finite theta");

    let mut t = theta.rem_euclid(4.0 * PI);
    let mut phase = 0.0f64;
    let mut apply_zz = false;
    let mut flip_x = false;

    // Step 1: RZZ(t + 2π) = -RZZ(t) = e^{iπ} RZZ(t)
    if t >= 2.0 * PI {
        t -= 2.0 * PI;
        phase += PI;
    }

    // Step 2: RZZ(t + π) = -i (Z ⊗ Z) RZZ(t)
    if t >= PI {
        t -= PI;
        apply_zz = true;
        phase -= FRAC_PI_2;
    }

    // Step 3: For t ∈ (π/2, π), write t = π - u with u ∈ (0, π/2):
    // RZZ(π - u) = -i (Z ⊗ Z) (X ⊗ I) RZZ(u) (X ⊗ I)
    if t > FRAC_PI_2 + tol {
        t = PI - t;
        apply_zz = !apply_zz;
        flip_x = true;
        phase -= FRAC_PI_2;
    }

    // Step 4: Snap boundary angles near 0 or π/2.
    let pre_q0 = Matrix2x2::identity();
    let mut pre_q1 = Matrix2x2::identity();
    let mut post_q0 = Matrix2x2::identity();
    let mut post_q1 = Matrix2x2::identity();

    if flip_x {
        let x = matrix_x();
        pre_q1 = x;
        post_q1 = x;
    }

    let entangler = if t <= tol {
        // Near 0 (mod π): snap to zero entanglers (never emit rzz(0)).
        // If `apply_zz` was set (e.g. theta = π), RZZ(π) = -i (Z ⊗ Z) stays exact.
        FoldedRzzEntangler::Identity
    } else if (t - FRAC_PI_2).abs() <= tol {
        if prefer_cz_at_half_pi {
            // RZZ(π/2) = e^{-iπ/4} (S ⊗ S) CZ
            let s = matrix_s();
            post_q0 = s.matmul(&post_q0);
            post_q1 = s.matmul(&post_q1);
            phase -= FRAC_PI_4;
            FoldedRzzEntangler::Cz
        } else {
            FoldedRzzEntangler::Rzz(FRAC_PI_2)
        }
    } else {
        // Strictly inside (0, π/2)
        FoldedRzzEntangler::Rzz(t.clamp(f64::MIN_POSITIVE, FRAC_PI_2))
    };

    if apply_zz {
        let z = matrix_z();
        post_q0 = z.matmul(&post_q0);
        post_q1 = z.matmul(&post_q1);
    }

    FoldedRzz {
        entangler,
        pre_q0,
        pre_q1,
        post_q0,
        post_q1,
        global_phase: phase,
    }
}

/// Expands an arbitrary `rzz(theta)` on `(q0, q1)` directly into legal operations using
/// `{x, rz, cz, rzz}` (strictly satisfying `rzz ∈ (0, π/2]`) and returns
/// `(operations, exact_global_phase_delta)`.
///
/// Uses exact phase identities:
/// - `Z = e^{iπ/2} Rz(π)` ⇒ `-i (Z ⊗ Z) = e^{iπ/2} (Rz(π) ⊗ Rz(π))`
/// - `S = e^{iπ/4} Rz(π/2)` ⇒ `e^{-iπ/4} (S ⊗ S) CZ = e^{+iπ/4} (Rz(π/2) ⊗ Rz(π/2)) CZ`
pub fn expand_rzz_to_legal_ops(
    theta: f64,
    q0: QubitId,
    q1: QubitId,
    tol: f64,
    prefer_cz_at_half_pi: bool,
) -> (Vec<Operation>, f64) {
    let mut t = theta.rem_euclid(4.0 * PI);
    let mut phase = 0.0f64;
    let mut apply_zz = false;
    let mut flip_x = false;

    if t >= 2.0 * PI {
        t -= 2.0 * PI;
        phase += PI;
    }
    if t >= PI {
        t -= PI;
        apply_zz = true;
        phase -= FRAC_PI_2;
    }
    if t > FRAC_PI_2 + tol {
        t = PI - t;
        apply_zz = !apply_zz;
        flip_x = true;
        phase -= FRAC_PI_2;
    }

    let mut ops = Vec::with_capacity(6);
    let is_zero_entangler = t <= tol;
    if flip_x && !is_zero_entangler {
        ops.push(Operation::custom_gate("x", vec![q1], vec![]));
    }

    if is_zero_entangler {
        // Snapped to 0 entanglers.
    } else if (t - FRAC_PI_2).abs() <= tol && prefer_cz_at_half_pi {
        ops.push(Operation::custom_gate("cz", vec![q0, q1], vec![]));
        ops.push(Operation::custom_gate(
            "rz",
            vec![q0],
            vec![ParameterExpr::constant(FRAC_PI_2)],
        ));
        ops.push(Operation::custom_gate(
            "rz",
            vec![q1],
            vec![ParameterExpr::constant(FRAC_PI_2)],
        ));
        // e^{-iπ/4} (S ⊗ S) CZ = e^{-iπ/4} (e^{iπ/2} Rz(π/2) ⊗ Rz(π/2)) CZ = e^{+iπ/4} ...
        phase += FRAC_PI_4;
    } else {
        let clamped = if (t - FRAC_PI_2).abs() <= tol {
            FRAC_PI_2
        } else {
            t.clamp(f64::MIN_POSITIVE, FRAC_PI_2)
        };
        ops.push(Operation::custom_gate(
            "rzz",
            vec![q0, q1],
            vec![ParameterExpr::constant(clamped)],
        ));
    }

    if flip_x && !is_zero_entangler {
        ops.push(Operation::custom_gate("x", vec![q1], vec![]));
    }
    if apply_zz {
        // Z ⊗ Z = (i Rz(π)) ⊗ (i Rz(π)) = e^{iπ} (Rz(π) ⊗ Rz(π))
        ops.push(Operation::custom_gate(
            "rz",
            vec![q0],
            vec![ParameterExpr::constant(PI)],
        ));
        ops.push(Operation::custom_gate(
            "rz",
            vec![q1],
            vec![ParameterExpr::constant(PI)],
        ));
        phase += PI;
    }

    (ops, phase)
}
