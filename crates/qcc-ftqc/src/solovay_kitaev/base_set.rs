//! Deterministic single-qubit `Clifford+T` gate alphabet, 24-element Clifford group,
//! and deduplicated BFS basic approximation net (`ADR-0015`, `V4-S08.P129.T01`).

use std::collections::{BTreeMap, VecDeque};

use serde::{Deserialize, Serialize};

use qcc::quantum::gate_matrix::{matrix_h, matrix_s, matrix_sdg, matrix_t, matrix_tdg, Matrix2x2};

use crate::solovay_kitaev::commutator::{normalize_to_su2, Su2Quat};

/// Single-qubit elementary `Clifford+T` output gate alphabet (`{h, s, sdg, t, tdg}`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum CliffordTGate {
    /// Hadamard gate `H`.
    H,
    /// Phase gate `S = diag(1, i)`.
    S,
    /// Adjoint phase gate `S† = diag(1, -i)`.
    Sdg,
    /// `T = diag(1, e^{i pi/4})` gate.
    T,
    /// Adjoint `T† = diag(1, e^{-i pi/4})` gate.
    Tdg,
}

impl CliffordTGate {
    /// Canonical lowercase OpenQASM / QccIR gate mnemonic.
    #[inline]
    pub const fn mnemonic(self) -> &'static str {
        match self {
            Self::H => "h",
            Self::S => "s",
            Self::Sdg => "sdg",
            Self::T => "t",
            Self::Tdg => "tdg",
        }
    }

    /// Exact `2x2` unitary matrix matching QCC's gate conventions.
    #[inline]
    pub fn matrix(self) -> Matrix2x2 {
        match self {
            Self::H => matrix_h(),
            Self::S => matrix_s(),
            Self::Sdg => matrix_sdg(),
            Self::T => matrix_t(),
            Self::Tdg => matrix_tdg(),
        }
    }

    /// Exact `SU(2)` unit quaternion representation (`det = 1`).
    #[inline]
    pub fn su2_quat(self) -> Su2Quat {
        let (m, _) = normalize_to_su2(&self.matrix(), "CliffordTGate").expect("exact unitary");
        Su2Quat::from_su2_matrix(&m)
    }

    /// Exact inverse gate.
    #[inline]
    pub const fn inverse(self) -> Self {
        match self {
            Self::H => Self::H,
            Self::S => Self::Sdg,
            Self::Sdg => Self::S,
            Self::T => Self::Tdg,
            Self::Tdg => Self::T,
        }
    }

    /// Returns `true` iff this gate consumes a magic `|T>` state (`T` or `Tdg`).
    #[inline]
    pub const fn is_t_gate(self) -> bool {
        matches!(self, Self::T | Self::Tdg)
    }

    /// Phase power exponent in `Z_8` for diagonal phase gates (`S`/`Sdg`/`T`/`Tdg`), else `None`.
    #[inline]
    pub const fn z8_power(self) -> Option<u8> {
        match self {
            Self::T => Some(1),
            Self::S => Some(2),
            Self::Sdg => Some(6),
            Self::Tdg => Some(7),
            Self::H => None,
        }
    }
}

/// Evaluates a gate sequence in QCC left-multiplication execution order
/// (`gates[0]` runs first, `gates[len-1]` runs last).
pub fn evaluate_sequence_matrix(gates: &[CliffordTGate]) -> Matrix2x2 {
    let mut acc = Matrix2x2::identity();
    for g in gates {
        acc = g.matrix().matmul(&acc);
    }
    acc
}

/// Evaluates a gate sequence directly as an `SU(2)` unit quaternion.
pub fn evaluate_sequence_quat(gates: &[CliffordTGate]) -> Su2Quat {
    let mut acc = Su2Quat::identity();
    let h = CliffordTGate::H.su2_quat();
    let s = CliffordTGate::S.su2_quat();
    let sdg = CliffordTGate::Sdg.su2_quat();
    let t = CliffordTGate::T.su2_quat();
    let tdg = CliffordTGate::Tdg.su2_quat();
    for g in gates {
        let q = match g {
            CliffordTGate::H => h,
            CliffordTGate::S => s,
            CliffordTGate::Sdg => sdg,
            CliffordTGate::T => t,
            CliffordTGate::Tdg => tdg,
        };
        acc = q.compose(acc);
    }
    acc.renormalize()
}

/// Returns the inverse gate sequence (reversed order, each gate inverted).
pub fn invert_sequence(gates: &[CliffordTGate]) -> Vec<CliffordTGate> {
    gates.iter().rev().map(|g| g.inverse()).collect()
}

/// Counts `T` / `Tdg` gates in a sequence.
#[inline]
pub fn count_t_gates(gates: &[CliffordTGate]) -> usize {
    gates.iter().filter(|g| g.is_t_gate()).count()
}

