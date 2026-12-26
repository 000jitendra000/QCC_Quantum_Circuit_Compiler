//! Affine `{CX, RZ, Z, S, Sdg, T, Tdg, X}` phase-polynomial IR extraction & baseline reconstruction
//! (`ADR-0011`, `V4-S04.P104`).
//!
//! # Mathematical Convention
//! Over a slice's sorted active logical qubits $q_0 < q_1 < \dots < q_{k-1}$ (`k <= 64`,
//! little-endian inside the slice):
//! $$|x\rangle \longmapsto e^{i\phi} \left(\prod_{(p, \theta_p)} \exp\!\left(-i \frac{\theta_p}{2} (-1)^{p \cdot x}\right)\right) |Ax \oplus b\rangle$$
//! where:
//! - `parity_matrix[i]` is row $i$ of $A \in GL(k, \mathbb{F}_2)$ (bit $j$ = $A_{i,j}$),
//! - `flip_mask` stores $b \in \mathbb{F}_2^k$ (bit $i$ = $b_i$),
//! - `terms` maps non-zero parity mask $p \in \mathbb{F}_2^k \setminus \{0\}$ to merged angle $\theta_p \in (-\pi, \pi]$,
//! - `global_phase` stores $\phi$ including exact `Z/S/Sdg/T/Tdg` and `RZ(±2π)` spinor contributions.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, FRAC_PI_8, PI};

use crate::ir::circuit::Circuit;
use crate::ir::node::OperationId;
use crate::ir::operation::Operation;
use crate::ir::parameter::ParameterExpr;
use crate::ir::wire::QubitId;
use crate::optimizer::nonlocal::{is_slice_convex, NonLocalError};

/// Hard qubit bitmask capacity for `u64`-backed phase-polynomial slices.
pub const MAX_PHASE_POLY_QUBITS: usize = 64;

/// Default numerical tolerance for merging/canceling `RZ` rotation angles.
pub const DEFAULT_PHASE_POLY_ANGLE_TOLERANCE: f64 = 1e-12;

/// Configuration for convex phase-polynomial slice extraction.
#[derive(Clone, Debug, PartialEq)]
pub struct PhasePolyExtractConfig {
    /// Maximum active qubits allowed in a single extracted slice (clamped to `1..=64`).
    pub max_slice_qubits: usize,
    /// Whether `X` gates are included in the affine parity alphabet (`|x⟩ ↦ |Ax ⊕ b⟩`).
    pub include_x: bool,
    /// Angle tolerance for dropping zero/`±4π` terms and detecting `±2π` spinor signs.
    pub angle_tolerance: f64,
    /// Minimum number of operations required to retain an extracted slice.
    pub min_slice_ops: usize,
    /// Symbol evaluation environment for parameterized `RZ` gates.
    pub symbol_env: HashMap<String, f64>,
}

impl Default for PhasePolyExtractConfig {
    fn default() -> Self {
        Self {
            max_slice_qubits: MAX_PHASE_POLY_QUBITS,
            include_x: true,
            angle_tolerance: DEFAULT_PHASE_POLY_ANGLE_TOLERANCE,
            min_slice_ops: 1,
            symbol_env: HashMap::new(),
        }
    }
}

impl PhasePolyExtractConfig {
    /// Creates a default extraction config with custom `max_slice_qubits` (clamped to `1..=64`).
    pub fn with_max_slice_qubits(mut self, max_qubits: usize) -> Self {
        self.max_slice_qubits = max_qubits.clamp(1, MAX_PHASE_POLY_QUBITS);
        self
    }

    /// Sets whether `X` gates participate in affine parity tracking.
    pub fn with_include_x(mut self, include_x: bool) -> Self {
        self.include_x = include_x;
        self
    }

    /// Sets the symbol environment for evaluating concrete parameter expressions.
    pub fn with_symbol_env(mut self, env: HashMap<String, f64>) -> Self {
        self.symbol_env = env;
        self
    }

    /// Sets the minimum operation count for retaining extracted slices.
    pub fn with_min_slice_ops(mut self, min_ops: usize) -> Self {
        self.min_slice_ops = min_ops.max(1);
        self
    }
}

