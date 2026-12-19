//! Patel–Markov–Hayes (`PMH`) linear-reversible CNOT synthesis over $\mathbb{F}_2$
//! (`ADR-0011`, `V4-S04.P105`).
//!
//! Uses Phase 104's row-matrix convention:
//! - `target_matrix[i]` is row $i$ of $R \in GL(k, \mathbb{F}_2)$ (bit $j$ = $R_{i,j}$).
//! - Executing `CX(control, target)` updates `row[target] ^= row[control]`.
//!
//! Because every `CX` is self-inverse, if row-reduction applies $E_L \cdots E_1 R = I_k$,
//! executing the recorded `(control, target)` pairs in **reverse order** ($E_L, \dots, E_1$)
//! transforms $I_k \mapsto R$ identically.

use std::collections::HashMap;

use crate::optimizer::nonlocal::phase_poly::MAX_PHASE_POLY_QUBITS;
use crate::optimizer::nonlocal::NonLocalError;

/// Multiplies two $k \times k$ $\mathbb{F}_2$ row matrices: returns $A \cdot B$.
pub fn mat_mul_gf2(a: &[u64], b: &[u64]) -> Vec<u64> {
    let k = a.len();
    debug_assert_eq!(k, b.len());
    let mut out = vec![0u64; k];
    for (i, out_row) in out.iter_mut().enumerate() {
        let mut r = a[i];
        let mut acc = 0u64;
        while r != 0 {
            let l = r.trailing_zeros() as usize;
            acc ^= b[l];
            r &= r - 1;
        }
        *out_row = acc;
    }
    out
}

/// Computes the exact inverse $M^{-1}$ of an invertible $k \times k$ $\mathbb{F}_2$ row matrix.
pub fn invert_gf2_matrix(matrix: &[u64]) -> Result<Vec<u64>, NonLocalError> {
    let k = matrix.len();
    if k > MAX_PHASE_POLY_QUBITS {
        return Err(NonLocalError::SliceTooWide {
            count: k,
            max: MAX_PHASE_POLY_QUBITS,
        });
    }
    let mut mat = matrix.to_vec();
    let mut inv: Vec<u64> = (0..k).map(|i| 1u64 << i).collect();

    for col in 0..k {
        let bit = 1u64 << col;
        let Some(pivot) = (col..k).find(|&r| (mat[r] & bit) != 0) else {
            return Err(NonLocalError::SingularParityMatrix { num_qubits: k });
        };
        if pivot != col {
            mat.swap(col, pivot);
            inv.swap(col, pivot);
        }
        let pivot_mat = mat[col];
        let pivot_inv = inv[col];
        for r in 0..k {
            if r != col && (mat[r] & bit) != 0 {
                mat[r] ^= pivot_mat;
                inv[r] ^= pivot_inv;
            }
        }
    }
    Ok(inv)
}

/// Forward-simulates a `(control, target)` CNOT sequence starting from $I_k$.
pub fn simulate_cnot_matrix(cxs: &[(usize, usize)], num_qubits: usize) -> Vec<u64> {
    let mut mat: Vec<u64> = (0..num_qubits).map(|i| 1u64 << i).collect();
    for &(c, t) in cxs {
        mat[t] ^= mat[c];
    }
    mat
}

/// Performs lower-triangular PMH section reduction on `mat` in place, appending recorded
/// `(control, target)` row ops. If `reversed` is `true`, rows and columns are addressed
/// in reversed order (`k - 1 - idx`), enabling pure row-op upper-triangular elimination.
fn pmh_reduce_lower(
    mat: &mut [u64],
    num_qubits: usize,
    block_size: usize,
    reversed: bool,
    ops: &mut Vec<(usize, usize)>,
) -> Result<(), NonLocalError> {
    let m = block_size.max(1).min(num_qubits.max(1));
    let mut sec_start = 0usize;

    let map_idx = |i: usize| -> usize {
        if reversed {
            num_qubits - 1 - i
        } else {
            i
        }
    };

    let get_slice = |row: u64, start: usize, end: usize| -> u64 {
        let mut pat = 0u64;
        for c in start..end {
            let real_c = if reversed { num_qubits - 1 - c } else { c };
            if ((row >> real_c) & 1) != 0 {
                pat |= 1u64 << (c - start);
            }
        }
        pat
    };

    while sec_start < num_qubits {
        let sec_end = (sec_start + m).min(num_qubits);

        // 1. Sub-row deduplication across rows [sec_start, num_qubits).
        let mut patterns: HashMap<u64, usize> = HashMap::new();
        for r in sec_start..num_qubits {
            let real_r = map_idx(r);
            let pat = get_slice(mat[real_r], sec_start, sec_end);
            if pat == 0 {
                continue;
            }
            if let Some(&first_r) = patterns.get(&pat) {
                let real_first = map_idx(first_r);
                mat[real_r] ^= mat[real_first];
                ops.push((real_first, real_r));
            } else {
                patterns.insert(pat, r);
            }
        }

        // 2. Column elimination within the section (using 1-CNOT pivot addition instead of 3-CNOT swap).
        for col in sec_start..sec_end {
            let real_col = map_idx(col);
            let bit = 1u64 << real_col;

            if (mat[real_col] & bit) == 0 {
                let Some(pivot) = ((col + 1)..num_qubits).find(|&r| (mat[map_idx(r)] & bit) != 0)
                else {
                    return Err(NonLocalError::SingularParityMatrix { num_qubits });
                };
                let real_pivot = map_idx(pivot);
                mat[real_col] ^= mat[real_pivot];
                ops.push((real_pivot, real_col));
            }

            let pivot_row = mat[real_col];
            for r in (col + 1)..num_qubits {
                let real_r = map_idx(r);
                if (mat[real_r] & bit) != 0 {
                    mat[real_r] ^= pivot_row;
                    ops.push((real_col, real_r));
                }
            }
        }

        sec_start = sec_end;
    }

    Ok(())
}

