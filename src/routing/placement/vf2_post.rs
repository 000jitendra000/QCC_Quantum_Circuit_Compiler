//! Post-routing `VF2PostLayout` isomorphic physical subgraph remapping.
//!
//! Given a routed physical circuit touching active physical subset $P_{\text{used}}$,
//! searches for an isomorphic physical qubit subset $P'_{\text{used}}$ on `Target`
//! that improves a pluggable [`SubgraphScore`] (calibrated gate/readout error when
//! available in `TargetCalibration`; otherwise explicitly `None` per the Explicit
//! Unknown Principle).
//!
//! # Critical Correctness Guarantees
//! When a strictly better physical-to-physical isomorphism $\sigma$ is accepted:
//! 1. $\sigma$ is extended deterministically to a bijection on `0..num_physical`.
//! 2. **Every** physical operation (`Gate`, `Measure`, `Reset`, `Barrier`) in the circuit
//!    is remapped through $\sigma$ in topological order, preserving classical wires,
//!    dependency hazards (RAW/WAR/WAW), and explicit circuit `global_phase`.
//! 3. **All three** layouts (`initial`, `current`, `final_layout`) inside [`CircuitLayout`]
//!    are composed with $\sigma$ identically so ADR-0001 layout-aware equivalence holds.
//! 4. Target legality (including directed 2Q gates, 1Q gates, `measure`, and `reset`) is
//!    verified for every operation under $\sigma$ before accepting.

use serde::{Deserialize, Serialize};

use crate::ir::circuit::Circuit;
use crate::ir::operation::Operation;
use crate::ir::wire::QubitId;
use crate::routing::layout::CircuitLayout;
use crate::routing::layout_map::LayoutMap;
use crate::routing::placement::strategy::PlacementError;
use crate::routing::placement::vf2::{
    find_vf2_matches, PatternGraph, TargetGraph, DEFAULT_VF2_CALL_LIMIT, DEFAULT_VF2_MAX_TRIALS,
};
use crate::target::model::Target;
use crate::target::operation::{PhysicalQubitId, TargetOpId};

/// Default DFS recursive call limit for post-routing `VF2PostLayout`.
pub const DEFAULT_VF2_POST_CALL_LIMIT: usize = 50_000;

/// Default maximum number of isomorphic embeddings evaluated by `VF2PostLayout`.
pub const DEFAULT_VF2_POST_MAX_TRIALS: usize = 128;

/// Maximum error clamp used inside `-ln(1 - e)` so `e = 1.0` stays finite and ordered.
const MAX_ERR_CLAMP: f64 = 1.0 - 1e-12;

/// Configuration for post-routing `VF2PostLayout` optimization.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Vf2PostLayoutConfig {
    /// Maximum recursive DFS search calls permitted.
    pub call_limit: usize,
    /// Maximum number of isomorphic physical embeddings evaluated.
    pub max_trials: usize,
    /// Enforce strict directed two-qubit gate legality during embedding search (default: `true`).
    pub strict_direction: bool,
    /// When calibration error data is completely absent (`total_error == None`), whether to
    /// accept a strictly lower canonical physical index sum. Defaults to `false` to avoid
    /// churning uncalibrated layouts unnecessarily.
    pub prefer_lower_index_when_uncalibrated: bool,
}

impl Default for Vf2PostLayoutConfig {
    fn default() -> Self {
        Self {
            call_limit: DEFAULT_VF2_CALL_LIMIT.min(DEFAULT_VF2_POST_CALL_LIMIT),
            max_trials: DEFAULT_VF2_MAX_TRIALS.max(DEFAULT_VF2_POST_MAX_TRIALS),
            strict_direction: true,
            prefer_lower_index_when_uncalibrated: false,
        }
    }
}

