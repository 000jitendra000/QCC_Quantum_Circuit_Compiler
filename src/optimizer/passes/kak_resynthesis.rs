//! Post-routing KAK two-qubit block consolidation and resynthesis pass (ADR-0007).
//!
//! Collects maximal convex contiguous two-qubit unitary blocks acting strictly on an adjacent
//! physical qubit pair `{p_a, p_b}` (`local_0 = min(p_a, p_b)` LSB, `local_1 = max(p_a, p_b)` MSB),
//! synthesizes each block with `>= 2` two-qubit gates via [`KakSynthesizer`], and replaces the block
//! atomically via [`CircuitTransaction::replace_sequence`] **only when** KAK strictly reduces
//! the two-qubit gate count (`result.cx_count < block_two_q_count`).

use std::collections::{HashMap, HashSet, VecDeque};
use std::f64::consts::PI;

use crate::gate_catalog::GateCatalog;
use crate::ir::circuit::Circuit;
use crate::ir::graph::CircuitGraph;
use crate::ir::node::OperationId;
use crate::ir::operation::Operation;
use crate::ir::parameter::ParameterExpr;
use crate::ir::rewrite::CircuitTransaction;
use crate::ir::wire::QubitId;
use crate::quantum::gate_matrix::{
    kron_2x2, matrix_cx_c0_t1, matrix_cx_c1_t0, matrix_cz, matrix_ecr_c0_t1, matrix_ecr_c1_t0,
    matrix_iswap, matrix_rxx, matrix_rzz, matrix_swap, matrix_sx, matrix_u3, Matrix2x2, Matrix4x4,
};
use crate::quantum::parameter::Angle;
use crate::synthesis::kak::{
    KakCxDirection, KakSynthesizer, TwoQubitNativeBasis, DEFAULT_KAK_UNITARY_TOLERANCE,
    DEFAULT_KAK_VERIFICATION_TOLERANCE, DEFAULT_KAK_WEYL_TOLERANCE,
};
use crate::target::model::Target;
use crate::target::operation::PhysicalQubitId;
use crate::translation::rules::check_operation_legality_with_exprs;

/// Configuration for [`KakResynthesisPass`].
#[derive(Clone, Debug, PartialEq)]
pub struct KakResynthesisConfig {
    /// Unitarity check tolerance for $4 \times 4$ block matrices.
    pub unitary_tolerance: f64,
    /// Weyl coordinate threshold for 0/1/2/3-CX classification.
    pub weyl_tolerance: f64,
    /// Fail-closed max-element matrix equivalence tolerance.
    pub verification_tolerance: f64,
    /// Runtime symbol environment for evaluating parameterized operations.
    pub symbol_env: HashMap<String, f64>,
}

impl Default for KakResynthesisConfig {
    fn default() -> Self {
        Self {
            unitary_tolerance: DEFAULT_KAK_UNITARY_TOLERANCE,
            weyl_tolerance: DEFAULT_KAK_WEYL_TOLERANCE,
            verification_tolerance: DEFAULT_KAK_VERIFICATION_TOLERANCE,
            symbol_env: HashMap::new(),
        }
    }
}

/// Telemetry collected during a [`KakResynthesisPass`] execution.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KakResynthesisStats {
    /// Total multi-CX contiguous 2-qubit blocks examined.
    pub blocks_examined: usize,
    /// Number of blocks successfully replaced with fewer CX gates.
    pub blocks_resynthesized: usize,
    /// Total `cx` gates in the circuit before resynthesis.
    pub cx_before: usize,
    /// Total `cx` gates in the circuit after resynthesis.
    pub cx_after: usize,
    /// Total `cz` gates in the circuit before resynthesis.
    pub cz_before: usize,
    /// Total `cz` gates in the circuit after resynthesis.
    pub cz_after: usize,
    /// Total `rzz` gates in the circuit before resynthesis.
    pub rzz_before: usize,
    /// Total `rzz` gates in the circuit after resynthesis.
    pub rzz_after: usize,
    /// Total operations removed across replaced blocks.
    pub operations_removed: usize,
    /// Total operations inserted across replaced blocks.
    pub operations_added: usize,
    /// Number of non-zero circuit global phase adjustments applied.
    pub global_phase_adjustments: usize,
    /// Blocks skipped because KAK did not strictly reduce two-qubit gate count.
    pub blocks_skipped_no_gain: usize,
    /// Blocks skipped because target coupling, direction, or 1Q basis was unsupported.
    pub blocks_skipped_illegal: usize,
    /// Blocks rolled back due to failed KAK synthesis/verification or convexity checks.
    pub blocks_failed_verification: usize,
}

impl KakResynthesisStats {
    /// Returns the net `cx` reduction (`cx_before - cx_after`).
    #[inline]
    pub fn net_cx_reduction(&self) -> isize {
        self.cx_before as isize - self.cx_after as isize
    }

    /// Returns the net `cz` reduction (`cz_before - cz_after`).
    #[inline]
    pub fn net_cz_reduction(&self) -> isize {
        self.cz_before as isize - self.cz_after as isize
    }

