//! Seeded dynamic trajectory simulator and exact branch-tree enumerator (`ADR-0012`, `V4-S05.P114`).
//!
//! Supports mid-circuit Born-rule projective `Measure` collapse, active `Reset` to $|0\rangle$,
//! `ClassicalCondition` evaluation (little-endian unsigned `<= 64`-bit), and nested
//! `ControlFlowOp::{IfElse, WhileLoop, SwitchCase}` while leaving the static `execute_circuit`
//! fast path completely untouched.

use std::collections::BTreeMap;

use num_complex::Complex64;

use crate::ir::circuit::Circuit;
use crate::ir::control_flow::{ControlFlowOp, DEFAULT_WHILE_MAX_ITERATIONS};
use crate::ir::operation::Operation;
use crate::simulator::error::{ExecutionError, SimulatorError};
use crate::simulator::operation_dispatch::dispatch_gate;
use crate::simulator::sampling::{SeededRng, SplitMix64};
use crate::simulator::statevector::StateVector;

/// Default maximum qubit count allowed in exact branch-tree enumeration.
pub const DEFAULT_MAX_BRANCH_QUBITS: usize = 8;

/// Default maximum live branch count allowed in exact branch-tree enumeration.
pub const DEFAULT_MAX_BRANCHES: usize = 4096;

/// Configuration for dynamic trajectory simulation and exact branch enumeration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DynamicSimulationConfig {
    /// Safety cap for `WhileLoop` iterations when `op.max_iterations` is `None` (or exceeds this cap).
    pub max_while_iterations: u32,
    /// Maximum qubit count permitted by [`enumerate_dynamic_branches`].
    pub max_branch_qubits: usize,
    /// Maximum live branch count permitted by [`enumerate_dynamic_branches`].
    pub max_branches: usize,
}

impl Default for DynamicSimulationConfig {
    fn default() -> Self {
        Self {
            max_while_iterations: DEFAULT_WHILE_MAX_ITERATIONS,
            max_branch_qubits: DEFAULT_MAX_BRANCH_QUBITS,
            max_branches: DEFAULT_MAX_BRANCHES,
        }
    }
}

/// Output histogram and metadata from [`simulate_dynamic_shots`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DynamicSimulationResult {
    /// Shot histogram keyed by little-endian classical bitstrings (rightmost char = `c[0]`).
    pub counts: BTreeMap<String, usize>,
    /// Total executed shots.
    pub shots: usize,
    /// Deterministic PRNG seed used.
    pub seed: u64,
    /// Maximum `WhileLoop` iteration count observed across all shots and loops.
    pub max_while_iterations_used: u32,
}

/// One weighted leaf branch emitted by [`enumerate_dynamic_branches`].
#[derive(Clone, Debug, PartialEq)]
pub struct ExactBranchState {
    /// Little-endian classical bitstring outcome (rightmost char = `c[0]`).
    pub bitstring: String,
    /// Exact Born-rule branch probability.
    pub probability: f64,
    /// Normalized post-selected statevector on this branch.
    pub statevector: StateVector,
}

/// Exact weighted outcome distribution returned by [`enumerate_dynamic_branches`].
#[derive(Clone, Debug, PartialEq)]
pub struct ExactBranchDistribution {
    /// Aggregated exact probabilities keyed by little-endian classical bitstring.
    pub probabilities: BTreeMap<String, f64>,
    /// Individual weighted leaf branches including post-selected statevectors.
    pub branches: Vec<ExactBranchState>,
    /// Sum of probabilities across all leaf branches (equals `1.0` within tolerance).
    pub total_probability: f64,
}

/// Formats classical bits in little-endian bitstring order (rightmost char = `clbits[0]`).
pub fn format_clbits_le(clbits: &[bool]) -> String {
    if clbits.is_empty() {
        return String::new();
    }
    clbits
        .iter()
        .rev()
        .map(|&b| if b { '1' } else { '0' })
        .collect()
}