/// Pluggable evaluation score for a candidate physical subgraph embedding.
///
/// Follows the Explicit Unknown Principle: `total_error` is `None` whenever any
/// evaluated operation lacks calibration error data (never defaulted to zero).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SubgraphScore {
    /// Total circuit error estimate $1 - \prod_i (1 - e_i)$ if ALL evaluated operations have
    /// calibrated error estimates; `None` if calibration is absent or incomplete.
    pub total_error: Option<f64>,
    /// Sum of calibrated error estimates across known operations (used only when comparing
    /// equal non-zero `calibrated_ops` coverage).
    pub known_error_sum: f64,
    /// Count of evaluated operations that carried finite calibration error estimates.
    pub calibrated_ops: usize,
    /// Total operations evaluated (1Q/2Q gates and measurements).
    pub total_ops: usize,
    /// Deterministic tie-break: sum of physical qubit indices in the active embedding.
    pub canonical_index_sum: usize,
    /// Optional sum of static `|zz_crosstalk_hz|` across active 2Q pairs in the embedding
    /// (used only as a tie-breaker when calibrated; strictly `None` when absent).
    pub crosstalk_hz_sum: Option<f64>,
}

impl SubgraphScore {
    /// Returns `true` if `self` is strictly superior to `current`.
    pub fn is_strictly_better_than(&self, current: &Self, allow_uncalibrated_index: bool) -> bool {
        const EPS: f64 = 1e-12;
        match (self.total_error, current.total_error) {
            (Some(cand_e), Some(curr_e)) => {
                if cand_e + EPS < curr_e {
                    return true;
                }
                if (cand_e - curr_e).abs() <= EPS {
                    if let (Some(cx), Some(cur_cx)) =
                        (self.crosstalk_hz_sum, current.crosstalk_hz_sum)
                    {
                        if cx + 1e-9 < cur_cx {
                            return true;
                        }
                        if cur_cx + 1e-9 < cx {
                            return false;
                        }
                    }
                    if allow_uncalibrated_index {
                        return self.canonical_index_sum < current.canonical_index_sum;
                    }
                }
                false
            }
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (None, None) => {
                if self.calibrated_ops > 0 && self.calibrated_ops == current.calibrated_ops {
                    if self.known_error_sum + EPS < current.known_error_sum {
                        return true;
                    }
                    if (self.known_error_sum - current.known_error_sum).abs() <= EPS
                        && allow_uncalibrated_index
                    {
                        return self.canonical_index_sum < current.canonical_index_sum;
                    }
                    false
                } else if allow_uncalibrated_index {
                    self.canonical_index_sum < current.canonical_index_sum
                } else {
                    false
                }
            }
        }
    }
}

/// Telemetry returned by [`apply_vf2_post_layout`].
#[derive(Clone, Debug, PartialEq)]
pub struct Vf2PostLayoutReport {
    /// Whether a strictly better isomorphic physical subgraph was applied.
    pub remapped: bool,
    /// Score of the original post-routing physical embedding.
    pub original_score: SubgraphScore,
    /// Score of the selected physical embedding (equals `original_score` if not remapped).
    pub selected_score: SubgraphScore,
    /// Number of valid isomorphic embeddings evaluated.
    pub candidates_evaluated: usize,
    /// Recursive DFS calls used.
    pub calls_used: usize,
    /// Whether the search stopped due to `call_limit`.
    pub exhausted_limit: bool,
}

