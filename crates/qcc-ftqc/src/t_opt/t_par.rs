//! `T`-par phase-polynomial `T`-count & `T`-depth optimizer (Amy, Maslov & Mosca 2014)
//! (`ADR-0015`, Track C Phase C2).
//!
//! Partitions a circuit into maximal contiguous `{cx, z, s, sdg, t, tdg}` (+ exact `k * pi/4`
//! `rz`/`p`/`u1`) slices separated by `{h, x, y, cz, measure, reset, control_flow, ...}`.
//!
//! Within each slice:
//! 1. Tracks the exact linear parity matrix `L ∈ GL(m, F_2)` (`u128` bit-rows for `m <= 128`,
//!    deterministic `Vec<u64>` multi-word bit-rows for `m > 128`).
//! 2. Accumulates diagonal phase terms `exp(-i * k * (pi/8) * Z^p)` in a deterministic
//!    `BTreeMap<ParityMask, u8>` modulo `8`.
//! 3. Partitions odd-`k` terms into minimum-`T`-depth linearly independent GF(2) batches using
//!    greedy max-rank basis packing followed by Edmonds' matroid-partition swap augmentation.
//! 4. Completes each batch to a full-rank `M_j ∈ GL(m, F_2)` maximizing wire overlap with the
//!    current parity state `L_cur`, synthesizes `M_j L_cur^{-1}` via PMH (`m <= 64`) or
//!    Gaussian elimination (`m > 64`), emits parallel `T`/`Tdg`, and restores `L_target`.
//! 5. Applies a strict monotonicity guard: replaces a slice only when
//!    `(new_t_count, new_t_depth) < (old_t_count, old_t_depth)` (or ties both and strictly
//!    reduces `cx_count`).
//!
//! Zero `unsafe`, zero external crates beyond `qcc`, strictly deterministic.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use qcc::ir::circuit::Circuit;
use qcc::ir::node::OperationId;
use qcc::ir::operation::Operation;
use qcc::ir::wire::QubitId;
use qcc::optimizer::nonlocal::cnot_pmh::synthesize_linear_cnot_best;

use crate::error::FtqcError;
use crate::resources::{
    classify_rotation_angle, estimate_ftqc_resources, AngleClass, CLIFFORD_T_ANGLE_TOL,
};

/// Maximum odd-term count for which full Edmonds matroid-partition swap augmentation runs.
const MAX_AUGMENT_TERMS: usize = 128;

/// Dynamic-width GF(2) parity bit-vector: `u128` fast path for `m <= 128`, multi-word `Vec<u64>`
/// fallback for `m > 128`. Ordered deterministically for use as `BTreeMap` keys.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum ParityMask {
    Small(u128),
    Large(Vec<u64>),
}

impl ParityMask {
    fn zero(num_qubits: usize) -> Self {
        if num_qubits <= 128 {
            Self::Small(0)
        } else {
            Self::Large(vec![0u64; num_qubits.div_ceil(64)])
        }
    }

    fn unit(num_qubits: usize, bit: usize) -> Self {
        if num_qubits <= 128 {
            Self::Small(1u128 << bit)
        } else {
            let mut words = vec![0u64; num_qubits.div_ceil(64)];
            words[bit / 64] = 1u64 << (bit % 64);
            Self::Large(words)
        }
    }

    fn is_zero(&self) -> bool {
        match self {
            Self::Small(v) => *v == 0,
            Self::Large(ws) => ws.iter().all(|&w| w == 0),
        }
    }

    fn bit(&self, idx: usize) -> bool {
        match self {
            Self::Small(v) => ((v >> idx) & 1) != 0,
            Self::Large(ws) => ((ws[idx / 64] >> (idx % 64)) & 1) != 0,
        }
    }

    fn xor_assign(&mut self, other: &Self) {
        match (self, other) {
            (Self::Small(a), Self::Small(b)) => *a ^= *b,
            (Self::Large(a), Self::Large(b)) => {
                for (wa, wb) in a.iter_mut().zip(b.iter()) {
                    *wa ^= *wb;
                }
            }
            _ => unreachable!("mismatched ParityMask widths"),
        }
    }

    fn first_set_bit(&self) -> Option<usize> {
        match self {
            Self::Small(v) => (*v != 0).then_some(v.trailing_zeros() as usize),
            Self::Large(ws) => {
                for (wi, &w) in ws.iter().enumerate() {
                    if w != 0 {
                        return Some(wi * 64 + w.trailing_zeros() as usize);
                    }
                }
                None
            }
        }
    }