    /// Returns the net `rzz` reduction (`rzz_before - rzz_after`).
    #[inline]
    pub fn net_rzz_reduction(&self) -> isize {
        self.rzz_before as isize - self.rzz_after as isize
    }
}

/// Target-aware post-routing two-qubit block consolidation and KAK resynthesis pass.
#[derive(Clone, Debug)]
pub struct KakResynthesisPass {
    config: KakResynthesisConfig,
}

impl Default for KakResynthesisPass {
    fn default() -> Self {
        Self::new()
    }
}

impl KakResynthesisPass {
    /// Creates a new KAK resynthesis pass with default strict tolerances.
    pub fn new() -> Self {
        Self {
            config: KakResynthesisConfig::default(),
        }
    }

    /// Creates a new KAK resynthesis pass with custom configuration.
    pub fn with_config(config: KakResynthesisConfig) -> Self {
        Self { config }
    }

    /// Executes KAK two-qubit block consolidation on `circuit` respecting all `target` legality
    /// and directionality rules.
    pub fn run(
        &self,
        circuit: &mut Circuit,
        target: &Target,
    ) -> Result<KakResynthesisStats, String> {
        let mut stats = KakResynthesisStats {
            cx_before: count_gate_by_name(circuit, "cx"),
            cz_before: count_gate_by_name(circuit, "cz"),
            rzz_before: count_gate_by_name(circuit, "rzz"),
            ..Default::default()
        };

        let mut skipped_seed_2q_ids: HashMap<OperationId, (QubitId, QubitId)> = HashMap::new();
        let mut skipped_by_qubit: HashMap<QubitId, Vec<OperationId>> = HashMap::new();
        let record_skipped = |skipped: &mut HashMap<OperationId, (QubitId, QubitId)>,
                              by_q: &mut HashMap<QubitId, Vec<OperationId>>,
                              ids: &[OperationId],
                              q0: QubitId,
                              q1: QubitId| {
            for &id in ids {
                if skipped.insert(id, (q0, q1)).is_none() {
                    by_q.entry(q0).or_default().push(id);
                    by_q.entry(q1).or_default().push(id);
                }
            }
        };

        // Reusable scratch buffers shared across all blocks in every sweep (zero per-block allocs).
        struct KakScratch {
            block_set: HashSet<OperationId>,
            block_ids: Vec<OperationId>,
            block_2q_ids: Vec<OperationId>,
            target_set: HashSet<OperationId>,
            descendants: HashSet<OperationId>,
            visited: HashSet<OperationId>,
            queue: VecDeque<OperationId>,
        }
        let mut scratch = KakScratch {
            block_set: HashSet::new(),
            block_ids: Vec::new(),
            block_2q_ids: Vec::new(),
            target_set: HashSet::new(),
            descendants: HashSet::new(),
            visited: HashSet::new(),
            queue: VecDeque::new(),
        };

        // Cache native 2Q/1Q legality and basis metadata per ordered physical pair `(p0, p1)`.
        #[derive(Clone, Copy)]
        struct PairTargetInfo {
            native: Option<(TwoQubitNativeBasis, bool)>,
            common_basis: Option<crate::target::synthesis_basis::SingleQubitBasis>,
            has_native_x: bool,
        }
        let mut pair_cache: HashMap<(u32, u32), PairTargetInfo> = HashMap::new();

        type KakBatchEntry = (Vec<OperationId>, OperationId, Vec<Operation>);
        struct KakSweepPlan {
            batches: Vec<KakBatchEntry>,
            phase_delta: f64,
            phase_adjustments: usize,
            removed: usize,
            added: usize,
            dirty_qubits: HashSet<QubitId>,
            deferred_conflict: bool,
        }

        let mut collect_sweep = |current_graph: &CircuitGraph,
                                 stats: &mut KakResynthesisStats,
                                 skipped_seed_2q_ids: &mut HashMap<
            OperationId,
            (QubitId, QubitId),
        >,
                                 skipped_by_qubit: &mut HashMap<QubitId, Vec<OperationId>>,
                                 scratch: &mut KakScratch|
         -> Result<KakSweepPlan, String> {
            let order = current_graph
                .deterministic_topological_order()
                .map_err(|e| format!("failed to order DAG nodes during KAK resynthesis: {e}"))?;

            let mut topo_pos: HashMap<OperationId, usize> = HashMap::with_capacity(order.len());
            for (idx, &id) in order.iter().enumerate() {
                topo_pos.insert(id, idx);
            }

            let mut consumed_in_sweep: HashSet<OperationId> = HashSet::new();
            let mut pending_batches: Vec<(Vec<OperationId>, OperationId, Vec<Operation>)> =
                Vec::new();
            let mut dirty_qubits: HashSet<QubitId> = HashSet::new();
            let mut deferred_conflict = false;
            let mut pending_phase_delta = 0.0f64;
            let mut pending_phase_adjustments = 0usize;
            let mut pending_removed = 0usize;
            let mut pending_added = 0usize;

            for &node_id in &order {
                if consumed_in_sweep.contains(&node_id)
                    || skipped_seed_2q_ids.contains_key(&node_id)
                {
                    continue;
                }
                let Some(node) = current_graph.get_node(node_id) else {
                    continue;
                };

                // Seed collection from an eligible 2-qubit unitary gate.
                let (q_a, q_b) = match extract_two_qubit_pair(&node.operation) {
                    Some(pair) => pair,
                    None => continue,
                };
                let (local_0, local_1) = if q_a.0 < q_b.0 {
                    (q_a, q_b)
                } else {
                    (q_b, q_a)
                };

                if !collect_maximal_convex_2q_block_into(
                    current_graph,
                    node.id,
                    local_0,
                    local_1,
                    &self.config.symbol_env,
                    &mut scratch.block_set,
                    &mut scratch.block_ids,
                    &mut scratch.block_2q_ids,
                ) {
                    record_skipped(
                        skipped_seed_2q_ids,
                        skipped_by_qubit,
                        &[node.id],
                        local_0,
                        local_1,
                    );
                    continue;
                }

                // Zero-alloc single-gate fast-path: `collect_maximal_convex_2q_block_into`
                // leaves `block_2q_ids.len() < 2` without touching `block_set` when there is
                // no forward 2Q partner on `{local_0, local_1}`.
                if scratch.block_2q_ids.len() < 2 {
                    continue;
                }

                if scratch
                    .block_ids
                    .iter()
                    .any(|id| consumed_in_sweep.contains(id))
                {
                    deferred_conflict = true;
                    continue;
                }

                scratch
                    .block_ids
                    .sort_by_key(|id| topo_pos.get(id).copied().unwrap_or(usize::MAX));

                let block_2q_count = scratch.block_2q_ids.len();
                if block_2q_count < 2 {
                    record_skipped(
                        skipped_seed_2q_ids,
                        skipped_by_qubit,
                        &scratch.block_2q_ids,
                        local_0,
                        local_1,
                    );
                    continue;
                }

                stats.blocks_examined += 1;

                // Two contiguous 2Q nodes meeting directly on both wires are trivially convex.
                let is_trivially_convex = scratch.block_ids.len() == 2 && block_2q_count == 2;
                if !is_trivially_convex
                    && !check_convexity_bounded_scratch(
                        current_graph,
                        &scratch.block_ids,
                        &topo_pos,
                        &mut scratch.target_set,
                        &mut scratch.descendants,
                        &mut scratch.visited,
                        &mut scratch.queue,
                    )
                {
                    stats.blocks_failed_verification += 1;
                    record_skipped(
                        skipped_seed_2q_ids,
                        skipped_by_qubit,
                        &scratch.block_2q_ids,
                        local_0,
                        local_1,
                    );
                    continue;
                }

                // Query Target (cached per physical pair) for preferred native 2Q entangler:
                // 1. CX first (preserves byte-identical v0.6.0 behavior on CX-native targets)
                // 2. CZ + bounded RZZ (IBM Heron fractional targets)
                // 3. Symmetric CZ-only
                let p0 = PhysicalQubitId(local_0.0 as u32);
                let p1 = PhysicalQubitId(local_1.0 as u32);
                let pair_info = *pair_cache.entry((p0.0, p1.0)).or_insert_with(|| {
                    let cz_01 = target.check_operand_legality("cz", &[p0, p1]).is_ok();
                    let cz_10 = target.check_operand_legality("cz", &[p1, p0]).is_ok();
                    let rzz_01 = target.check_operand_legality("rzz", &[p0, p1]).is_ok();
                    let rzz_10 = target.check_operand_legality("rzz", &[p1, p0]).is_ok();
                    let native = if target.check_operand_legality("cx", &[p0, p1]).is_ok() {
                        Some((TwoQubitNativeBasis::Cx(KakCxDirection::C0T1), false))
                    } else if target.check_operand_legality("cx", &[p1, p0]).is_ok() {
                        Some((TwoQubitNativeBasis::Cx(KakCxDirection::C1T0), false))
                    } else if (cz_01 && rzz_01) || (cz_10 && rzz_10) {
                        Some((
                            TwoQubitNativeBasis::CzRzz {
                                prefer_cz_at_half_pi: true,
                            },
                            !(cz_01 && rzz_01),
                        ))
                    } else if cz_01 {
                        Some((TwoQubitNativeBasis::Cz, false))
                    } else if cz_10 {
                        Some((TwoQubitNativeBasis::Cz, true))
                    } else if target.check_operand_legality("ecr", &[p0, p1]).is_ok() {
                        Some((TwoQubitNativeBasis::Ecr(KakCxDirection::C0T1), false))
                    } else if target.check_operand_legality("ecr", &[p1, p0]).is_ok() {
                        Some((TwoQubitNativeBasis::Ecr(KakCxDirection::C1T0), false))
                    } else if target.check_operand_legality("iswap", &[p0, p1]).is_ok() {
                        Some((TwoQubitNativeBasis::Iswap, false))
                    } else if target.check_operand_legality("iswap", &[p1, p0]).is_ok() {
                        Some((TwoQubitNativeBasis::Iswap, true))
                    } else if target.check_operand_legality("rxx", &[p0, p1]).is_ok() {
                        Some((TwoQubitNativeBasis::Rxx, false))
                    } else if target.check_operand_legality("rxx", &[p1, p0]).is_ok() {
                        Some((TwoQubitNativeBasis::Rxx, true))
                    } else if rzz_01 {
                        Some((TwoQubitNativeBasis::Rzz, false))
                    } else if rzz_10 {
                        Some((TwoQubitNativeBasis::Rzz, true))
                    } else {
                        None
                    };
                    let common_basis = target
                        .supported_single_qubit_bases(p0)
                        .into_iter()
                        .find(|b| b.is_supported_by(target, p1));
                    let has_native_x = target.check_operand_legality("x", &[p0]).is_ok()
                        && target.check_operand_legality("x", &[p1]).is_ok();
                    PairTargetInfo {
                        native,
                        common_basis,
                        has_native_x,
                    }
                });

                let Some((native_basis, flip_sym_2q_operands)) = pair_info.native else {
                    stats.blocks_skipped_illegal += 1;
                    record_skipped(
                        skipped_seed_2q_ids,
                        skipped_by_qubit,
                        &scratch.block_2q_ids,
                        local_0,
                        local_1,
                    );
                    continue;
                };

                let Some(common_basis) = pair_info.common_basis else {
                    stats.blocks_skipped_illegal += 1;
                    record_skipped(
                        skipped_seed_2q_ids,
                        skipped_by_qubit,
                        &scratch.block_2q_ids,
                        local_0,
                        local_1,
                    );
                    continue;
                };

                // Accumulate exact 4x4 block unitary in topological left-multiplication order.
                let Some(block_unitary) = accumulate_block_matrix(
                    current_graph,
                    &scratch.block_ids,
                    local_0,
                    local_1,
                    &self.config.symbol_env,
                ) else {
                    stats.blocks_failed_verification += 1;
                    record_skipped(
                        skipped_seed_2q_ids,
                        skipped_by_qubit,
                        &scratch.block_2q_ids,
                        local_0,
                        local_1,
                    );
                    continue;
                };

                let has_native_x = pair_info.has_native_x;
                let synth = KakSynthesizer::new()
                    .with_unitary_tolerance(self.config.unitary_tolerance)
                    .with_weyl_tolerance(self.config.weyl_tolerance)
                    .with_verification_tolerance(self.config.verification_tolerance)
                    .with_one_qubit_basis(common_basis)
                    .with_native_x(has_native_x);

                let Ok(mut kak_res) =
                    synth.synthesize_with_basis(&block_unitary, local_0, local_1, native_basis)
                else {
                    stats.blocks_failed_verification += 1;
                    record_skipped(
                        skipped_seed_2q_ids,
                        skipped_by_qubit,
                        &scratch.block_2q_ids,
                        local_0,
                        local_1,
                    );
                    continue;
                };

                // Exploit symmetric 2Q gates on directed edges without inserting Hadamards.
                if flip_sym_2q_operands {
                    for op in &mut kak_res.operations {
                        if matches!(op.name(), "cz" | "rzz" | "rxx" | "iswap")
                            && op.qubits().len() == 2
                        {
                            *op = Operation::custom_gate(
                                op.name(),
                                vec![local_1, local_0],
                                op.parameters().to_vec(),
                            );
                        }
                    }
                }

                // Cost guard:
                // - On CX-native targets, keep strict 2Q reduction for byte-identical v0.6.0 behavior.
                // - On CZ and CzRzz targets, accept strictly fewer 2Q gates, or equal 2Q gates with
                //   strictly fewer (total gates, sx gates).
                // - On CzRzz targets, also replace if an input `rzz` gate was out of domain.
                let kak_2q_count = kak_res.two_qubit_gate_count();
                let should_replace = match native_basis {
                    TwoQubitNativeBasis::Cx(_) => kak_2q_count < block_2q_count,
                    TwoQubitNativeBasis::Cz
                    | TwoQubitNativeBasis::CzRzz { .. }
                    | TwoQubitNativeBasis::Ecr(_)
                    | TwoQubitNativeBasis::Iswap
                    | TwoQubitNativeBasis::Rxx
                    | TwoQubitNativeBasis::Rzz => {
                        let has_illegal_rzz =
                            matches!(native_basis, TwoQubitNativeBasis::CzRzz { .. })
                                && scratch.block_2q_ids.iter().any(|id| {
                                    current_graph
                                        .get_node(*id)
                                        .map(|n| {
                                            if n.operation.name().eq_ignore_ascii_case("rzz")
                                                && n.operation.qubits().len() == 2
                                            {
                                                let qs = n.operation.qubits();
                                                let phys = [
                                                    PhysicalQubitId(qs[0].0 as u32),
                                                    PhysicalQubitId(qs[1].0 as u32),
                                                ];
                                                check_operation_legality_with_exprs(
                                                    target,
                                                    n.operation.name(),
                                                    &phys,
                                                    n.operation.parameters(),
                                                )
                                                .is_err()
                                            } else {
                                                false
                                            }
                                        })
                                        .unwrap_or(false)
                                });
                        if has_illegal_rzz || kak_2q_count < block_2q_count {
                            true
                        } else if kak_2q_count == block_2q_count {
                            let block_sx_count =
                                count_sx_in_block(current_graph, &scratch.block_ids);
                            let kak_sx_count = kak_res
                                .operations
                                .iter()
                                .filter(|op| op.name().eq_ignore_ascii_case("sx"))
                                .count();
                            (kak_res.operations.len(), kak_sx_count)
                                < (scratch.block_ids.len(), block_sx_count)
                        } else {
                            false
                        }
                    }
                };
                if !should_replace {
                    stats.blocks_skipped_no_gain += 1;
                    record_skipped(
                        skipped_seed_2q_ids,
                        skipped_by_qubit,
                        &scratch.block_2q_ids,
                        local_0,
                        local_1,
                    );
                    continue;
                }

                // Verify every emitted operation is legal on `target` before committing.
                if !all_operations_legal(target, &kak_res.operations) {
                    stats.blocks_skipped_illegal += 1;
                    record_skipped(
                        skipped_seed_2q_ids,
                        skipped_by_qubit,
                        &scratch.block_2q_ids,
                        local_0,
                        local_1,
                    );
                    continue;
                }

                let rem_count = scratch.block_ids.len();
                let add_count = kak_res.operations.len();
                let phase_rad = kak_res.global_phase.angle().radians();
                let anchor_id = scratch.block_2q_ids[0];

                for &id in &scratch.block_ids {
                    consumed_in_sweep.insert(id);
                }

                let norm_phase = phase_rad.rem_euclid(2.0 * PI);
                let is_zero_phase = norm_phase <= self.config.verification_tolerance
                    || (2.0 * PI - norm_phase) <= self.config.verification_tolerance;
                if !is_zero_phase {
                    pending_phase_delta += norm_phase;
                    pending_phase_adjustments += 1;
                }

                pending_removed += rem_count;
                pending_added += add_count;
                if kak_2q_count == 0 {
                    dirty_qubits.insert(local_0);
                    dirty_qubits.insert(local_1);
                }
                pending_batches.push((scratch.block_ids.clone(), anchor_id, kak_res.operations));
            }

            Ok(KakSweepPlan {
                batches: pending_batches,
                phase_delta: pending_phase_delta,
                phase_adjustments: pending_phase_adjustments,
                removed: pending_removed,
                added: pending_added,
                dirty_qubits,
                deferred_conflict,
            })
        };

        let mut plan = collect_sweep(
            &circuit.graph,
            &mut stats,
            &mut skipped_seed_2q_ids,
            &mut skipped_by_qubit,
            &mut scratch,
        )?;

        if plan.batches.is_empty() {
            stats.cx_after = stats.cx_before;
            stats.cz_after = stats.cz_before;
            stats.rzz_after = stats.rzz_before;
            return Ok(stats);
        }

        let mut tx = CircuitTransaction::begin(circuit);
        loop {
            let batch_count = plan.batches.len();
            tx.replace_sequences_batch(plan.batches)
                .map_err(|e| format!("KAK batch replacement failed: {e}"))?;

            if plan.phase_adjustments > 0 {
                tx.add_global_phase(ParameterExpr::constant(plan.phase_delta));
                stats.global_phase_adjustments += plan.phase_adjustments;
            }
            stats.blocks_resynthesized += batch_count;
            stats.operations_removed += plan.removed;
            stats.operations_added += plan.added;

            // Only evict cached skipped blocks and rescan when a 0-2Q collapse freed qubits or
            // a multi-2Q block was deferred because it shared boundary 1Q gates with an earlier
            // replaced block in this sweep.
            if plan.dirty_qubits.is_empty() && !plan.deferred_conflict {
                break;
            }
            for dq in &plan.dirty_qubits {
                if let Some(ids) = skipped_by_qubit.remove(dq) {
                    for id in ids {
                        skipped_seed_2q_ids.remove(&id);
                    }
                }
            }

            plan = collect_sweep(
                &tx.circuit().graph,
                &mut stats,
                &mut skipped_seed_2q_ids,
                &mut skipped_by_qubit,
                &mut scratch,
            )?;
            if plan.batches.is_empty() {
                break;
            }
        }

        tx.commit()
            .map_err(|e| format!("KAK resynthesis transaction commit failed: {e}"))?;

        stats.cx_after = count_gate_by_name(circuit, "cx");
        stats.cz_after = count_gate_by_name(circuit, "cz");
        stats.rzz_after = count_gate_by_name(circuit, "rzz");
        Ok(stats)
    }
}

