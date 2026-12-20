//! Causal-cone mid-circuit measurement & reset (MCMR) active qubit reuse (`ADR-0012`, `V4-S05.P113`).
//!
//! Reduces circuit qubit width by reusing terminal-measured qubits after inserting active `Reset`
//! operations, guarded by dual safety checks:
//! 1. **Conservative Exclusion**: Wires referenced inside `ControlFlow` or `BoxBoundary` regions
//!    (or with quantum ops / barriers after their last `Measure`) are never reused.
//! 2. **Strict DAG Acyclicity (`!has_path(birth(q_dst), death(q_src))`)**: Before merging
//!    `q_dst` onto slot `s` (whose latest occupant terminates at `death(s)`), verifies there is
//!    zero directed causal path from `birth(q_dst)` to `death(s)` in the current working DAG
//!    (including all previously committed reuse edges). Any candidate that would introduce a cycle
//!    is rejected and counted in [`McmrReuseStats::merges_rejected_cycle`].
//!
//! Also supports comparing forward vs. reversed-schedule greedy reuse order (picking strictly lower
//! active qubit width, breaking ties by fewer inserted `Reset`s).

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};

use crate::ir::circuit::Circuit;
use crate::ir::node::OperationId;
use crate::ir::operation::Operation;
use crate::ir::wire::QubitId;

/// Configuration for [`McmrQubitReusePass`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct McmrReuseConfig {
    /// When `true` (default), compares forward and reversed-schedule greedy reuse heuristics and
    /// selects the strictly narrower circuit (breaking ties by fewer inserted `Reset`s).
    pub dual_time_reversal: bool,
}

impl Default for McmrReuseConfig {
    fn default() -> Self {
        Self {
            dual_time_reversal: true,
        }
    }
}

/// Summary statistics returned by [`McmrQubitReusePass`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct McmrReuseStats {
    /// Total logical qubits before MCMR reuse.
    pub qubits_before: usize,
    /// Total logical qubits after MCMR reuse and register compaction.
    pub qubits_after: usize,
    /// Number of active `Reset` operations inserted to enable reuse.
    pub resets_inserted: usize,
    /// Number of candidate merges rejected by the causal-cone cycle guard.
    pub merges_rejected_cycle: usize,
}

/// Analyzed lifetime record for a single logical qubit wire.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QubitLifetime {
    /// Logical qubit wire.
    pub qubit: QubitId,
    /// First operation ID touching this qubit.
    pub birth_id: OperationId,
    /// Last operation ID touching this qubit.
    pub death_id: OperationId,
    /// Topological index of `birth_id`.
    pub birth_pos: usize,
    /// Topological index of `death_id`.
    pub death_pos: usize,
    /// `true` iff `death_id` is a `Measure` with no subsequent quantum operations or barriers on this wire.
    pub has_terminal_measure: bool,
    /// `true` iff this wire touches a `ControlFlow` or `BoxBoundary` region and must be excluded.
    pub excluded: bool,
}

/// Full result returned by [`McmrQubitReusePass::run`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McmrReuseReport {
    /// Summary width/reset/cycle-rejection statistics.
    pub stats: McmrReuseStats,
    /// Mapping from original logical qubit ID to compacted post-reuse qubit ID.
    pub qubit_map: BTreeMap<QubitId, QubitId>,
    /// Analyzed per-qubit lifetimes prior to reuse.
    pub lifetimes: Vec<QubitLifetime>,
}

/// Causal-cone reachability and lifetime analyzer over a `QccIR` basic-block DAG.
pub struct CausalConeAnalyzer;

impl CausalConeAnalyzer {
    /// Analyzes per-qubit birth/death lifetimes and conservative exclusions on `circuit`.
    pub fn analyze(circuit: &Circuit) -> Result<Vec<QubitLifetime>, String> {
        let ordered = circuit
            .graph
            .ordered_nodes()
            .map_err(|e| format!("DAG traversal failed during MCMR analysis: {e}"))?;

        let n = circuit.num_qubits();
        let mut birth: Vec<Option<(OperationId, usize)>> = vec![None; n];
        let mut death: Vec<Option<(OperationId, usize, bool)>> = vec![None; n];
        let mut excluded: Vec<bool> = vec![false; n];

        for (pos, node) in ordered.iter().enumerate() {
            match &node.operation {
                Operation::ControlFlow { qubits, .. } => {
                    for &q in qubits {
                        if q.0 < n {
                            excluded[q.0] = true;
                        }
                    }
                }
                Operation::BoxBoundary { qubits, .. } => {
                    for &q in qubits {
                        if q.0 < n {
                            excluded[q.0] = true;
                        }
                    }
                }
                Operation::Measure { qubit, .. } => {
                    if qubit.0 < n {
                        if birth[qubit.0].is_none() {
                            birth[qubit.0] = Some((node.id, pos));
                        }
                        death[qubit.0] = Some((node.id, pos, true));
                    }
                }
                op => {
                    for &q in op.qubits() {
                        if q.0 < n {
                            if birth[q.0].is_none() {
                                birth[q.0] = Some((node.id, pos));
                            }
                            death[q.0] = Some((node.id, pos, false));
                        }
                    }
                }
            }
        }

        let mut out = Vec::new();
        for q in 0..n {
            if let (Some((b_id, b_pos)), Some((d_id, d_pos, is_meas))) = (birth[q], death[q]) {
                out.push(QubitLifetime {
                    qubit: QubitId(q),
                    birth_id: b_id,
                    death_id: d_id,
                    birth_pos: b_pos,
                    death_pos: d_pos,
                    has_terminal_measure: is_meas && !excluded[q],
                    excluded: excluded[q],
                });
            }
        }
        Ok(out)
    }