/// Deterministic entry in the Clifford group or BFS basic approximation net.
#[derive(Clone, Debug, PartialEq)]
pub struct NetEntry {
    /// Gate sequence in execution order (`gates[0]` first).
    pub gates: Vec<CliffordTGate>,
    /// Canonical `SU(2)` quaternion representation of `gates`.
    pub quat: Su2Quat,
    /// Number of `T` / `Tdg` gates in `gates`.
    pub t_count: usize,
}

/// Deduplication tolerance in phase-invariant spectral operator distance.
const DEDUP_DIST_TOL: f64 = 1e-8;
/// Quantization scale for spatial bucket lookup in `BTreeMap`.
const KEY_SCALE: f64 = 1e6;

/// Inserts `(quat, gates)` into a deterministic bucketed table if no existing entry lies
/// within `DEDUP_DIST_TOL` modulo global phase.
fn insert_unique(
    buckets: &mut BTreeMap<[i64; 4], Vec<usize>>,
    entries: &mut Vec<NetEntry>,
    quat: Su2Quat,
    gates: Vec<CliffordTGate>,
) -> bool {
    let q = quat.canonical_sign();
    let key = q.canonical_key(KEY_SCALE);
    // Check immediate neighboring buckets to prevent boundary duplicates.
    let mut is_dup = false;
    'search: for dc in -1..=1 {
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let nk = [key[0] + dc, key[1] + dx, key[2] + dy, key[3] + dz];
                    if let Some(indices) = buckets.get(&nk) {
                        for &idx in indices {
                            if entries[idx].quat.phase_invariant_dist(q) <= DEDUP_DIST_TOL {
                                is_dup = true;
                                break 'search;
                            }
                        }
                    }
                }
            }
        }
    }
    if is_dup {
        return false;
    }
    let idx = entries.len();
    let t_count = count_t_gates(&gates);
    entries.push(NetEntry {
        gates,
        quat: q,
        t_count,
    });
    buckets.entry(key).or_default().push(idx);
    true
}

/// Generates the exact 24-element single-qubit Clifford group in `{H, S, Sdg}` via
/// deterministic shortest-length BFS.
pub fn generate_clifford_group_24() -> Vec<NetEntry> {
    let generators = [
        (CliffordTGate::H, CliffordTGate::H.su2_quat()),
        (CliffordTGate::S, CliffordTGate::S.su2_quat()),
        (CliffordTGate::Sdg, CliffordTGate::Sdg.su2_quat()),
    ];
    let mut entries = Vec::with_capacity(24);
    let mut buckets: BTreeMap<[i64; 4], Vec<usize>> = BTreeMap::new();
    let mut queue = VecDeque::new();

    insert_unique(&mut buckets, &mut entries, Su2Quat::identity(), Vec::new());
    queue.push_back((Su2Quat::identity(), Vec::<CliffordTGate>::new()));

    while let Some((q, seq)) = queue.pop_front() {
        for &(g, gq) in &generators {
            if let Some(&last) = seq.last() {
                if last.inverse() == g {
                    continue;
                }
            }
            let next_q = gq.compose(q).renormalize();
            let mut next_seq = seq.clone();
            next_seq.push(g);
            if insert_unique(&mut buckets, &mut entries, next_q, next_seq.clone()) {
                queue.push_back((next_q, next_seq));
            }
        }
    }
    debug_assert_eq!(entries.len(), 24);
    entries
}

/// Generates all distinct single-`T` unitaries (`C1 * T * C2` modulo global phase)
/// using exact shortest sequences over `{H, S, Sdg, T, Tdg}`.
///
/// Covers `T`, `Tdg`, `Rz(k*pi/4)`, `Rx(k*pi/4)`, `Ry(k*pi/4)` for all odd `k`, and every
/// Clifford-conjugated `T` gate (`72` unique elements).
pub fn generate_single_t_coset(cliffords: &[NetEntry]) -> Vec<NetEntry> {
    let t_q = CliffordTGate::T.su2_quat();
    let mut candidates: Vec<(usize, Vec<CliffordTGate>, Su2Quat)> = Vec::new();
    for c2 in cliffords {
        let mid_q = t_q.compose(c2.quat).renormalize();
        for c1 in cliffords {
            let full_q = c1.quat.compose(mid_q).renormalize().canonical_sign();
            let mut seq = Vec::with_capacity(c2.gates.len() + 1 + c1.gates.len());
            seq.extend_from_slice(&c2.gates);
            seq.push(CliffordTGate::T);
            seq.extend_from_slice(&c1.gates);
            let simplified = crate::solovay_kitaev::peephole_simplify(&seq);
            let t_cnt = count_t_gates(&simplified);
            if t_cnt != 1 {
                continue;
            }
            candidates.push((simplified.len(), simplified, full_q));
        }
    }
    // Sort deterministically by `(gate_len, gate_order)` so minimal canonical form wins.
    candidates.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

    let mut entries = Vec::with_capacity(72);
    let mut buckets: BTreeMap<[i64; 4], Vec<usize>> = BTreeMap::new();
    for (_, seq, q) in candidates {
        insert_unique(&mut buckets, &mut entries, q, seq);
    }
    entries
}