/// Verifies DAG convexity of `targets` strictly within `[min_topo, max_topo]`, reusing
/// caller-owned scratch buffers to avoid per-block heap allocations.
fn check_convexity_bounded_scratch(
    graph: &CircuitGraph,
    targets: &[OperationId],
    topo_pos: &HashMap<OperationId, usize>,
    target_set: &mut HashSet<OperationId>,
    descendants: &mut HashSet<OperationId>,
    visited: &mut HashSet<OperationId>,
    queue: &mut VecDeque<OperationId>,
) -> bool {
    if targets.len() <= 1 {
        return !targets.is_empty();
    }

    let mut min_pos = usize::MAX;
    let mut max_pos = 0usize;
    target_set.clear();
    for &id in targets {
        if !target_set.insert(id) {
            return false;
        }
        let Some(&pos) = topo_pos.get(&id) else {
            return false;
        };
        if pos < min_pos {
            min_pos = pos;
        }
        if pos > max_pos {
            max_pos = pos;
        }
    }

    descendants.clear();
    visited.clear();
    queue.clear();
    queue.extend(targets.iter().copied());
    while let Some(curr) = queue.pop_front() {
        graph.for_each_successor_id(curr, |succ| {
            if topo_pos.get(&succ).copied().unwrap_or(usize::MAX) <= max_pos && visited.insert(succ)
            {
                if !target_set.contains(&succ) {
                    descendants.insert(succ);
                }
                queue.push_back(succ);
            }
        });
    }

    visited.clear();
    queue.clear();
    queue.extend(targets.iter().copied());
    while let Some(curr) = queue.pop_front() {
        let mut violates = false;
        graph.for_each_predecessor_id(curr, |pred| {
            if !violates
                && topo_pos.get(&pred).copied().unwrap_or(0) >= min_pos
                && visited.insert(pred)
            {
                if !target_set.contains(&pred) && descendants.contains(&pred) {
                    violates = true;
                } else {
                    queue.push_back(pred);
                }
            }
        });
        if violates {
            return false;
        }
    }

    true
}