    fn to_u64_strict(&self) -> u64 {
        match self {
            Self::Small(v) => *v as u64,
            Self::Large(_) => unreachable!("expected width <= 64"),
        }
    }
}

/// Statistics returned by [`t_par_optimize`].
#[derive(Clone, Debug)]
pub struct TParResult {
    /// Optimized circuit.
    pub circuit: Circuit,
    /// Number of maximal phase-polynomial slices inspected.
    pub slices_inspected: usize,
    /// Number of slices strictly improved and replaced.
    pub slices_replaced: usize,
    /// Total `T`-count before `T`-par.
    pub t_count_before: usize,
    /// Total `T`-count after `T`-par.
    pub t_count_after: usize,
    /// Total DAG `T`-depth before `T`-par.
    pub t_depth_before: usize,
    /// Total DAG `T`-depth after `T`-par.
    pub t_depth_after: usize,
    /// Total CNOT count before `T`-par.
    pub cnot_count_before: usize,
    /// Total CNOT count after `T`-par.
    pub cnot_count_after: usize,
}

/// Elementary operation inside a phase-polynomial slice.
#[derive(Clone, Debug)]
enum SliceOp {
    Cx(usize, usize),
    DiagZ { qubit: usize, k8: u8 }, // k8 in 1..8 representing exp(-i * k8 * (pi/8) * Z)
}

/// Returns `Some(SliceOp)` if `op` belongs to the `{cx, z, s, sdg, t, tdg}` + exact `k*pi/4` `rz`
/// phase-polynomial fragment.
fn classify_slice_op(op: &Operation) -> Result<Option<SliceOp>, FtqcError> {
    let Operation::Gate {
        gate_name,
        qubits,
        parameters,
    } = op
    else {
        return Ok(None);
    };
    let name = gate_name.to_ascii_lowercase();
    match (name.as_str(), qubits.len(), parameters.len()) {
        ("cx" | "cnot", 2, 0) => Ok(Some(SliceOp::Cx(qubits[0].0, qubits[1].0))),
        ("t", 1, 0) => Ok(Some(SliceOp::DiagZ {
            qubit: qubits[0].0,
            k8: 1,
        })),
        ("s", 1, 0) => Ok(Some(SliceOp::DiagZ {
            qubit: qubits[0].0,
            k8: 2,
        })),
        ("z", 1, 0) => Ok(Some(SliceOp::DiagZ {
            qubit: qubits[0].0,
            k8: 4,
        })),
        ("sdg", 1, 0) => Ok(Some(SliceOp::DiagZ {
            qubit: qubits[0].0,
            k8: 6,
        })),
        ("tdg", 1, 0) => Ok(Some(SliceOp::DiagZ {
            qubit: qubits[0].0,
            k8: 7,
        })),
        ("rz" | "p" | "u1", 1, 1) => {
            let Some(angle) = parameters[0].as_constant() else {
                return Err(FtqcError::SymbolicParameter {
                    context: format!("t_par gate '{name}'"),
                    expr: parameters[0].to_string(),
                });
            };
            if !angle.is_finite() {
                return Err(FtqcError::NonFiniteParameter {
                    context: format!("t_par gate '{name}'"),
                    value: angle.to_string(),
                });
            }
            if classify_rotation_angle(angle, CLIFFORD_T_ANGLE_TOL) == AngleClass::NonCliffordT {
                return Ok(None); // Treat non-Clifford+T angle as a slice boundary.
            }
            let k8 = (angle / (std::f64::consts::PI * 0.25))
                .round()
                .rem_euclid(8.0) as u8;
            if k8 == 0 {
                Ok(Some(SliceOp::DiagZ {
                    qubit: qubits[0].0,
                    k8: 0,
                }))
            } else {
                Ok(Some(SliceOp::DiagZ {
                    qubit: qubits[0].0,
                    k8,
                }))
            }
        }
        _ => Ok(None),
    }
}

/// GF(2) echelon basis storing pivot columns alongside the combination bitset of original
/// basis element indices (used both for independence checks and exact fundamental circuits).
#[derive(Clone, Debug)]
struct LinearBasis {
    /// `(pivot_bit, reduced_row, combo_mask)` where `combo_mask` lists which elements in the
    /// batch (by index inside the batch `Vec`) XOR together to produce `reduced_row`.
    rows: Vec<(usize, ParityMask, ParityMask)>,
}

impl LinearBasis {
    fn new(_num_qubits: usize) -> Self {
        Self { rows: Vec::new() }
    }