/// Synthesizes an invertible $\mathbb{F}_2$ parity matrix `target_matrix` into an ordered
/// sequence of `(control, target)` CNOT gates using the Patel–Markov–Hayes (`PMH`) algorithm
/// with section width `block_size`.
///
/// Fails closed if `target_matrix` is singular, wider than `MAX_PHASE_POLY_QUBITS`, or if the
/// internal forward verification fails.
pub fn synthesize_linear_cnot_pmh(
    target_matrix: &[u64],
    num_qubits: usize,
    block_size: usize,
) -> Result<Vec<(usize, usize)>, NonLocalError> {
    if num_qubits > MAX_PHASE_POLY_QUBITS {
        return Err(NonLocalError::SliceTooWide {
            count: num_qubits,
            max: MAX_PHASE_POLY_QUBITS,
        });
    }
    if target_matrix.len() != num_qubits {
        return Err(NonLocalError::QubitWidthMismatch {
            expected: num_qubits,
            actual: target_matrix.len(),
        });
    }
    if num_qubits == 0 {
        return Ok(Vec::new());
    }

    // Fast path: identity matrix requires 0 CNOT gates.
    let is_identity = target_matrix
        .iter()
        .enumerate()
        .all(|(i, &row)| row == (1u64 << i));
    if is_identity {
        return Ok(Vec::new());
    }

    let mut mat = target_matrix.to_vec();
    let mut ops = Vec::new();
    let m = block_size.max(1);

    // Phase 1: reduce lower triangle to upper triangular with 1s on diagonal.
    pmh_reduce_lower(&mut mat, num_qubits, m, false, &mut ops)?;
    // Phase 2: reduce upper triangle to identity using reversed row/column indexing.
    pmh_reduce_lower(&mut mat, num_qubits, m, true, &mut ops)?;

    // Reverse self-inverse row operations so forward execution maps I -> target_matrix.
    ops.reverse();

    // Fail-closed algebraic postcondition check.
    let check = simulate_cnot_matrix(&ops, num_qubits);
    if check != target_matrix {
        return Err(NonLocalError::SingularParityMatrix { num_qubits });
    }

    Ok(ops)
}

/// Evaluates candidate PMH block sizes $m \in \{1, \dots, \max(1, \lceil \log_2 k \rceil)\}$
/// (on both $R$ reversed and $R^{-1}$ forward) and returns the deterministic minimum-CNOT
/// synthesis (tie-breaking on `(cx_count, m)`).
pub fn synthesize_linear_cnot_best(
    target_matrix: &[u64],
    num_qubits: usize,
) -> Result<Vec<(usize, usize)>, NonLocalError> {
    if num_qubits > MAX_PHASE_POLY_QUBITS {
        return Err(NonLocalError::SliceTooWide {
            count: num_qubits,
            max: MAX_PHASE_POLY_QUBITS,
        });
    }
    if target_matrix.len() != num_qubits {
        return Err(NonLocalError::QubitWidthMismatch {
            expected: num_qubits,
            actual: target_matrix.len(),
        });
    }
    if num_qubits == 0 {
        return Ok(Vec::new());
    }

    let is_identity = target_matrix
        .iter()
        .enumerate()
        .all(|(i, &row)| row == (1u64 << i));
    if is_identity {
        return Ok(Vec::new());
    }

    let max_m = if num_qubits <= 2 {
        1
    } else {
        (num_qubits as f64).log2().ceil().max(1.0) as usize
    }
    .min(6);

    type CnotCandidate = (usize, usize, Vec<(usize, usize)>);
    let mut best: Option<CnotCandidate> = None;

    for m in 1..=max_m {
        let ops = synthesize_linear_cnot_pmh(target_matrix, num_qubits, m)?;
        let take = match &best {
            None => true,
            Some((best_len, best_m, _)) => (ops.len(), m) < (*best_len, *best_m),
        };
        if take {
            best = Some((ops.len(), m, ops));
        }
    }

    // Also try reducing A^{-1} directly (whose un-reversed sequence left-multiplies I -> A).
    if let Ok(inv) = invert_gf2_matrix(target_matrix) {
        for m in 1..=max_m {
            let mut mat = inv.clone();
            let mut ops = Vec::new();
            if pmh_reduce_lower(&mut mat, num_qubits, m, false, &mut ops).is_ok()
                && pmh_reduce_lower(&mut mat, num_qubits, m, true, &mut ops).is_ok()
                && simulate_cnot_matrix(&ops, num_qubits) == target_matrix
            {
                let take = match &best {
                    None => true,
                    Some((best_len, best_m, _)) => (ops.len(), m) < (*best_len, *best_m),
                };
                if take {
                    best = Some((ops.len(), m, ops));
                }
            }
        }
    }

    Ok(best.expect("at least m=1 synthesis succeeded").2)
}