/// Searches for a strictly better isomorphic physical subgraph on `target` and, if found,
/// atomically remaps `circuit` operations AND `initial`/`current`/`final` layouts in `layout`.
pub fn apply_vf2_post_layout(
    circuit: &mut Circuit,
    layout: &mut CircuitLayout,
    target: &Target,
    config: &Vf2PostLayoutConfig,
) -> Result<Vf2PostLayoutReport, PlacementError> {
    let num_physical = target.num_qubits();
    if num_physical == 0 {
        return Err(PlacementError::ZeroPhysicalQubits);
    }

    // Zero-overhead fast bypass for noiseless targets when index canonicalization is disabled.
    if target.calibration.is_none() && !config.prefer_lower_index_when_uncalibrated {
        let total_ops = circuit
            .graph
            .nodes()
            .filter(|n| {
                matches!(
                    n.operation,
                    Operation::Gate { .. } | Operation::Measure { .. }
                )
            })
            .count();
        let active_sum: usize = circuit
            .graph
            .nodes()
            .flat_map(|n| n.operation.qubits().iter().map(|q| q.0))
            .collect::<std::collections::BTreeSet<usize>>()
            .into_iter()
            .sum();
        let score = SubgraphScore {
            total_error: None,
            known_error_sum: 0.0,
            calibrated_ops: 0,
            total_ops,
            canonical_index_sum: active_sum,
            crosstalk_hz_sum: None,
        };
        return Ok(Vf2PostLayoutReport {
            remapped: false,
            original_score: score,
            selected_score: score,
            candidates_evaluated: 0,
            calls_used: 0,
            exhausted_limit: false,
        });
    }

    // Collect operations in deterministic topological order once.
    let topo_ids = circuit
        .graph
        .deterministic_topological_order()
        .map_err(|e| {
            PlacementError::Layout(crate::routing::layout_map::LayoutError::InvalidState(
                format!("failed to obtain topological order for VF2PostLayout: {e}"),
            ))
        })?;
    let ops: Vec<Operation> = topo_ids
        .iter()
        .filter_map(|&id| circuit.graph.get_operation(id).cloned())
        .collect();

    // Extract active 2Q edges and distinct 2Q gate names.
    let mut raw_edges = Vec::new();
    let mut gate_names_2q: Vec<String> = Vec::new();
    let mut touched_phys = vec![false; num_physical];
    for op in &ops {
        match op {
            Operation::Gate {
                gate_name, qubits, ..
            } => {
                for &q in qubits {
                    if q.0 < num_physical {
                        touched_phys[q.0] = true;
                    }
                }
                if qubits.len() == 2 {
                    let u = qubits[0].0;
                    let v = qubits[1].0;
                    if u != v && u < num_physical && v < num_physical {
                        raw_edges.push((u, v));
                        if !gate_names_2q.iter().any(|g| g == gate_name) {
                            gate_names_2q.push(gate_name.clone());
                        }
                    }
                }
            }
            Operation::Measure { qubit, .. } | Operation::Reset { qubit } => {
                if qubit.0 < num_physical {
                    touched_phys[qubit.0] = true;
                }
            }
            Operation::Barrier { qubits }
            | Operation::BoxBoundary { qubits, .. }
            | Operation::ControlFlow { qubits, .. } => {
                for &q in qubits {
                    if q.0 < num_physical {
                        touched_phys[q.0] = true;
                    }
                }
            }
            Operation::Classical { .. } => {}
        }
    }
    gate_names_2q.sort();

    let pattern = PatternGraph::from_edges(num_physical, &raw_edges);
    let identity_active: Vec<usize> = pattern.active_ids.clone();
    let identity_perm: Vec<usize> = (0..num_physical).collect();
    let has_any_rz_error = target.calibration.as_ref().is_some_and(|cal| {
        cal.tuples
            .iter()
            .any(|t| t.operation.as_str() == "rz" && t.calibration.error_estimate.is_some())
    });
    let (original_score, original_log_infid) = score_embedding_with_log_infidelity(
        &ops,
        &identity_active,
        &identity_perm,
        target,
        has_any_rz_error,
    );

    // If there are no 2Q edges, check 1Q/readout-only remapping on calibrated targets.
    if pattern.active_ids.is_empty() {
        if let Some(cal) = &target.calibration {
            let active_1q: Vec<usize> = (0..num_physical).filter(|&p| touched_phys[p]).collect();
            if !active_1q.is_empty() && cal.has_non_uniform_errors() {
                let mut per_q_weights: Vec<(usize, f64)> = active_1q
                    .iter()
                    .map(|&p| {
                        (
                            p,
                            single_qubit_log_infidelity(&ops, p, target, has_any_rz_error),
                        )
                    })
                    .collect();
                per_q_weights.sort_by(|a, b| {
                    b.1.partial_cmp(&a.1)
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then_with(|| a.0.cmp(&b.0))
                });
                let mut phys_1q_err: Vec<(usize, f64)> = (0..num_physical)
                    .map(|p| (p, baseline_qubit_1q_ro_log_infidelity(cal, p)))
                    .collect();
                phys_1q_err.sort_by(|a, b| {
                    a.1.partial_cmp(&b.1)
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then_with(|| a.0.cmp(&b.0))
                });
                let active_dst: Vec<usize> = per_q_weights
                    .iter()
                    .enumerate()
                    .map(|(idx, _)| phys_1q_err[idx].0)
                    .collect();
                let active_src: Vec<usize> = per_q_weights.iter().map(|&(q, _)| q).collect();
                let perm = extend_to_bijection(num_physical, &active_src, &active_dst);
                if embedding_is_target_legal(&ops, &perm, target) {
                    let (cand_score, cand_log_infid) = score_embedding_with_log_infidelity(
                        &ops,
                        &active_dst,
                        &perm,
                        target,
                        has_any_rz_error,
                    );
                    if is_candidate_strictly_better(
                        &cand_score,
                        cand_log_infid,
                        &original_score,
                        original_log_infid,
                        config.prefer_lower_index_when_uncalibrated,
                    ) {
                        let remapped_circuit = rebuild_remapped_circuit(circuit, &ops, &perm)?;
                        let remapped_layout = remap_circuit_layout(layout, &perm)?;
                        *circuit = remapped_circuit;
                        *layout = remapped_layout;
                        return Ok(Vf2PostLayoutReport {
                            remapped: true,
                            original_score,
                            selected_score: cand_score,
                            candidates_evaluated: 1,
                            calls_used: 0,
                            exhausted_limit: false,
                        });
                    }
                }
            }
        }
        return Ok(Vf2PostLayoutReport {
            remapped: false,
            original_score,
            selected_score: original_score,
            candidates_evaluated: 0,
            calls_used: 0,
            exhausted_limit: false,
        });
    }

    let mut target_graph =
        TargetGraph::from_target(target, config.strict_direction, &gate_names_2q);
    // When calibration exists, order physical root candidates deterministically by lowest
    // average incident 2Q error (falling back to 1Q + readout error, then physical index) so
    // clean regions are discovered first inside the bounded search budget.
    if let Some(cal) = &target.calibration {
        let mut avg_err: Vec<Option<f64>> = vec![None; num_physical];
        for (p, avg_slot) in avg_err.iter_mut().enumerate().take(num_physical) {
            let mut sum = 0.0;
            let mut cnt = 0usize;
            let p_id = PhysicalQubitId::new(p as u32);
            for &nbr in &target_graph.undir_adj[p] {
                let n_id = PhysicalQubitId::new(nbr as u32);
                for op_name in &gate_names_2q {
                    let op_id = TargetOpId::new(op_name.as_str());
                    if let Some(e) = cal.tuple_error(&op_id, &[p_id, n_id]) {
                        sum += e;
                        cnt += 1;
                    }
                    if let Some(e) = cal.tuple_error(&op_id, &[n_id, p_id]) {
                        sum += e;
                        cnt += 1;
                    }
                }
            }
            if cnt > 0 {
                *avg_slot = Some(sum / (cnt as f64));
            } else {
                let ro_1q = baseline_qubit_1q_ro_log_infidelity(cal, p);
                if ro_1q > 0.0 {
                    *avg_slot = Some(1.0 - (-ro_1q).exp());
                }
            }
        }
        target_graph
            .candidate_order
            .sort_by(|&a, &b| match (avg_err[a], avg_err[b]) {
                (Some(ea), Some(eb)) => ea
                    .partial_cmp(&eb)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.cmp(&b)),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => a.cmp(&b),
            });
    }

    let multi = find_vf2_matches(
        &pattern,
        &target_graph,
        config.call_limit,
        config.max_trials,
    );

    let mut best_score = original_score;
    let mut best_log_infid = original_log_infid;
    let mut best_perm: Option<Vec<usize>> = None;
    let mut candidates_evaluated = 0usize;

    for active_map in &multi.matches {
        candidates_evaluated += 1;
        let perm = extend_to_bijection(num_physical, &pattern.active_ids, active_map);
        if !embedding_is_target_legal(&ops, &perm, target) {
            continue;
        }
        let (score, log_infid) =
            score_embedding_with_log_infidelity(&ops, active_map, &perm, target, has_any_rz_error);
        if is_candidate_strictly_better(
            &score,
            log_infid,
            &best_score,
            best_log_infid,
            config.prefer_lower_index_when_uncalibrated,
        ) {
            best_score = score;
            best_log_infid = log_infid;
            best_perm = Some(perm);
        }
    }

    if let Some(perm) = best_perm {
        let remapped_circuit = rebuild_remapped_circuit(circuit, &ops, &perm)?;
        let remapped_layout = remap_circuit_layout(layout, &perm)?;
        *circuit = remapped_circuit;
        *layout = remapped_layout;

        Ok(Vf2PostLayoutReport {
            remapped: true,
            original_score,
            selected_score: best_score,
            candidates_evaluated,
            calls_used: multi.calls_used,
            exhausted_limit: multi.exhausted_limit,
        })
    } else {
        Ok(Vf2PostLayoutReport {
            remapped: false,
            original_score,
            selected_score: original_score,
            candidates_evaluated,
            calls_used: multi.calls_used,
            exhausted_limit: multi.exhausted_limit,
        })
    }
}