    /// Returns `true` iff there is a directed causal path from `src` to `dst` in `adj`.
    pub fn has_path(
        adj: &[Vec<usize>],
        src: usize,
        dst: usize,
        stamp: &mut [u32],
        cur: u32,
    ) -> bool {
        if src == dst {
            return true;
        }
        let mut queue = VecDeque::new();
        stamp[src] = cur;
        queue.push_back(src);
        while let Some(u) = queue.pop_front() {
            for &v in &adj[u] {
                if v == dst {
                    return true;
                }
                if stamp[v] != cur {
                    stamp[v] = cur;
                    queue.push_back(v);
                }
            }
        }
        false
    }
}

/// Internal candidate result produced by one greedy scheduling order.
struct GreedyOutcome {
    circuit: Circuit,
    stats: McmrReuseStats,
    qubit_map: BTreeMap<QubitId, QubitId>,
}

/// Opt-in causal-cone MCMR active qubit reuse pass (`ADR-0012`, `V4-S05.P113`).
#[derive(Clone, Debug, Default)]
pub struct McmrQubitReusePass {
    config: McmrReuseConfig,
}

impl McmrQubitReusePass {
    /// Creates a new pass with default configuration (`dual_time_reversal: true`).
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a new pass with explicit [`McmrReuseConfig`].
    pub fn with_config(config: McmrReuseConfig) -> Self {
        Self { config }
    }

    /// Executes MCMR active qubit reuse in-place on `circuit`, returning [`McmrReuseReport`].
    pub fn run(&self, circuit: &mut Circuit) -> Result<McmrReuseReport, String> {
        let lifetimes = CausalConeAnalyzer::analyze(circuit)?;
        // Conservative guard: never compact or redirect qubits across nested ControlFlow regions.
        if circuit.contains_control_flow() {
            let n = circuit.num_qubits();
            let qubit_map = (0..n).map(|q| (QubitId(q), QubitId(q))).collect();
            return Ok(McmrReuseReport {
                stats: McmrReuseStats {
                    qubits_before: n,
                    qubits_after: n,
                    resets_inserted: 0,
                    merges_rejected_cycle: 0,
                },
                qubit_map,
                lifetimes,
            });
        }
        let fwd = Self::run_greedy(circuit, &lifetimes, false)?;

        let chosen = if self.config.dual_time_reversal {
            let rev = Self::run_greedy(circuit, &lifetimes, true)?;
            let rev_better = rev.stats.qubits_after < fwd.stats.qubits_after
                || (rev.stats.qubits_after == fwd.stats.qubits_after
                    && rev.stats.resets_inserted < fwd.stats.resets_inserted);
            if rev_better {
                rev
            } else {
                fwd
            }
        } else {
            fwd
        };

        if chosen.stats.resets_inserted > 0
            || chosen.stats.qubits_after < chosen.stats.qubits_before
        {
            *circuit = chosen.circuit;
        }

        Ok(McmrReuseReport {
            stats: chosen.stats,
            qubit_map: chosen.qubit_map,
            lifetimes,
        })
    }

    fn run_greedy(
        circuit: &Circuit,
        lifetimes: &[QubitLifetime],
        reverse_priority: bool,
    ) -> Result<GreedyOutcome, String> {
        let n_qubits = circuit.num_qubits();
        let ordered = circuit
            .graph
            .ordered_nodes()
            .map_err(|e| format!("DAG traversal failed: {e}"))?;

        let n_ops = ordered.len();
        let mut id_to_idx: BTreeMap<OperationId, usize> = BTreeMap::new();
        for (i, node) in ordered.iter().enumerate() {
            id_to_idx.insert(node.id, i);
        }

        // Build mutable DAG adjacency lists from exact QccIR edges (preserving quantum + classical hazards).
        let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n_ops];
        for (i, node) in ordered.iter().enumerate() {
            for (s, _dep) in circuit.graph.successors(node.id) {
                if let Some(&j) = id_to_idx.get(&s) {
                    adj[i].push(j);
                }
            }
        }

