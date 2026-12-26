//! Pure-Rust `T`-count & `T`-depth optimization stack (`ADR-0015`, Track C Phase C2).
//!
//! Combines three strictly deterministic, zero-`unsafe` passes:
//! 1. Local peephole simplification (`H·H`, `CX·CX`, and mod-`8` diagonal `{Z, S, Sdg, T, Tdg}`
//!    fusion including exact `k * pi/4` `rz`/`p`/`u1`).
//! 2. Zero-ancilla Pauli-rotation `T`-merging ([`pauli_t_merge`]).
//! 3. `T`-par phase-polynomial `T`-count & `T`-depth optimizer ([`t_par_optimize`]).
//! 4. Opt-in internal Hadamard gadgetization ([`apply_h_gadgetization`], **OFF by default**).
//!
//! Top-level non-regression invariant: [`optimize_clifford_t`] never returns a circuit with
//! strictly worse `t_count` or `t_depth` than the input.

pub mod h_gadget;
pub mod pauli_t_merge;
pub mod t_par;

pub use h_gadget::{apply_h_gadgetization, verify_h_gadget_branches, HGadgetResult};
pub use pauli_t_merge::{pauli_t_merge, PauliTMergeResult};
pub use t_par::{t_par_optimize, TParResult};

use serde::{Deserialize, Serialize};

use qcc::ir::circuit::Circuit;
use qcc::ir::operation::Operation;
use qcc::ir::wire::QubitId;

use crate::error::FtqcError;
use crate::resources::{
    classify_rotation_angle, estimate_ftqc_resources, AngleClass, CLIFFORD_T_ANGLE_TOL,
};

/// Configuration for [`optimize_clifford_t`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TOptConfig {
    /// Enable zero-ancilla Pauli-rotation `T`-merging (default `true`).
    pub enable_pauli_t_merge: bool,
    /// Enable `T`-par phase-polynomial partitioning & CNOT resynthesis (default `true`).
    pub enable_t_par: bool,
    /// Enable opt-in internal Hadamard gadgetization (default `false`, requires ancillas).
    pub enable_h_gadgetization: bool,
    /// Maximum clean `|0⟩` ancillas allowed for Hadamard gadgetization (default `0`).
    pub max_h_ancillas: usize,
    /// Maximum fixpoint iterations (default `3`).
    pub max_passes: usize,
    /// Optional CNOT-expansion guard for `pauli_t_merge`: when `Some(limit)`, rejects a
    /// `pauli_t_merge` rewrite if `new_cnot - old_cnot > limit * t_saved` (default `None`).
    #[serde(default)]
    pub max_cnot_increase_per_t_saved: Option<usize>,
}

impl Default for TOptConfig {
    fn default() -> Self {
        Self {
            enable_pauli_t_merge: true,
            enable_t_par: true,
            enable_h_gadgetization: false,
            max_h_ancillas: 0,
            max_passes: 3,
            max_cnot_increase_per_t_saved: None,
        }
    }
}

/// Resource & pass telemetry returned by [`optimize_clifford_t`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TOptReport {
    /// Exact `T`-count before optimization.
    pub t_count_before: usize,
    /// Exact `T`-count after optimization.
    pub t_count_after: usize,
    /// Exact DAG `T`-depth before optimization.
    pub t_depth_before: usize,
    /// Exact DAG `T`-depth after optimization.
    pub t_depth_after: usize,
    /// CNOT count before optimization.
    pub cnot_count_before: usize,
    /// CNOT count after optimization.
    pub cnot_count_after: usize,
    /// Number of fixpoint iterations executed.
    pub passes_run: usize,
    /// Total pairwise Pauli-`T` merges applied across accepted runs.
    pub pauli_merges_applied: usize,
    /// Total `T`-par phase-polynomial slices replaced across accepted runs.
    pub t_par_slices_replaced: usize,
    /// Total internal Hadamard gadgets applied (0 unless opt-in enabled).
    pub h_gadgets_applied: usize,
    /// Total clean ancilla qubits allocated (0 unless Hadamard gadgetization enabled).
    pub ancillas_allocated: usize,
}

/// Output of [`optimize_clifford_t`].
#[derive(Clone, Debug)]
pub struct TOptResult {
    /// Optimized `Clifford+T` circuit.
    pub circuit: Circuit,
    /// Detailed before/after resource metrics and pass counters.
    pub report: TOptReport,
}

/// Internal gate classification for fast local peephole simplification.
#[derive(Clone, Debug)]
enum LocalOp {
    H(usize),
    Cx(usize, usize),
    DiagZ(usize, u8), // k8 in 0..8
    Other(Operation),
}