/// Normalizes an `RZ` angle into `(-π, π]` while returning the exact spinor global-phase shift
/// (`0.0` for even $2\pi$ multiples, `π` for odd $2\pi$ multiples).
///
/// Satisfies $R_Z(\theta) = e^{i \cdot \text{phase\_shift}} R_Z(\text{rem})$ identically.
/// Returns `(None, phase_shift)` when `|rem| <= tolerance`.
pub fn normalize_rz_angle_with_phase(theta: f64, tolerance: f64) -> (Option<f64>, f64) {
    let two_pi = 2.0 * PI;
    let k = (theta / two_pi).round();
    let mut rem = theta - k * two_pi;
    let is_odd = (k.rem_euclid(2.0) - 1.0).abs() < 0.5;
    let mut phase_shift = if is_odd { PI } else { 0.0 };

    // Keep canonical half-open interval (-π, π].
    if rem <= -PI {
        rem += two_pi;
        phase_shift = if phase_shift == 0.0 { PI } else { 0.0 };
    } else if rem > PI {
        rem -= two_pi;
        phase_shift = if phase_shift == 0.0 { PI } else { 0.0 };
    }

    if rem.abs() <= tolerance {
        (None, phase_shift)
    } else {
        (Some(rem), phase_shift)
    }
}

/// Normalizes a scalar global phase into `(-π, π]`.
#[inline]
fn wrap_global_phase(phi: f64) -> f64 {
    let two_pi = 2.0 * PI;
    let mut w = (phi + PI).rem_euclid(two_pi) - PI;
    if w <= -PI {
        w += two_pi;
    }
    if w == 0.0 {
        0.0
    } else {
        w
    }
}

/// Returns `true` iff `rows` ($k \times k$ matrix over $\mathbb{F}_2$) is invertible ($\det = 1$).
fn is_gf2_invertible(rows: &[u64]) -> bool {
    let k = rows.len();
    if k > MAX_PHASE_POLY_QUBITS {
        return false;
    }
    let mut mat = rows.to_vec();
    for col in 0..k {
        let bit = 1u64 << col;
        let Some(pivot) = (col..k).find(|&r| (mat[r] & bit) != 0) else {
            return false;
        };
        mat.swap(col, pivot);
        let pivot_row = mat[col];
        for (r, row) in mat.iter_mut().enumerate() {
            if r != col && (*row & bit) != 0 {
                *row ^= pivot_row;
            }
        }
    }
    true
}

/// Synthesizes an invertible $\mathbb{F}_2$ parity matrix `target` into a sequence of
/// `(control, target)` CNOT pairs using exact Gauss-Jordan elimination.
fn synthesize_linear_gf2_cxs(target: &[u64]) -> Result<Vec<(usize, usize)>, NonLocalError> {
    let k = target.len();
    if k > MAX_PHASE_POLY_QUBITS {
        return Err(NonLocalError::SliceTooWide {
            count: k,
            max: MAX_PHASE_POLY_QUBITS,
        });
    }

    let mut mat = target.to_vec();
    let mut ops_inv: Vec<(usize, usize)> = Vec::new();

    for col in 0..k {
        let bit = 1u64 << col;
        let Some(pivot) = (col..k).find(|&r| (mat[r] & bit) != 0) else {
            return Err(NonLocalError::SingularParityMatrix { num_qubits: k });
        };
        if pivot != col {
            // Row swap via 3 self-inverse CNOTs: (col, pivot), (pivot, col), (col, pivot).
            mat[pivot] ^= mat[col];
            ops_inv.push((col, pivot));
            mat[col] ^= mat[pivot];
            ops_inv.push((pivot, col));
            mat[pivot] ^= mat[col];
            ops_inv.push((col, pivot));
        }
        let pivot_row = mat[col];
        for (r, row) in mat.iter_mut().enumerate() {
            if r != col && (*row & bit) != 0 {
                *row ^= pivot_row;
                ops_inv.push((col, r));
            }
        }
    }

    // Because every CX is self-inverse and `E_m ... E_1 A = I`,
    // applying `E_m, ..., E_1` in reverse to `I` yields `A`.
    ops_inv.reverse();
    Ok(ops_inv)
}

