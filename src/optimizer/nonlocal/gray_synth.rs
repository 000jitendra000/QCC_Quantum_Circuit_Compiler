//! Amy–Azimzadeh–Mosca `GraySynth` phase-polynomial synthesis (`ADR-0011`, `V4-S04.P105`).
//!
//! Synthesizes an affine [`PhasePolynomial`] into `{cx, rz, x}` operations plus exact
//! scalar `global_phase`:
//! 1. If `terms` is empty, routes straight to [`synthesize_linear_cnot_best`] (zero overhead).
//! 2. Otherwise executes recursive `GraySynth` column partitioning while maintaining the
//!    running wire parity matrix $M$ (updating active parity masks in the current basis).
//! 3. Computes the exact residual linear transform $R = A M^{-1}$ over $\mathbb{F}_2$ and
//!    synthesizes $R$ via [`synthesize_linear_cnot_best`].
//! 4. Emits trailing `x` gates for `poly.flip_mask`.

use crate::ir::operation::Operation;
use crate::ir::parameter::ParameterExpr;
use crate::ir::wire::QubitId;
use crate::optimizer::nonlocal::cnot_pmh::{
    invert_gf2_matrix, mat_mul_gf2, synthesize_linear_cnot_best,
};
use crate::optimizer::nonlocal::phase_poly::{
    normalize_rz_angle_with_phase, PhasePolynomial, DEFAULT_PHASE_POLY_ANGLE_TOLERANCE,
    MAX_PHASE_POLY_QUBITS,
};
use crate::optimizer::nonlocal::NonLocalError;

struct GraySynthState {
    num_qubits: usize,
    /// Running parity matrix $M$: row `i` is the input parity currently residing on wire `i`.
    parity_m: Vec<u64>,
    /// Active parity terms in the current wire basis (`mask == 0` marks emitted).
    term_masks: Vec<u64>,
    term_angles: Vec<f64>,
    ops: Vec<Operation>,
    qubits: Vec<QubitId>,
    phase_shift: f64,
    angle_tol: f64,
}

impl GraySynthState {
    fn emit_cx(&mut self, ctrl: usize, targ: usize) {
        debug_assert_ne!(ctrl, targ);
        self.parity_m[targ] ^= self.parity_m[ctrl];
        let targ_bit = 1u64 << targ;
        let ctrl_bit = 1u64 << ctrl;
        for m in &mut self.term_masks {
            if (*m & targ_bit) != 0 {
                *m ^= ctrl_bit;
            }
        }
        self.ops.push(Operation::Gate {
            gate_name: "cx".to_string(),
            qubits: vec![self.qubits[ctrl], self.qubits[targ]],
            parameters: Vec::new(),
        });
    }

    fn emit_term_if_weight_one(&mut self, idx: usize) -> bool {
        let mask = self.term_masks[idx];
        if mask.count_ones() != 1 {
            return false;
        }
        let wire = mask.trailing_zeros() as usize;
        let raw_angle = self.term_angles[idx];
        let (norm, shift) = normalize_rz_angle_with_phase(raw_angle, self.angle_tol);
        self.phase_shift += shift;
        if let Some(angle) = norm {
            self.ops.push(Operation::Gate {
                gate_name: "rz".to_string(),
                qubits: vec![self.qubits[wire]],
                parameters: vec![ParameterExpr::constant(angle)],
            });
        }
        self.term_masks[idx] = 0;
        true
    }

    fn flush_weight_ones(&mut self, indices: &mut Vec<usize>) {
        let mut i = 0;
        while i < indices.len() {
            let idx = indices[i];
            if self.term_masks[idx] == 0 || self.emit_term_if_weight_one(idx) {
                indices.swap_remove(i);
            } else {
                i += 1;
            }
        }
    }

    fn collapse_direct(&mut self, indices: &mut Vec<usize>, preferred_target: Option<usize>) {
        self.flush_weight_ones(indices);
        while let Some(idx) = indices.pop() {
            if self.term_masks[idx] == 0 {
                continue;
            }
            if self.emit_term_if_weight_one(idx) {
                continue;
            }
            let mask = self.term_masks[idx];
            let target = match preferred_target {
                Some(t) if ((mask >> t) & 1) != 0 => t,
                _ => mask.trailing_zeros() as usize,
            };
            let mut rem = mask & !(1u64 << target);
            while rem != 0 {
                let c = rem.trailing_zeros() as usize;
                self.emit_cx(c, target);
                rem &= rem - 1;
            }
            let _ = self.emit_term_if_weight_one(idx);
            self.flush_weight_ones(indices);
        }
    }