fn classify_local_op(op: &Operation) -> Result<LocalOp, FtqcError> {
    if let Operation::Gate {
        gate_name,
        qubits,
        parameters,
    } = op
    {
        let name = gate_name.to_ascii_lowercase();
        match (name.as_str(), qubits.len(), parameters.len()) {
            ("h", 1, 0) => return Ok(LocalOp::H(qubits[0].0)),
            ("cx" | "cnot", 2, 0) => return Ok(LocalOp::Cx(qubits[0].0, qubits[1].0)),
            ("t", 1, 0) => return Ok(LocalOp::DiagZ(qubits[0].0, 1)),
            ("s", 1, 0) => return Ok(LocalOp::DiagZ(qubits[0].0, 2)),
            ("z", 1, 0) => return Ok(LocalOp::DiagZ(qubits[0].0, 4)),
            ("sdg", 1, 0) => return Ok(LocalOp::DiagZ(qubits[0].0, 6)),
            ("tdg", 1, 0) => return Ok(LocalOp::DiagZ(qubits[0].0, 7)),
            ("rz" | "p" | "u1", 1, 1) => {
                if let Some(val) = parameters[0].as_constant() {
                    if val.is_finite()
                        && classify_rotation_angle(val, CLIFFORD_T_ANGLE_TOL)
                            != AngleClass::NonCliffordT
                    {
                        let k8 = (val / (std::f64::consts::PI * 0.25))
                            .round()
                            .rem_euclid(8.0) as u8;
                        return Ok(LocalOp::DiagZ(qubits[0].0, k8));
                    }
                }
            }
            _ => {}
        }
    }
    Ok(LocalOp::Other(op.clone()))
}

fn touched_qubits(op: &LocalOp) -> Vec<usize> {
    match op {
        LocalOp::H(q) | LocalOp::DiagZ(q, _) => vec![*q],
        LocalOp::Cx(c, t) => vec![*c, *t],
        LocalOp::Other(inner) => match inner {
            Operation::Gate { qubits, .. }
            | Operation::Barrier { qubits }
            | Operation::BoxBoundary { qubits, .. }
            | Operation::ControlFlow { qubits, .. } => qubits.iter().map(|q| q.0).collect(),
            Operation::Measure { qubit, .. } | Operation::Reset { qubit } => vec![qubit.0],
            Operation::Classical { .. } => Vec::new(),
        },
    }
}

fn is_global_barrier(op: &LocalOp) -> bool {
    matches!(
        op,
        LocalOp::Other(Operation::Classical { .. } | Operation::ControlFlow { .. })
    )
}