/// Value-semantic affine phase-polynomial IR over $k \le 64$ local qubits.
#[derive(Clone, Debug, PartialEq)]
pub struct PhasePolynomial {
    /// Local qubit count $k$ (`<= 64`).
    pub num_qubits: usize,
    /// Rows of invertible matrix $A \in GL(k, \mathbb{F}_2)$: bit $j$ of `parity_matrix[i]` is $A_{i,j}$.
    pub parity_matrix: Vec<u64>,
    /// Affine bit-flip vector $b \in \mathbb{F}_2^k$ (bit $i$ = output flip on wire $i$).
    pub flip_mask: u64,
    /// Canonical diagonal phase terms mapping non-zero parity mask $p$ to angle $\theta_p \in (-\pi, \pi]$.
    pub terms: BTreeMap<u64, f64>,
    /// Exact scalar global phase $\phi$ in radians (wrapped into `(-π, π]`).
    pub global_phase: f64,
}

impl PhasePolynomial {
    /// Constructs the identity phase polynomial over `num_qubits <= 64`.
    pub fn identity(num_qubits: usize) -> Result<Self, NonLocalError> {
        if num_qubits > MAX_PHASE_POLY_QUBITS {
            return Err(NonLocalError::SliceTooWide {
                count: num_qubits,
                max: MAX_PHASE_POLY_QUBITS,
            });
        }
        let parity_matrix = (0..num_qubits).map(|i| 1u64 << i).collect();
        Ok(Self {
            num_qubits,
            parity_matrix,
            flip_mask: 0,
            terms: BTreeMap::new(),
            global_phase: 0.0,
        })
    }

    /// Accumulates an `RZ(theta)` phase term on non-zero `parity_mask`, accounting for
    /// flip conjugation (`b_bit == 1` negates `theta` with zero extra phase) and exact
    /// spinor global-phase wrapping modulo $2\pi$.
    pub fn add_phase_term(&mut self, parity_mask: u64, theta: f64, flipped: bool, tolerance: f64) {
        debug_assert_ne!(parity_mask, 0);
        let signed = if flipped { -theta } else { theta };
        let prev = self.terms.get(&parity_mask).copied().unwrap_or(0.0);
        let (norm, shift) = normalize_rz_angle_with_phase(prev + signed, tolerance);
        self.global_phase = wrap_global_phase(self.global_phase + shift);
        match norm {
            Some(angle) => {
                self.terms.insert(parity_mask, angle);
            }
            None => {
                self.terms.remove(&parity_mask);
            }
        }
    }

    /// Extracts an exact [`PhasePolynomial`] from an ordered convex slice `op_ids` over `qubits`.
    ///
    /// Expects `op_ids` to be ordered consistently with topological execution order in `circuit`.
    pub fn from_slice(
        circuit: &Circuit,
        op_ids: &[OperationId],
        qubits: &[QubitId],
        config: &PhasePolyExtractConfig,
    ) -> Result<Self, NonLocalError> {
        if !op_ids.is_empty() && !is_slice_convex(circuit, op_ids) {
            return Err(NonLocalError::NonConvexSlice {
                reason: "provided operation list violates strict DAG convexity".to_string(),
            });
        }
        Self::from_convex_slice_inner(circuit, op_ids, qubits, config)
    }

