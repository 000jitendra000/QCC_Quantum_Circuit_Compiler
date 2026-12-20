//! Deterministic pure-safe-Rust `O(k^3)` Kuhn–Munkres (Hungarian) minimum-cost assignment solver.
//!
//! Supports both:
//! - [`solve_hungarian`]: exact fixed-point `i64` arithmetic (internally promoted to `i128`
//!   so there is zero floating-point dual drift and zero `i64` overflow for any finite input).
//! - [`solve_hungarian_f64`]: floating-point costs supporting `f64::INFINITY` forbidden edges
//!   with fail-closed rejection of `NaN`, `-INFINITY`, and infeasible rows.

use crate::routing::modular::ModularRoutingError;

/// Solves minimum-cost rectangular assignment (`rows <= cols`) in exact fixed-point arithmetic.
///
/// Uses `i128` dual potentials internally so every `i64` input value (including `i64::MIN` and
/// `i64::MAX`) is handled without overflow or floating-point drift.
///
/// Returns `assignment` of length `rows` where `assignment[r]` is the assigned column index
/// in `0..cols` (all assigned columns are distinct).
///
/// # Errors
/// - Returns [`ModularRoutingError::InvalidCostMatrix`] if `rows == 0`, `cols == 0`,
///   `rows > cols`, or `cost_matrix.len() != rows * cols`.
pub fn solve_hungarian(
    cost_matrix: &[i64],
    rows: usize,
    cols: usize,
) -> Result<Vec<usize>, ModularRoutingError> {
    if rows == 0 || cols == 0 {
        return Err(ModularRoutingError::InvalidCostMatrix {
            reason: format!("cost matrix dimensions must be >= 1, got {rows}x{cols}"),
        });
    }
    if rows > cols {
        return Err(ModularRoutingError::InvalidCostMatrix {
            reason: format!("Hungarian solver requires rows <= cols, got {rows}x{cols}"),
        });
    }
    let expected_len =
        rows.checked_mul(cols)
            .ok_or_else(|| ModularRoutingError::InvalidCostMatrix {
                reason: format!("cost matrix dimensions {rows}x{cols} overflow usize"),
            })?;
    if cost_matrix.len() != expected_len {
        return Err(ModularRoutingError::InvalidCostMatrix {
            reason: format!(
                "cost matrix length {} does not match {rows}x{cols} = {expected_len}",
                cost_matrix.len()
            ),
        });
    }

    const INF: i128 = i128::MAX / 4;
    let mut u = vec![0_i128; rows + 1];
    let mut v = vec![0_i128; cols + 1];
    let mut p = vec![0_usize; cols + 1];
    let mut way = vec![0_usize; cols + 1];

    for i in 1..=rows {
        p[0] = i;
        let mut j0 = 0_usize;
        let mut minv = vec![INF; cols + 1];
        let mut used = vec![false; cols + 1];

        loop {
            used[j0] = true;
            let i0 = p[j0];
            let mut delta = INF;
            let mut j1 = 0_usize;
            let row_offset = (i0 - 1) * cols;

            for j in 1..=cols {
                if !used[j] {
                    let cur = (cost_matrix[row_offset + (j - 1)] as i128) - u[i0] - v[j];
                    if cur < minv[j] {
                        minv[j] = cur;
                        way[j] = j0;
                    }
                    if minv[j] < delta {
                        delta = minv[j];
                        j1 = j;
                    }
                }
            }

            if j1 == 0 || delta == INF {
                return Err(ModularRoutingError::InfeasibleAssignment { row: i - 1 });
            }

            for j in 0..=cols {
                if used[j] {
                    u[p[j]] += delta;
                    v[j] -= delta;
                } else {
                    minv[j] -= delta;
                }
            }

            j0 = j1;
            if p[j0] == 0 {
                break;
            }
        }

        loop {
            let j1 = way[j0];
            p[j0] = p[j1];
            j0 = j1;
            if j0 == 0 {
                break;
            }
        }
    }

    let mut assignment = vec![0_usize; rows];
    for (j, &row_1based) in p.iter().enumerate().skip(1) {
        if row_1based > 0 {
            assignment[row_1based - 1] = j - 1;
        }
    }
    Ok(assignment)
}