/// Deduplicated deterministic BFS basic approximation net over `{H, T, Tdg}` (seeded with
/// all 24 single-qubit Cliffords so every exact Clifford is always in the net at `0` `T`).
#[derive(Clone, Debug)]
pub struct BasicApproximationNet {
    entries: Vec<NetEntry>,
    cliffords: Vec<NetEntry>,
    single_t: Vec<NetEntry>,
    base_depth: usize,
}

impl BasicApproximationNet {
    /// Builds a deterministic net up to `max_t_depth` extra `{H, T, Tdg}` layers and at most
    /// `max_entries` unique unitaries modulo global phase.
    pub fn build(max_depth: usize, max_entries: usize) -> Self {
        let cliffords = generate_clifford_group_24();
        let single_t = generate_single_t_coset(&cliffords);

        let mut entries = Vec::with_capacity(max_entries.min(16_384));
        let mut buckets: BTreeMap<[i64; 4], Vec<usize>> = BTreeMap::new();
        let mut queue = VecDeque::new();

        // Seed with all 24 Cliffords (depth 0) so base lookup never drops exact Cliffords.
        for c in &cliffords {
            if entries.len() >= max_entries {
                break;
            }
            if insert_unique(&mut buckets, &mut entries, c.quat, c.gates.clone()) {
                queue.push_back((0usize, c.quat, c.gates.clone()));
            }
        }
        // Seed with `{H, T, Tdg}` expansions in strict BFS order.
        let step_gens = [
            (CliffordTGate::H, CliffordTGate::H.su2_quat()),
            (CliffordTGate::T, CliffordTGate::T.su2_quat()),
            (CliffordTGate::Tdg, CliffordTGate::Tdg.su2_quat()),
        ];

        // Also seed `single_t` coset at depth 1 (always small, 72 entries) for uniform coverage.
        if max_depth >= 1 {
            for st in &single_t {
                if entries.len() >= max_entries {
                    break;
                }
                if insert_unique(&mut buckets, &mut entries, st.quat, st.gates.clone()) {
                    queue.push_back((1usize, st.quat, st.gates.clone()));
                }
            }
        }

        while let Some((depth, q, seq)) = queue.pop_front() {
            if depth >= max_depth || entries.len() >= max_entries {
                continue;
            }
            for &(g, gq) in &step_gens {
                if let Some(&last) = seq.last() {
                    if last.inverse() == g {
                        continue;
                    }
                    // Skip redundant T;T;T;T or Tdg;Tdg;Tdg;Tdg runs (length >= 4).
                    if (g == CliffordTGate::T || g == CliffordTGate::Tdg)
                        && seq.len() >= 3
                        && seq[seq.len() - 1] == g
                        && seq[seq.len() - 2] == g
                        && seq[seq.len() - 3] == g
                    {
                        continue;
                    }
                }
                let next_q = gq.compose(q).renormalize();
                let mut next_seq = seq.clone();
                next_seq.push(g);
                if insert_unique(&mut buckets, &mut entries, next_q, next_seq.clone()) {
                    queue.push_back((depth + 1, next_q, next_seq));
                    if entries.len() >= max_entries {
                        break;
                    }
                }
            }
        }

        Self {
            entries,
            cliffords,
            single_t,
            base_depth: max_depth,
        }
    }

    /// Number of unique entries in the approximation net.
    #[inline]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if the net is empty.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Configured BFS depth limit.
    #[inline]
    pub fn base_depth(&self) -> usize {
        self.base_depth
    }

    /// All entries in deterministic insertion order.
    #[inline]
    pub fn entries(&self) -> &[NetEntry] {
        &self.entries
    }

    /// The exact 24-element single-qubit Clifford group.
    #[inline]
    pub fn cliffords(&self) -> &[NetEntry] {
        &self.cliffords
    }

    /// The exact 72-element single-`T` Clifford coset (`C1 * T * C2`).
    #[inline]
    pub fn single_t_coset(&self) -> &[NetEntry] {
        &self.single_t
    }

    /// Finds the deterministic nearest entry in the net to `target` modulo global phase.
    ///
    /// Maximizes `|dot(target, entry)|`; ties break deterministically by `(t_count, gate_len, index)`.
    pub fn find_nearest(&self, target: Su2Quat) -> (&NetEntry, f64) {
        let mut best_idx = 0usize;
        let mut best_dot = -1.0f64;
        for (idx, entry) in self.entries.iter().enumerate() {
            let d = target.dot(entry.quat).abs();
            if d > best_dot + 1e-15 {
                best_dot = d;
                best_idx = idx;
            } else if (d - best_dot).abs() <= 1e-15 {
                let cur = &self.entries[best_idx];
                if (entry.t_count, entry.gates.len()) < (cur.t_count, cur.gates.len()) {
                    best_dot = d;
                    best_idx = idx;
                }
            }
        }
        let chosen = &self.entries[best_idx];
        let dist = target.phase_invariant_dist(chosen.quat);
        (chosen, dist)
    }
}
