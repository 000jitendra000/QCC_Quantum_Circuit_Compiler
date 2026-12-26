//! Cost-gated bounded local ZX-calculus simplification pass (`ADR-0011`, `V4-S04.P107`).
//!
//! Extracts strictly convex `{h, z, s, sdg, t, tdg, rz, x, sx, sxdg, rx, ry, cx, cz, swap}`
//! slices into [`crate::optimizer::nonlocal::ZxGraph`]s, runs bounded gFlow-preserving Clifford simplification
//! (`lcomp`, `pivot`, `gadget_fuse`), extracts circuits via frontier Gaussian elimination
//! over $\mathbb{F}_2$, and commits replacements atomically through [`CircuitTransaction`]
//! **only when** the hard `ADR-0011` cost gate passes:
//!
//! `(new_2q < orig_2q) || (new_2q == orig_2q && new_non_2q < orig_non_2q)`

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use crate::ir::circuit::Circuit;
use crate::ir::node::OperationId;
use crate::ir::operation::Operation;
use crate::ir::parameter::ParameterExpr;
use crate::ir::rewrite::CircuitTransaction;
use crate::opt::context::PassContext;
use crate::opt::errors::PassError;
use crate::opt::pass::{CompilerPass, PassId, PassMutation, PassResult, SemanticDomain};
use crate::optimizer::nonlocal::{
    extract_circuit_from_graph_like, is_slice_convex, zx_graph::extract_convex_zx_slices,
    ZxExtractConfig, DEFAULT_ZX_MAX_EXTRACT_STEPS, DEFAULT_ZX_MAX_REWRITE_STEPS,
    DEFAULT_ZX_MAX_SLICE_QUBITS, DEFAULT_ZX_MAX_VERTICES,
};

/// Configuration for [`ZxSimplifyPass`].
#[derive(Clone, Debug, PartialEq)]
pub struct ZxSimplifyConfig {
    /// Maximum active qubits per convex ZX slice.
    pub max_slice_qubits: usize,
    /// Maximum live vertices permitted per `ZxGraph`.
    pub max_vertices: usize,
    /// Maximum rewrite steps per slice in `simplify_clifford_bounded`.
    pub max_rewrite_steps: usize,
    /// Maximum frontier extraction iterations per slice.
    pub max_extract_steps: usize,
    /// Symbol environment for resolving concrete parameter expressions.
    pub symbol_env: HashMap<String, f64>,
    /// When `true` (used by pre-routing `O3`), reject tie-breaks that do not strictly reduce `2Q`.
    pub require_strict_2q_reduction: bool,
}

impl Default for ZxSimplifyConfig {
    fn default() -> Self {
        Self {
            max_slice_qubits: DEFAULT_ZX_MAX_SLICE_QUBITS,
            max_vertices: DEFAULT_ZX_MAX_VERTICES,
            max_rewrite_steps: DEFAULT_ZX_MAX_REWRITE_STEPS,
            max_extract_steps: DEFAULT_ZX_MAX_EXTRACT_STEPS,
            symbol_env: HashMap::new(),
            require_strict_2q_reduction: false,
        }
    }
}

impl ZxSimplifyConfig {
    /// Creates a new default `ZxSimplifyConfig`.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets `max_slice_qubits`.
    pub fn with_max_slice_qubits(mut self, max_qubits: usize) -> Self {
        self.max_slice_qubits = max_qubits.max(1);
        self
    }

    /// Sets `max_vertices`.
    pub fn with_max_vertices(mut self, max_vertices: usize) -> Self {
        self.max_vertices = max_vertices.max(1);
        self
    }

    /// Sets `max_rewrite_steps`.
    pub fn with_max_rewrite_steps(mut self, max_steps: usize) -> Self {
        self.max_rewrite_steps = max_steps;
        self
    }

    /// Sets `max_extract_steps`.
    pub fn with_max_extract_steps(mut self, max_steps: usize) -> Self {
        self.max_extract_steps = max_steps;
        self
    }