        // Map each original qubit to its lifetime info.
        let mut lt_by_q: Vec<Option<&QubitLifetime>> = vec![None; n_qubits];
        for lt in lifetimes {
            lt_by_q[lt.qubit.0] = Some(lt);
        }

        // Candidate qubits eligible to be reused (sources) and target qubits eligible to move.
        let mut q_order: Vec<usize> = lifetimes.iter().map(|lt| lt.qubit.0).collect();
        if reverse_priority {
            q_order.sort_by_key(|&q| {
                let lt = lt_by_q[q].unwrap();
                (std::cmp::Reverse(lt.birth_pos), std::cmp::Reverse(q))
            });
        } else {
            q_order.sort_by_key(|&q| {
                let lt = lt_by_q[q].unwrap();
                (lt.birth_pos, q)
            });
        }

        // Active physical slots: slot_owner_death[slot] = (death_op_idx, has_terminal_measure).
        let mut slot_of: Vec<usize> = (0..n_qubits).collect();
        let mut slot_death: Vec<Option<(usize, bool)>> = vec![None; n_qubits];
        let mut slot_excluded: Vec<bool> = vec![false; n_qubits];
        let mut placed: Vec<bool> = vec![false; n_qubits];

        for lt in lifetimes {
            let q = lt.qubit.0;
            let d_idx = id_to_idx[&lt.death_id];
            slot_death[q] = Some((d_idx, lt.has_terminal_measure));
            slot_excluded[q] = lt.excluded;
        }

        // Extra synthetic nodes representing inserted `Reset` ops: (node_idx, slot_qubit).
        let mut inserted_resets: Vec<(usize, usize)> = Vec::new();
        let mut stamp: Vec<u32> = vec![0; n_ops + n_qubits + 4];
        let mut cur_stamp: u32 = 1;
        let mut merges_rejected_cycle = 0usize;

        for &q_dst in &q_order {
            let Some(lt_dst) = lt_by_q[q_dst] else {
                continue;
            };
            if lt_dst.excluded {
                placed[q_dst] = true;
                continue;
            }
            let b_idx = id_to_idx[&lt_dst.birth_id];
            let d_dst_idx = id_to_idx[&lt_dst.death_id];

            // Collect currently freed candidate slots (owned by already-placed qubits).
            let mut candidates: Vec<(usize, usize)> = Vec::new();
            for s in 0..n_qubits {
                if s == q_dst || slot_excluded[s] {
                    continue;
                }
                if let Some((sd_idx, is_meas)) = slot_death[s] {
                    if is_meas && placed[s] {
                        candidates.push((sd_idx, s));
                    }
                }
            }
            if reverse_priority {
                candidates.sort_by_key(|&(sd, s)| (std::cmp::Reverse(sd), std::cmp::Reverse(s)));
            } else {
                candidates.sort_by_key(|&(sd, s)| (sd, s));
            }

            let mut chosen_slot: Option<(usize, usize)> = None;
            for (sd_idx, s) in candidates {
                cur_stamp = cur_stamp.wrapping_add(1);
                if cur_stamp == 0 {
                    stamp.fill(0);
                    cur_stamp = 1;
                }
                if CausalConeAnalyzer::has_path(&adj, b_idx, sd_idx, &mut stamp, cur_stamp) {
                    merges_rejected_cycle += 1;
                    continue;
                }
                chosen_slot = Some((sd_idx, s));
                break;
            }

            if let Some((sd_idx, s)) = chosen_slot {
                // Insert synthetic Reset node strictly between sd_idx -> reset_idx -> b_idx.
                let reset_idx = adj.len();
                adj.push(vec![b_idx]);
                adj[sd_idx].push(reset_idx);
                if reset_idx >= stamp.len() {
                    stamp.resize(reset_idx + 64, 0);
                }
                inserted_resets.push((reset_idx, s));

                slot_of[q_dst] = s;
                slot_death[s] = Some((d_dst_idx, lt_dst.has_terminal_measure));
                // Slot `s` now holds `q_dst`; mark `placed[s] = true` (already true) and `placed[q_dst] = false`
                // so `q_dst` itself cannot act as a separate slot!
                placed[q_dst] = false;
                // Keep `slot_of[q_dst] == s` permanently.
            } else {
                // Keep `q_dst` on its own slot.
                placed[q_dst] = true;
            }
        }