/// Returns `(q0, q1)` if `op` is an eligible unitary 2-qubit gate on distinct qubits.
fn extract_two_qubit_pair(op: &Operation) -> Option<(QubitId, QubitId)> {
    match op {
        Operation::Gate { qubits, .. } if qubits.len() == 2 && qubits[0] != qubits[1] => {
            Some((qubits[0], qubits[1]))
        }
        _ => None,
    }
}

/// Zero-trig fast check for supported 1-qubit unitary gates in KAK block collection.
#[inline]
fn is_supported_1q_gate_name(name: &str, param_count: usize) -> bool {
    if param_count == 0 {
        return name.eq_ignore_ascii_case("sx")
            || name.eq_ignore_ascii_case("sxdg")
            || name.eq_ignore_ascii_case("x")
            || name.eq_ignore_ascii_case("y")
            || name.eq_ignore_ascii_case("z")
            || name.eq_ignore_ascii_case("h")
            || name.eq_ignore_ascii_case("s")
            || name.eq_ignore_ascii_case("sdg")
            || name.eq_ignore_ascii_case("t")
            || name.eq_ignore_ascii_case("tdg")
            || name.eq_ignore_ascii_case("id");
    }
    if param_count == 1 {
        return name.eq_ignore_ascii_case("rz")
            || name.eq_ignore_ascii_case("rx")
            || name.eq_ignore_ascii_case("ry")
            || name.eq_ignore_ascii_case("p")
            || name.eq_ignore_ascii_case("u1");
    }
    if param_count == 3 {
        return name.eq_ignore_ascii_case("u3") || name.eq_ignore_ascii_case("u");
    }
    GateCatalog::lookup(name)
        .is_some_and(|sig| sig.is_single_qubit() && sig.parameter_count == param_count)
}