/// Normalizes a raw count histogram into a probability distribution.
pub fn counts_to_probabilities(counts: &BTreeMap<String, usize>) -> BTreeMap<String, f64> {
    let total: usize = counts.values().sum();
    if total == 0 {
        return BTreeMap::new();
    }
    let denom = total as f64;
    counts
        .iter()
        .map(|(k, &v)| (k.clone(), v as f64 / denom))
        .collect()
}

/// Computes the total variation distance $\mathrm{TVD}(p, q) = \frac{1}{2} \sum_x |p(x) - q(x)|$.
pub fn total_variation_distance(p: &BTreeMap<String, f64>, q: &BTreeMap<String, f64>) -> f64 {
    let mut sum = 0.0;
    for (k, &pv) in p {
        let qv = q.get(k).copied().unwrap_or(0.0);
        sum += (pv - qv).abs();
    }
    for (k, &qv) in q {
        if !p.contains_key(k) {
            sum += qv.abs();
        }
    }
    0.5 * sum
}

/// Computes the classical fidelity proxy $1 - \mathrm{TVD}(p, q) \in [0, 1]$.
#[inline]
pub fn classical_fidelity_1_minus_tvd(p: &BTreeMap<String, f64>, q: &BTreeMap<String, f64>) -> f64 {
    (1.0 - total_variation_distance(p, q)).clamp(0.0, 1.0)
}

/// Computes the Born-rule probability of measuring qubit `q` in state `|1>`.
fn prob_one(state: &StateVector, qubit: usize) -> f64 {
    let bit = 1usize << qubit;
    let mut p1 = 0.0;
    for (idx, amp) in state.amplitudes().iter().enumerate() {
        if (idx & bit) != 0 {
            p1 += amp.norm_sqr();
        }
    }
    p1.clamp(0.0, 1.0)
}

/// Projects `state` onto `outcome` for `qubit` and renormalizes using the exact post-projection
/// norm (preventing catastrophic drift when `1.0 - p1` is near machine epsilon).
fn project_and_normalize(
    state: &mut StateVector,
    qubit: usize,
    outcome: bool,
    _prob: f64,
) -> Result<(), ExecutionError> {
    let bit = 1usize << qubit;
    let amps = state.amplitudes_mut();
    let mut actual_norm_sq = 0.0f64;
    for (idx, amp) in amps.iter_mut().enumerate() {
        if ((idx & bit) != 0) == outcome {
            actual_norm_sq += amp.norm_sqr();
        } else {
            *amp = Complex64::new(0.0, 0.0);
        }
    }
    let scale = 1.0 / actual_norm_sq.sqrt().max(1e-300);
    for amp in amps.iter_mut() {
        *amp *= scale;
    }
    Ok(())
}

/// Applies Born-rule measurement collapse to `qubit` using `rng` and returns the classical bit.
fn measure_and_collapse(
    state: &mut StateVector,
    qubit: usize,
    rng: &mut SplitMix64,
) -> Result<bool, ExecutionError> {
    if qubit >= state.num_qubits() {
        return Err(ExecutionError::Simulator(
            SimulatorError::TargetOutOfBounds {
                target: qubit,
                num_qubits: state.num_qubits(),
            },
        ));
    }
    let p1 = prob_one(state, qubit);
    let outcome = if p1 <= 1e-15 {
        false
    } else if p1 >= 1.0 - 1e-15 {
        true
    } else {
        rng.next_f64() < p1
    };
    let p_chosen = if outcome { p1 } else { 1.0 - p1 };
    project_and_normalize(state, qubit, outcome, p_chosen)?;
    Ok(outcome)
}

/// Resets `qubit` to $|0\rangle$ via projective collapse followed by conditional `X`.
fn reset_qubit(
    state: &mut StateVector,
    qubit: usize,
    rng: &mut SplitMix64,
) -> Result<(), ExecutionError> {
    let outcome = measure_and_collapse(state, qubit, rng)?;
    if outcome {
        state.apply_x(qubit)?;
    }
    Ok(())
}

