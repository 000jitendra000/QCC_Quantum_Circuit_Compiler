//! Cost-gated `PauliNetworkPass` for symplectic Pauli-gadget simplification (`ADR-0011`, `V4-S04.P106`).
//!
//! Extracts maximal strictly convex `{h, s, sdg, sx, sxdg, x, y, z, cx, cz, swap, rz, rx, ry, t, tdg, rzz}`
//! slices via [`extract_convex_pauli_slices`], merges commuting identical-support gadgets, cancels
//! disjoint-commuting Clifford frame inverses, synthesizes balanced-depth CNOT parity trees, and
//! commits rewrites atomically through [`CircuitTransaction`] **only when** the hard `ADR-0011`
//! cost gate passes:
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
    extract_convex_pauli_slices, is_slice_convex, PauliExtractConfig,
};

/// Configuration for [`PauliNetworkPass`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PauliNetworkConfig {
    /// Extraction parameters (qubit cap, gadget cap, angle tolerance, symbol env).
    pub extract: PauliExtractConfig,
    /// When `true` (used by pre-routing `O3`), reject tie-breaks that do not strictly reduce `2Q`.
    pub require_strict_2q_reduction: bool,
}

impl PauliNetworkConfig {
    /// Creates a new config with default `ADR-0011` settings (`max_slice_qubits = 64`).
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets `max_slice_qubits` (clamped to `1..=64`).
    pub fn with_max_slice_qubits(mut self, max_qubits: usize) -> Self {
        self.extract = self.extract.with_max_slice_qubits(max_qubits);
        self
    }

    /// Sets `max_slice_gadgets`.
    pub fn with_max_slice_gadgets(mut self, max_gadgets: usize) -> Self {
        self.extract = self.extract.with_max_slice_gadgets(max_gadgets);
        self
    }

    /// Sets the symbol environment for evaluating concrete parameter expressions.
    pub fn with_symbol_env(mut self, env: HashMap<String, f64>) -> Self {
        self.extract = self.extract.with_symbol_env(env);
        self
    }

    /// Requires strict `new_2q < orig_2q` to accept a rewrite (recommended pre-routing).
    pub fn with_require_strict_2q_reduction(mut self, strict: bool) -> Self {
        self.require_strict_2q_reduction = strict;
        self
    }
}

/// Telemetry statistics collected by [`PauliNetworkPass`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PauliNetworkStats {
    /// Total convex non-trivial (`>= 2` ops) slices extracted and evaluated.
    pub slices_extracted: usize,
    /// Number of slices accepted by the hard cost gate and replaced.
    pub slices_accepted: usize,
    /// Number of slices rejected because synthesized cost did not strictly improve.
    pub slices_rejected_by_cost: usize,
    /// Sum of extracted Pauli gadgets before simplification across considered slices.
    pub gadgets_before: usize,
    /// Sum of Pauli gadgets after simplification across accepted slices (unchanged count for rejected).
    pub gadgets_after: usize,
    /// Total gadget merges/eliminations across accepted slices.
    pub gadgets_merged: usize,
    /// Circuit two-qubit gate count before the pass.
    pub two_q_before: usize,
    /// Circuit two-qubit gate count after the pass.
    pub two_q_after: usize,
    /// Total circuit operations before the pass.
    pub total_gates_before: usize,
    /// Total circuit operations after the pass.
    pub total_gates_after: usize,
}

impl PauliNetworkStats {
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

/// Finds a guaranteed-safe internal `anchor_id` inside `targets` whose topological position
/// lies strictly after every external ancestor of `targets` and before every external descendant.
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

/// Cost-gated non-local Pauli-gadget network simplification pass.
#[derive(Clone, Debug)]
pub struct PauliNetworkPass {
    config: PauliNetworkConfig,
    last_stats: Option<PauliNetworkStats>,
}

impl Default for PauliNetworkPass {
    fn default() -> Self {
        Self::new()
    }
}

impl PauliNetworkPass {
    /// Creates a new `PauliNetworkPass` with default `ADR-0011` settings.
    pub fn new() -> Self {
        Self {
            config: PauliNetworkConfig::default(),
            last_stats: None,
        }
    }