/// Extends an active-vertex physical mapping `active_ids[i] -> active_map[i]` into a
/// deterministic bijection on `0..num_physical`.
fn extend_to_bijection(
    num_physical: usize,
    active_ids: &[usize],
    active_map: &[usize],
) -> Vec<usize> {
    let mut perm = vec![usize::MAX; num_physical];
    let mut used_target = vec![false; num_physical];

    for (&src, &dst) in active_ids.iter().zip(active_map.iter()) {
        perm[src] = dst;
        used_target[dst] = true;
    }

    let mut next_free = 0usize;
    for slot in &mut perm {
        if *slot != usize::MAX {
            continue;
        }
        while next_free < num_physical && used_target[next_free] {
            next_free += 1;
        }
        *slot = next_free;
        used_target[next_free] = true;
        next_free += 1;
    }

    perm
}

/// Verifies every operation in `ops` remains legal on `target` after applying `perm`.
fn embedding_is_target_legal(ops: &[Operation], perm: &[usize], target: &Target) -> bool {
    let mut stack_phys = [PhysicalQubitId::new(0); 4];
    let mut heap_phys = Vec::new();
    for op in ops {
        match op {
            Operation::Gate {
                gate_name, qubits, ..
            } => {
                let mapped: &[PhysicalQubitId] = if qubits.len() <= stack_phys.len() {
                    for (dst, q) in stack_phys.iter_mut().zip(qubits.iter()) {
                        *dst = PhysicalQubitId::new(perm[q.0] as u32);
                    }
                    &stack_phys[..qubits.len()]
                } else {
                    heap_phys.clear();
                    heap_phys.extend(
                        qubits
                            .iter()
                            .map(|q| PhysicalQubitId::new(perm[q.0] as u32)),
                    );
                    &heap_phys
                };
                if !target.is_valid_operand_tuple(gate_name, mapped) {
                    return false;
                }
            }
            Operation::Measure { qubit, .. } => {
                let p = PhysicalQubitId::new(perm[qubit.0] as u32);
                if target.is_operation_supported("measure")
                    && !target.is_valid_operand_tuple("measure", &[p])
                {
                    return false;
                }
            }
            Operation::Reset { qubit } => {
                let p = PhysicalQubitId::new(perm[qubit.0] as u32);
                if target.is_operation_supported("reset")
                    && !target.is_valid_operand_tuple("reset", &[p])
                {
                    return false;
                }
            }
            Operation::Barrier { .. }
            | Operation::BoxBoundary { .. }
            | Operation::ControlFlow { .. }
            | Operation::Classical { .. } => {}
        }
    }
    true
}