/// Zero-trig fast check for supported 2-qubit unitary gates in KAK block collection.
#[inline]
fn is_supported_2q_gate_name(name: &str, param_count: usize) -> bool {
    (param_count == 0
        && (name.eq_ignore_ascii_case("cx")
            || name.eq_ignore_ascii_case("cz")
            || name.eq_ignore_ascii_case("iswap")
            || name.eq_ignore_ascii_case("ecr")
            || name.eq_ignore_ascii_case("swap")))
        || (param_count == 1
            && (name.eq_ignore_ascii_case("rzz") || name.eq_ignore_ascii_case("rxx")))
}

/// Checks if a node is an eligible unitary gate acting solely within `{local_0, local_1}` with no
/// classical dependencies/hazards and finite parameters (zero trig/matrix construction).
fn is_eligible_block_node(
    graph: &CircuitGraph,
    id: OperationId,
    local_0: QubitId,
    local_1: QubitId,
    symbol_env: &HashMap<String, f64>,
) -> bool {
    let Some(node) = graph.get_node(id) else {
        return false;
    };

    // Reject any node with classical dependencies or hazards (RAW/WAR/WAW).
    if graph.has_classical_or_nonquantum_dependency(id) {
        return false;
    }

    match &node.operation {
        Operation::Gate {
            gate_name,
            qubits,
            parameters,
        } => {
            match qubits.len() {
                1 => {
                    let q = qubits[0];
                    if (q != local_0 && q != local_1)
                        || !is_supported_1q_gate_name(gate_name, parameters.len())
                    {
                        return false;
                    }
                }
                2 => {
                    let q0 = qubits[0];
                    let q1 = qubits[1];
                    if q0 == q1
                        || !((q0 == local_0 && q1 == local_1) || (q0 == local_1 && q1 == local_0))
                        || !is_supported_2q_gate_name(gate_name, parameters.len())
                    {
                        return false;
                    }
                }
                _ => return false,
            }

            // Finite parameter check (zero heap allocation).
            for p in parameters {
                let Ok(val) = p.eval(symbol_env) else {
                    return false;
                };
                if !val.is_finite() {
                    return false;
                }
            }
            true
        }
        Operation::Barrier { .. }
        | Operation::BoxBoundary { .. }
        | Operation::ControlFlow { .. }
        | Operation::Measure { .. }
        | Operation::Reset { .. }
        | Operation::Classical { .. } => false,
    }
}