    fn from_batch(num_qubits: usize, vecs: &[ParityMask]) -> Self {
        let mut basis = Self::new(num_qubits);
        for (idx, v) in vecs.iter().enumerate() {
            let ok = basis.insert_with_index(v, idx, vecs.len());
            debug_assert!(ok, "batch must be linearly independent over GF(2)");
        }
        basis
    }

    /// Reduces `vec` against the current basis.
    /// Returns `Ok(combo)` if `vec` lies in the span (where `combo` identifies the exact
    /// fundamental circuit indices), or `Err((pivot, residual, combo))` if independent.
    fn reduce(
        &self,
        vec: &ParityMask,
        combo_width: usize,
    ) -> Result<ParityMask, (usize, ParityMask, ParityMask)> {
        let mut cur = vec.clone();
        let mut combo = ParityMask::zero(combo_width.max(1));
        for (pivot, row, row_combo) in &self.rows {
            if cur.bit(*pivot) {
                cur.xor_assign(row);
                let mut rc = row_combo.clone();
                // Align combo widths cleanly (combo_width can grow by 1).
                match (&mut combo, &mut rc) {
                    (ParityMask::Small(a), ParityMask::Small(b)) => *a ^= *b,
                    (ParityMask::Large(a), ParityMask::Large(b)) => {
                        for (wa, wb) in a.iter_mut().zip(b.iter()) {
                            *wa ^= *wb;
                        }
                    }
                    _ => {
                        for bit in 0..combo_width {
                            if row_combo.bit(bit) {
                                let u = ParityMask::unit(combo_width.max(1), bit);
                                combo.xor_assign(&u);
                            }
                        }
                    }
                }
            }
        }
        if let Some(pivot) = cur.first_set_bit() {
            Err((pivot, cur, combo))
        } else {
            Ok(combo)
        }
    }

    fn insert_with_index(&mut self, vec: &ParityMask, idx: usize, combo_width: usize) -> bool {
        match self.reduce(vec, combo_width) {
            Ok(_) => false,
            Err((pivot, residual, mut combo)) => {
                let unit = ParityMask::unit(combo_width.max(1), idx);
                combo.xor_assign(&unit);
                self.rows.push((pivot, residual, combo));
                true
            }
        }
    }

    fn is_independent(&self, vec: &ParityMask) -> bool {
        let mut cur = vec.clone();
        for (pivot, row, _) in &self.rows {
            if cur.bit(*pivot) {
                cur.xor_assign(row);
            }
        }
        !cur.is_zero()
    }

    fn insert_plain(&mut self, vec: &ParityMask) -> bool {
        let mut cur = vec.clone();
        for (pivot, row, _) in &self.rows {
            if cur.bit(*pivot) {
                cur.xor_assign(row);
            }
        }
        let Some(pivot) = cur.first_set_bit() else {
            return false;
        };
        let dummy = ParityMask::zero(1);
        self.rows.push((pivot, cur, dummy));
        true
    }
}

/// Attempts to insert `candidate` into one of `batches[0..limit]` via Edmonds' matroid-partition
/// augmenting-path BFS. Returns `true` and mutates `batches` iff insertion succeeded.
fn matroid_augment_insert(
    num_qubits: usize,
    batches: &mut [Vec<usize>],
    vectors: &[ParityMask],
    candidate: usize,
) -> bool {
    let num_batches = batches.len();
    if num_batches == 0 {
        return false;
    }

    let bases: Vec<LinearBasis> = batches
        .iter()
        .map(|b| {
            let bv: Vec<ParityMask> = b.iter().map(|&vid| vectors[vid].clone()).collect();
            LinearBasis::from_batch(num_qubits, &bv)
        })
        .collect();

    // Parent record: for a visited vector index `vid`, store `(prev_vid, batch_idx_we_move_into)`
    // so we can rewind the augmenting path cleanly.
    let mut visited: BTreeSet<usize> = BTreeSet::new();
    let mut parent: BTreeMap<usize, (usize, usize)> = BTreeMap::new();
    let mut queue: VecDeque<usize> = VecDeque::new();

    visited.insert(candidate);
    queue.push_back(candidate);

    let mut found_free: Option<(usize, usize)> = None; // (vid, target_batch)
    while let Some(u) = queue.pop_front() {
        for (b_idx, basis) in bases.iter().enumerate() {
            // Skip if `u` already sits inside batch `b_idx`.
            if batches[b_idx].contains(&u) {
                continue;
            }
            let width = batches[b_idx].len();
            match basis.reduce(&vectors[u], width) {
                Err(_) => {
                    // Direct insertion into `b_idx` preserves independence!
                    found_free = Some((u, b_idx));
                    break;
                }
                Ok(combo) => {
                    for (pos, &w) in batches[b_idx].iter().enumerate() {
                        if combo.bit(pos) && visited.insert(w) {
                            parent.insert(w, (u, b_idx));
                            queue.push_back(w);
                        }
                    }
                }
            }
        }
        if found_free.is_some() {
            break;
        }
    }

    let Some((mut cur, target_batch)) = found_free else {
        return false;
    };

    // Apply swaps backward along the augmenting path on a scratch clone, and verify all
    // affected batches stay linearly independent (protects multi-hit same-batch paths).
    let mut trial: Vec<Vec<usize>> = batches.to_vec();
    let mut moves: Vec<(usize, usize)> = vec![(cur, target_batch)];
    while cur != candidate {
        let &(prev, prev_batch) = parent.get(&cur).expect("parent exists for visited node");
        moves.push((prev, prev_batch));
        cur = prev;
    }

    // Remove each displaced element from its old batch first, then push into its new batch.
    for &(vid, _) in &moves {
        if vid == candidate {
            continue;
        }
        for batch in trial.iter_mut() {
            if let Some(pos) = batch.iter().position(|&x| x == vid) {
                batch.remove(pos);
                break;
            }
        }
    }
    for (vid, dst_batch) in moves {
        trial[dst_batch].push(vid);
    }

    // Postcondition: every batch must remain linearly independent over GF(2).
    for batch in &trial {
        let mut basis = LinearBasis::new(num_qubits);
        for &vid in batch {
            if !basis.insert_plain(&vectors[vid]) {
                return false;
            }
        }
    }
    batches.clone_from_slice(&trial);

    true
}