/// Exact local peephole simplification over `{H, CX, Z, S, Sdg, T, Tdg}` (plus exact `k*pi/4` `rz`):
/// cancels `H·H`, cancels `CX·CX`, and merges adjacent single-qubit diagonal phases mod `8`.
fn local_peephole(circuit: &Circuit) -> Result<Circuit, FtqcError> {
    let n_q = circuit.num_qubits();
    let order = circuit
        .graph
        .deterministic_topological_order()
        .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;

    let mut stack: Vec<LocalOp> = Vec::with_capacity(order.len());
    // `last_on_qubit[q]` points to the most recent active index in `stack` touching `q`.
    let mut last_on_qubit: Vec<Option<usize>> = vec![None; n_q];
    let mut alive: Vec<bool> = Vec::with_capacity(order.len());

    let clear_alive =
        |idx: usize, stack: &[LocalOp], alive: &mut [bool], last_on_qubit: &mut [Option<usize>]| {
            alive[idx] = false;
            let qs = touched_qubits(&stack[idx]);
            for q in qs {
                if q < last_on_qubit.len() && last_on_qubit[q] == Some(idx) {
                    // Scan backward deterministically to restore previous live op on `q`.
                    let mut prev = None;
                    for back in (0..idx).rev() {
                        if !alive[back] {
                            continue;
                        }
                        if is_global_barrier(&stack[back])
                            || touched_qubits(&stack[back]).contains(&q)
                        {
                            prev = Some(back);
                            break;
                        }
                    }
                    last_on_qubit[q] = prev;
                }
            }
        };

    for op_id in order {
        let Some(node) = circuit.graph.get_node(op_id) else {
            continue;
        };
        let cur = classify_local_op(&node.operation)?;
        if is_global_barrier(&cur) {
            let idx = stack.len();
            stack.push(cur);
            alive.push(true);
            last_on_qubit.fill(Some(idx));
            continue;
        }

        match cur {
            LocalOp::DiagZ(q, k8) => {
                let k = k8 % 8;
                if k == 0 {
                    continue;
                }
                if q < n_q {
                    if let Some(prev_idx) = last_on_qubit[q] {
                        if alive[prev_idx] {
                            if let LocalOp::DiagZ(pq, pk) = stack[prev_idx] {
                                if pq == q {
                                    let sum = (pk + k) % 8;
                                    if sum == 0 {
                                        clear_alive(
                                            prev_idx,
                                            &stack,
                                            &mut alive,
                                            &mut last_on_qubit,
                                        );
                                    } else {
                                        stack[prev_idx] = LocalOp::DiagZ(q, sum);
                                    }
                                    continue;
                                }
                            }
                        }
                    }
                }
                let idx = stack.len();
                stack.push(LocalOp::DiagZ(q, k));
                alive.push(true);
                if q < n_q {
                    last_on_qubit[q] = Some(idx);
                }
            }
            LocalOp::H(q) => {
                if q < n_q {
                    if let Some(prev_idx) = last_on_qubit[q] {
                        if alive[prev_idx] {
                            if let LocalOp::H(pq) = stack[prev_idx] {
                                if pq == q {
                                    clear_alive(prev_idx, &stack, &mut alive, &mut last_on_qubit);
                                    continue;
                                }
                            }
                        }
                    }
                }
                let idx = stack.len();
                stack.push(LocalOp::H(q));
                alive.push(true);
                if q < n_q {
                    last_on_qubit[q] = Some(idx);
                }
            }
            LocalOp::Cx(c, t) => {
                if c < n_q && t < n_q {
                    if let (Some(pc), Some(pt)) = (last_on_qubit[c], last_on_qubit[t]) {
                        if pc == pt && alive[pc] {
                            if let LocalOp::Cx(prev_c, prev_t) = stack[pc] {
                                if prev_c == c && prev_t == t {
                                    clear_alive(pc, &stack, &mut alive, &mut last_on_qubit);
                                    continue;
                                }
                            }
                        }
                    }
                }
                let idx = stack.len();
                stack.push(LocalOp::Cx(c, t));
                alive.push(true);
                if c < n_q {
                    last_on_qubit[c] = Some(idx);
                }
                if t < n_q {
                    last_on_qubit[t] = Some(idx);
                }
            }
            LocalOp::Other(inner) => {
                let qs = touched_qubits(&LocalOp::Other(inner.clone()));
                let idx = stack.len();
                stack.push(LocalOp::Other(inner));
                alive.push(true);
                for q in qs {
                    if q < n_q {
                        last_on_qubit[q] = Some(idx);
                    }
                }
            }
        }
    }

    let mut out = Circuit::new(circuit.name.clone());
    if n_q > 0 {
        out.add_quantum_register("q", n_q)
            .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
    }
    if circuit.num_classical_bits() > 0 {
        out.add_classical_register("c", circuit.num_classical_bits())
            .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
    }

    let emit_diag = |out: &mut Circuit, q: usize, k8: u8| -> Result<(), FtqcError> {
        let gates: &[&str] = match k8 % 8 {
            0 => &[],
            1 => &["t"],
            2 => &["s"],
            3 => &["s", "t"],
            4 => &["z"],
            5 => &["z", "t"],
            6 => &["sdg"],
            7 => &["tdg"],
            _ => unreachable!(),
        };
        for &g in gates {
            out.add_operation(Operation::custom_gate(g, vec![QubitId(q)], vec![]))
                .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
        }
        Ok(())
    };

    for (idx, op) in stack.into_iter().enumerate() {
        if !alive[idx] {
            continue;
        }
        match op {
            LocalOp::H(q) => {
                out.add_operation(Operation::custom_gate("h", vec![QubitId(q)], vec![]))
                    .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
            }
            LocalOp::Cx(c, t) => {
                out.add_operation(Operation::custom_gate(
                    "cx",
                    vec![QubitId(c), QubitId(t)],
                    vec![],
                ))
                .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
            }
            LocalOp::DiagZ(q, k8) => emit_diag(&mut out, q, k8)?,
            LocalOp::Other(inner) => {
                out.add_operation(inner)
                    .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
            }
        }
    }

    Ok(out)
}

/// Checks whether a circuit contains only unitary operations (no `Measure`/`Reset`/`ControlFlow`).
fn is_pure_unitary(circuit: &Circuit) -> bool {
    let Ok(order) = circuit.graph.deterministic_topological_order() else {
        return false;
    };
    for id in order {
        if let Some(node) = circuit.graph.get_node(id) {
            if matches!(
                node.operation,
                Operation::Measure { .. }
                    | Operation::Reset { .. }
                    | Operation::Classical { .. }
                    | Operation::ControlFlow { .. }
            ) {
                return false;
            }
        }
    }
    true
}