/// Collects a maximal convex contiguous 2-qubit block on `{local_0, local_1}` seeded at `seed_id`,
/// reusing caller-owned `block_set`, `out_ids`, and `out_2q_ids` buffers.
///
/// Tracks 2-qubit members directly in `out_2q_ids` during growth so single-2Q blocks bypass
/// `block_set` hashing and sorting completely.
#[allow(clippy::too_many_arguments)]
fn collect_maximal_convex_2q_block_into(
    graph: &CircuitGraph,
    seed_id: OperationId,
    local_0: QubitId,
    local_1: QubitId,
    symbol_env: &HashMap<String, f64>,
    block_set: &mut HashSet<OperationId>,
    out_ids: &mut Vec<OperationId>,
    out_2q_ids: &mut Vec<OperationId>,
) -> bool {
    if !is_eligible_block_node(graph, seed_id, local_0, local_1, symbol_env) {
        return false;
    }

    out_ids.clear();
    out_2q_ids.clear();
    out_ids.push(seed_id);
    out_2q_ids.push(seed_id);

    // 1. Absorb contiguous 1Q gates immediately preceding `seed_id` on `local_0` and `local_1`.
    // Wires `local_0` and `local_1` are disjoint before `seed_id`, so no duplicates can occur
    // without touching `block_set`.
    for wire_q in [local_0, local_1] {
        let mut curr = seed_id;
        while let Some(pred_id) = direct_quantum_predecessor(graph, curr, wire_q) {
            let Some(pred_node) = graph.get_node(pred_id) else {
                break;
            };
            if pred_node.operation.qubits().len() != 1
                || !is_eligible_block_node(graph, pred_id, local_0, local_1, symbol_env)
            {
                break;
            }
            out_ids.push(pred_id);
            curr = pred_id;
        }
    }

    // 2. Grow forward along `local_0` and `local_1`, absorbing 1Q gates and matching 2Q gates
    // on `{local_0, local_1}` whenever both frontiers meet at the exact same 2Q node.
    // Lazily populate `block_set` only once a second 2Q gate is confirmed on this pair.
    let mut tail_0 = seed_id;
    let mut tail_1 = seed_id;
    let mut set_seeded = false;

    loop {
        let mut progressed = false;

        while let Some(succ_0) = direct_quantum_successor(graph, tail_0, local_0) {
            if set_seeded && block_set.contains(&succ_0) {
                break;
            }
            let Some(succ_node) = graph.get_node(succ_0) else {
                break;
            };
            if succ_node.operation.qubits().len() == 1
                && is_eligible_block_node(graph, succ_0, local_0, local_1, symbol_env)
            {
                if set_seeded {
                    block_set.insert(succ_0);
                }
                out_ids.push(succ_0);
                tail_0 = succ_0;
                progressed = true;
            } else {
                break;
            }
        }

        while let Some(succ_1) = direct_quantum_successor(graph, tail_1, local_1) {
            if set_seeded && block_set.contains(&succ_1) {
                break;
            }
            let Some(succ_node) = graph.get_node(succ_1) else {
                break;
            };
            if succ_node.operation.qubits().len() == 1
                && is_eligible_block_node(graph, succ_1, local_0, local_1, symbol_env)
            {
                if set_seeded {
                    block_set.insert(succ_1);
                }
                out_ids.push(succ_1);
                tail_1 = succ_1;
                progressed = true;
            } else {
                break;
            }
        }

        let next_0 = direct_quantum_successor(graph, tail_0, local_0);
        let next_1 = direct_quantum_successor(graph, tail_1, local_1);
        if let (Some(n0), Some(n1)) = (next_0, next_1) {
            if n0 == n1
                && (!set_seeded || !block_set.contains(&n0))
                && is_eligible_block_node(graph, n0, local_0, local_1, symbol_env)
            {
                if !set_seeded {
                    block_set.clear();
                    block_set.extend(out_ids.iter().copied());
                    set_seeded = true;
                }
                block_set.insert(n0);
                out_ids.push(n0);
                out_2q_ids.push(n0);
                tail_0 = n0;
                tail_1 = n0;
                progressed = true;
            }
        }

        if !progressed {
            break;
        }
    }

    true
}