/// Partitions `vectors` into minimum-count linearly independent GF(2) batches.
fn partition_independent_batches(num_qubits: usize, vectors: &[ParityMask]) -> Vec<Vec<usize>> {
    if vectors.is_empty() {
        return Vec::new();
    }

    // 1. Deterministic greedy max-rank basis packing.
    let mut batches: Vec<Vec<usize>> = Vec::new();
    let mut bases: Vec<LinearBasis> = Vec::new();
    for (vid, vec) in vectors.iter().enumerate() {
        let mut placed = false;
        for (b_idx, basis) in bases.iter_mut().enumerate() {
            if basis.insert_plain(vec) {
                batches[b_idx].push(vid);
                placed = true;
                break;
            }
        }
        if !placed {
            let mut basis = LinearBasis::new(num_qubits);
            let ok = basis.insert_plain(vec);
            debug_assert!(
                ok,
                "nonzero odd parity vector must be independent of empty basis"
            );
            batches.push(vec![vid]);
            bases.push(basis);
        }
    }

    // 2. Edmonds matroid-partition augmentation to minimize total batch count (= T-depth).
    if vectors.len() <= MAX_AUGMENT_TERMS {
        while batches.len() > 1 {
            // Try absorbing the smallest batch into the remaining batches.
            let smallest_idx = batches
                .iter()
                .enumerate()
                .min_by_key(|&(idx, b)| (b.len(), idx))
                .map(|(idx, _)| idx)
                .unwrap();

            let trial_items = batches[smallest_idx].clone();
            let mut reduced: Vec<Vec<usize>> = batches
                .iter()
                .enumerate()
                .filter(|&(idx, _)| idx != smallest_idx)
                .map(|(_, b)| b.clone())
                .collect();

            let mut all_ok = true;
            for item in trial_items {
                if !matroid_augment_insert(num_qubits, &mut reduced, vectors, item) {
                    all_ok = false;
                    break;
                }
            }
            if all_ok {
                batches = reduced;
            } else {
                break;
            }
        }
    }

    batches
}

/// Multiplies two `m × m` GF(2) row matrices: returns `A * B`.
fn mat_mul_gf2_any(a: &[ParityMask], b: &[ParityMask]) -> Vec<ParityMask> {
    let m = a.len();
    let mut out = Vec::with_capacity(m);
    for row_a in a {
        let mut acc = ParityMask::zero(m);
        for (col, row_b) in b.iter().enumerate() {
            if row_a.bit(col) {
                acc.xor_assign(row_b);
            }
        }
        out.push(acc);
    }
    out
}