    /// Sets the symbol evaluation environment.
    pub fn with_symbol_env(mut self, env: HashMap<String, f64>) -> Self {
        self.symbol_env = env;
        self
    }

    /// Requires strict `new_2q < orig_2q` to accept a rewrite (recommended pre-routing).
    pub fn with_require_strict_2q_reduction(mut self, strict: bool) -> Self {
        self.require_strict_2q_reduction = strict;
        self
    }
}

/// Telemetry statistics collected by [`ZxSimplifyPass`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ZxSimplifyStats {
    /// Total convex non-trivial slices extracted and attempted.
    pub slices_extracted: usize,
    /// Number of slices accepted by the hard cost gate and replaced.
    pub slices_accepted: usize,
    /// Number of slices rejected because synthesized cost did not strictly improve.
    pub slices_rejected_by_cost: usize,
    /// Number of slices aborted cleanly due to vertex/rewrite/extraction caps or stalls.
    pub slices_aborted_by_budget: usize,
    /// Total vertices removed across accepted slices.
    pub vertices_removed: usize,
    /// Circuit two-qubit gate count before the pass.
    pub two_q_before: usize,
    /// Circuit two-qubit gate count after the pass.
    pub two_q_after: usize,
    /// Total circuit operations before the pass.
    pub total_gates_before: usize,
    /// Total circuit operations after the pass.
    pub total_gates_after: usize,
}

impl ZxSimplifyStats {
    /// Net two-qubit gate reduction (`two_q_before - two_q_after`).
    #[inline]
    pub fn net_two_q_reduction(&self) -> isize {
        self.two_q_before as isize - self.two_q_after as isize
    }
}

fn count_two_q_circuit(circuit: &Circuit) -> usize {
    circuit
        .graph
        .nodes()
        .filter(|n| {
            n.operation.qubits().len() >= 2 && matches!(n.operation, Operation::Gate { .. })
        })
        .count()
}

fn count_slice_2q_and_non_2q<'a>(ops: impl Iterator<Item = &'a Operation>) -> (usize, usize) {
    let mut two_q = 0usize;
    let mut non_2q = 0usize;
    for op in ops {
        if op.qubits().len() >= 2 && matches!(op, Operation::Gate { .. }) {
            two_q += 1;
        } else {
            non_2q += 1;
        }
    }
    (two_q, non_2q)
}

fn find_safe_anchor(
    circuit: &Circuit,
    targets: &[OperationId],
    topo_idx: &HashMap<OperationId, usize>,
) -> Option<OperationId> {
    let target_set: HashSet<OperationId> = targets.iter().copied().collect();

    let mut min_pos = 0usize;
    let mut visited: HashSet<OperationId> = HashSet::new();
    let mut queue: VecDeque<OperationId> = targets.iter().copied().collect();
    while let Some(cur) = queue.pop_front() {
        for (pred, _) in circuit.graph.predecessors(cur) {
            if visited.insert(pred) {
                if !target_set.contains(&pred) {
                    if let Some(&pi) = topo_idx.get(&pred) {
                        min_pos = min_pos.max(pi + 1);
                    }
                }
                queue.push_back(pred);
            }
        }
    }

    let mut max_pos = usize::MAX;
    visited.clear();
    queue.extend(targets.iter().copied());
    while let Some(cur) = queue.pop_front() {
        for (succ, _) in circuit.graph.successors(cur) {
            if visited.insert(succ) {
                if !target_set.contains(&succ) {
                    if let Some(&si) = topo_idx.get(&succ) {
                        max_pos = max_pos.min(si);
                    }
                }
                queue.push_back(succ);
            }
        }
    }

    targets.iter().copied().find(|id| {
        topo_idx
            .get(id)
            .is_some_and(|&pos| pos >= min_pos && pos < max_pos)
    })
}

/// Cost-gated bounded local ZX-calculus simplification pass.
#[derive(Clone, Debug)]
pub struct ZxSimplifyPass {
    config: ZxSimplifyConfig,
    last_stats: Option<ZxSimplifyStats>,
}

impl Default for ZxSimplifyPass {
    fn default() -> Self {
        Self::new()
    }
}