#[inline]
fn direct_quantum_successor(
    graph: &CircuitGraph,
    node_id: OperationId,
    qubit: QubitId,
) -> Option<OperationId> {
    graph.adjacent_quantum_successor(node_id, qubit)
}

#[inline]
fn direct_quantum_predecessor(
    graph: &CircuitGraph,
    node_id: OperationId,
    qubit: QubitId,
) -> Option<OperationId> {
    graph.adjacent_quantum_predecessor(node_id, qubit)
}

fn eval_1q_matrix(name: &str, params: &[f64]) -> Option<Matrix2x2> {
    if name.eq_ignore_ascii_case("sx") && params.is_empty() {
        return Some(matrix_sx());
    }
    if (name.eq_ignore_ascii_case("u3") || name.eq_ignore_ascii_case("u")) && params.len() == 3 {
        return Some(matrix_u3(
            Angle::from_radians(params[0]),
            Angle::from_radians(params[1]),
            Angle::from_radians(params[2]),
        ));
    }
    let sig = GateCatalog::lookup(name)?;
    if !sig.is_single_qubit() || sig.parameter_count != params.len() {
        return None;
    }
    GateCatalog::matrix_for_gate_1q(sig.id, params)
}

fn eval_2q_matrix(
    name: &str,
    params: &[f64],
    q_a: QubitId,
    q_b: QubitId,
    local_0: QubitId,
    local_1: QubitId,
) -> Option<Matrix4x4> {
    if name.eq_ignore_ascii_case("cx") && params.is_empty() {
        if q_a == local_0 && q_b == local_1 {
            Some(matrix_cx_c0_t1())
        } else if q_a == local_1 && q_b == local_0 {
            Some(matrix_cx_c1_t0())
        } else {
            None
        }
    } else if name.eq_ignore_ascii_case("cz") && params.is_empty() {
        Some(matrix_cz())
    } else if name.eq_ignore_ascii_case("rzz") && params.len() == 1 && params[0].is_finite() {
        Some(matrix_rzz(params[0]))
    } else if name.eq_ignore_ascii_case("rxx") && params.len() == 1 && params[0].is_finite() {
        Some(matrix_rxx(params[0]))
    } else if name.eq_ignore_ascii_case("iswap") && params.is_empty() {
        Some(matrix_iswap())
    } else if name.eq_ignore_ascii_case("ecr") && params.is_empty() {
        if q_a == local_0 && q_b == local_1 {
            Some(matrix_ecr_c0_t1())
        } else if q_a == local_1 && q_b == local_0 {
            Some(matrix_ecr_c1_t0())
        } else {
            None
        }
    } else if name.eq_ignore_ascii_case("swap") && params.is_empty() {
        Some(matrix_swap())
    } else {
        None
    }
}