    /// Creates a new `PauliNetworkPass` with custom configuration.
    pub fn with_config(config: PauliNetworkConfig) -> Self {
        Self {
            config,
            last_stats: None,
        }
    }

    /// Returns telemetry recorded by the most recent execution, if any.
    #[inline]
    pub fn last_stats(&self) -> Option<&PauliNetworkStats> {
        self.last_stats.as_ref()
    }

    /// Runs the pass directly and returns structured [`PauliNetworkStats`].
    pub fn run_with_stats(
        &mut self,
        circuit: &mut Circuit,
    ) -> Result<PauliNetworkStats, PassError> {
        let mut stats = PauliNetworkStats {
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

        let mut extract_cfg = self.config.extract.clone();
        extract_cfg.min_slice_ops = extract_cfg.min_slice_ops.max(2);

        let slices = extract_convex_pauli_slices(circuit, &extract_cfg);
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

        struct PendingPauliReplacement {
            targets: Vec<OperationId>,
            repl_ops: Vec<Operation>,
            phase_delta: f64,
            gadgets_after: usize,
            gadgets_merged: usize,
        }
        let mut batch_replacements: Vec<(Vec<OperationId>, OperationId, Vec<Operation>)> =
            Vec::new();
        let mut individual_replacements: Vec<PendingPauliReplacement> = Vec::new();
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

            let simp = slice.network.simplify(extract_cfg.angle_tolerance);
            stats.gadgets_before += simp.gadgets_before;

            let Ok((cand_ops, cand_phase)) = slice
                .network
                .synthesize(&slice.qubits, extract_cfg.angle_tolerance)
            else {
                stats.gadgets_after += simp.gadgets_before;
                stats.slices_rejected_by_cost += 1;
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
                stats.gadgets_after += simp.gadgets_before;
                stats.slices_rejected_by_cost += 1;
                continue;
            }

            if let Some(anchor_id) = find_safe_anchor(circuit, &slice.op_ids, &topo_idx) {
                stats.slices_accepted += 1;
                stats.gadgets_after += simp.gadgets_after;
                stats.gadgets_merged += simp.gadgets_merged;
                net_phase_delta += cand_phase;
                batch_replacements.push((slice.op_ids, anchor_id, cand_ops));
            } else {
                individual_replacements.push(PendingPauliReplacement {
                    targets: slice.op_ids,
                    repl_ops: cand_ops,
                    phase_delta: cand_phase,
                    gadgets_after: simp.gadgets_after,
                    gadgets_merged: simp.gadgets_merged,
                });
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
            }
            for rep in individual_replacements {
                if !is_slice_convex(tx.circuit(), &rep.targets) {
                    stats.slices_rejected_by_cost += 1;
                    continue;
                }
                tx.replace_sequence(&rep.targets, rep.repl_ops)
                    .map_err(|e| PassError::ExecutionFailed {
                        pass_id: self.id(),
                        reason: e.to_string(),
                    })?;
                stats.slices_accepted += 1;
                stats.gadgets_after += rep.gadgets_after;
                stats.gadgets_merged += rep.gadgets_merged;
                net_phase_delta += rep.phase_delta;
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

impl CompilerPass for PauliNetworkPass {
    fn id(&self) -> PassId {
        PassId::new("pauli_network")
    }

    fn description(&self) -> &'static str {
        "Cost-gated symplectic Pauli-gadget network simplification and Clifford commutation"
    }

    fn config_summary(&self) -> BTreeMap<String, serde_json::Value> {
        let mut map = BTreeMap::new();
        map.insert(
            "max_slice_qubits".to_string(),
            serde_json::json!(self.config.extract.max_slice_qubits),
        );
        map.insert(
            "max_slice_gadgets".to_string(),
            serde_json::json!(self.config.extract.max_slice_gadgets),
        );
        map.insert(
            "angle_tolerance".to_string(),
            serde_json::json!(self.config.extract.angle_tolerance),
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
            "replaced {}/{} slices (2Q {} -> {}, gadgets merged {})",
            stats.slices_accepted,
            stats.slices_extracted,
            stats.two_q_before,
            stats.two_q_after,
            stats.gadgets_merged,
        )))
    }
}