/// Inverts an invertible `m × m` GF(2) row matrix.
fn invert_gf2_any(matrix: &[ParityMask]) -> Result<Vec<ParityMask>, FtqcError> {
    let m = matrix.len();
    let mut mat = matrix.to_vec();
    let mut inv: Vec<ParityMask> = (0..m).map(|i| ParityMask::unit(m, i)).collect();

    for col in 0..m {
        let Some(pivot) = (col..m).find(|&r| mat[r].bit(col)) else {
            return Err(FtqcError::InvalidCircuitGraph(format!(
                "singular GF(2) parity matrix of dimension {m} in T-par"
            )));
        };
        if pivot != col {
            mat.swap(col, pivot);
            inv.swap(col, pivot);
        }
        let pm = mat[col].clone();
        let pi = inv[col].clone();
        for r in 0..m {
            if r != col && mat[r].bit(col) {
                mat[r].xor_assign(&pm);
                inv[r].xor_assign(&pi);
            }
        }
    }
    Ok(inv)
}

/// Forward-simulates `(control, target)` CNOT ops starting from `I_m`.
fn simulate_cnot_any(ops: &[(usize, usize)], m: usize) -> Vec<ParityMask> {
    let mut mat: Vec<ParityMask> = (0..m).map(|i| ParityMask::unit(m, i)).collect();
    for &(c, t) in ops {
        let rc = mat[c].clone();
        mat[t].xor_assign(&rc);
    }
    mat
}

/// Synthesizes `target ∈ GL(m, F_2)` into `(control, target)` CNOT pairs.
/// Reuses `qcc`'s Patel–Markov–Hayes synthesizer for `m <= 64`, with clean Gaussian elimination
/// fallback for `m > 64`.
fn synthesize_cnot_any(target: &[ParityMask], m: usize) -> Result<Vec<(usize, usize)>, FtqcError> {
    if m <= 64 {
        let t_u64: Vec<u64> = target.iter().map(ParityMask::to_u64_strict).collect();
        if let Ok(ops) = synthesize_linear_cnot_best(&t_u64, m) {
            return Ok(ops);
        }
    }

    // Pure Gaussian elimination fallback for arbitrary `m`.
    let mut mat = target.to_vec();
    let mut ops: Vec<(usize, usize)> = Vec::new();
    for col in 0..m {
        if !mat[col].bit(col) {
            let Some(pivot) = ((col + 1)..m).find(|&r| mat[r].bit(col)) else {
                return Err(FtqcError::InvalidCircuitGraph(format!(
                    "singular parity transition matrix of dimension {m}"
                )));
            };
            let rp = mat[pivot].clone();
            mat[col].xor_assign(&rp);
            ops.push((pivot, col));
        }
        let pm = mat[col].clone();
        for (r, row) in mat.iter_mut().enumerate().take(m) {
            if r != col && row.bit(col) {
                row.xor_assign(&pm);
                ops.push((col, r));
            }
        }
    }
    ops.reverse();
    debug_assert_eq!(simulate_cnot_any(&ops, m), target);
    Ok(ops)
}

/// Completes a linearly independent `batch` of parity masks into an invertible `m × m` matrix
/// maximizing wire overlap with `current_l`. Returns `(matrix, batch_wire_assignments)`.
fn complete_batch_matrix(
    m: usize,
    batch: &[ParityMask],
    current_l: &[ParityMask],
) -> (Vec<ParityMask>, Vec<usize>) {
    let mut rows: Vec<Option<ParityMask>> = vec![None; m];
    let mut assigned_wires: Vec<Option<usize>> = vec![None; batch.len()];
    let mut basis = LinearBasis::new(m);

    // 1. Place any batch vector that already matches an unused wire in `current_l` (0 CNOTs!).
    for (bi, vec) in batch.iter().enumerate() {
        if let Some(wire) = (0..m).find(|&w| rows[w].is_none() && current_l[w] == *vec) {
            rows[wire] = Some(vec.clone());
            assigned_wires[bi] = Some(wire);
            let ok = basis.insert_plain(vec);
            debug_assert!(ok);
        }
    }

    // 2. Place remaining batch vectors into the first free slots.
    for (bi, vec) in batch.iter().enumerate() {
        if assigned_wires[bi].is_some() {
            continue;
        }
        let wire = (0..m)
            .find(|&w| rows[w].is_none())
            .expect("batch.len() <= m");
        rows[wire] = Some(vec.clone());
        assigned_wires[bi] = Some(wire);
        let ok = basis.insert_plain(vec);
        debug_assert!(ok);
    }

    // 3. Complete remaining slots preferring `current_l[w]` whenever linearly independent.
    for w in 0..m {
        if rows[w].is_some() {
            continue;
        }
        if basis.is_independent(&current_l[w]) {
            rows[w] = Some(current_l[w].clone());
            basis.insert_plain(&current_l[w]);
        }
    }

    // 4. Fill any remaining dependent slots with standard basis vectors.
    for row in rows.iter_mut().take(m) {
        if row.is_some() {
            continue;
        }
        let filler = (0..m)
            .map(|b| ParityMask::unit(m, b))
            .find(|e| basis.insert_plain(e))
            .expect("full-rank completion always exists");
        *row = Some(filler);
    }

    let matrix: Vec<ParityMask> = rows.into_iter().map(Option::unwrap).collect();
    let wires: Vec<usize> = assigned_wires.into_iter().map(Option::unwrap).collect();
    (matrix, wires)
}