/// Executes a single dynamic trajectory recursively over `circuit`.
fn execute_trajectory_block(
    state: &mut StateVector,
    clbits: &mut [bool],
    circuit: &Circuit,
    rng: &mut SplitMix64,
    cfg: &DynamicSimulationConfig,
    max_while_used: &mut u32,
) -> Result<(), ExecutionError> {
    let ordered = circuit.graph.ordered_nodes()?;
    for node in ordered {
        match &node.operation {
            Operation::Gate {
                gate_name,
                qubits,
                parameters,
            } => {
                let q_idx: Vec<usize> = qubits.iter().map(|q| q.0).collect();
                dispatch_gate(state, gate_name, &q_idx, parameters, None)?;
            }
            Operation::Measure { qubit, destination } => {
                let bit = measure_and_collapse(state, qubit.0, rng)?;
                if destination.0 < clbits.len() {
                    clbits[destination.0] = bit;
                }
            }
            Operation::Reset { qubit } => {
                reset_qubit(state, qubit.0, rng)?;
            }
            Operation::Barrier { .. }
            | Operation::BoxBoundary { .. }
            | Operation::Classical { .. } => {}
            Operation::ControlFlow { op, .. } => match op.as_ref() {
                ControlFlowOp::IfElse {
                    condition,
                    then_body,
                    else_body,
                } => {
                    let take_then = condition.evaluate(clbits)?;
                    if take_then {
                        execute_trajectory_block(
                            state,
                            clbits,
                            then_body,
                            rng,
                            cfg,
                            max_while_used,
                        )?;
                    } else if let Some(eb) = else_body {
                        execute_trajectory_block(state, clbits, eb, rng, cfg, max_while_used)?;
                    }
                }
                ControlFlowOp::WhileLoop {
                    condition,
                    body,
                    max_iterations,
                } => {
                    let cap = max_iterations
                        .unwrap_or(cfg.max_while_iterations)
                        .min(cfg.max_while_iterations);
                    let mut iters = 0u32;
                    while condition.evaluate(clbits)? {
                        if iters >= cap {
                            return Err(ExecutionError::WhileLoopLimitExceeded {
                                max_iterations: cap,
                            });
                        }
                        iters += 1;
                        *max_while_used = (*max_while_used).max(iters);
                        execute_trajectory_block(state, clbits, body, rng, cfg, max_while_used)?;
                    }
                }
                ControlFlowOp::SwitchCase {
                    register,
                    cases,
                    default_body,
                } => {
                    let val = register.evaluate_u64(clbits)?;
                    if let Some(arm) = cases.iter().find(|a| a.labels.contains(&val)) {
                        execute_trajectory_block(
                            state,
                            clbits,
                            &arm.body,
                            rng,
                            cfg,
                            max_while_used,
                        )?;
                    } else if let Some(db) = default_body {
                        execute_trajectory_block(state, clbits, db, rng, cfg, max_while_used)?;
                    }
                }
            },
        }
    }
    Ok(())
}

/// Applies a constant global phase $e^{i\phi}$ directly to all amplitudes of `state`.
fn apply_global_phase(state: &mut StateVector, circuit: &Circuit) {
    if let Some(phi) = circuit.global_phase().as_constant() {
        if phi != 0.0 {
            let factor = Complex64::from_polar(1.0, phi);
            for amp in state.amplitudes_mut() {
                *amp *= factor;
            }
        }
    }
}