    fn recurse(&mut self, mut indices: Vec<usize>, candidate_bits: u64, target: Option<usize>) {
        loop {
            self.flush_weight_ones(&mut indices);
            if indices.is_empty() {
                return;
            }

            // If a target qubit is established, collapse any bit that is 1 in ALL active terms
            // of this subset onto `t` (simultaneously reducing Hamming weight of the whole block).
            let mut collapsed_any = false;
            if let Some(t) = target {
                let mut common = !0u64;
                for &idx in &indices {
                    common &= self.term_masks[idx];
                }
                if ((common >> t) & 1) != 0 {
                    let mut extra = common & !(1u64 << t);
                    while extra != 0 {
                        let c = extra.trailing_zeros() as usize;
                        if c < self.num_qubits {
                            self.emit_cx(c, t);
                            collapsed_any = true;
                        }
                        extra &= extra - 1;
                    }
                }
            }
            if collapsed_any {
                continue;
            }
            break;
        }

        if candidate_bits == 0 {
            self.collapse_direct(&mut indices, target);
            return;
        }

        // Choose pivot bit in `candidate_bits` maximizing max(count_0, count_1),
        // tie-breaking deterministically on lowest qubit index.
        let mut best_bit: Option<(usize, usize, usize)> = None;
        let mut bits = candidate_bits;
        while bits != 0 {
            let b = bits.trailing_zeros() as usize;
            bits &= bits - 1;
            if b >= self.num_qubits {
                continue;
            }
            let bit_mask = 1u64 << b;
            let mut c1 = 0usize;
            for &idx in &indices {
                if (self.term_masks[idx] & bit_mask) != 0 {
                    c1 += 1;
                }
            }
            let c0 = indices.len() - c1;
            let score = c0.max(c1);
            let take = match best_bit {
                None => true,
                Some((_, best_score, best_b)) => (score, best_b) > (best_score, b),
            };
            if take {
                best_bit = Some((b, score, b));
            }
        }

        let Some((pivot_bit, _, _)) = best_bit else {
            self.collapse_direct(&mut indices, target);
            return;
        };

        let next_candidates = candidate_bits & !(1u64 << pivot_bit);
        let pivot_mask = 1u64 << pivot_bit;

        let mut s0 = Vec::new();
        let mut s1 = Vec::new();
        for &idx in &indices {
            if (self.term_masks[idx] & pivot_mask) != 0 {
                s1.push(idx);
            } else {
                s0.push(idx);
            }
        }

        // Recurse deterministically on s1 (setting target if none established) then s0.
        if !s1.is_empty() {
            let t1 = target.or(Some(pivot_bit));
            self.recurse(s1, next_candidates, t1);
        }
        if !s0.is_empty() {
            self.recurse(s0, next_candidates, target);
        }
    }
}

/// Synthesizes an affine [`PhasePolynomial`] into `{cx, rz, x}` operations plus exact
/// scalar `global_phase` using Amy–Azimzadeh–Mosca `GraySynth` + `PMH` linear synthesis.
pub fn synthesize_phase_polynomial(
    poly: &PhasePolynomial,
    qubits: &[QubitId],
) -> Result<(Vec<Operation>, f64), NonLocalError> {
    let k = poly.num_qubits;
    if k > MAX_PHASE_POLY_QUBITS {
        return Err(NonLocalError::SliceTooWide {
            count: k,
            max: MAX_PHASE_POLY_QUBITS,
        });
    }
    if qubits.len() != k {
        return Err(NonLocalError::QubitWidthMismatch {
            expected: k,
            actual: qubits.len(),
        });
    }

    // Fast path: pure linear CNOT (+ optional X flips) with zero phase terms.
    if poly.terms.is_empty() {
        let cxs = synthesize_linear_cnot_best(&poly.parity_matrix, k)?;
        let mut ops = Vec::with_capacity(cxs.len() + poly.flip_mask.count_ones() as usize);
        for (c, t) in cxs {
            ops.push(Operation::Gate {
                gate_name: "cx".to_string(),
                qubits: vec![qubits[c], qubits[t]],
                parameters: Vec::new(),
            });
        }
        for (i, &q) in qubits.iter().enumerate() {
            if ((poly.flip_mask >> i) & 1) == 1 {
                ops.push(Operation::Gate {
                    gate_name: "x".to_string(),
                    qubits: vec![q],
                    parameters: Vec::new(),
                });
            }
        }
        return Ok((ops, poly.global_phase));
    }

    let mut term_masks = Vec::with_capacity(poly.terms.len());
    let mut term_angles = Vec::with_capacity(poly.terms.len());
    for (&mask, &angle) in &poly.terms {
        if mask != 0 && angle.abs() > DEFAULT_PHASE_POLY_ANGLE_TOLERANCE {
            term_masks.push(mask);
            term_angles.push(angle);
        }
    }

    let mut state = GraySynthState {
        num_qubits: k,
        parity_m: (0..k).map(|i| 1u64 << i).collect(),
        term_masks,
        term_angles,
        ops: Vec::new(),
        qubits: qubits.to_vec(),
        phase_shift: 0.0,
        angle_tol: DEFAULT_PHASE_POLY_ANGLE_TOLERANCE,
    };

    let all_bits = if k == 64 { u64::MAX } else { (1u64 << k) - 1 };
    let all_indices: Vec<usize> = (0..state.term_masks.len()).collect();
    state.recurse(all_indices, all_bits, None);

    // Exact residual linear transform: R = A * M^{-1} so that R * M = A.
    let m_inv = invert_gf2_matrix(&state.parity_m)?;
    let residual_r = mat_mul_gf2(&poly.parity_matrix, &m_inv);
    let residual_cxs = synthesize_linear_cnot_best(&residual_r, k)?;

    for (c, t) in residual_cxs {
        state.ops.push(Operation::Gate {
            gate_name: "cx".to_string(),
            qubits: vec![qubits[c], qubits[t]],
            parameters: Vec::new(),
        });
    }

    // Final affine bit-flips b.
    for (i, &q) in qubits.iter().enumerate() {
        if ((poly.flip_mask >> i) & 1) == 1 {
            state.ops.push(Operation::Gate {
                gate_name: "x".to_string(),
                qubits: vec![q],
                parameters: Vec::new(),
            });
        }
    }

    let two_pi = 2.0 * std::f64::consts::PI;
    let pi = std::f64::consts::PI;
    let mut final_phase = (poly.global_phase + state.phase_shift + pi).rem_euclid(two_pi) - pi;
    if final_phase <= -pi {
        final_phase += two_pi;
    }
    if final_phase == 0.0 {
        final_phase = 0.0;
    }

    Ok((state.ops, final_phase))
}