#[inline]
fn is_symmetric_2q_gate(gate_name: &str) -> bool {
    gate_name.eq_ignore_ascii_case("cz")
        || gate_name.eq_ignore_ascii_case("rzz")
        || gate_name.eq_ignore_ascii_case("swap")
}

#[inline]
fn is_candidate_strictly_better(
    cand: &SubgraphScore,
    cand_log_infid: f64,
    curr: &SubgraphScore,
    curr_log_infid: f64,
    allow_uncalibrated_index: bool,
) -> bool {
    const EPS: f64 = 1e-12;
    match (cand.total_error, curr.total_error) {
        (Some(_), Some(_)) => {
            if cand_log_infid + EPS < curr_log_infid {
                return true;
            }
            if (cand_log_infid - curr_log_infid).abs() <= EPS {
                if let (Some(cx), Some(cur_cx)) = (cand.crosstalk_hz_sum, curr.crosstalk_hz_sum) {
                    if cx + 1e-9 < cur_cx {
                        return true;
                    }
                    if cur_cx + 1e-9 < cx {
                        return false;
                    }
                }
                if allow_uncalibrated_index {
                    return cand.canonical_index_sum < curr.canonical_index_sum;
                }
            }
            false
        }
        (Some(_), None) => true,
        (None, Some(_)) => false,
        (None, None) => {
            if cand.calibrated_ops > 0 && cand.calibrated_ops == curr.calibrated_ops {
                if cand_log_infid + EPS < curr_log_infid {
                    return true;
                }
                if (cand_log_infid - curr_log_infid).abs() <= EPS && allow_uncalibrated_index {
                    return cand.canonical_index_sum < curr.canonical_index_sum;
                }
                false
            } else {
                cand.is_strictly_better_than(curr, allow_uncalibrated_index)
            }
        }
    }
}