/// Solves minimum-cost rectangular assignment (`rows <= cols`) over `f64` costs where
/// [`f64::INFINITY`] marks forbidden edges.
///
/// # Errors
/// - Returns [`ModularRoutingError::InvalidCostMatrix`] if `rows == 0`, `cols == 0`,
///   `rows > cols`, length mismatches, or any entry is `NaN` or `-INFINITY`.
/// - Returns [`ModularRoutingError::InfeasibleAssignment`] if no finite-cost matching exists
///   covering all rows.
pub fn solve_hungarian_f64(
    cost_matrix: &[f64],
    rows: usize,
    cols: usize,
) -> Result<Vec<usize>, ModularRoutingError> {
    if rows == 0 || cols == 0 {
        return Err(ModularRoutingError::InvalidCostMatrix {
            reason: format!("cost matrix dimensions must be >= 1, got {rows}x{cols}"),
        });
    }
    if rows > cols {
        return Err(ModularRoutingError::InvalidCostMatrix {
            reason: format!("Hungarian solver requires rows <= cols, got {rows}x{cols}"),
        });
    }
    let expected_len =
        rows.checked_mul(cols)
            .ok_or_else(|| ModularRoutingError::InvalidCostMatrix {
                reason: format!("cost matrix dimensions {rows}x{cols} overflow usize"),
            })?;
    if cost_matrix.len() != expected_len {
        return Err(ModularRoutingError::InvalidCostMatrix {
            reason: format!(
                "cost matrix length {} does not match {rows}x{cols} = {expected_len}",
                cost_matrix.len()
            ),
        });
    }

    for (idx, &val) in cost_matrix.iter().enumerate() {
        if val.is_nan() || val == f64::NEG_INFINITY {
            return Err(ModularRoutingError::InvalidCostMatrix {
                reason: format!(
                    "cost matrix entry ({}, {}) has invalid value {val}",
                    idx / cols,
                    idx % cols
                ),
            });
        }
    }

    let mut u = vec![0.0_f64; rows + 1];
    let mut v = vec![0.0_f64; cols + 1];
    let mut p = vec![0_usize; cols + 1];
    let mut way = vec![0_usize; cols + 1];

    for i in 1..=rows {
        p[0] = i;
        let mut j0 = 0_usize;
        let mut minv = vec![f64::INFINITY; cols + 1];
        let mut used = vec![false; cols + 1];

        loop {
            used[j0] = true;
            let i0 = p[j0];
            let mut delta = f64::INFINITY;
            let mut j1 = 0_usize;
            let row_offset = (i0 - 1) * cols;

            for j in 1..=cols {
                if !used[j] {
                    let c = cost_matrix[row_offset + (j - 1)];
                    if c.is_finite() {
                        let cur = c - u[i0] - v[j];
                        if cur < minv[j] {
                            minv[j] = cur;
                            way[j] = j0;
                        }
                    }
                    if minv[j] < delta {
                        delta = minv[j];
                        j1 = j;
                    }
                }
            }

            if j1 == 0 || !delta.is_finite() {
                return Err(ModularRoutingError::InfeasibleAssignment { row: i - 1 });
            }

            for j in 0..=cols {
                if used[j] {
                    u[p[j]] += delta;
                    v[j] -= delta;
                } else {
                    minv[j] -= delta;
                }
            }

            j0 = j1;
            if p[j0] == 0 {
                break;
            }
        }

        loop {
            let j1 = way[j0];
            p[j0] = p[j1];
            j0 = j1;
            if j0 == 0 {
                break;
            }
        }
    }

    let mut assignment = vec![0_usize; rows];
    for (j, &row_1based) in p.iter().enumerate().skip(1) {
        if row_1based > 0 {
            assignment[row_1based - 1] = j - 1;
        }
    }
    for (r, &c) in assignment.iter().enumerate() {
        if !cost_matrix[r * cols + c].is_finite() {
            return Err(ModularRoutingError::InfeasibleAssignment { row: r });
        }
    }
    Ok(assignment)
}