fn accumulate_block_matrix(
    graph: &CircuitGraph,
    ordered_block_ids: &[OperationId],
    local_0: QubitId,
    local_1: QubitId,
    symbol_env: &HashMap<String, f64>,
) -> Option<Matrix4x4> {
    let mut acc = Matrix4x4::identity();
    for &id in ordered_block_ids {
        let node = graph.get_node(id)?;
        let Operation::Gate {
            gate_name,
            qubits,
            parameters,
        } = &node.operation
        else {
            return None;
        };

        let mut stack_params = [0.0f64; 4];
        let mut heap_params = Vec::new();
        let params: &[f64] = if parameters.len() <= 4 {
            for (i, p) in parameters.iter().enumerate() {
                let val = p.eval(symbol_env).ok()?;
                if !val.is_finite() {
                    return None;
                }
                stack_params[i] = val;
            }
            &stack_params[..parameters.len()]
        } else {
            heap_params.reserve(parameters.len());
            for p in parameters {
                let val = p.eval(symbol_env).ok()?;
                if !val.is_finite() {
                    return None;
                }
                heap_params.push(val);
            }
            &heap_params
        };

        let op_mat = match qubits.len() {
            1 => {
                let m2 = eval_1q_matrix(gate_name, params)?;
                if qubits[0] == local_0 {
                    kron_2x2(&Matrix2x2::identity(), &m2)
                } else if qubits[0] == local_1 {
                    kron_2x2(&m2, &Matrix2x2::identity())
                } else {
                    return None;
                }
            }
            2 => eval_2q_matrix(gate_name, params, qubits[0], qubits[1], local_0, local_1)?,
            _ => return None,
        };
        acc = op_mat.matmul(&acc);
    }
    Some(acc)
}

fn all_operations_legal(target: &Target, operations: &[Operation]) -> bool {
    let mut stack_phys = [PhysicalQubitId(0); 4];
    let mut heap_phys = Vec::new();
    for op in operations {
        let qubits = op.qubits();
        let phys: &[PhysicalQubitId] = if qubits.len() <= 4 {
            for (i, q) in qubits.iter().enumerate() {
                stack_phys[i] = PhysicalQubitId(q.0 as u32);
            }
            &stack_phys[..qubits.len()]
        } else {
            heap_phys.clear();
            heap_phys.extend(qubits.iter().map(|q| PhysicalQubitId(q.0 as u32)));
            &heap_phys
        };
        if check_operation_legality_with_exprs(target, op.name(), phys, op.parameters()).is_err() {
            return false;
        }
    }
    true
}

fn count_gate_by_name(circuit: &Circuit, name: &str) -> usize {
    circuit
        .graph
        .nodes()
        .filter(|n| n.operation.name().eq_ignore_ascii_case(name))
        .count()
}

fn count_sx_in_block(graph: &CircuitGraph, block_ids: &[OperationId]) -> usize {
    block_ids
        .iter()
        .filter_map(|id| graph.get_node(*id))
        .filter(|n| n.operation.name().eq_ignore_ascii_case("sx"))
        .count()
}