/// Runs `shots` independent seeded trajectories over `circuit` (supports static & dynamic circuits).
pub fn simulate_dynamic_shots(
    circuit: &Circuit,
    shots: usize,
    seed: u64,
    config: &DynamicSimulationConfig,
) -> Result<DynamicSimulationResult, ExecutionError> {
    circuit.validate()?;
    if circuit.num_qubits() == 0 {
        return Err(ExecutionError::ZeroQubitCircuit);
    }
    if shots == 0 {
        return Err(ExecutionError::Simulator(
            SimulatorError::InvalidShotCount { count: 0 },
        ));
    }

    let n_q = circuit.num_qubits();
    let n_c = circuit.num_classical_bits();
    let mut rng = SplitMix64::new(seed);
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut max_while_used = 0u32;

    for _ in 0..shots {
        let mut state = StateVector::new(n_q)?;
        apply_global_phase(&mut state, circuit);
        let mut clbits = vec![false; n_c];
        execute_trajectory_block(
            &mut state,
            &mut clbits,
            circuit,
            &mut rng,
            config,
            &mut max_while_used,
        )?;
        let key = format_clbits_le(&clbits);
        *counts.entry(key).or_insert(0) += 1;
    }

    Ok(DynamicSimulationResult {
        counts,
        shots,
        seed,
        max_while_iterations_used: max_while_used,
    })
}

/// Internal branch state used during exact branch-tree enumeration.
#[derive(Clone)]
struct LiveBranch {
    state: StateVector,
    clbits: Vec<bool>,
    prob: f64,
}

/// Enumerates all exact weighted Born-rule outcome branches over `branches` executing `circuit`.
fn enumerate_block(
    branches: Vec<LiveBranch>,
    circuit: &Circuit,
    cfg: &DynamicSimulationConfig,
) -> Result<Vec<LiveBranch>, ExecutionError> {
    let ordered = circuit.graph.ordered_nodes()?;
    let mut current = branches;

    for node in ordered {
        let mut next: Vec<LiveBranch> = Vec::with_capacity(current.len());
        match &node.operation {
            Operation::Gate {
                gate_name,
                qubits,
                parameters,
            } => {
                let q_idx: Vec<usize> = qubits.iter().map(|q| q.0).collect();
                for mut b in current {
                    dispatch_gate(&mut b.state, gate_name, &q_idx, parameters, None)?;
                    next.push(b);
                }
            }
            Operation::Measure { qubit, destination } => {
                for b in current {
                    let p1 = prob_one(&b.state, qubit.0);
                    let p0 = 1.0 - p1;
                    for (outcome, p_out) in [(false, p0), (true, p1)] {
                        if p_out > 1e-15 {
                            let mut st = b.state.clone();
                            project_and_normalize(&mut st, qubit.0, outcome, p_out)?;
                            let mut cb = b.clbits.clone();
                            if destination.0 < cb.len() {
                                cb[destination.0] = outcome;
                            }
                            next.push(LiveBranch {
                                state: st,
                                clbits: cb,
                                prob: b.prob * p_out,
                            });
                            if next.len() > cfg.max_branches {
                                return Err(ExecutionError::BranchBudgetExceeded {
                                    limit: cfg.max_branches,
                                });
                            }
                        }
                    }
                }
            }
            Operation::Reset { qubit } => {
                for b in current {
                    let p1 = prob_one(&b.state, qubit.0);
                    let p0 = 1.0 - p1;
                    for (outcome, p_out) in [(false, p0), (true, p1)] {
                        if p_out > 1e-15 {
                            let mut st = b.state.clone();
                            project_and_normalize(&mut st, qubit.0, outcome, p_out)?;
                            if outcome {
                                st.apply_x(qubit.0)?;
                            }
                            next.push(LiveBranch {
                                state: st,
                                clbits: b.clbits.clone(),
                                prob: b.prob * p_out,
                            });
                            if next.len() > cfg.max_branches {
                                return Err(ExecutionError::BranchBudgetExceeded {
                                    limit: cfg.max_branches,
                                });
                            }
                        }
                    }
                }
            }
            Operation::Barrier { .. }
            | Operation::BoxBoundary { .. }
            | Operation::Classical { .. } => {
                next = current;
            }
            Operation::ControlFlow { op, .. } => match op.as_ref() {
                ControlFlowOp::IfElse {
                    condition,
                    then_body,
                    else_body,
                } => {
                    for b in current {
                        if condition.evaluate(&b.clbits)? {
                            next.extend(enumerate_block(vec![b], then_body, cfg)?);
                        } else if let Some(eb) = else_body {
                            next.extend(enumerate_block(vec![b], eb, cfg)?);
                        } else {
                            next.push(b);
                        }
                        if next.len() > cfg.max_branches {
                            return Err(ExecutionError::BranchBudgetExceeded {
                                limit: cfg.max_branches,
                            });
                        }
                    }
                }
                ControlFlowOp::WhileLoop {
                    condition,
                    body,
                    max_iterations,
                } => {
                    let cap = max_iterations
                        .unwrap_or(cfg.max_while_iterations)
                        .min(cfg.max_while_iterations);
                    let mut active = current;
                    let mut iters = 0u32;
                    while !active.is_empty() {
                        let mut still_running = Vec::new();
                        for b in active {
                            if condition.evaluate(&b.clbits)? {
                                still_running.push(b);
                            } else {
                                next.push(b);
                            }
                        }
                        if still_running.is_empty() {
                            break;
                        }
                        if iters >= cap {
                            return Err(ExecutionError::WhileLoopLimitExceeded {
                                max_iterations: cap,
                            });
                        }
                        iters += 1;
                        active = enumerate_block(still_running, body, cfg)?;
                        if active.len() + next.len() > cfg.max_branches {
                            return Err(ExecutionError::BranchBudgetExceeded {
                                limit: cfg.max_branches,
                            });
                        }
                    }
                }
                ControlFlowOp::SwitchCase {
                    register,
                    cases,
                    default_body,
                } => {
                    for b in current {
                        let val = register.evaluate_u64(&b.clbits)?;
                        if let Some(arm) = cases.iter().find(|a| a.labels.contains(&val)) {
                            next.extend(enumerate_block(vec![b], &arm.body, cfg)?);
                        } else if let Some(db) = default_body {
                            next.extend(enumerate_block(vec![b], db, cfg)?);
                        } else {
                            next.push(b);
                        }
                        if next.len() > cfg.max_branches {
                            return Err(ExecutionError::BranchBudgetExceeded {
                                limit: cfg.max_branches,
                            });
                        }
                    }
                }
            },
        }
        current = next;
    }
    Ok(current)
}