    fn from_convex_slice_inner(
        circuit: &Circuit,
        op_ids: &[OperationId],
        qubits: &[QubitId],
        config: &PhasePolyExtractConfig,
    ) -> Result<Self, NonLocalError> {
        let k = qubits.len();
        if k > MAX_PHASE_POLY_QUBITS {
            return Err(NonLocalError::SliceTooWide {
                count: k,
                max: MAX_PHASE_POLY_QUBITS,
            });
        }

        let mut local_map: HashMap<QubitId, usize> = HashMap::with_capacity(k);
        for (idx, &q) in qubits.iter().enumerate() {
            local_map.insert(q, idx);
        }

        let mut poly = Self::identity(k)?;

        for &op_id in op_ids {
            let op = circuit
                .graph
                .get_operation(op_id)
                .ok_or(NonLocalError::OperationNotFound { id: op_id })?;

            let Operation::Gate {
                gate_name,
                qubits: op_qs,
                parameters,
            } = op
            else {
                return Err(NonLocalError::UnsupportedOperation {
                    gate: op.name().to_string(),
                    reason: "non-gate operations cannot appear inside a PhasePolynomial slice"
                        .to_string(),
                });
            };

            let name = gate_name.to_ascii_lowercase();
            match name.as_str() {
                "cx" => {
                    if op_qs.len() != 2 || !parameters.is_empty() {
                        return Err(NonLocalError::UnsupportedOperation {
                            gate: name,
                            reason: "invalid CX arity or parameters".to_string(),
                        });
                    }
                    let c = *local_map.get(&op_qs[0]).ok_or_else(|| {
                        NonLocalError::UnsupportedOperation {
                            gate: name.clone(),
                            reason: format!("control qubit {} outside slice", op_qs[0]),
                        }
                    })?;
                    let t = *local_map.get(&op_qs[1]).ok_or_else(|| {
                        NonLocalError::UnsupportedOperation {
                            gate: name.clone(),
                            reason: format!("target qubit {} outside slice", op_qs[1]),
                        }
                    })?;
                    if c == t {
                        return Err(NonLocalError::UnsupportedOperation {
                            gate: name,
                            reason: "duplicate operand qubit in CX".to_string(),
                        });
                    }
                    poly.parity_matrix[t] ^= poly.parity_matrix[c];
                    let c_flip = (poly.flip_mask >> c) & 1;
                    poly.flip_mask ^= c_flip << t;
                }
                "x" => {
                    if !config.include_x {
                        return Err(NonLocalError::UnsupportedOperation {
                            gate: name,
                            reason: "X gates disabled by PhasePolyExtractConfig::include_x"
                                .to_string(),
                        });
                    }
                    if op_qs.len() != 1 || !parameters.is_empty() {
                        return Err(NonLocalError::UnsupportedOperation {
                            gate: name,
                            reason: "invalid X arity or parameters".to_string(),
                        });
                    }
                    let q = *local_map.get(&op_qs[0]).ok_or_else(|| {
                        NonLocalError::UnsupportedOperation {
                            gate: name.clone(),
                            reason: format!("qubit {} outside slice", op_qs[0]),
                        }
                    })?;
                    poly.flip_mask ^= 1u64 << q;
                }
                "rz" | "z" | "s" | "sdg" | "t" | "tdg" => {
                    if op_qs.len() != 1 {
                        return Err(NonLocalError::UnsupportedOperation {
                            gate: name,
                            reason: "expected 1 qubit operand".to_string(),
                        });
                    }
                    let q = *local_map.get(&op_qs[0]).ok_or_else(|| {
                        NonLocalError::UnsupportedOperation {
                            gate: name.clone(),
                            reason: format!("qubit {} outside slice", op_qs[0]),
                        }
                    })?;
                    let (theta, gphase) = match name.as_str() {
                        "rz" => {
                            if parameters.len() != 1 {
                                return Err(NonLocalError::UnsupportedOperation {
                                    gate: name,
                                    reason: "expected exactly 1 angle parameter".to_string(),
                                });
                            }
                            let val = parameters[0].eval(&config.symbol_env).map_err(|e| {
                                NonLocalError::UnsupportedOperation {
                                    gate: name.clone(),
                                    reason: format!("unbound symbolic parameter: {e}"),
                                }
                            })?;
                            if !val.is_finite() {
                                return Err(NonLocalError::NonFiniteParameter { value: val });
                            }
                            (val, 0.0)
                        }
                        // Exact identities matching src/quantum/gate_matrix.rs:
                        // Z   = e^{ i pi/2} RZ( pi)
                        // S   = e^{ i pi/4} RZ( pi/2)
                        // Sdg = e^{-i pi/4} RZ(-pi/2)
                        // T   = e^{ i pi/8} RZ( pi/4)
                        // Tdg = e^{-i pi/8} RZ(-pi/4)
                        "z" => (PI, FRAC_PI_2),
                        "s" => (FRAC_PI_2, FRAC_PI_4),
                        "sdg" => (-FRAC_PI_2, -FRAC_PI_4),
                        "t" => (FRAC_PI_4, FRAC_PI_8),
                        "tdg" => (-FRAC_PI_4, -FRAC_PI_8),
                        _ => unreachable!(),
                    };
                    poly.global_phase = wrap_global_phase(poly.global_phase + gphase);
                    let parity = poly.parity_matrix[q];
                    let flipped = ((poly.flip_mask >> q) & 1) == 1;
                    poly.add_phase_term(parity, theta, flipped, config.angle_tolerance);
                }
                other => {
                    return Err(NonLocalError::UnsupportedOperation {
                        gate: other.to_string(),
                        reason: "gate outside ADR-0011 PhasePolynomial alphabet".to_string(),
                    });
                }
            }
        }

        if !is_gf2_invertible(&poly.parity_matrix) {
            return Err(NonLocalError::SingularParityMatrix { num_qubits: k });
        }

        Ok(poly)
    }

