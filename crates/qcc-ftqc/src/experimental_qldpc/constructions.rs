//! Deterministic benchmark CSS & qLDPC code constructors (`ADR-0015`, `V4-S08.P132.T03`).
//!
//! Includes Steane `[[7,1,3]]`, planar surface `[[9,1,3]]`, general hypergraph product,
//! general bivariate-bicycle cyclic-shift codes, and Bravyi et al. (2024) `[[72,12,6]]` and
//! `[[144,12,12]]` (Gross) codes.

use crate::error::FtqcError;
use crate::experimental_qldpc::css::{BinaryMatrix, CssCode};

/// Steane `[[7, 1, 3]]` color/CSS code built from the classical Hamming `[7, 4, 3]` matrix.
pub fn steane_7_1_3() -> Result<CssCode, FtqcError> {
    let rows = vec![
        vec![1, 0, 1, 0, 1, 0, 1],
        vec![0, 1, 1, 0, 0, 1, 1],
        vec![0, 0, 0, 1, 1, 1, 1],
    ];
    let h = BinaryMatrix::from_rows(&rows)?;
    CssCode::new("steane_7_1_3", h.clone(), h, Some(3))
}

/// Unrotated planar surface code `[[9, 1, 3]]` (3x3 data grid).
pub fn planar_surface_9_1_3() -> Result<CssCode, FtqcError> {
    // Qubits 0..9 in row-major 3x3 layout:
    //   0 1 2
    //   3 4 5
    //   6 7 8
    // 4 X-stabilizers (plaquettes/columns) and 4 Z-stabilizers orthogonal to all X-stabilizers.
    let hx_rows = vec![
        vec![1, 1, 0, 1, 1, 0, 0, 0, 0], // top-left 2x2
        vec![0, 0, 0, 0, 1, 1, 0, 1, 1], // bottom-right 2x2
        vec![0, 1, 1, 0, 0, 0, 0, 0, 0], // top-right boundary weight-2
        vec![0, 0, 0, 0, 0, 0, 1, 1, 0], // bottom-left boundary weight-2
    ];
    let hz_rows = vec![
        vec![0, 1, 1, 0, 1, 1, 0, 0, 0], // top-right 2x2
        vec![0, 0, 0, 1, 1, 0, 1, 1, 0], // bottom-left 2x2
        vec![1, 0, 0, 1, 0, 0, 0, 0, 0], // left-top boundary weight-2
        vec![0, 0, 0, 0, 0, 1, 0, 0, 1], // right-bottom boundary weight-2
    ];
    let hx = BinaryMatrix::from_rows(&hx_rows)?;
    let hz = BinaryMatrix::from_rows(&hz_rows)?;
    CssCode::new("planar_surface_9_1_3", hx, hz, Some(3))
}

/// Classical repetition-code parity-check matrix `((n - 1) x n)`.
pub fn repetition_parity_check(n: usize) -> Result<BinaryMatrix, FtqcError> {
    if n < 2 {
        return Err(FtqcError::LatticeSurgeryError(format!(
            "repetition code requires n >= 2 (got {n})"
        )));
    }
    let mut m = BinaryMatrix::zeros(n - 1, n);
    for r in 0..(n - 1) {
        m.set(r, r, true);
        m.set(r, r + 1, true);
    }
    Ok(m)
}

/// Tillich–Zémor hypergraph-product CSS code from classical parity-check matrices `h1, h2`.
///
/// - `H_X = [ H_1 ⊗ I_{n_2}  |  I_{r_1} ⊗ H_2^T ]`
/// - `H_Z = [ I_{n_1} ⊗ H_2  |  H_1^T ⊗ I_{r_2} ]`
///
/// Total physical qubits: `n = n_1 * n_2 + r_1 * r_2`.
/// Leaves `known_distance = None` unless analytically supplied later (Explicit Unknown).
pub fn hypergraph_product(
    name: impl Into<String>,
    h1: &BinaryMatrix,
    h2: &BinaryMatrix,
) -> Result<CssCode, FtqcError> {
    let (r1, n1) = (h1.rows, h1.cols);
    let (r2, n2) = (h2.rows, h2.cols);
    if r1 == 0 || n1 == 0 || r2 == 0 || n2 == 0 {
        return Err(FtqcError::LatticeSurgeryError(
            "hypergraph_product matrices must be non-empty".to_string(),
        ));
    }

    let n_left = n1 * n2;
    let n_right = r1 * r2;
    let total_n = n_left + n_right;

    // H_X has `r1 * n2` rows.
    let mut hx = BinaryMatrix::zeros(r1 * n2, total_n);
    for i in 0..r1 {
        for j in 0..n2 {
            let row = i * n2 + j;
            // Left block: H_1[i, a] * I_{n2}[j, j] -> col a * n2 + j
            for a in 0..n1 {
                if h1.get(i, a) {
                    hx.set(row, a * n2 + j, true);
                }
            }
            // Right block: I_{r1}[i, i] * H_2^T[j, b] (= H_2[b, j]) -> col n_left + i * r2 + b
            for b in 0..r2 {
                if h2.get(b, j) {
                    hx.set(row, n_left + i * r2 + b, true);
                }
            }
        }
    }

    // H_Z has `n1 * r2` rows.
    let mut hz = BinaryMatrix::zeros(n1 * r2, total_n);
    for a in 0..n1 {
        for b in 0..r2 {
            let row = a * r2 + b;
            // Left block: I_{n1}[a, a] * H_2[b, j] -> col a * n2 + j
            for j in 0..n2 {
                if h2.get(b, j) {
                    hz.set(row, a * n2 + j, true);
                }
            }
            // Right block: H_1^T[a, i] (= H_1[i, a]) * I_{r2}[b, b] -> col n_left + i * r2 + b
            for i in 0..r1 {
                if h1.get(i, a) {
                    hz.set(row, n_left + i * r2 + b, true);
                }
            }
        }
    }

    CssCode::new(name, hx, hz, None)
}