/// Metrics of a local slice op sequence (`(t_count, t_depth, cx_count)`).
fn slice_metrics(ops: &[SliceOp], m: usize) -> (usize, usize, usize) {
    let mut t_count = 0usize;
    let mut cx_count = 0usize;
    let mut depth = vec![0usize; m];
    for op in ops {
        match *op {
            SliceOp::Cx(c, t) => {
                cx_count += 1;
                let d = depth[c].max(depth[t]);
                depth[c] = d;
                depth[t] = d;
            }
            SliceOp::DiagZ { qubit, k8 } => {
                if k8 % 2 == 1 {
                    t_count += 1;
                    depth[qubit] += 1;
                }
            }
        }
    }
    let t_depth = depth.into_iter().max().unwrap_or(0);
    (t_count, t_depth, cx_count)
}

/// Emits minimal diagonal `Z` rotation `exp(-i * k8 * (pi/8) * Z)` as `SliceOp`s.
fn push_diag_z_ops(out: &mut Vec<SliceOp>, qubit: usize, k8: u8) {
    match k8 % 8 {
        0 => {}
        1 | 2 | 4 | 6 | 7 => out.push(SliceOp::DiagZ { qubit, k8: k8 % 8 }),
        3 => {
            out.push(SliceOp::DiagZ { qubit, k8: 2 });
            out.push(SliceOp::DiagZ { qubit, k8: 1 });
        }
        5 => {
            out.push(SliceOp::DiagZ { qubit, k8: 4 });
            out.push(SliceOp::DiagZ { qubit, k8: 1 });
        }
        _ => unreachable!(),
    }
}

