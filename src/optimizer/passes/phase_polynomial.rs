//! Cost-gated `PhasePolynomialPass` using `GraySynth` + `PMH` (`ADR-0011`, `V4-S04.P105`).
//!
//! Extracts maximal strictly convex `{cx, rz, z, s, sdg, t, tdg, x}` slices via
//! [`extract_convex_phase_poly_slices`], synthesizes candidate replacements with
//! [`synthesize_phase_polynomial`], and commits rewrites atomically through
//! [`CircuitTransaction`] **only when** the hard `ADR-0011` cost gate passes:
//!
//! `(new_cx < orig_cx) || (new_cx == orig_cx && new_non_cx < orig_non_cx)`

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
    extract_convex_phase_poly_slices, is_slice_convex, synthesize_phase_polynomial,
    PhasePolyExtractConfig,
};

/// Configuration for [`PhasePolynomialPass`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PhasePolynomialConfig {
    /// Extraction parameters (qubit cap, `include_x`, angle tolerance, symbol env).
    pub extract: PhasePolyExtractConfig,
    /// When `true` (used by pre-routing `O3`), reject tie-breaks that do not strictly reduce `cx`.
    pub require_strict_2q_reduction: bool,
}

impl PhasePolynomialConfig {
    /// Creates a new config with default `ADR-0011` settings (`max_slice_qubits = 64`).
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the symbol evaluation environment for concrete parameterized `RZ` gates.
    pub fn with_symbol_env(mut self, env: HashMap<String, f64>) -> Self {
        self.extract = self.extract.with_symbol_env(env);
        self
    }

    /// Sets the maximum active qubits permitted per convex slice (clamped to `1..=64`).
    pub fn with_max_slice_qubits(mut self, max_qubits: usize) -> Self {
        self.extract = self.extract.with_max_slice_qubits(max_qubits);
        self
    }

    /// Sets whether `X` gates are included in affine parity slices.
    pub fn with_include_x(mut self, include_x: bool) -> Self {
        self.extract = self.extract.with_include_x(include_x);
        self
    }

    /// Requires strict `new_cx < orig_cx` to accept a rewrite (recommended pre-routing).
    pub fn with_require_strict_2q_reduction(mut self, strict: bool) -> Self {
        self.require_strict_2q_reduction = strict;
        self
    }
}

/// Telemetry statistics collected by [`PhasePolynomialPass`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PhasePolynomialStats {
    /// Total convex non-trivial (`>= 2` ops) slices extracted and considered.
    pub slices_extracted: usize,
    /// Number of slices accepted by the hard cost gate and replaced.
    pub slices_accepted: usize,
    /// Number of slices rejected because synthesized cost did not strictly improve.
    pub slices_rejected_by_cost: usize,
    /// Circuit `cx` count before the pass.
    pub cx_before: usize,
    /// Circuit `cx` count after the pass.
    pub cx_after: usize,
    /// Circuit `rz` count before the pass.
    pub rz_before: usize,
    /// Circuit `rz` count after the pass.
    pub rz_after: usize,
    /// Total circuit operations before the pass.
    pub total_gates_before: usize,
    /// Total circuit operations after the pass.
    pub total_gates_after: usize,
}

impl PhasePolynomialStats {
    /// Net `cx` reduction (`cx_before - cx_after`).
    #[inline]
    pub fn net_cx_reduction(&self) -> isize {
        self.cx_before as isize - self.cx_after as isize
    }
}

fn count_gate(circuit: &Circuit, target: &str) -> usize {
    circuit
        .graph
        .nodes()
        .filter(|n| n.operation.name().eq_ignore_ascii_case(target))
        .count()
}

fn count_slice_cx_and_non_cx<'a>(ops: impl Iterator<Item = &'a Operation>) -> (usize, usize) {
    let mut cx = 0usize;
    let mut non_cx = 0usize;
    for op in ops {
        if op.name().eq_ignore_ascii_case("cx") {
            cx += 1;
        } else {
            non_cx += 1;
        }
    }
    (cx, non_cx)
}