    /// Evaluates the output computational basis bitstring $A x \oplus b$ on local input `basis_state`.
    pub fn eval_output_basis(&self, basis_state: u64) -> u64 {
        let mut out = self.flip_mask;
        for (i, &row) in self.parity_matrix.iter().enumerate() {
            let bit = ((row & basis_state).count_ones() & 1) as u64;
            out ^= bit << i;
        }
        out
    }

    /// Evaluates the exact accumulated phase (radians) applied to local input `basis_state`
    /// including `self.global_phase`.
    pub fn eval_diagonal_phase(&self, basis_state: u64) -> f64 {
        let mut phase = self.global_phase;
        for (&mask, &theta) in &self.terms {
            let parity = (mask & basis_state).count_ones() & 1;
            let sign = if parity == 0 { -1.0 } else { 1.0 };
            phase += sign * 0.5 * theta;
        }
        wrap_global_phase(phase)
    }

    /// Deterministic lossless baseline reconstruction back into `QccIR` operations
    /// (`{cx, rz, x}`) plus exact scalar `global_phase`.
    ///
    /// Synthesizes:
    /// 1. Each parity term via compute CNOT ladder + `rz(theta)` + uncompute CNOT ladder.
    /// 2. Residual invertible matrix $A \in GL(k, \mathbb{F}_2)$ via reversed Gauss-Jordan elimination.
    /// 3. Output bit-flip vector `flip_mask` via trailing `x` gates.
    pub fn to_reference_ops(
        &self,
        qubits: &[QubitId],
    ) -> Result<(Vec<Operation>, f64), NonLocalError> {
        if qubits.len() != self.num_qubits {
            return Err(NonLocalError::QubitWidthMismatch {
                expected: self.num_qubits,
                actual: qubits.len(),
            });
        }
        if !is_gf2_invertible(&self.parity_matrix) {
            return Err(NonLocalError::SingularParityMatrix {
                num_qubits: self.num_qubits,
            });
        }

        let mut ops = Vec::new();

        // 1. Diagonal parity phase terms expressed in the input basis.
        for (&mask, &theta) in &self.terms {
            if mask == 0 || theta.abs() <= DEFAULT_PHASE_POLY_ANGLE_TOLERANCE {
                continue;
            }
            let pivot = mask.trailing_zeros() as usize;
            if pivot >= self.num_qubits {
                return Err(NonLocalError::SliceTooWide {
                    count: pivot + 1,
                    max: self.num_qubits,
                });
            }
            let mut others = Vec::new();
            let mut rem = mask & !(1u64 << pivot);
            while rem != 0 {
                let j = rem.trailing_zeros() as usize;
                if j >= self.num_qubits {
                    return Err(NonLocalError::SliceTooWide {
                        count: j + 1,
                        max: self.num_qubits,
                    });
                }
                others.push(j);
                rem &= rem - 1;
            }

            for &j in &others {
                ops.push(Operation::Gate {
                    gate_name: "cx".to_string(),
                    qubits: vec![qubits[j], qubits[pivot]],
                    parameters: Vec::new(),
                });
            }
            ops.push(Operation::Gate {
                gate_name: "rz".to_string(),
                qubits: vec![qubits[pivot]],
                parameters: vec![ParameterExpr::constant(theta)],
            });
            for &j in others.iter().rev() {
                ops.push(Operation::Gate {
                    gate_name: "cx".to_string(),
                    qubits: vec![qubits[j], qubits[pivot]],
                    parameters: Vec::new(),
                });
            }
        }

        // 2. Linear invertible transformation A via reversed Gauss-Jordan elimination.
        let linear_cxs = synthesize_linear_gf2_cxs(&self.parity_matrix)?;
        for (c, t) in linear_cxs {
            ops.push(Operation::Gate {
                gate_name: "cx".to_string(),
                qubits: vec![qubits[c], qubits[t]],
                parameters: Vec::new(),
            });
        }

        // 3. Final affine bit-flips b.
        for (i, &q) in qubits.iter().enumerate() {
            if ((self.flip_mask >> i) & 1) == 1 {
                ops.push(Operation::Gate {
                    gate_name: "x".to_string(),
                    qubits: vec![q],
                    parameters: Vec::new(),
                });
            }
        }

        Ok((ops, self.global_phase))
    }
}

