//! Exact bit-packed GF(2) binary matrices and CSS code orthogonality verifier
//! (`H_X H_Z^T == 0 mod 2`, `ADR-0015`, `V4-S08.P132.T02`).
//!
//! Strictly deterministic, zero external crates, zero `unsafe`.

use serde::{Deserialize, Serialize};

use crate::error::FtqcError;

/// Row-major bit-packed binary matrix over `GF(2)`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BinaryMatrix {
    /// Number of rows (parity checks).
    pub rows: usize,
    /// Number of columns (physical qubits).
    pub cols: usize,
    /// Number of `u64` words storing each row (`cols.div_ceil(64)`).
    pub words_per_row: usize,
    /// Packed bits (`row * words_per_row + col / 64`, bit `col % 64`).
    pub data: Vec<u64>,
}

impl BinaryMatrix {
    /// Allocates an all-zero `rows x cols` binary matrix.
    pub fn zeros(rows: usize, cols: usize) -> Self {
        let words_per_row = cols.div_ceil(64);
        Self {
            rows,
            cols,
            words_per_row,
            data: vec![0u64; rows.saturating_mul(words_per_row)],
        }
    }

    /// Constructs a `BinaryMatrix` from explicit `0`/`1` rows (fail-closed on ragged rows
    /// or values outside `{0, 1}`).
    pub fn from_rows(rows_data: &[Vec<u8>]) -> Result<Self, FtqcError> {
        let rows = rows_data.len();
        if rows == 0 {
            return Err(FtqcError::LatticeSurgeryError(
                "BinaryMatrix requires at least 1 row".to_string(),
            ));
        }
        let cols = rows_data[0].len();
        if cols == 0 {
            return Err(FtqcError::LatticeSurgeryError(
                "BinaryMatrix requires at least 1 column".to_string(),
            ));
        }
        let mut mat = Self::zeros(rows, cols);
        for (r, row) in rows_data.iter().enumerate() {
            if row.len() != cols {
                return Err(FtqcError::LatticeSurgeryError(format!(
                    "ragged BinaryMatrix row {r}: expected {cols} cols, got {}",
                    row.len()
                )));
            }
            for (c, &val) in row.iter().enumerate() {
                match val {
                    0 => {}
                    1 => mat.set(r, c, true),
                    other => {
                        return Err(FtqcError::LatticeSurgeryError(format!(
                            "invalid GF(2) entry {other} at ({r}, {c})"
                        )));
                    }
                }
            }
        }
        Ok(mat)
    }

    /// Reads entry `(row, col)` as `bool`.
    #[inline]
    pub fn get(&self, row: usize, col: usize) -> bool {
        debug_assert!(row < self.rows && col < self.cols);
        let word = self.data[row * self.words_per_row + col / 64];
        ((word >> (col % 64)) & 1) != 0
    }

    /// Sets entry `(row, col)` to `val`.
    #[inline]
    pub fn set(&mut self, row: usize, col: usize, val: bool) {
        debug_assert!(row < self.rows && col < self.cols);
        let idx = row * self.words_per_row + col / 64;
        let mask = 1u64 << (col % 64);
        if val {
            self.data[idx] |= mask;
        } else {
            self.data[idx] &= !mask;
        }
    }

    /// Toggles entry `(row, col)` (`x ^= 1`), useful for fault-injection tests.
    #[inline]
    pub fn flip(&mut self, row: usize, col: usize) {
        debug_assert!(row < self.rows && col < self.cols);
        let idx = row * self.words_per_row + col / 64;
        self.data[idx] ^= 1u64 << (col % 64);
    }

    /// XORs entry `(row, col)` by `1` if `val` is `true`.
    #[inline]
    pub fn xor_entry(&mut self, row: usize, col: usize, val: bool) {
        if val {
            self.flip(row, col);
        }
    }

    /// Returns the transpose `M^T` (`cols x rows`).
    pub fn transpose(&self) -> Self {
        let mut out = Self::zeros(self.cols, self.rows);
        for r in 0..self.rows {
            for c in 0..self.cols {
                if self.get(r, c) {
                    out.set(c, r, true);
                }
            }
        }
        out
    }