fn baseline_qubit_1q_ro_log_infidelity(
    cal: &crate::target::calibration::TargetCalibration,
    phys: usize,
) -> f64 {
    let p = PhysicalQubitId::new(phys as u32);
    let mut sum = 0.0;
    if let Some(ro) = cal.get_qubit(p).and_then(|q| q.readout_error) {
        if ro.is_finite() && (0.0..=1.0).contains(&ro) {
            sum += -(1.0 - ro.clamp(0.0, MAX_ERR_CLAMP)).ln();
        }
    }
    for name in ["sx", "x", "rx"] {
        let op_id = TargetOpId::new(name);
        if let Some(e) = cal.tuple_error(&op_id, &[p]) {
            if e.is_finite() && (0.0..=1.0).contains(&e) {
                sum += -(1.0 - e.clamp(0.0, MAX_ERR_CLAMP)).ln();
                break;
            }
        }
    }
    sum
}

fn single_qubit_log_infidelity(
    ops: &[Operation],
    qubit_idx: usize,
    target: &Target,
    has_any_rz_error: bool,
) -> f64 {
    let Some(cal) = &target.calibration else {
        return 0.0;
    };
    let p = PhysicalQubitId::new(qubit_idx as u32);
    let mut sum = 0.0;
    for op in ops {
        match op {
            Operation::Gate {
                gate_name, qubits, ..
            } if qubits.len() == 1 && qubits[0].0 == qubit_idx => {
                if gate_name.eq_ignore_ascii_case("rz") && !has_any_rz_error {
                    continue;
                }
                let op_id = TargetOpId::new(gate_name.as_str());
                if let Some(e) = cal.tuple_error(&op_id, &[p]) {
                    if e.is_finite() && (0.0..=1.0).contains(&e) {
                        sum += -(1.0 - e.clamp(0.0, MAX_ERR_CLAMP)).ln();
                    }
                }
            }
            Operation::Measure { qubit, .. } if qubit.0 == qubit_idx => {
                if let Some(ro) = cal.get_qubit(p).and_then(|q| q.readout_error) {
                    if ro.is_finite() && (0.0..=1.0).contains(&ro) {
                        sum += -(1.0 - ro.clamp(0.0, MAX_ERR_CLAMP)).ln();
                    }
                }
            }
            _ => {}
        }
    }
    sum
}