        // Map all surviving active slots to compact contiguous qubits `0..qubits_after`.
        let mut active_slots = BTreeSet::new();
        for &s in slot_of.iter().take(n_qubits) {
            active_slots.insert(s);
        }
        let mut slot_to_compact: BTreeMap<usize, usize> = BTreeMap::new();
        for (new_idx, s) in active_slots.into_iter().enumerate() {
            slot_to_compact.insert(s, new_idx);
        }
        let qubits_after = slot_to_compact.len();
        let mut qubit_map = BTreeMap::new();
        for q in 0..n_qubits {
            let compact = slot_to_compact[&slot_of[q]];
            qubit_map.insert(QubitId(q), QubitId(compact));
        }

        let stats = McmrReuseStats {
            qubits_before: n_qubits,
            qubits_after,
            resets_inserted: inserted_resets.len(),
            merges_rejected_cycle,
        };

        if inserted_resets.is_empty() && qubits_after == n_qubits {
            return Ok(GreedyOutcome {
                circuit: circuit.clone(),
                stats,
                qubit_map,
            });
        }

        // Topological sort of the augmented DAG via Kahn's algorithm (deterministic min-heap order).
        let total_nodes = adj.len();
        let mut indegree = vec![0usize; total_nodes];
        for succs in &adj {
            for &v in succs {
                indegree[v] += 1;
            }
        }
        let mut ready = BTreeSet::new();
        for (i, &deg) in indegree.iter().enumerate() {
            if deg == 0 {
                ready.insert(i);
            }
        }
        let mut topo = Vec::with_capacity(total_nodes);
        while let Some(u) = ready.pop_first() {
            topo.push(u);
            for &v in &adj[u] {
                indegree[v] -= 1;
                if indegree[v] == 0 {
                    ready.insert(v);
                }
            }
        }
        if topo.len() != total_nodes {
            return Err("MCMR reuse produced a cyclic DAG (unexpected safety failure)".to_string());
        }

        // Build lookup for inserted reset nodes.
        let mut reset_qubit_map: BTreeMap<usize, usize> = BTreeMap::new();
        for &(r_idx, slot) in &inserted_resets {
            reset_qubit_map.insert(r_idx, slot_to_compact[&slot]);
        }

        // Rebuild compacted valid Circuit preserving exact classical registers and bit destinations.
        let mut out = Circuit::new(circuit.name.clone());
        out.add_quantum_register("q", qubits_after)
            .map_err(|e| format!("failed to allocate compacted qubit register: {e}"))?;
        for creg in &circuit.classical_registers {
            out.add_classical_register(&creg.name, creg.size)
                .map_err(|e| format!("failed to mirror classical register '{}': {e}", creg.name))?;
        }
        out.set_global_phase(circuit.global_phase().clone());

        let remap = |q: QubitId| -> QubitId { QubitId(slot_to_compact[&slot_of[q.0]]) };
        for node_idx in topo {
            if let Some(&compact_q) = reset_qubit_map.get(&node_idx) {
                out.add_operation(Operation::reset(QubitId(compact_q)))
                    .map_err(|e| format!("failed to insert MCMR reset: {e}"))?;
                continue;
            }
            let orig_op = &ordered[node_idx].operation;
            let mapped_op = match orig_op {
                Operation::Gate {
                    gate_name,
                    qubits,
                    parameters,
                } => Operation::Gate {
                    gate_name: gate_name.clone(),
                    qubits: qubits.iter().copied().map(remap).collect(),
                    parameters: parameters.clone(),
                },
                Operation::Measure { qubit, destination } => Operation::Measure {
                    qubit: remap(*qubit),
                    destination: *destination,
                },
                Operation::Reset { qubit } => Operation::Reset {
                    qubit: remap(*qubit),
                },
                Operation::Barrier { qubits } => Operation::Barrier {
                    qubits: qubits.iter().copied().map(remap).collect(),
                },
                Operation::Classical {
                    name,
                    reads,
                    writes,
                } => Operation::Classical {
                    name: name.clone(),
                    reads: reads.clone(),
                    writes: writes.clone(),
                },
                Operation::BoxBoundary { annotation, qubits } => Operation::BoxBoundary {
                    annotation: annotation.clone(),
                    qubits: qubits.iter().copied().map(remap).collect(),
                },
                Operation::ControlFlow { op, .. } => {
                    // Excluded qubits are never merged; still map untouched qubit indices safely.
                    let _ = op;
                    orig_op.clone()
                }
            };
            out.add_operation(mapped_op)
                .map_err(|e| format!("failed to emit remapped MCMR op: {e}"))?;
        }

        out.validate()
            .map_err(|e| format!("MCMR-reused circuit failed QccIR validation: {e}"))?;

        Ok(GreedyOutcome {
            circuit: out,
            stats,
            qubit_map,
        })
    }
}