/// Deterministically enumerates all exact weighted outcome branches for small dynamic circuits
/// (`num_qubits <= config.max_branch_qubits`, live branches `<= config.max_branches`).
pub fn enumerate_dynamic_branches(
    circuit: &Circuit,
    config: &DynamicSimulationConfig,
) -> Result<ExactBranchDistribution, ExecutionError> {
    circuit.validate()?;
    let n_q = circuit.num_qubits();
    if n_q == 0 {
        return Err(ExecutionError::ZeroQubitCircuit);
    }
    if n_q > config.max_branch_qubits {
        return Err(ExecutionError::BranchBudgetExceeded {
            limit: config.max_branch_qubits,
        });
    }

    let mut init = StateVector::new(n_q)?;
    apply_global_phase(&mut init, circuit);
    let initial = vec![LiveBranch {
        state: init,
        clbits: vec![false; circuit.num_classical_bits()],
        prob: 1.0,
    }];

    let leaves = enumerate_block(initial, circuit, config)?;
    let mut probabilities: BTreeMap<String, f64> = BTreeMap::new();
    let mut branches = Vec::with_capacity(leaves.len());
    let mut total_probability = 0.0;

    for leaf in leaves {
        let bitstring = format_clbits_le(&leaf.clbits);
        *probabilities.entry(bitstring.clone()).or_insert(0.0) += leaf.prob;
        total_probability += leaf.prob;
        branches.push(ExactBranchState {
            bitstring,
            probability: leaf.prob,
            statevector: leaf.state,
        });
    }

    Ok(ExactBranchDistribution {
        probabilities,
        branches,
        total_probability,
    })
}