impl ZxSimplifyPass {
    /// Creates a new `ZxSimplifyPass` with default `ADR-0011` budgets.
    pub fn new() -> Self {
        Self {
            config: ZxSimplifyConfig::default(),
            last_stats: None,
        }
    }

    /// Creates a new `ZxSimplifyPass` with custom budgets.
    pub fn with_config(config: ZxSimplifyConfig) -> Self {
        Self {
            config,
            last_stats: None,
        }
    }

    /// Returns telemetry recorded by the most recent execution, if any.
    #[inline]
    pub fn last_stats(&self) -> Option<&ZxSimplifyStats> {
        self.last_stats.as_ref()
    }

    /// Runs the pass directly and returns structured [`ZxSimplifyStats`].
    pub fn run_with_stats(&mut self, circuit: &mut Circuit) -> Result<ZxSimplifyStats, PassError> {
        let mut stats = ZxSimplifyStats {
            two_q_before: count_two_q_circuit(circuit),
            total_gates_before: circuit.num_operations(),
            ..Default::default()
        };

        if self.config.require_strict_2q_reduction && stats.two_q_before < 2 {
            stats.two_q_after = stats.two_q_before;
            stats.total_gates_after = stats.total_gates_before;
            self.last_stats = Some(stats);
            return Ok(stats);
        }

        let extract_cfg = ZxExtractConfig {
            max_slice_qubits: self.config.max_slice_qubits,
            max_vertices: self.config.max_vertices,
            symbol_env: self.config.symbol_env.clone(),
            min_slice_ops: 2,
        };

        let (slices, aborted_build) = extract_convex_zx_slices(circuit, &extract_cfg);
        stats.slices_aborted_by_budget += aborted_build;

        if slices.is_empty() {
            stats.two_q_after = stats.two_q_before;
            stats.total_gates_after = stats.total_gates_before;
            self.last_stats = Some(stats);
            return Ok(stats);
        }

        let topo = circuit
            .graph
            .deterministic_topological_order()
            .map_err(|e| PassError::ExecutionFailed {
                pass_id: self.id(),
                reason: e.to_string(),
            })?;
        let topo_idx: HashMap<OperationId, usize> =
            topo.iter().enumerate().map(|(i, &id)| (id, i)).collect();

        let mut batch_replacements: Vec<(Vec<OperationId>, OperationId, Vec<Operation>)> =
            Vec::new();
        let mut batch_meta: Vec<(usize, f64)> = Vec::new();
        let mut individual_replacements: Vec<(Vec<OperationId>, Vec<Operation>, usize, f64)> =
            Vec::new();
        let mut net_phase_delta = 0.0_f64;

        for mut slice in slices {
            if slice.op_ids.len() < 2 || !is_slice_convex(circuit, &slice.op_ids) {
                continue;
            }
            stats.slices_extracted += 1;

            let orig_ops: Vec<&Operation> = slice
                .op_ids
                .iter()
                .filter_map(|&id| circuit.graph.get_operation(id))
                .collect();
            if orig_ops.len() != slice.op_ids.len() {
                continue;
            }
            let (orig_2q, orig_non_2q) = count_slice_2q_and_non_2q(orig_ops.into_iter());

            let rw_stats = match slice
                .graph
                .simplify_clifford_bounded(self.config.max_rewrite_steps)
            {
                Ok(rs) => rs,
                Err(_) => {
                    stats.slices_aborted_by_budget += 1;
                    continue;
                }
            };
            if rw_stats.budget_hit {
                stats.slices_aborted_by_budget += 1;
                continue;
            }

            let Ok((cand_ops, cand_phase)) = extract_circuit_from_graph_like(
                &slice.graph,
                &slice.qubits,
                self.config.max_extract_steps,
            ) else {
                stats.slices_aborted_by_budget += 1;
                continue;
            };
            let (new_2q, new_non_2q) = count_slice_2q_and_non_2q(cand_ops.iter());

            // Hard ADR-0011 cost gate: strictly non-increasing 2Q count; in pre-routing O3 mode require
            // strict 2Q reduction to avoid scrambling 2Q interaction locality for 1Q-only savings.
            let accepted = if self.config.require_strict_2q_reduction {
                new_2q < orig_2q
            } else {
                new_2q < orig_2q || (new_2q == orig_2q && new_non_2q < orig_non_2q)
            };
            if !accepted {
                stats.slices_rejected_by_cost += 1;
                continue;
            }

            let verts_removed = rw_stats
                .vertices_before
                .saturating_sub(rw_stats.vertices_after);

            if let Some(anchor_id) = find_safe_anchor(circuit, &slice.op_ids, &topo_idx) {
                batch_replacements.push((slice.op_ids, anchor_id, cand_ops));
                batch_meta.push((verts_removed, cand_phase));
            } else {
                individual_replacements.push((slice.op_ids, cand_ops, verts_removed, cand_phase));
            }
        }

        if !batch_replacements.is_empty() || !individual_replacements.is_empty() {
            let mut tx = CircuitTransaction::begin(circuit);
            if !batch_replacements.is_empty() {
                tx.replace_sequences_batch(batch_replacements)
                    .map_err(|e| PassError::ExecutionFailed {
                        pass_id: self.id(),
                        reason: e.to_string(),
                    })?;
                for (vr, ph) in batch_meta {
                    stats.slices_accepted += 1;
                    stats.vertices_removed += vr;
                    net_phase_delta += ph;
                }
            }
            for (targets, repl_ops, vr, ph) in individual_replacements {
                if !is_slice_convex(tx.circuit(), &targets) {
                    stats.slices_aborted_by_budget += 1;
                    continue;
                }
                tx.replace_sequence(&targets, repl_ops).map_err(|e| {
                    PassError::ExecutionFailed {
                        pass_id: self.id(),
                        reason: e.to_string(),
                    }
                })?;
                stats.slices_accepted += 1;
                stats.vertices_removed += vr;
                net_phase_delta += ph;
            }
            if net_phase_delta.abs() > 0.0 {
                tx.add_global_phase(ParameterExpr::constant(net_phase_delta));
            }
            tx.commit().map_err(|e| PassError::ExecutionFailed {
                pass_id: self.id(),
                reason: e.to_string(),
            })?;
        }

        stats.two_q_after = count_two_q_circuit(circuit);
        stats.total_gates_after = circuit.num_operations();
        self.last_stats = Some(stats);
        Ok(stats)
    }
}