/// Evaluates [`SubgraphScore`] AND exact cumulative negative log-fidelity
/// `sum -ln(1 - clamp(e, 0, 1 - 1e-12))` for a candidate bijection `perm`.
fn score_embedding_with_log_infidelity(
    ops: &[Operation],
    active_mapped: &[usize],
    perm: &[usize],
    target: &Target,
    has_any_rz_error: bool,
) -> (SubgraphScore, f64) {
    let canonical_index_sum: usize = active_mapped.iter().sum();
    let Some(cal) = &target.calibration else {
        let total_ops = ops
            .iter()
            .filter(|op| matches!(op, Operation::Gate { .. } | Operation::Measure { .. }))
            .count();
        return (
            SubgraphScore {
                total_error: None,
                known_error_sum: 0.0,
                calibrated_ops: 0,
                total_ops,
                canonical_index_sum,
                crosstalk_hz_sum: None,
            },
            0.0,
        );
    };

    let mut total_ops = 0usize;
    let mut calibrated_ops = 0usize;
    let mut known_error_sum = 0.0f64;
    let mut log_infidelity = 0.0f64;
    let mut all_known = true;
    let mut stack_phys = [PhysicalQubitId::new(0); 4];
    let mut heap_phys = Vec::new();
    let mut crosstalk_sum = 0.0f64;
    let mut has_crosstalk = false;

    for op in ops {
        let err_opt = match op {
            Operation::Gate {
                gate_name, qubits, ..
            } => {
                // Virtual `rz` gates without any calibrated `rz` error on the device are
                // uniform zero-error phase updates and must not mask real 2Q/1Q/readout scoring.
                if gate_name.eq_ignore_ascii_case("rz") && !has_any_rz_error {
                    continue;
                }
                total_ops += 1;
                let mapped: &[PhysicalQubitId] = if qubits.len() <= stack_phys.len() {
                    for (dst, q) in stack_phys.iter_mut().zip(qubits.iter()) {
                        *dst = PhysicalQubitId::new(perm[q.0] as u32);
                    }
                    &stack_phys[..qubits.len()]
                } else {
                    heap_phys.clear();
                    heap_phys.extend(
                        qubits
                            .iter()
                            .map(|q| PhysicalQubitId::new(perm[q.0] as u32)),
                    );
                    &heap_phys
                };
                if mapped.len() == 2 {
                    if let Some(hz) = cal.zz_crosstalk_hz_value(mapped[0], mapped[1]) {
                        if hz.is_finite() {
                            crosstalk_sum += hz.abs();
                            has_crosstalk = true;
                        }
                    }
                }
                let op_id = TargetOpId::new(gate_name.as_str());
                cal.tuple_error(&op_id, mapped).or_else(|| {
                    if mapped.len() == 2 && is_symmetric_2q_gate(gate_name) {
                        cal.tuple_error(&op_id, &[mapped[1], mapped[0]])
                    } else {
                        None
                    }
                })
            }
            Operation::Measure { qubit, .. } => {
                total_ops += 1;
                let p = PhysicalQubitId::new(perm[qubit.0] as u32);
                cal.get_qubit(p).and_then(|q| q.readout_error)
            }
            _ => None,
        };

        if let Some(e) = err_opt {
            if e.is_finite() && (0.0..=1.0).contains(&e) {
                calibrated_ops += 1;
                known_error_sum += e;
                let clamped = e.clamp(0.0, MAX_ERR_CLAMP);
                log_infidelity += -(1.0 - clamped).ln();
            } else {
                all_known = false;
            }
        } else if matches!(op, Operation::Gate { .. } | Operation::Measure { .. }) {
            all_known = false;
        }
    }

    let total_error = if total_ops > 0 && all_known {
        Some(1.0 - (-log_infidelity).exp())
    } else {
        None
    };

    (
        SubgraphScore {
            total_error,
            known_error_sum,
            calibrated_ops,
            total_ops,
            canonical_index_sum,
            crosstalk_hz_sum: if has_crosstalk {
                Some(crosstalk_sum)
            } else {
                None
            },
        },
        log_infidelity,
    )
}