/// Attempts `T`-par resynthesis on a single maximal slice of global-qubit `SliceOp`s.
/// Returns `Some(new_global_ops)` strictly when `(new_t, new_t_depth, new_cx) < (old_t, old_t_depth, old_cx)`
/// (actually replacing only when `(new_t, new_t_depth) < (old_t, old_t_depth)` OR tying both with
/// strictly lower `cx_count`).
fn optimize_slice(slice: &[SliceOp]) -> Result<Option<Vec<SliceOp>>, FtqcError> {
    if slice.is_empty() {
        return Ok(None);
    }

    // Map active global qubits in deterministic ascending order onto compact local indices `0..m`.
    let mut active_set: BTreeSet<usize> = BTreeSet::new();
    for op in slice {
        match *op {
            SliceOp::Cx(c, t) => {
                active_set.insert(c);
                active_set.insert(t);
            }
            SliceOp::DiagZ { qubit, .. } => {
                active_set.insert(qubit);
            }
        }
    }
    let active_qubits: Vec<usize> = active_set.into_iter().collect();
    let m = active_qubits.len();
    let mut global_to_local: BTreeMap<usize, usize> = BTreeMap::new();
    for (local, &global) in active_qubits.iter().enumerate() {
        global_to_local.insert(global, local);
    }

    let local_slice: Vec<SliceOp> = slice
        .iter()
        .map(|op| match *op {
            SliceOp::Cx(c, t) => SliceOp::Cx(global_to_local[&c], global_to_local[&t]),
            SliceOp::DiagZ { qubit, k8 } => SliceOp::DiagZ {
                qubit: global_to_local[&qubit],
                k8,
            },
        })
        .collect();

    let old_metrics = slice_metrics(&local_slice, m);
    if old_metrics.0 == 0 && old_metrics.2 == 0 {
        return Ok(None);
    }

    // 1. Forward-simulate parity matrix `L_target` and accumulate mod-8 phase polynomial.
    let mut l_target: Vec<ParityMask> = (0..m).map(|i| ParityMask::unit(m, i)).collect();
    let mut phase_map: BTreeMap<ParityMask, u8> = BTreeMap::new();
    for op in &local_slice {
        match *op {
            SliceOp::Cx(c, t) => {
                let rc = l_target[c].clone();
                l_target[t].xor_assign(&rc);
            }
            SliceOp::DiagZ { qubit, k8 } => {
                let k = k8 % 8;
                if k != 0 {
                    let entry = phase_map.entry(l_target[qubit].clone()).or_insert(0);
                    *entry = (*entry + k) % 8;
                }
            }
        }
    }

    phase_map.retain(|mask, k| !mask.is_zero() && *k != 0);

    let mut odd_masks: Vec<ParityMask> = Vec::new();
    let mut odd_exps: Vec<u8> = Vec::new();
    let mut even_terms: BTreeMap<ParityMask, u8> = BTreeMap::new();
    for (mask, k) in phase_map {
        if k % 2 == 1 {
            odd_masks.push(mask);
            odd_exps.push(k);
        } else {
            even_terms.insert(mask, k);
        }
    }

    // 2. Partition odd-`k` terms into minimum-`T`-depth linearly independent batches.
    let batches = partition_independent_batches(m, &odd_masks);

    // 3. Emit CNOT transitions, parallel `T`/`Tdg` layers, and opportunistic even-`k` Cliffords.
    let mut l_cur: Vec<ParityMask> = (0..m).map(|i| ParityMask::unit(m, i)).collect();
    let mut out_local: Vec<SliceOp> = Vec::new();

    let flush_available_evens = |l_cur: &[ParityMask],
                                 even_terms: &mut BTreeMap<ParityMask, u8>,
                                 out: &mut Vec<SliceOp>| {
        for (wire, row) in l_cur.iter().enumerate() {
            if let Some(k) = even_terms.remove(row) {
                push_diag_z_ops(out, wire, k);
            }
        }
    };

    flush_available_evens(&l_cur, &mut even_terms, &mut out_local);

    for batch_ids in &batches {
        let batch_vecs: Vec<ParityMask> =
            batch_ids.iter().map(|&id| odd_masks[id].clone()).collect();
        let (m_next, wires) = complete_batch_matrix(m, &batch_vecs, &l_cur);
        let l_inv = invert_gf2_any(&l_cur)?;
        let transition = mat_mul_gf2_any(&m_next, &l_inv);
        let cxs = synthesize_cnot_any(&transition, m)?;
        for (c, t) in cxs {
            out_local.push(SliceOp::Cx(c, t));
        }
        l_cur = m_next;

        for (&id, &wire) in batch_ids.iter().zip(wires.iter()) {
            push_diag_z_ops(&mut out_local, wire, odd_exps[id]);
        }
        flush_available_evens(&l_cur, &mut even_terms, &mut out_local);
    }

    // Emit any remaining even-`k` Clifford terms by batching them as independent layers.
    if !even_terms.is_empty() {
        let ev_masks: Vec<ParityMask> = even_terms.keys().cloned().collect();
        let ev_exps: Vec<u8> = even_terms.values().copied().collect();
        let ev_batches = partition_independent_batches(m, &ev_masks);
        for batch_ids in &ev_batches {
            let batch_vecs: Vec<ParityMask> =
                batch_ids.iter().map(|&id| ev_masks[id].clone()).collect();
            let (m_next, wires) = complete_batch_matrix(m, &batch_vecs, &l_cur);
            let l_inv = invert_gf2_any(&l_cur)?;
            let transition = mat_mul_gf2_any(&m_next, &l_inv);
            let cxs = synthesize_cnot_any(&transition, m)?;
            for (c, t) in cxs {
                out_local.push(SliceOp::Cx(c, t));
            }
            l_cur = m_next;
            for (&id, &wire) in batch_ids.iter().zip(wires.iter()) {
                push_diag_z_ops(&mut out_local, wire, ev_exps[id]);
            }
        }
    }

    // 4. Final transition `L_cur -> L_target`.
    if l_cur != l_target {
        let l_inv = invert_gf2_any(&l_cur)?;
        let transition = mat_mul_gf2_any(&l_target, &l_inv);
        let cxs = synthesize_cnot_any(&transition, m)?;
        for (c, t) in cxs {
            out_local.push(SliceOp::Cx(c, t));
        }
    }

    let new_metrics = slice_metrics(&out_local, m);
    let improved = (new_metrics.0, new_metrics.1) < (old_metrics.0, old_metrics.1)
        || (new_metrics.0 == old_metrics.0
            && new_metrics.1 == old_metrics.1
            && new_metrics.2 < old_metrics.2);
    if !improved {
        return Ok(None);
    }

    let mapped: Vec<SliceOp> = out_local
        .into_iter()
        .map(|op| match op {
            SliceOp::Cx(c, t) => SliceOp::Cx(active_qubits[c], active_qubits[t]),
            SliceOp::DiagZ { qubit, k8 } => SliceOp::DiagZ {
                qubit: active_qubits[qubit],
                k8,
            },
        })
        .collect();
    Ok(Some(mapped))
}