    /// Hamming weight of row `r`.
    pub fn row_weight(&self, r: usize) -> usize {
        debug_assert!(r < self.rows);
        let start = r * self.words_per_row;
        self.data[start..start + self.words_per_row]
            .iter()
            .map(|w| w.count_ones() as usize)
            .sum()
    }

    /// Hamming weight of column `c`.
    pub fn col_weight(&self, c: usize) -> usize {
        debug_assert!(c < self.cols);
        let word_off = c / 64;
        let mask = 1u64 << (c % 64);
        (0..self.rows)
            .filter(|&r| (self.data[r * self.words_per_row + word_off] & mask) != 0)
            .count()
    }

    /// Maximum row Hamming weight (maximum stabilizer check weight).
    pub fn max_row_weight(&self) -> usize {
        (0..self.rows)
            .map(|r| self.row_weight(r))
            .max()
            .unwrap_or(0)
    }

    /// Maximum column Hamming weight (maximum qubit check degree).
    pub fn max_col_weight(&self) -> usize {
        (0..self.cols)
            .map(|c| self.col_weight(c))
            .max()
            .unwrap_or(0)
    }

    /// Exact GF(2) check whether `self * other^T == 0 (mod 2)`.
    pub fn mul_transpose_is_zero(&self, other: &Self) -> Result<bool, FtqcError> {
        if self.cols != other.cols {
            return Err(FtqcError::LatticeSurgeryError(format!(
                "CSS column mismatch: H_X has {} cols, H_Z has {} cols",
                self.cols, other.cols
            )));
        }
        let wpr = self.words_per_row;
        for r1 in 0..self.rows {
            let s1 = r1 * wpr;
            for r2 in 0..other.rows {
                let s2 = r2 * wpr;
                let mut parity = 0u32;
                for w in 0..wpr {
                    parity ^= (self.data[s1 + w] & other.data[s2 + w]).count_ones() & 1;
                }
                if parity != 0 {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    /// Exact GF(2) rank via deterministic row-echelon Gaussian elimination.
    pub fn rank_gf2(&self) -> usize {
        if self.rows == 0 || self.cols == 0 {
            return 0;
        }
        let mut work = self.data.clone();
        let wpr = self.words_per_row;
        let mut pivot_row = 0usize;

        for col in 0..self.cols {
            if pivot_row >= self.rows {
                break;
            }
            let word_off = col / 64;
            let mask = 1u64 << (col % 64);

            // Find first row >= pivot_row with bit `col` set.
            let mut found = None;
            for r in pivot_row..self.rows {
                if (work[r * wpr + word_off] & mask) != 0 {
                    found = Some(r);
                    break;
                }
            }
            let Some(pr) = found else {
                continue;
            };
            if pr != pivot_row {
                for w in 0..wpr {
                    work.swap(pivot_row * wpr + w, pr * wpr + w);
                }
            }
            // Eliminate bit `col` from all rows below `pivot_row`.
            for r in (pivot_row + 1)..self.rows {
                if (work[r * wpr + word_off] & mask) != 0 {
                    let dst = r * wpr;
                    let src = pivot_row * wpr;
                    for w in 0..wpr {
                        work[dst + w] ^= work[src + w];
                    }
                }
            }
            pivot_row += 1;
        }
        pivot_row
    }
}

/// Summary of exact structural parameters computed from a validated [`CssCode`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CssCodeSummary {
    /// Human-readable code name.
    pub name: String,
    /// Physical qubit count `n`.
    pub num_physical_qubits: usize,
    /// Number of `X` stabilizer checks (rows of `H_X`).
    pub num_x_checks: usize,
    /// Number of `Z` stabilizer checks (rows of `H_Z`).
    pub num_z_checks: usize,
    /// Exact GF(2) rank of `H_X`.
    pub rank_hx: usize,
    /// Exact GF(2) rank of `H_Z`.
    pub rank_hz: usize,
    /// Exact logical qubit count `k = n - rank_2(H_X) - rank_2(H_Z)`.
    pub num_logical_qubits: usize,
    /// Encoding rate `k / n`.
    pub encoding_rate: f64,
    /// Proven/supplied code distance `d`, or `None` if unknown (Explicit Unknown).
    pub distance: Option<usize>,
    /// Maximum check-node Hamming weight across `H_X` and `H_Z`.
    pub max_check_weight: usize,
    /// Maximum qubit-node degree (checks touching any single qubit across `H_X` and `H_Z`).
    pub max_qubit_degree: usize,
    /// Confirmed `H_X H_Z^T == 0 (mod 2)`.
    pub orthogonality_verified: bool,
}

/// Validated CSS quantum error-correcting code `(H_X, H_Z)` satisfying `H_X H_Z^T = 0 (mod 2)`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CssCode {
    /// Code identifier.
    pub name: String,
    /// `X`-type parity-check matrix (`m_x x n`).
    pub hx: BinaryMatrix,
    /// `Z`-type parity-check matrix (`m_z x n`).
    pub hz: BinaryMatrix,
    /// Optional analytically proven code distance `d` (`None` = unknown).
    pub known_distance: Option<usize>,
}

impl CssCode {
    /// Constructs and validates a CSS code fail-closed.
    pub fn new(
        name: impl Into<String>,
        hx: BinaryMatrix,
        hz: BinaryMatrix,
        known_distance: Option<usize>,
    ) -> Result<Self, FtqcError> {
        let code = Self {
            name: name.into(),
            hx,
            hz,
            known_distance,
        };
        code.validate()?;
        Ok(code)
    }

    /// Re-validates shape consistency, distance positivity, and `H_X H_Z^T == 0 (mod 2)`.
    pub fn validate(&self) -> Result<(), FtqcError> {
        if self.hx.rows == 0 || self.hz.rows == 0 || self.hx.cols == 0 || self.hz.cols == 0 {
            return Err(FtqcError::LatticeSurgeryError(
                "CSS code matrices H_X and H_Z must be non-empty".to_string(),
            ));
        }
        if self.hx.words_per_row != self.hx.cols.div_ceil(64)
            || self.hz.words_per_row != self.hz.cols.div_ceil(64)
            || self.hx.data.len() != self.hx.rows * self.hx.words_per_row
            || self.hz.data.len() != self.hz.rows * self.hz.words_per_row
        {
            return Err(FtqcError::LatticeSurgeryError(
                "corrupted BinaryMatrix buffer dimensions".to_string(),
            ));
        }
        if let Some(d) = self.known_distance {
            if d == 0 {
                return Err(FtqcError::LatticeSurgeryError(
                    "known_distance must be >= 1 when specified".to_string(),
                ));
            }
        }
        if !self.hx.mul_transpose_is_zero(&self.hz)? {
            return Err(FtqcError::LatticeSurgeryError(format!(
                "CSS orthogonality violated for '{}': H_X * H_Z^T != 0 (mod 2)",
                self.name
            )));
        }
        let rank_x = self.hx.rank_gf2();
        let rank_z = self.hz.rank_gf2();
        if rank_x + rank_z > self.hx.cols {
            return Err(FtqcError::LatticeSurgeryError(format!(
                "invalid CSS ranks for '{}': rank(H_X)={rank_x} + rank(H_Z)={rank_z} > n={}",
                self.name, self.hx.cols
            )));
        }
        Ok(())
    }

    /// Computes exact GF(2) summary statistics (including `k = n - rank(H_X) - rank(H_Z)`).
    pub fn summary(&self) -> Result<CssCodeSummary, FtqcError> {
        self.validate()?;
        let n = self.hx.cols;
        let rank_hx = self.hx.rank_gf2();
        let rank_hz = self.hz.rank_gf2();
        let k = n - rank_hx - rank_hz;
        let max_check_weight = self.hx.max_row_weight().max(self.hz.max_row_weight());
        let max_qubit_degree = (0..n)
            .map(|c| self.hx.col_weight(c) + self.hz.col_weight(c))
            .max()
            .unwrap_or(0);
        Ok(CssCodeSummary {
            name: self.name.clone(),
            num_physical_qubits: n,
            num_x_checks: self.hx.rows,
            num_z_checks: self.hz.rows,
            rank_hx,
            rank_hz,
            num_logical_qubits: k,
            encoding_rate: k as f64 / n as f64,
            distance: self.known_distance,
            max_check_weight,
            max_qubit_degree,
            orthogonality_verified: true,
        })
    }
}