/// Finds a guaranteed-safe internal `anchor_id` inside `targets` whose topological position
/// lies strictly after every external ancestor (using already-contracted batch anchor positions
/// when an ancestor belongs to a previously batched slice) and strictly before every external
/// descendant (using contracted batch anchor positions likewise).
///
/// This guarantees the single-pass `replace_sequences_batch` rebuild produces a valid linear
/// extension of the contracted slice DAG with zero inter-slice causal inversions.
fn find_safe_anchor(
    circuit: &Circuit,
    targets: &[OperationId],
    topo_idx: &HashMap<OperationId, usize>,
    contracted_anchor_pos: &HashMap<OperationId, usize>,
) -> Option<OperationId> {
    let target_set: HashSet<OperationId> = targets.iter().copied().collect();
    let eff_pos = |id: OperationId| -> Option<usize> {
        contracted_anchor_pos
            .get(&id)
            .copied()
            .or_else(|| topo_idx.get(&id).copied())
    };

    let mut min_pos = 0usize;
    let mut visited: HashSet<OperationId> = HashSet::new();
    let mut queue: VecDeque<OperationId> = targets.iter().copied().collect();
    while let Some(cur) = queue.pop_front() {
        for (pred, _) in circuit.graph.predecessors(cur) {
            if visited.insert(pred) {
                if !target_set.contains(&pred) {
                    if let Some(pi) = eff_pos(pred) {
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
                    if let Some(si) = eff_pos(succ) {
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

/// Cost-gated non-local phase-polynomial optimization pass (`GraySynth` + `PMH`).
#[derive(Clone, Debug)]
pub struct PhasePolynomialPass {
    config: PhasePolynomialConfig,
    last_stats: Option<PhasePolynomialStats>,
}

impl Default for PhasePolynomialPass {
    fn default() -> Self {
        Self::new()
    }
}

impl PhasePolynomialPass {
    /// Creates a new `PhasePolynomialPass` with default `ADR-0011` settings.
    pub fn new() -> Self {
        Self {
            config: PhasePolynomialConfig::default(),
            last_stats: None,
        }
    }

    /// Creates a new `PhasePolynomialPass` with custom configuration.
    pub fn with_config(config: PhasePolynomialConfig) -> Self {
        Self {
            config,
            last_stats: None,
        }
    }

    /// Returns telemetry recorded by the most recent execution, if any.
    #[inline]
    pub fn last_stats(&self) -> Option<&PhasePolynomialStats> {
        self.last_stats.as_ref()
    }

    /// Runs the pass directly and returns structured [`PhasePolynomialStats`].
    pub fn run_with_stats(
        &mut self,
        circuit: &mut Circuit,
    ) -> Result<PhasePolynomialStats, PassError> {
        let mut stats = PhasePolynomialStats {
            cx_before: count_gate(circuit, "cx"),
            rz_before: count_gate(circuit, "rz"),
            total_gates_before: circuit.num_operations(),
            ..Default::default()
        };

        // O(N) fast pre-scan: bail out in microseconds when there is no actionable
        // CX + phase-folding structure (e.g., < 2 CX in strict-2Q mode, or 0 CX).
        if stats.cx_before == 0 || (self.config.require_strict_2q_reduction && stats.cx_before < 2)
        {
            stats.cx_after = stats.cx_before;
            stats.rz_after = stats.rz_before;
            stats.total_gates_after = stats.total_gates_before;
            self.last_stats = Some(stats);
            return Ok(stats);
        }

        // Quick O(N) adjacency filter: in strict-2Q mode, if no two CX gates share a slice
        // window (fewer than 2 CX and no phase gates beyond single-qubit rotations), skip.
        let mut extract_cfg = self.config.extract.clone();
        extract_cfg.min_slice_ops = extract_cfg.min_slice_ops.max(2);

        let slices = extract_convex_phase_poly_slices(circuit, &extract_cfg);
        if slices.is_empty() {
            stats.cx_after = stats.cx_before;
            stats.rz_after = stats.rz_before;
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
        let mut contracted_anchor_pos: HashMap<OperationId, usize> = HashMap::new();
        let mut individual_replacements: Vec<(Vec<OperationId>, Vec<Operation>, f64)> = Vec::new();
        let mut net_phase_delta = 0.0_f64;

        for slice in slices {
            // `extract_convex_phase_poly_slices` already guarantees strict DAG convexity.
            if slice.op_ids.len() < 2 {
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
            let (orig_cx, orig_non_cx) = count_slice_cx_and_non_cx(orig_ops.into_iter());

            let Ok((cand_ops, cand_phase)) =
                synthesize_phase_polynomial(&slice.polynomial, &slice.qubits)
            else {
                stats.slices_rejected_by_cost += 1;
                continue;
            };
            let (new_cx, new_non_cx) = count_slice_cx_and_non_cx(cand_ops.iter());

            // Hard ADR-0011 cost gate: strictly non-increasing CX. In pre-routing O3 mode,
            // require strict CX reduction on <=3q slices and >=25% CX reduction on wide slices
            // (>=4q) so marginal wide-slice rewrites never scramble heavy-hex routing locality.
            let accepted = if self.config.require_strict_2q_reduction {
                if slice.qubits.len() >= 4 {
                    new_cx * 4 <= orig_cx * 3 && new_cx < orig_cx
                } else {
                    new_cx < orig_cx
                }
            } else {
                new_cx < orig_cx || (new_cx == orig_cx && new_non_cx < orig_non_cx)
            };
            if !accepted {
                stats.slices_rejected_by_cost += 1;
                continue;
            }

            if let Some(anchor_id) =
                find_safe_anchor(circuit, &slice.op_ids, &topo_idx, &contracted_anchor_pos)
            {
                if let Some(&anchor_pos) = topo_idx.get(&anchor_id) {
                    for &id in &slice.op_ids {
                        contracted_anchor_pos.insert(id, anchor_pos);
                    }
                }
                stats.slices_accepted += 1;
                net_phase_delta += cand_phase;
                batch_replacements.push((slice.op_ids, anchor_id, cand_ops));
            } else {
                individual_replacements.push((slice.op_ids, cand_ops, cand_phase));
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
            for (targets, repl_ops, phase_delta) in individual_replacements {
                if !is_slice_convex(tx.circuit(), &targets) {
                    stats.slices_rejected_by_cost += 1;
                    continue;
                }
                tx.replace_sequence(&targets, repl_ops).map_err(|e| {
                    PassError::ExecutionFailed {
                        pass_id: self.id(),
                        reason: e.to_string(),
                    }
                })?;
                stats.slices_accepted += 1;
                net_phase_delta += phase_delta;
            }
            if net_phase_delta.abs() > 0.0 {
                tx.add_global_phase(ParameterExpr::constant(net_phase_delta));
            }
            tx.commit().map_err(|e| PassError::ExecutionFailed {
                pass_id: self.id(),
                reason: e.to_string(),
            })?;
        }

        stats.cx_after = count_gate(circuit, "cx");
        stats.rz_after = count_gate(circuit, "rz");
        stats.total_gates_after = circuit.num_operations();
        self.last_stats = Some(stats);
        Ok(stats)
    }
}

impl CompilerPass for PhasePolynomialPass {
    fn id(&self) -> PassId {
        PassId::new("phase_polynomial")
    }

    fn description(&self) -> &'static str {
        "Cost-gated GraySynth + PMH phase-polynomial non-local optimization"
    }

    fn config_summary(&self) -> BTreeMap<String, serde_json::Value> {
        let mut map = BTreeMap::new();
        map.insert(
            "max_slice_qubits".to_string(),
            serde_json::json!(self.config.extract.max_slice_qubits),
        );
        map.insert(
            "include_x".to_string(),
            serde_json::json!(self.config.extract.include_x),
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
            "replaced {}/{} slices (CX {} -> {}, RZ {} -> {})",
            stats.slices_accepted,
            stats.slices_extracted,
            stats.cx_before,
            stats.cx_after,
            stats.rz_before,
            stats.rz_after,
        )))
    }
}