/// Builds the `(l*m) x (l*m)` cyclic-shift sum matrix `sum_{(px, py) in terms} x^{px} y^{py}`
/// over `GF(2)`, where `x = S_l ⊗ I_m` and `y = I_l ⊗ S_m`.
fn build_bb_block(l: usize, m: usize, terms: &[(usize, usize)]) -> Result<BinaryMatrix, FtqcError> {
    let dim = l * m;
    let mut mat = BinaryMatrix::zeros(dim, dim);
    for &(px, py) in terms {
        if px >= l || py >= m {
            return Err(FtqcError::LatticeSurgeryError(format!(
                "bivariate bicycle term ({px}, {py}) out of bounds for (l={l}, m={m})"
            )));
        }
        for i in 0..l {
            let ni = (i + px) % l;
            for j in 0..m {
                let nj = (j + py) % m;
                let row = i * m + j;
                let col = ni * m + nj;
                mat.xor_entry(row, col, true);
            }
        }
    }
    Ok(mat)
}

/// Constructs a Bravyi et al. (2024) Bivariate Bicycle (`BB`) qLDPC code:
/// - `H_X = [ A | B ]`
/// - `H_Z = [ B^T | A^T ]`
///
/// Total physical qubits: `n = 2 * l * m`.
pub fn bivariate_bicycle_code(
    name: impl Into<String>,
    l: usize,
    m: usize,
    a_terms: &[(usize, usize)],
    b_terms: &[(usize, usize)],
    known_distance: Option<usize>,
) -> Result<CssCode, FtqcError> {
    if l < 2 || m < 2 {
        return Err(FtqcError::LatticeSurgeryError(format!(
            "bivariate bicycle code requires l >= 2 and m >= 2 (got l={l}, m={m})"
        )));
    }
    if a_terms.is_empty() || b_terms.is_empty() {
        return Err(FtqcError::LatticeSurgeryError(
            "bivariate bicycle code requires non-empty a_terms and b_terms".to_string(),
        ));
    }

    let dim = l * m;
    let a = build_bb_block(l, m, a_terms)?;
    let b = build_bb_block(l, m, b_terms)?;
    let at = a.transpose();
    let bt = b.transpose();

    let mut hx = BinaryMatrix::zeros(dim, 2 * dim);
    let mut hz = BinaryMatrix::zeros(dim, 2 * dim);
    for r in 0..dim {
        for c in 0..dim {
            if a.get(r, c) {
                hx.set(r, c, true);
            }
            if b.get(r, c) {
                hx.set(r, dim + c, true);
            }
            if bt.get(r, c) {
                hz.set(r, c, true);
            }
            if at.get(r, c) {
                hz.set(r, dim + c, true);
            }
        }
    }

    CssCode::new(name, hx, hz, known_distance)
}

/// Bravyi et al. (2024) Bivariate Bicycle `[[72, 12, 6]]` code:
/// `l = 6, m = 6, A = x^3 + y + y^2, B = y^3 + x + x^2`.
pub fn bb_72_12_6() -> Result<CssCode, FtqcError> {
    bivariate_bicycle_code(
        "bb_72_12_6",
        6,
        6,
        &[(3, 0), (0, 1), (0, 2)],
        &[(0, 3), (1, 0), (2, 0)],
        Some(6),
    )
}

/// Bravyi et al. (2024) Gross Bivariate Bicycle `[[144, 12, 12]]` code:
/// `l = 12, m = 6, A = x^3 + y + y^2, B = y^3 + x + x^2`.
pub fn bb_144_12_12_gross() -> Result<CssCode, FtqcError> {
    bivariate_bicycle_code(
        "bb_144_12_12_gross",
        12,
        6,
        &[(3, 0), (0, 1), (0, 2)],
        &[(0, 3), (1, 0), (2, 0)],
        Some(12),
    )
}