/// Extracted strictly convex phase-polynomial slice anchored to `QccIR` node IDs.
#[derive(Clone, Debug, PartialEq)]
pub struct PhasePolySlice {
    /// Original operation IDs in deterministic topological order.
    pub op_ids: Vec<OperationId>,
    /// Sorted unique active logical qubits touched by this slice.
    pub qubits: Vec<QubitId>,
    /// Extracted value-semantic affine phase polynomial.
    pub polynomial: PhasePolynomial,
}

/// Checks if an operation is eligible for extraction under `config` and returns its qubits
/// without allocating.
#[inline]
fn eligible_op_qubits<'a>(
    op: &'a Operation,
    config: &PhasePolyExtractConfig,
) -> Option<&'a [QubitId]> {
    let Operation::Gate {
        gate_name,
        qubits,
        parameters,
    } = op
    else {
        return None;
    };

    if gate_name.eq_ignore_ascii_case("cx") {
        if qubits.len() != 2 || !parameters.is_empty() || qubits[0] == qubits[1] {
            return None;
        }
        Some(qubits.as_slice())
    } else if gate_name.eq_ignore_ascii_case("x") {
        if !config.include_x || qubits.len() != 1 || !parameters.is_empty() {
            return None;
        }
        Some(qubits.as_slice())
    } else if gate_name.eq_ignore_ascii_case("rz") {
        if qubits.len() != 1 || parameters.len() != 1 {
            return None;
        }
        let val = parameters[0].eval(&config.symbol_env).ok()?;
        if !val.is_finite() {
            return None;
        }
        Some(qubits.as_slice())
    } else if (gate_name.eq_ignore_ascii_case("z")
        || gate_name.eq_ignore_ascii_case("s")
        || gate_name.eq_ignore_ascii_case("sdg")
        || gate_name.eq_ignore_ascii_case("t")
        || gate_name.eq_ignore_ascii_case("tdg"))
        && qubits.len() == 1
        && parameters.is_empty()
    {
        Some(qubits.as_slice())
    } else {
        None
    }
}

struct OpenSlice {
    op_ids: Vec<OperationId>,
    op_set: HashSet<usize>,
    qubits: BTreeSet<QubitId>,
    live_qubits: BTreeSet<QubitId>,
    tainted: HashSet<usize>,
}