/// Runs the unified `Clifford+T` optimization stack on `circuit`.
///
/// Pass schedule (up to `config.max_passes` iterations, stopping early when `(t_count, t_depth)`
/// stops improving):
/// 1. Optional opt-in Hadamard gadgetization (ONLY if `enable_h_gadgetization && max_h_ancillas > 0`).
/// 2. Local peephole (`H·H`, `CX·CX`, mod-8 diagonal fusion).
/// 3. Zero-ancilla `pauli_t_merge` (when `enable_pauli_t_merge` and circuit is exact unitary `Clifford+T`).
/// 4. `T`-par phase-polynomial partitioning (`t_par_optimize`, when `enable_t_par`).
/// 5. Local peephole cleanup.
///
/// Strict top-level non-regression invariant: never returns `t_count_after > t_count_before`
/// or `t_depth_after > t_depth_before`.
pub fn optimize_clifford_t(
    circuit: &Circuit,
    config: &TOptConfig,
) -> Result<TOptResult, FtqcError> {
    let before = estimate_ftqc_resources(circuit)?;
    if !before.is_exact_clifford_t {
        if let Some(bad) = before.non_clifford_t_angles.first() {
            return Err(FtqcError::UnsupportedOperation {
                op: bad.gate.clone(),
                reason: format!(
                    "non-Clifford+T angle {:.6} rad requires Gridsynth/Solovay-Kitaev before optimize_clifford_t",
                    bad.angle_rad
                ),
            });
        }
    }

    let mut working = circuit.clone();
    let mut h_gadgets_applied = 0usize;
    let mut ancillas_allocated = 0usize;

    if config.enable_h_gadgetization && config.max_h_ancillas > 0 {
        let hg = apply_h_gadgetization(&working, config.max_h_ancillas)?;
        h_gadgets_applied = hg.h_gadgets_applied;
        ancillas_allocated = hg.ancillas_allocated;
        working = hg.circuit;
    }

    let mut passes_run = 0usize;
    let mut pauli_merges_applied = 0usize;
    let mut t_par_slices_replaced = 0usize;

    for _ in 0..config.max_passes {
        let iter_start = estimate_ftqc_resources(&working)?;
        let iter_pair = (iter_start.t_count, iter_start.t_depth);
        passes_run += 1;

        working = local_peephole(&working)?;

        if config.enable_pauli_t_merge && is_pure_unitary(&working) {
            if let Ok(pm) = pauli_t_merge(&working) {
                if pm.applied {
                    let pm_res = estimate_ftqc_resources(&pm.circuit)?;
                    let cur_res = estimate_ftqc_resources(&working)?;
                    // Accept `pauli_t_merge` when it strictly reduces `t_count` and honors any
                    // configured CNOT-expansion guard (`new_cnot - old_cnot <= limit * t_saved`).
                    let t_saved = cur_res.t_count.saturating_sub(pm_res.t_count);
                    let cx_added = pm_res.cnot_count.saturating_sub(cur_res.cnot_count);
                    let cnot_ok = config
                        .max_cnot_increase_per_t_saved
                        .map_or(true, |limit| cx_added <= limit.saturating_mul(t_saved));
                    if pm_res.t_count < cur_res.t_count && cnot_ok {
                        working = pm.circuit;
                        pauli_merges_applied += pm.merges_performed;
                    }
                }
            }
        }

        if config.enable_t_par {
            let tp = t_par_optimize(&working)?;
            if tp.slices_replaced > 0 {
                working = tp.circuit;
                t_par_slices_replaced += tp.slices_replaced;
            }
        }

        working = local_peephole(&working)?;

        let iter_end = estimate_ftqc_resources(&working)?;
        let end_pair = (iter_end.t_count, iter_end.t_depth);
        if end_pair >= iter_pair {
            break;
        }
    }

    let after = estimate_ftqc_resources(&working)?;

    // Top-level strict non-regression guard: never worsen `t_count` OR `t_depth`.
    if after.t_count > before.t_count || after.t_depth > before.t_depth {
        return Ok(TOptResult {
            circuit: circuit.clone(),
            report: TOptReport {
                t_count_before: before.t_count,
                t_count_after: before.t_count,
                t_depth_before: before.t_depth,
                t_depth_after: before.t_depth,
                cnot_count_before: before.cnot_count,
                cnot_count_after: before.cnot_count,
                passes_run,
                pauli_merges_applied: 0,
                t_par_slices_replaced: 0,
                h_gadgets_applied: 0,
                ancillas_allocated: 0,
            },
        });
    }

    Ok(TOptResult {
        circuit: working,
        report: TOptReport {
            t_count_before: before.t_count,
            t_count_after: after.t_count,
            t_depth_before: before.t_depth,
            t_depth_after: after.t_depth,
            cnot_count_before: before.cnot_count,
            cnot_count_after: after.cnot_count,
            passes_run,
            pauli_merges_applied,
            t_par_slices_replaced,
            h_gadgets_applied,
            ancillas_allocated,
        },
    })
}