impl CompilerPass for ZxSimplifyPass {
    fn id(&self) -> PassId {
        PassId::new("zx_simplify")
    }

    fn description(&self) -> &'static str {
        "Cost-gated bounded local ZX-calculus simplification with gFlow frontier extraction"
    }

    fn config_summary(&self) -> BTreeMap<String, serde_json::Value> {
        let mut map = BTreeMap::new();
        map.insert(
            "max_slice_qubits".to_string(),
            serde_json::json!(self.config.max_slice_qubits),
        );
        map.insert(
            "max_vertices".to_string(),
            serde_json::json!(self.config.max_vertices),
        );
        map.insert(
            "max_rewrite_steps".to_string(),
            serde_json::json!(self.config.max_rewrite_steps),
        );
        map.insert(
            "max_extract_steps".to_string(),
            serde_json::json!(self.config.max_extract_steps),
        );
        map
    }

    fn semantic_domain(&self) -> SemanticDomain {
        SemanticDomain::GeneralStructural
    }

    fn mutation_scope(&self) -> PassMutation {
        PassMutation::CircuitTopology
    }

    fn run(
        &mut self,
        circuit: &mut Circuit,
        _context: &mut PassContext,
    ) -> Result<PassResult, PassError> {
        let stats = self.run_with_stats(circuit)?;
        if stats.slices_accepted == 0 {
            return Ok(PassResult::unmodified());
        }
        Ok(PassResult::modified(format!(
            "replaced {}/{} slices (2Q {} -> {}, vertices removed {})",
            stats.slices_accepted,
            stats.slices_extracted,
            stats.two_q_before,
            stats.two_q_after,
            stats.vertices_removed,
        )))
    }
}