/// Rebuilds a physical `Circuit` with all qubit operands mapped through `perm`.
fn rebuild_remapped_circuit(
    original: &Circuit,
    ops: &[Operation],
    perm: &[usize],
) -> Result<Circuit, PlacementError> {
    let mut rebuilt = Circuit::new(original.name.clone());
    rebuilt.global_phase = original.global_phase.clone();
    rebuilt.quantum_registers = original.quantum_registers.clone();
    rebuilt.classical_registers = original.classical_registers.clone();
    rebuilt.metadata = original.metadata.clone();

    for op in ops {
        let mapped_op = match op {
            Operation::Gate {
                gate_name,
                qubits,
                parameters,
            } => Operation::Gate {
                gate_name: gate_name.clone(),
                qubits: qubits.iter().map(|q| QubitId(perm[q.0])).collect(),
                parameters: parameters.clone(),
            },
            Operation::Measure { qubit, destination } => Operation::Measure {
                qubit: QubitId(perm[qubit.0]),
                destination: *destination,
            },
            Operation::Reset { qubit } => Operation::Reset {
                qubit: QubitId(perm[qubit.0]),
            },
            Operation::Barrier { qubits } => Operation::Barrier {
                qubits: qubits.iter().map(|q| QubitId(perm[q.0])).collect(),
            },
            Operation::BoxBoundary { qubits, annotation } => Operation::BoxBoundary {
                qubits: qubits.iter().map(|q| QubitId(perm[q.0])).collect(),
                annotation: annotation.clone(),
            },
            Operation::ControlFlow { op, .. } => {
                return Err(PlacementError::Layout(
                    crate::routing::layout_map::LayoutError::InvalidState(format!(
                        "dynamic control_flow operation '{op}' is unsupported in VF2PostLayout remapping until Phase 112"
                    )),
                ));
            }
            Operation::Classical {
                name,
                reads,
                writes,
            } => Operation::Classical {
                name: name.clone(),
                reads: reads.clone(),
                writes: writes.clone(),
            },
        };
        rebuilt.graph.add_operation(mapped_op).map_err(|e| {
            PlacementError::Layout(crate::routing::layout_map::LayoutError::InvalidState(
                format!("failed to rebuild remapped circuit: {e}"),
            ))
        })?;
    }

    Ok(rebuilt)
}

/// Composes bijection `perm` onto `initial`, `current`, and `final_layout` consistently.
fn remap_circuit_layout(
    layout: &CircuitLayout,
    perm: &[usize],
) -> Result<CircuitLayout, PlacementError> {
    let remap_one = |src: &LayoutMap| -> Result<LayoutMap, PlacementError> {
        let mappings = src.assigned_logical_qubits().into_iter().map(|q| {
            let old_p = src
                .get_physical(q)
                .expect("assigned logical qubit has physical mapping");
            let new_p = PhysicalQubitId::new(perm[old_p.index()] as u32);
            (q, new_p)
        });
        Ok(LayoutMap::from_mappings(
            src.num_logical(),
            src.num_physical(),
            mappings,
        )?)
    };

    let new_initial = remap_one(layout.initial())?;
    let new_current = remap_one(layout.current())?;
    let new_final = remap_one(layout.final_layout())?;
    Ok(CircuitLayout::with_layouts(
        new_initial,
        new_current,
        new_final,
    )?)
}