fn emit_slice_op(circuit: &mut Circuit, op: &SliceOp) -> Result<(), FtqcError> {
    match *op {
        SliceOp::Cx(c, t) => circuit
            .add_operation(Operation::custom_gate(
                "cx",
                vec![QubitId(c), QubitId(t)],
                vec![],
            ))
            .map(|_| ())
            .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string())),
        SliceOp::DiagZ { qubit, k8 } => {
            let gate = match k8 % 8 {
                0 => return Ok(()),
                1 => "t",
                2 => "s",
                4 => "z",
                6 => "sdg",
                7 => "tdg",
                _ => unreachable!("push_diag_z_ops emits only single-gate k8 values"),
            };
            circuit
                .add_operation(Operation::custom_gate(gate, vec![QubitId(qubit)], vec![]))
                .map(|_| ())
                .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))
        }
    }
}

/// Runs `T`-par phase-polynomial optimization across all maximal `{cx, z, s, sdg, t, tdg}`
/// (+ exact `k*pi/4` `rz`) slices in `circuit`.
///
/// Boundaries (`h, x, y, cz, measure, reset, control_flow`, non-`k*pi/4` rotations) are
/// preserved verbatim in topological order.
pub fn t_par_optimize(circuit: &Circuit) -> Result<TParResult, FtqcError> {
    let before = estimate_ftqc_resources(circuit)?;
    let order: Vec<OperationId> = circuit
        .graph
        .deterministic_topological_order()
        .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;

    let mut out = Circuit::new(circuit.name.clone());
    if circuit.num_qubits() > 0 {
        out.add_quantum_register("q", circuit.num_qubits())
            .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
    }
    if circuit.num_classical_bits() > 0 {
        out.add_classical_register("c", circuit.num_classical_bits())
            .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
    }

    let mut pending_slice: Vec<SliceOp> = Vec::new();
    let mut pending_orig_ops: Vec<Operation> = Vec::new();
    let mut slices_inspected = 0usize;
    let mut slices_replaced = 0usize;

    let flush_slice = |out: &mut Circuit,
                       pending_slice: &mut Vec<SliceOp>,
                       pending_orig_ops: &mut Vec<Operation>,
                       inspected: &mut usize,
                       replaced: &mut usize|
     -> Result<(), FtqcError> {
        if pending_slice.is_empty() {
            return Ok(());
        }
        *inspected += 1;
        if let Some(opt_ops) = optimize_slice(pending_slice)? {
            *replaced += 1;
            for op in &opt_ops {
                emit_slice_op(out, op)?;
            }
        } else {
            for orig in pending_orig_ops.iter() {
                out.add_operation(orig.clone())
                    .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
            }
        }
        pending_slice.clear();
        pending_orig_ops.clear();
        Ok(())
    };

    for op_id in order {
        let Some(node) = circuit.graph.get_node(op_id) else {
            continue;
        };
        if let Some(slice_op) = classify_slice_op(&node.operation)? {
            pending_slice.push(slice_op);
            pending_orig_ops.push(node.operation.clone());
        } else {
            flush_slice(
                &mut out,
                &mut pending_slice,
                &mut pending_orig_ops,
                &mut slices_inspected,
                &mut slices_replaced,
            )?;
            out.add_operation(node.operation.clone())
                .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
        }
    }
    flush_slice(
        &mut out,
        &mut pending_slice,
        &mut pending_orig_ops,
        &mut slices_inspected,
        &mut slices_replaced,
    )?;

    let after = estimate_ftqc_resources(&out)?;
    if (after.t_count, after.t_depth) > (before.t_count, before.t_depth)
        || (after.t_count == before.t_count
            && after.t_depth == before.t_depth
            && after.cnot_count > before.cnot_count)
    {
        return Ok(TParResult {
            circuit: circuit.clone(),
            slices_inspected,
            slices_replaced: 0,
            t_count_before: before.t_count,
            t_count_after: before.t_count,
            t_depth_before: before.t_depth,
            t_depth_after: before.t_depth,
            cnot_count_before: before.cnot_count,
            cnot_count_after: before.cnot_count,
        });
    }

    Ok(TParResult {
        circuit: out,
        slices_inspected,
        slices_replaced,
        t_count_before: before.t_count,
        t_count_after: after.t_count,
        t_depth_before: before.t_depth,
        t_depth_after: after.t_depth,
        cnot_count_before: before.cnot_count,
        cnot_count_after: after.cnot_count,
    })
}