/// Partitions eligible phase-polynomial gates in `circuit` into mutually disjoint,
/// strictly convex maximal slices using topological-order taint propagation.
///
/// Never crosses `Measure`, `Reset`, `Barrier`, `Operation::BoxBoundary`, `Classical`,
/// non-alphabet gates, or unresolved symbolic parameters, and enforces `max_slice_qubits <= 64`.
pub fn extract_convex_phase_poly_slices(
    circuit: &Circuit,
    config: &PhasePolyExtractConfig,
) -> Vec<PhasePolySlice> {
    let max_q = config.max_slice_qubits.clamp(1, MAX_PHASE_POLY_QUBITS);
    let Ok(topo) = circuit.graph.deterministic_topological_order() else {
        return Vec::new();
    };

    let mut topo_idx: HashMap<OperationId, usize> = HashMap::with_capacity(topo.len());
    for (i, &op_id) in topo.iter().enumerate() {
        topo_idx.insert(op_id, i);
    }

    let mut open_slices: Vec<OpenSlice> = Vec::new();
    let mut finished_raw: Vec<(Vec<OperationId>, Vec<QubitId>)> = Vec::new();
    let mut pred_indices: Vec<usize> = Vec::new();
    let mut slice_flags: Vec<(bool, bool)> = Vec::new();

    for (vi, &op_id) in topo.iter().enumerate() {
        let Some(op) = circuit.graph.get_operation(op_id) else {
            continue;
        };
        let touched_qubits = op.qubits();
        let elig_qs = eligible_op_qubits(op, config);

        // Fast skip when no open slice is active and this gate is ineligible.
        if open_slices.is_empty() && elig_qs.is_none() {
            continue;
        }

        pred_indices.clear();
        circuit.graph.for_each_predecessor_id(op_id, |pid| {
            if let Some(&pi) = topo_idx.get(&pid) {
                pred_indices.push(pi);
            }
        });

        if let Some(op_qs) = elig_qs {
            if op_qs.len() <= max_q {
                // Choose deterministically: prefer a slice that directly precedes this node
                // (lowest index on ties) and does not violate convexity or max_q.
                let mut best_choice: Option<(usize, bool)> = None;
                slice_flags.clear();
                slice_flags.reserve(open_slices.len());

                for (si, s) in open_slices.iter().enumerate() {
                    let has_tainted_pred =
                        !s.tainted.is_empty() && pred_indices.iter().any(|p| s.tainted.contains(p));
                    let has_slice_pred = pred_indices.iter().any(|p| s.op_set.contains(p));
                    slice_flags.push((has_tainted_pred, has_slice_pred));

                    if has_tainted_pred {
                        continue;
                    }
                    let shares_live = op_qs.iter().any(|q| s.live_qubits.contains(q));
                    if !shares_live {
                        continue;
                    }
                    let new_qubits = op_qs.iter().filter(|q| !s.qubits.contains(q)).count();
                    if s.qubits.len() + new_qubits > max_q {
                        continue;
                    }
                    let better = match best_choice {
                        None => true,
                        Some((_, prev_direct)) => has_slice_pred && !prev_direct,
                    };
                    if better {
                        best_choice = Some((si, has_slice_pred));
                    }
                }

                let assigned = best_choice.map(|(si, _)| si);
                if let Some(target_si) = assigned {
                    let s = &mut open_slices[target_si];
                    s.op_ids.push(op_id);
                    s.op_set.insert(vi);
                    for &q in op_qs {
                        s.qubits.insert(q);
                        s.live_qubits.insert(q);
                    }
                } else {
                    let mut op_set = HashSet::new();
                    op_set.insert(vi);
                    let qubits: BTreeSet<QubitId> = op_qs.iter().copied().collect();
                    let live_qubits = qubits.clone();
                    open_slices.push(OpenSlice {
                        op_ids: vec![op_id],
                        op_set,
                        qubits,
                        live_qubits,
                        tainted: HashSet::new(),
                    });
                }

                // Taint every OTHER open slice that has a path into `vi`, and retire dead qubits.
                for (si, &(has_tainted_pred, has_slice_pred)) in slice_flags.iter().enumerate() {
                    if Some(si) == assigned {
                        continue;
                    }
                    let s = &mut open_slices[si];
                    if has_tainted_pred || has_slice_pred {
                        s.tainted.insert(vi);
                    }
                    for &q in op_qs {
                        s.live_qubits.remove(&q);
                    }
                }
            } else {
                // Too wide for slice: treat like an ineligible boundary.
                for s in &mut open_slices {
                    let tainted = pred_indices
                        .iter()
                        .any(|p| s.tainted.contains(p) || s.op_set.contains(p));
                    if tainted {
                        s.tainted.insert(vi);
                    }
                    for &q in touched_qubits {
                        s.live_qubits.remove(&q);
                    }
                }
            }
        } else {
            // Ineligible boundary (H, SX, Measure, Reset, Barrier, BoxBoundary, symbolic, etc.).
            for s in &mut open_slices {
                let tainted = pred_indices
                    .iter()
                    .any(|p| s.tainted.contains(p) || s.op_set.contains(p));
                if tainted {
                    s.tainted.insert(vi);
                }
                for &q in touched_qubits {
                    s.live_qubits.remove(&q);
                }
            }
        }

        // Flush slices with no remaining live qubits to keep active set small on 127q+ circuits.
        let mut i = 0;
        while i < open_slices.len() {
            if open_slices[i].live_qubits.is_empty() {
                let closed = open_slices.remove(i);
                finished_raw.push((closed.op_ids, closed.qubits.into_iter().collect()));
            } else {
                i += 1;
            }
        }
    }

    for closed in open_slices {
        finished_raw.push((closed.op_ids, closed.qubits.into_iter().collect()));
    }

    // Sort deterministically by first topological index and validate convexity + invertibility.
    finished_raw.sort_by_key(|(ids, _)| {
        ids.first()
            .and_then(|id| topo_idx.get(id).copied())
            .unwrap_or(usize::MAX)
    });

    let mut slices = Vec::new();
    for (op_ids, qubits) in finished_raw {
        if op_ids.len() < config.min_slice_ops {
            continue;
        }
        if !is_slice_convex(circuit, &op_ids) {
            continue;
        }
        if let Ok(polynomial) =
            PhasePolynomial::from_convex_slice_inner(circuit, &op_ids, &qubits, config)
        {
            slices.push(PhasePolySlice {
                op_ids,
                qubits,
                polynomial,
            });
        }
    }

    slices
}
