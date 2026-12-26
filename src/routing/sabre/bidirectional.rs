//! SABRE Bidirectional Router and Layout Refinement Engine.
//!
//! Implements bidirectional routing using reverse circuit traversal to derive optimized
//! initial layouts (Li et al., ASPLOS 2019), followed by forward SABRE routing and
//! multi-round iterative layout refinement.
//!
//! # Architecture & Correctness Invariants
//! - **Permutation Conventions**:
//!   - Logical qubits $Q$ and physical qubits $P$ are strictly separated.
//!   - At time $t = 0$, $L_{\text{initial}}(q) = p$ denotes that logical qubit $q$ begins at physical qubit $p$.
//!   - At time $t = T$, $L_{\text{final}}(q) = p'$ denotes where logical qubit $q$ ends after all SWAPs.
//!   - In reverse traversal, routing finishes at time $t = 0$. The resulting physical layout $L_{\text{rev\_final}}$
//!     places early circuit operands in close proximity and is directly used as the candidate forward initial layout:
//!     $$L_{\text{initial}}^{\text{candidate}} = L_{\text{rev\_final}}$$
//!   - Permutations and inverse permutations are never confused.
//! - **Circuit Immutability**:
//!   - The input logical [`Circuit`] is never mutated during reverse analysis.
//! - **ADR-0001 Strict Ancilla Zero-State**:
//!   - Unused physical qubits begin in $|0\rangle$ and must return to $|0\rangle$ at circuit termination.
//!   - Verified by [`LayoutEquivalenceChecker`].
//! - **Provenance Preservation**:
//!   - Every routed physical gate retains its logical provenance, and all inserted SWAPs record explicit causality.
//! - **Target Legality**:
//!   - All routed physical operations satisfy the hardware target's coupling graph and directionality constraints.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::ir::circuit::Circuit;
use crate::ir::node::OperationId;
use crate::ir::operation::Operation;
use crate::ir::wire::{ClassicalBitId, QubitId};
use crate::optimizer::algebra::invert_operation;
use crate::routing::cost::RoutingCostWeights;
use crate::routing::layout::CircuitLayout;
use crate::routing::layout_map::LayoutMap;
use crate::routing::metrics::RoutingMetrics;
use crate::routing::pathfinding::RoutingError;
use crate::routing::placement::{
    find_vf2_layout_for_circuit_with_distances, is_zero_swap_layout,
    place_circuit_with_distances_and_threads, PlacementStrategy, Vf2Config, Vf2Outcome,
};
use crate::routing::provenance::RouteProvenanceTracker;
use crate::routing::sabre::fast::{
    fast_route_single_pass, fast_route_single_pass_with_scratch, materialize_routed_circuit,
    FastIndexedCircuit, FastTargetCache, PassScratch, RoutedEvent,
};
use crate::routing::sabre::heuristic::SabreHeuristicConfig;
use crate::routing::sabre::layout_refinement::{
    is_refinement_improvement, RefinementRoundRecord, RefinementSummary,
};
use crate::routing::sabre::lookahead::LookaheadConfig;
use crate::target::legality::TargetLegalityValidator;
use crate::target::model::Target;
use crate::verification::layout_equivalence::LayoutEquivalenceChecker;

fn is_false(b: &bool) -> bool {
    !*b
}

fn is_zero_f64(v: &f64) -> bool {
    *v == 0.0
}

fn is_one_usize(v: &usize) -> bool {
    *v == 1
}

/// Configuration options for the SABRE bidirectional router and refinement passes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SabreRouterConfig {
    /// Heuristic configuration (lookahead weight $W$ and decay delta $\delta$).
    pub heuristic_config: SabreHeuristicConfig,
    /// Extended lookahead configuration (budget $W$ and max depth).
    pub lookahead_config: LookaheadConfig,
    /// Number of bidirectional refinement rounds to execute (default: 3).
    /// If 1, runs a single forward pass without reverse refinement.
    pub refinement_rounds: usize,
    /// Initial placement strategy if no initial layout is explicitly provided.
    pub placement_strategy: PlacementStrategy,
    /// Maximum number of physical SWAPs permitted before aborting.
    pub max_swaps: usize,
    /// Maximum number of scheduling loop iterations permitted.
    pub max_iterations: usize,
    /// Whether to automatically verify layout-aware equivalence on small circuits ($\le 16$ qubits).
    pub verify_equivalence: bool,
    /// Whether to validate target legality of the routed physical circuit.
    pub validate_target_legality: bool,
    /// Cost weights used to evaluate multi-objective composite routing quality.
    pub cost_weights: RoutingCostWeights,
    /// Optional random seed recorded in routing metrics for deterministic reproducibility.
    pub random_seed: Option<u64>,
    /// Optional worker thread count for threshold-gated parallel placement (`None` = auto, `Some(1)` = sequential).
    ///
    /// Excluded from candidate option hashing so candidate IDs remain identical across thread counts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threads: Option<usize>,
    /// Enables calibration-aware log-infidelity placement and SABRE routing (`max-fidelity`, ADR-0010).
    ///
    /// Fails closed if `target.calibration` is absent or has zero usable calibrated edges.
    #[serde(default, skip_serializing_if = "is_false")]
    pub fidelity_aware: bool,
    /// Optional additive static ZZ crosstalk penalty weight per Hz when `fidelity_aware` is enabled.
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub crosstalk_penalty_per_hz: f64,
    /// Enables incremental `O(1)` 2Q critical-path makespan tie-breaking in SWAP scoring (Track 3 / v1.1.0).
    #[serde(default, skip_serializing_if = "is_false")]
    pub depth_aware_tiebreak: bool,
    /// Number of deterministic parallel internal routing trials (`1` = single trial, default).
    ///
    /// Excluded from candidate option hashing so single-candidate vs. multi-candidate identities remain stable.
    #[serde(default = "default_one_usize", skip_serializing_if = "is_one_usize")]
    pub internal_trials: usize,
}

fn default_one_usize() -> usize {
    1
}

impl Default for SabreRouterConfig {
    fn default() -> Self {
        Self {
            heuristic_config: SabreHeuristicConfig::default(),
            lookahead_config: LookaheadConfig::default(),
            refinement_rounds: 3,
            placement_strategy: PlacementStrategy::Weighted,
            max_swaps: 100_000,
            max_iterations: 1_000_000,
            verify_equivalence: true,
            validate_target_legality: true,
            cost_weights: RoutingCostWeights::default(),
            random_seed: None,
            threads: None,
            fidelity_aware: false,
            crosstalk_penalty_per_hz: 0.0,
            depth_aware_tiebreak: false,
            internal_trials: 1,
        }
    }
}

/// Comprehensive report produced by the SABRE bidirectional router.
#[derive(Clone, Debug, PartialEq)]
pub struct SabreRouterReport {
    /// Total number of operations in the original logical circuit.
    pub original_operations: usize,
    /// Total number of operations in the routed physical circuit.
    pub routed_operations: usize,
    /// Number of physical SWAP operations inserted in the winning routed circuit.
    pub swaps_inserted: usize,
    /// Cumulative scheduling iterations executed across all forward and reverse refinement passes.
    pub total_iterations: usize,
    /// Cumulative physical SWAP operations emitted across all forward and reverse refinement passes.
    pub total_swaps_executed: usize,
    /// Multi-stage layout tracking initial and final physical qubit assignments.
    pub layout: CircuitLayout,
    /// Detailed provenance tracking mapping physical operations to their logical origin.
    pub provenance: RouteProvenanceTracker,
    /// Comprehensive routing quality metrics, DAG depth, duration, and composite cost.
    pub metrics: RoutingMetrics,
    /// Detailed history and summary of bidirectional refinement passes.
    pub refinement: RefinementSummary,
}

/// Constructs a mathematically exact reversed circuit $C_{rev}$ ($C^\dagger$) without mutating the original circuit.
///
/// # Mathematical Semantics
/// - **Unitary Inversion**: Applies the adjoint $U^\dagger$ to each quantum gate:
///   - Self-inverse gates ($H, X, Y, Z, CX, CZ, SWAP, Id$) retain their canonical identity.
///   - Paired discrete gates ($S \leftrightarrow S^\dagger, T \leftrightarrow T^\dagger$) map to their adjoint counterparts.
///   - Parameterized rotations ($Rx, Ry, Rz, P$) negate their continuous parameters ($\theta \to -\theta$).
/// - **Global Phase Inversion**: Preserves explicit global phase via $(e^{i\phi})^\dagger = e^{-i\phi}$ (`\phi \to -\phi`).
/// - **Topological & Dependency Reversal**: Reverses deterministic topological execution order.
/// - **Barriers**: Cross-wire synchronization barriers are preserved on their affected qubits.
/// - **Provenance**: Every inverted operation records provenance pointing back to its original logical operation ID.
///
/// # Non-Unitary Operation Handling
/// Measurements, resets, and classical branch/register operations are non-unitary and cannot be
/// semantically inverted. Returns [`RoutingError::NonUnitaryReverseTraversal`] if the circuit contains
/// any non-unitary operation.
pub fn reverse_circuit(circuit: &Circuit) -> Result<Circuit, RoutingError> {
    let mut rev = Circuit::new(format!("{}_rev", circuit.name));

    for qreg in &circuit.quantum_registers {
        rev.add_quantum_register(&qreg.name, qreg.size)
            .map_err(|e| RoutingError::Ir(e.to_string()))?;
    }
    for creg in &circuit.classical_registers {
        rev.add_classical_register(&creg.name, creg.size)
            .map_err(|e| RoutingError::Ir(e.to_string()))?;
    }

    // Invert circuit-level global phase: (e^{i\phi})^\dagger = e^{-i\phi}
    rev.set_global_phase(-circuit.global_phase().clone());

    // Iterate through deterministic topological order in reverse
    let topo_order = circuit
        .graph
        .deterministic_topological_order()
        .map_err(|e| RoutingError::Ir(e.to_string()))?;

    for &op_id in topo_order.iter().rev() {
        let op = circuit
            .graph
            .get_operation(op_id)
            .ok_or_else(|| RoutingError::Ir(format!("operation {op_id} not found in graph")))?;

        match op {
            Operation::Gate { .. } => {
                let inverted = invert_operation(op).map_err(|e| {
                    RoutingError::NonUnitaryReverseTraversal(format!(
                        "gate '{op}' cannot be inverted: {e}"
                    ))
                })?;
                rev.add_operation_with_provenance(inverted, vec![op_id])
                    .map_err(|e| RoutingError::Ir(e.to_string()))?;
            }
            Operation::Barrier { qubits } => {
                rev.add_operation_with_provenance(
                    Operation::Barrier {
                        qubits: qubits.clone(),
                    },
                    vec![op_id],
                )
                .map_err(|e| RoutingError::Ir(e.to_string()))?;
            }
            Operation::BoxBoundary { qubits, annotation } => {
                rev.add_operation_with_provenance(
                    Operation::BoxBoundary {
                        qubits: qubits.clone(),
                        annotation: annotation.clone(),
                    },
                    vec![op_id],
                )
                .map_err(|e| RoutingError::Ir(e.to_string()))?;
            }
            Operation::ControlFlow { op, .. } => {
                return Err(RoutingError::Ir(format!(
                    "dynamic control_flow operation '{op}' is unsupported in static SABRE routing until Phase 112"
                )));
            }
            Operation::Measure { .. } => {
                return Err(RoutingError::NonUnitaryReverseTraversal(
                    "measurement operation is non-unitary and cannot be semantically inverted; reverse circuit traversal is strictly restricted to unitary operations and barriers".to_string(),
                ));
            }
            Operation::Reset { .. } => {
                return Err(RoutingError::NonUnitaryReverseTraversal(
                    "reset operation is non-unitary and cannot be semantically inverted; reverse circuit traversal is strictly restricted to unitary operations and barriers".to_string(),
                ));
            }
            Operation::Classical { .. } => {
                return Err(RoutingError::NonUnitaryReverseTraversal(
                    "classical register operation cannot be semantically inverted; reverse circuit traversal is strictly restricted to unitary operations and barriers".to_string(),
                ));
            }
        }
    }

    Ok(rev)
}

type TerminalMeasureList = Vec<(QubitId, ClassicalBitId, OperationId)>;

/// Splits a circuit into a pure unitary body (plus barriers/box boundaries) and a strictly
/// terminal measurement tail, returning `Ok(None)` if the circuit has no measurements or
/// contains any non-terminal measurement, reset, classical operation, or control flow.
fn split_terminal_measures(
    circuit: &Circuit,
) -> Result<Option<(Circuit, TerminalMeasureList)>, RoutingError> {
    let topo_order = circuit
        .graph
        .deterministic_topological_order()
        .map_err(|e| RoutingError::Ir(e.to_string()))?;

    let mut measured_qubits = BTreeSet::new();
    let mut terminal_measures = Vec::new();
    let mut body_ops = Vec::with_capacity(topo_order.len());

    for &op_id in &topo_order {
        let op = circuit
            .graph
            .get_operation(op_id)
            .ok_or_else(|| RoutingError::Ir(format!("operation {op_id} not found in graph")))?;
        match op {
            Operation::Measure { qubit, destination } => {
                if !measured_qubits.insert(*qubit) {
                    // Re-measuring the same qubit is not strictly terminal.
                    return Ok(None);
                }
                terminal_measures.push((*qubit, *destination, op_id));
            }
            Operation::Reset { .. }
            | Operation::Classical { .. }
            | Operation::ControlFlow { .. } => {
                return Ok(None);
            }
            Operation::Gate { qubits, .. }
            | Operation::Barrier { qubits }
            | Operation::BoxBoundary { qubits, .. } => {
                if qubits.iter().any(|q| measured_qubits.contains(q)) {
                    // Subsequent operation touches an already-measured qubit.
                    return Ok(None);
                }
                body_ops.push((op_id, op.clone()));
            }
        }
    }

    if terminal_measures.is_empty() {
        return Ok(None);
    }

    let mut body = Circuit::new(circuit.name.clone());
    for qreg in &circuit.quantum_registers {
        body.add_quantum_register(&qreg.name, qreg.size)
            .map_err(|e| RoutingError::Ir(e.to_string()))?;
    }
    for creg in &circuit.classical_registers {
        body.add_classical_register(&creg.name, creg.size)
            .map_err(|e| RoutingError::Ir(e.to_string()))?;
    }
    body.set_global_phase(circuit.global_phase().clone());

    for (op_id, op) in body_ops {
        body.add_operation_with_provenance(op, vec![op_id])
            .map_err(|e| RoutingError::Ir(e.to_string()))?;
    }

    Ok(Some((body, terminal_measures)))
}

struct TrialOutcome {
    events: Vec<RoutedEvent>,
    layout: CircuitLayout,
    metrics: RoutingMetrics,
    winning_round: usize,
    rounds_history: Vec<RefinementRoundRecord>,
    total_iterations: usize,
    total_swaps_executed: usize,
}

#[allow(clippy::too_many_arguments)]
fn run_bidirectional_trial(
    circuit: &Circuit,
    reversed_circuit: &Circuit,
    fwd_indexed: &FastIndexedCircuit,
    rev_indexed: &FastIndexedCircuit,
    cache: &FastTargetCache,
    target: &Target,
    base_initial: &LayoutMap,
    config: &SabreRouterConfig,
    fidelity_matrix: Option<&crate::routing::placement::distance::LogInfidelityDistanceMatrix>,
) -> Result<TrialOutcome, RoutingError> {
    let num_ops = fwd_indexed.num_ops.max(rev_indexed.num_ops);
    let mut scratch = PassScratch::new(num_ops, cache.num_physical, cache.num_edges);
    let mut current_initial = base_initial.clone();
    let mut rounds_history = Vec::with_capacity(config.refinement_rounds);
    let mut total_iterations = 0usize;
    let mut total_swaps_executed = 0usize;

    let mut best_result: Option<(Vec<RoutedEvent>, CircuitLayout, RoutingMetrics, usize)> = None;
    let mut best_fidelity_gr: Option<f64> = None;

    for round_idx in 1..=config.refinement_rounds {
        if total_swaps_executed > config.max_swaps || total_iterations > config.max_iterations {
            return Err(RoutingError::IterationLimitExceeded {
                limit: if total_swaps_executed > config.max_swaps {
                    config.max_swaps
                } else {
                    config.max_iterations
                },
                details: format!(
                    "candidate cumulative resource budget exhausted before round {round_idx} forward pass: {total_swaps_executed}/{} swaps, {total_iterations}/{} iterations",
                    config.max_swaps, config.max_iterations
                ),
                partial_swaps: total_swaps_executed,
                partial_iterations: total_iterations,
            });
        }

        let rem_swaps = config.max_swaps.saturating_sub(total_swaps_executed);
        let rem_iters = config.max_iterations.saturating_sub(total_iterations);

        let mut fwd_config = config.clone();
        fwd_config.max_swaps = rem_swaps;
        fwd_config.max_iterations = rem_iters;

        let fwd_out = match fast_route_single_pass_with_scratch(
            circuit,
            fwd_indexed,
            cache,
            target,
            &current_initial,
            &fwd_config,
            fidelity_matrix,
            &mut scratch,
        ) {
            Ok(res) => res,
            Err(mut err) => {
                if let RoutingError::IterationLimitExceeded {
                    limit,
                    partial_swaps,
                    partial_iterations,
                    details,
                } = &mut err
                {
                    *partial_swaps += total_swaps_executed;
                    *partial_iterations += total_iterations;
                    *limit = config.max_swaps;
                    *details = format!(
                        "inserted SWAPs exceeded limit of {}: cannot insert physical SWAP #{} (total executed: {})",
                        config.max_swaps,
                        *partial_swaps + 1,
                        *partial_swaps
                    );
                }
                return Err(err);
            }
        };

        total_iterations += fwd_out.iterations;
        total_swaps_executed += fwd_out.metrics.routing_swaps_count;

        let fwd_swaps = fwd_out.metrics.routing_swaps_count;
        let fwd_depth = fwd_out.metrics.circuit_depth;
        let fwd_cost = fwd_out.metrics.weighted_cost;

        let fwd_fid_gr = if fidelity_matrix.is_some() {
            materialize_routed_circuit(
                circuit,
                fwd_indexed,
                &fwd_out.events,
                cache,
                &current_initial,
            )
            .ok()
            .and_then(|(c, _)| {
                crate::routing::fidelity::AnalyticalFidelityEstimator::estimate(&c, target, None)
                    .gate_and_readout()
            })
        } else {
            None
        };
        let is_accepted = match &best_result {
            None => true,
            Some((_, _, best_m, _)) => match (fwd_fid_gr, best_fidelity_gr) {
                (Some(nf), Some(bf)) => {
                    let cmp = nf.total_cmp(&bf);
                    if cmp.is_ne() {
                        cmp.is_gt()
                    } else if config.depth_aware_tiebreak {
                        (
                            fwd_out.metrics.routing_swaps_count,
                            fwd_out.metrics.two_qubit_depth,
                            fwd_out.metrics.circuit_depth,
                        ) < (
                            best_m.routing_swaps_count,
                            best_m.two_qubit_depth,
                            best_m.circuit_depth,
                        )
                    } else {
                        is_refinement_improvement(&fwd_out.metrics, best_m)
                    }
                }
                (Some(_), None) => true,
                (None, Some(_)) => false,
                (None, None) => {
                    if config.depth_aware_tiebreak {
                        (
                            fwd_out.metrics.routing_swaps_count,
                            fwd_out.metrics.two_qubit_depth,
                            fwd_out.metrics.circuit_depth,
                        ) < (
                            best_m.routing_swaps_count,
                            best_m.two_qubit_depth,
                            best_m.circuit_depth,
                        )
                    } else {
                        is_refinement_improvement(&fwd_out.metrics, best_m)
                    }
                }
            },
        };

        if is_accepted {
            best_fidelity_gr = fwd_fid_gr;
            best_result = Some((
                fwd_out.events,
                fwd_out.layout.clone(),
                fwd_out.metrics,
                round_idx,
            ));
        }

        if fwd_swaps == 0 {
            rounds_history.push(RefinementRoundRecord {
                round: round_idx,
                initial_layout: current_initial.clone(),
                forward_swaps: fwd_swaps,
                forward_depth: fwd_depth,
                forward_cost: fwd_cost,
                reverse_swaps: 0,
                reverse_cost: 0.0,
                next_initial_layout: fwd_out.layout.current().clone(),
                accepted: is_accepted,
            });
            break;
        }

        if total_swaps_executed > config.max_swaps || total_iterations > config.max_iterations {
            return Err(RoutingError::IterationLimitExceeded {
                limit: if total_swaps_executed > config.max_swaps {
                    config.max_swaps
                } else {
                    config.max_iterations
                },
                details: format!(
                    "candidate cumulative resource budget exhausted before round {round_idx} reverse pass: {total_swaps_executed}/{} swaps, {total_iterations}/{} iterations",
                    config.max_swaps, config.max_iterations
                ),
                partial_swaps: total_swaps_executed,
                partial_iterations: total_iterations,
            });
        }

        let rem_swaps = config.max_swaps.saturating_sub(total_swaps_executed);
        let rem_iters = config.max_iterations.saturating_sub(total_iterations);

        let mut rev_config = config.clone();
        rev_config.max_swaps = rem_swaps;
        rev_config.max_iterations = rem_iters;

        let rev_start_layout = fwd_out.layout.current().clone();
        let rev_out = match fast_route_single_pass_with_scratch(
            reversed_circuit,
            rev_indexed,
            cache,
            target,
            &rev_start_layout,
            &rev_config,
            fidelity_matrix,
            &mut scratch,
        ) {
            Ok(res) => res,
            Err(mut err) => {
                if let RoutingError::IterationLimitExceeded {
                    limit,
                    partial_swaps,
                    partial_iterations,
                    details,
                } = &mut err
                {
                    *partial_swaps += total_swaps_executed;
                    *partial_iterations += total_iterations;
                    *limit = config.max_swaps;
                    *details = format!(
                        "inserted SWAPs exceeded limit of {}: cannot insert physical SWAP #{} (total executed: {})",
                        config.max_swaps,
                        *partial_swaps + 1,
                        *partial_swaps
                    );
                }
                return Err(err);
            }
        };

        total_iterations += rev_out.iterations;
        total_swaps_executed += rev_out.metrics.routing_swaps_count;

        let rev_swaps = rev_out.metrics.routing_swaps_count;
        let rev_cost = rev_out.metrics.weighted_cost;
        let next_initial = rev_out.layout.current().clone();

        rounds_history.push(RefinementRoundRecord {
            round: round_idx,
            initial_layout: current_initial.clone(),
            forward_swaps: fwd_swaps,
            forward_depth: fwd_depth,
            forward_cost: fwd_cost,
            reverse_swaps: rev_swaps,
            reverse_cost: rev_cost,
            next_initial_layout: next_initial.clone(),
            accepted: is_accepted,
        });

        current_initial = next_initial;
    }

    let (events, layout, metrics, winning_round) =
        best_result.expect("at least one round executed");
    Ok(TrialOutcome {
        events,
        layout,
        metrics,
        winning_round,
        rounds_history,
        total_iterations,
        total_swaps_executed,
    })
}

#[inline]
fn splitmix64_step(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Samples a tight connected BFS physical cluster of size `num_logical` rooted at a
/// deterministic hub/seeded node and assigns logical qubits via seeded Fisher-Yates shuffle.
fn build_connected_cluster_layout(
    num_logical: usize,
    cache: &FastTargetCache,
    seed: u64,
    prefer_hub_root: bool,
) -> Result<LayoutMap, RoutingError> {
    let n = cache.num_physical;
    let mut rng = seed ^ 0x51A8_C105_7EED_0001;

    let root = if prefer_hub_root {
        let hubs = cache.distances.qubits_by_degree_descending();
        let top_k = hubs.len().min(n.max(1).div_ceil(4)).max(1);
        hubs[(splitmix64_step(&mut rng) as usize) % top_k].index()
    } else {
        (splitmix64_step(&mut rng) as usize) % n
    };

    let mut visited = vec![false; n];
    let mut cluster = Vec::with_capacity(num_logical);
    let mut queue = std::collections::VecDeque::new();
    visited[root] = true;
    queue.push_back(root);
    while let Some(u) = queue.pop_front() {
        cluster.push(u);
        if cluster.len() == num_logical {
            break;
        }
        // Deterministically traverse sorted neighbors with a seeded rotation offset.
        let nbrs = &cache.neighbors[u];
        if !nbrs.is_empty() {
            let offset = (splitmix64_step(&mut rng) as usize) % nbrs.len();
            for k in 0..nbrs.len() {
                let v = nbrs[(offset + k) % nbrs.len()].0;
                if !visited[v] {
                    visited[v] = true;
                    queue.push_back(v);
                }
            }
        }
    }
    if cluster.len() < num_logical {
        for (p, &vis) in visited.iter().enumerate() {
            if !vis {
                cluster.push(p);
                if cluster.len() == num_logical {
                    break;
                }
            }
        }
    }

    // Fisher-Yates shuffle inside the tight connected cluster so logical qubits stay local.
    for i in (1..cluster.len()).rev() {
        let j = (splitmix64_step(&mut rng) as usize) % (i + 1);
        cluster.swap(i, j);
    }

    let phys_ids: Vec<crate::target::operation::PhysicalQubitId> = cluster
        .into_iter()
        .map(|p| crate::target::operation::PhysicalQubitId::new(p as u32))
        .collect();
    LayoutMap::from_slice(n, &phys_ids).map_err(RoutingError::from)
}

/// Checks whether every 2Q gate in `circuit` maps directly to a strictly legal operand tuple
/// on `target` under `layout` (respecting directed coupling edges and `>2Q` rejection), and
/// whether all operations are unitary when `require_unitary` is true.
fn is_direct_zero_swap_legal(
    circuit: &Circuit,
    target: &Target,
    layout: &LayoutMap,
    require_unitary: bool,
) -> bool {
    for node in circuit.graph.nodes() {
        match &node.operation {
            Operation::Gate {
                gate_name, qubits, ..
            } => {
                if qubits.len() > 2 {
                    return false;
                }
                if qubits.len() == 2 {
                    let (Some(p0), Some(p1)) = (
                        layout.get_physical(qubits[0]),
                        layout.get_physical(qubits[1]),
                    ) else {
                        return false;
                    };
                    if !target.is_valid_operand_tuple(gate_name, &[p0, p1]) {
                        return false;
                    }
                }
            }
            Operation::Measure { .. }
            | Operation::Reset { .. }
            | Operation::Classical { .. }
            | Operation::ControlFlow { .. }
                if require_unitary =>
            {
                return false;
            }
            _ => {}
        }
    }
    true
}

fn target_is_all_to_all(target: &Target, num_logical: usize) -> bool {
    if target.num_qubits() < num_logical {
        return false;
    }
    let mut saw_2q = false;
    for (op_id, desc) in target.operations() {
        if desc.is_two_qubit() && op_id.as_str() != "swap" {
            saw_2q = true;
            if !matches!(
                desc.connectivity,
                crate::target::connectivity::OperationConnectivity::AllToAll
            ) {
                return false;
            }
        }
    }
    saw_2q
}

fn materialize_zero_swap_circuit(
    circuit: &Circuit,
    num_physical: usize,
    layout: &LayoutMap,
) -> Result<(Circuit, RouteProvenanceTracker, usize), RoutingError> {
    let nodes = circuit
        .graph
        .ordered_nodes()
        .map_err(|e| RoutingError::Ir(e.to_string()))?;
    let mut routed = Circuit::new(format!("{}_sabre", circuit.name));
    routed
        .add_quantum_register("p", num_physical)
        .map_err(|e| RoutingError::Ir(e.to_string()))?;
    for creg in &circuit.classical_registers {
        routed
            .add_classical_register(&creg.name, creg.size)
            .map_err(|e| RoutingError::Ir(e.to_string()))?;
    }
    routed.set_global_phase(circuit.global_phase().clone());
    routed.metadata = circuit.metadata.clone();

    let map_q = |q: QubitId| -> Result<QubitId, RoutingError> {
        let p = layout
            .get_physical(q)
            .ok_or_else(|| RoutingError::Layout(format!("qubit {q} not assigned")))?;
        Ok(QubitId(p.index()))
    };

    let mut provenance = RouteProvenanceTracker::new();
    let num_ops = nodes.len();
    for node in nodes {
        let orig_id = node.id;
        let mapped = match node.operation {
            Operation::Gate {
                gate_name,
                qubits,
                parameters,
            } => {
                let mut mqs = Vec::with_capacity(qubits.len());
                for q in qubits {
                    mqs.push(map_q(q)?);
                }
                Operation::Gate {
                    gate_name,
                    qubits: mqs,
                    parameters,
                }
            }
            Operation::Measure { qubit, destination } => Operation::Measure {
                qubit: map_q(qubit)?,
                destination,
            },
            Operation::Reset { qubit } => Operation::Reset {
                qubit: map_q(qubit)?,
            },
            Operation::Barrier { qubits } => {
                let mut mqs = Vec::with_capacity(qubits.len());
                for q in qubits {
                    mqs.push(map_q(q)?);
                }
                Operation::Barrier { qubits: mqs }
            }
            Operation::BoxBoundary { qubits, annotation } => {
                let mut mqs = Vec::with_capacity(qubits.len());
                for q in qubits {
                    mqs.push(map_q(q)?);
                }
                Operation::BoxBoundary {
                    qubits: mqs,
                    annotation,
                }
            }
            other => other,
        };
        let op_label = mapped.name().to_string();
        let new_id = routed
            .add_operation_with_provenance(mapped, vec![orig_id])
            .map_err(|e| RoutingError::Ir(e.to_string()))?;
        provenance.record_logical_operation(
            new_id,
            orig_id,
            format!("zero-swap direct map of '{op_label}'"),
        );
    }
    Ok((routed, provenance, num_ops))
}

fn build_internal_trial_specs(
    circuit: &Circuit,
    cache: &FastTargetCache,
    base_initial: &LayoutMap,
    base_cfg: &SabreRouterConfig,
    num_trials: usize,
) -> Result<Vec<(usize, LayoutMap, SabreRouterConfig)>, RoutingError> {
    let num_logical = circuit.num_qubits();
    let num_physical = cache.num_physical;
    let num_2q = circuit
        .graph
        .nodes()
        .filter(|n| matches!(&n.operation, Operation::Gate { qubits, .. } if qubits.len() == 2))
        .count();
    // Taper high O3 trial counts smoothly by 2Q gate count and qubit width while keeping
    // trials 0..8 identical to O2 for monotonicity.
    let trial_cap_by_2q = if num_2q > 1200 {
        8
    } else if num_2q > 350 {
        12
    } else {
        num_trials
    };
    let eff_trials = if num_logical > 65 {
        num_trials.min(12).min(trial_cap_by_2q)
    } else {
        num_trials.min(trial_cap_by_2q)
    };
    let mut specs = Vec::with_capacity(eff_trials);
    // Trial 0: strict anchor (exact baseline layout & hyperparameters, guarantees monotonicity).
    specs.push((0, base_initial.clone(), base_cfg.clone()));

    let seed_base = base_cfg.random_seed.unwrap_or(0x5AB8_E110_0000_0042);

    // Precompute Degree layout once (hub-to-hub mapping critical for DJ star graphs).
    let degree_layout = place_circuit_with_distances_and_threads(
        circuit,
        &cache.distances,
        PlacementStrategy::Degree,
        Some(1),
    )
    .ok()
    .map(|r| r.layout);

    // Hyperparameter diversification table inspired by LightSABRE multi-trial sweeps.
    const PARAMS: [(usize, f64, f64); 8] = [
        (20, 0.50, 0.001),
        (25, 0.55, 0.001),
        (30, 0.70, 0.002),
        (20, 0.35, 0.005),
        (15, 0.50, 0.0005),
        (28, 0.65, 0.003),
        (20, 0.50, 0.01),
        (35, 0.60, 0.0015),
    ];

    for tid in 1..eff_trials {
        let mut tcfg = base_cfg.clone();
        let (ls, lw, dd) = PARAMS[tid % PARAMS.len()];
        tcfg.lookahead_config.max_size = ls;
        tcfg.heuristic_config.lookahead_weight = lw;
        tcfg.heuristic_config.decay_delta = dd;
        tcfg.refinement_rounds = if num_logical <= 65 && tid <= 2 {
            base_cfg.refinement_rounds.max(3)
        } else {
            2
        };
        let mut rng = seed_base.wrapping_add((tid as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
        tcfg.random_seed = Some(splitmix64_step(&mut rng));

        let init_l = match tid {
            1 => degree_layout
                .clone()
                .unwrap_or_else(|| base_initial.clone()),
            3 => base_initial.clone(),
            _ => {
                // Alternate hub-rooted and arbitrary-rooted connected BFS clusters so QFT/QAOA/
                // adder circuits explore genuinely distinct physical embeddings immediately.
                if num_logical <= num_physical && num_physical > 1 {
                    let seed = tcfg.random_seed.unwrap_or(tid as u64);
                    build_connected_cluster_layout(num_logical, cache, seed, tid % 2 == 0)
                        .unwrap_or_else(|_| base_initial.clone())
                } else {
                    base_initial.clone()
                }
            }
        };

        specs.push((tid, init_l, tcfg));
    }

    Ok(specs)
}

/// The SABRE Bidirectional Router with multi-round layout refinement.
#[derive(Clone, Debug)]
pub struct SabreBidirectionalRouter {
    config: SabreRouterConfig,
}

impl Default for SabreBidirectionalRouter {
    fn default() -> Self {
        Self::new()
    }
}

impl SabreBidirectionalRouter {
    /// Constructs a new SABRE bidirectional router with default configuration.
    pub fn new() -> Self {
        Self {
            config: SabreRouterConfig::default(),
        }
    }

    /// Constructs a new SABRE bidirectional router with customized configuration.
    pub fn with_config(config: SabreRouterConfig) -> Self {
        Self { config }
    }

    /// Returns a reference to the router configuration.
    #[inline]
    pub fn config(&self) -> &SabreRouterConfig {
        &self.config
    }

    /// Executes a single unidirectional SABRE routing pass.
    ///
    /// Routes `circuit` onto `target` starting from `initial_layout`.
    pub fn route_single_pass(
        &self,
        circuit: &Circuit,
        target: &Target,
        initial_layout: &LayoutMap,
    ) -> Result<
        (
            Circuit,
            CircuitLayout,
            RouteProvenanceTracker,
            RoutingMetrics,
            usize,
        ),
        RoutingError,
    > {
        let mut cache = FastTargetCache::new(target);
        let indexed = FastIndexedCircuit::from_circuit(circuit, &mut cache, target)?;
        let out = fast_route_single_pass(
            circuit,
            &indexed,
            &cache,
            target,
            initial_layout,
            &self.config,
        )?;
        let (routed, provenance) =
            materialize_routed_circuit(circuit, &indexed, &out.events, &cache, initial_layout)?;
        Ok((routed, out.layout, provenance, out.metrics, out.iterations))
    }

    /// Routes a logical [`Circuit`] onto `target` with bidirectional layout refinement.
    ///
    /// Accepts an optional pre-computed initial layout. If `None`, computes the initial
    /// placement using the configured `PlacementStrategy`.
    ///
    /// # Errors
    /// Returns [`RoutingError::InsufficientCapacity`] if the target has fewer physical qubits than required.
    /// Returns [`RoutingError::DisconnectedTopology`] if interacting qubits cannot be bridged.
    /// Returns [`RoutingError::IterationLimitExceeded`] if SWAP or scheduling iteration limits are breached.
    pub fn route_circuit(
        &self,
        circuit: &Circuit,
        target: &Target,
        initial_layout: Option<LayoutMap>,
    ) -> Result<(Circuit, SabreRouterReport), RoutingError> {
        // Detach strictly terminal measurements before bidirectional SABRE so the unitary body
        // benefits from reverse layout refinement without attempting to invert non-unitary ops.
        // Mid-circuit measurements, resets, classical ops, and control flow stay on the existing
        // fail-closed / forward-only path.
        if let Some((body_circuit, terminal_measures)) = split_terminal_measures(circuit)? {
            let (mut routed, mut report) =
                self.route_circuit(&body_circuit, target, initial_layout)?;
            let final_layout = report.layout.final_layout();
            for (logical_q, cbit, orig_op_id) in terminal_measures {
                let phys_q = final_layout.get_physical(logical_q).ok_or_else(|| {
                    RoutingError::Layout(format!(
                        "missing final layout mapping for terminal measure on {logical_q}"
                    ))
                })?;
                let phys_op = Operation::measure(QubitId(phys_q.index()), cbit);
                let phys_id = routed
                    .add_operation_with_provenance(phys_op, vec![orig_op_id])
                    .map_err(|e| RoutingError::Ir(e.to_string()))?;
                report
                    .provenance
                    .record_logical_operation(phys_id, orig_op_id, "terminal measure");
            }
            report.original_operations = circuit.num_operations();
            report.routed_operations = routed.num_operations();
            if self.config.validate_target_legality {
                let validator = TargetLegalityValidator::new(target.clone());
                let leg_report = validator
                    .check_circuit(&routed)
                    .map_err(|e| RoutingError::TargetLegality(e.to_string()))?;
                if !leg_report.is_valid() {
                    return Err(RoutingError::TargetLegality(leg_report.summary()));
                }
            }
            return Ok((routed, report));
        }

        let num_logical = circuit.num_qubits();
        let num_physical = target.num_qubits();

        if num_physical < num_logical {
            return Err(RoutingError::InsufficientCapacity {
                required: num_logical,
                capacity: num_physical,
            });
        }

        let mut cache = FastTargetCache::new(target);

        // Fail closed when fidelity-aware routing is requested without valid calibration.
        let fidelity_matrix = if self.config.fidelity_aware {
            let fmat = crate::routing::placement::distance::LogInfidelityDistanceMatrix::compute_with_crosstalk(
                target,
                self.config.crosstalk_penalty_per_hz,
            )
            .map_err(|e| RoutingError::Layout(e.to_string()))?;
            if fmat.usable_edges() == 0 {
                return Err(RoutingError::Layout(format!(
                    "target '{}' has zero usable calibrated coupling edges for max-fidelity routing",
                    target.name
                )));
            }
            Some(fmat)
        } else {
            None
        };

        // 1. Determine base initial layout (reusing cached topology distances)
        let base_initial = match initial_layout {
            Some(layout) => {
                layout.validate()?;
                if layout.num_logical() != num_logical || layout.num_physical() != num_physical {
                    return Err(RoutingError::InsufficientCapacity {
                        required: num_logical,
                        capacity: num_physical,
                    });
                }
                layout
            }
            None => match self.config.placement_strategy {
                PlacementStrategy::Vf2 { call_limit } => {
                    let use_cal_vf2 =
                        fidelity_matrix.is_some() && target.has_non_uniform_calibration_error();
                    let vf2_cfg = Vf2Config {
                        call_limit,
                        max_trials: if use_cal_vf2 { 64 } else { 1 },
                        strict_direction: false,
                    };
                    let outcome = if use_cal_vf2 {
                        crate::routing::placement::find_best_vf2_layout_for_calibrated_target(
                            circuit,
                            target,
                            &cache.distances,
                            &vf2_cfg,
                        )?
                    } else {
                        find_vf2_layout_for_circuit_with_distances(
                            circuit,
                            &cache.distances,
                            &vf2_cfg,
                        )?
                    };
                    match outcome {
                        Vf2Outcome::Found(matched) => matched.layout,
                        Vf2Outcome::NotEmbeddable { .. } | Vf2Outcome::CallLimitReached { .. } => {
                            if let Some(ref fmat) = fidelity_matrix {
                                let ig = crate::routing::placement::InteractionGraph::from_circuit(
                                    circuit,
                                );
                                crate::routing::placement::WeightedPlacer::new()
                                    .place_with_fidelity(
                                        &ig,
                                        &cache.distances,
                                        fmat,
                                        target,
                                        self.config.threads,
                                    )
                                    .map_err(|e| RoutingError::Layout(e.to_string()))?
                                    .layout
                            } else {
                                let placement_res = place_circuit_with_distances_and_threads(
                                    circuit,
                                    &cache.distances,
                                    PlacementStrategy::Weighted,
                                    self.config.threads,
                                )?;
                                placement_res.layout
                            }
                        }
                    }
                }
                PlacementStrategy::Weighted => {
                    if let Some(ref fmat) = fidelity_matrix {
                        let ig = crate::routing::placement::InteractionGraph::from_circuit(circuit);
                        crate::routing::placement::WeightedPlacer::new()
                            .place_with_fidelity(
                                &ig,
                                &cache.distances,
                                fmat,
                                target,
                                self.config.threads,
                            )
                            .map_err(|e| RoutingError::Layout(e.to_string()))?
                            .layout
                    } else {
                        let placement_res = place_circuit_with_distances_and_threads(
                            circuit,
                            &cache.distances,
                            PlacementStrategy::Weighted,
                            self.config.threads,
                        )?;
                        placement_res.layout
                    }
                }
                strat => {
                    let placement_res = place_circuit_with_distances_and_threads(
                        circuit,
                        &cache.distances,
                        strat,
                        self.config.threads,
                    )?;
                    placement_res.layout
                }
            },
        };

        let use_commutation = !self.config.fidelity_aware;
        let fwd_indexed = FastIndexedCircuit::from_circuit_with_commutation(
            circuit,
            &mut cache,
            target,
            use_commutation,
        )?;

        // O(N) All-to-All / exact zero-SWAP fast-skip:
        // When the target has All-to-All connectivity for every entangling 2Q gate, OR the
        // initial layout already places every 2Q gate on an adjacent physical edge (including
        // non-VF2 placements and circuits with terminal measurements/resets), bypass
        // PassScratch allocation, reverse_circuit, and the SABRE scheduling loop entirely.
        let is_all_to_all = target_is_all_to_all(target, circuit.num_qubits());
        let zero_swap_fast_skip = fidelity_matrix.is_none()
            && if is_all_to_all {
                is_direct_zero_swap_legal(circuit, target, &base_initial, false)
            } else {
                is_direct_zero_swap_legal(
                    circuit,
                    target,
                    &base_initial,
                    self.config.refinement_rounds > 1,
                )
            };
        if zero_swap_fast_skip {
            let (routed, provenance, num_ops) =
                materialize_zero_swap_circuit(circuit, num_physical, &base_initial)?;
            let circuit_layout = CircuitLayout::with_layouts(
                base_initial.clone(),
                base_initial.clone(),
                base_initial.clone(),
            )?;
            let metrics = RoutingMetrics::evaluate_with_weights(
                &routed,
                target,
                &circuit_layout,
                &provenance,
                &self.config.cost_weights,
                self.config.random_seed,
                None,
            );
            let forward_depth = metrics.circuit_depth;
            let forward_cost = metrics.weighted_cost;
            let summary = RefinementSummary::new(
                vec![RefinementRoundRecord {
                    round: 1,
                    initial_layout: base_initial.clone(),
                    forward_swaps: 0,
                    forward_depth,
                    forward_cost,
                    reverse_swaps: 0,
                    reverse_cost: 0.0,
                    next_initial_layout: base_initial.clone(),
                    accepted: true,
                }],
                base_initial.clone(),
                base_initial,
                1,
                0,
                forward_depth,
                forward_cost,
            );
            let report = SabreRouterReport {
                original_operations: num_ops,
                routed_operations: routed.num_operations(),
                swaps_inserted: 0,
                total_iterations: num_ops,
                total_swaps_executed: 0,
                layout: circuit_layout,
                provenance,
                metrics,
                refinement: summary,
            };
            self.validate_report(circuit, &routed, &report, target)?;
            return Ok((routed, report));
        }

        // If refinement_rounds <= 1, execute a single forward pass without reverse refinement.
        if self.config.refinement_rounds <= 1 {
            let mut scratch = PassScratch::new(fwd_indexed.num_ops, num_physical, cache.num_edges);
            let fwd_out = fast_route_single_pass_with_scratch(
                circuit,
                &fwd_indexed,
                &cache,
                target,
                &base_initial,
                &self.config,
                fidelity_matrix.as_ref(),
                &mut scratch,
            )?;
            let (routed, provenance) = materialize_routed_circuit(
                circuit,
                &fwd_indexed,
                &fwd_out.events,
                &cache,
                &base_initial,
            )?;

            let forward_swaps = fwd_out.metrics.routing_swaps_count;
            let forward_depth = fwd_out.metrics.circuit_depth;
            let forward_cost = fwd_out.metrics.weighted_cost;
            let circuit_layout = fwd_out.layout;

            let summary = RefinementSummary::new(
                vec![RefinementRoundRecord {
                    round: 1,
                    initial_layout: base_initial.clone(),
                    forward_swaps,
                    forward_depth,
                    forward_cost,
                    reverse_swaps: 0,
                    reverse_cost: 0.0,
                    next_initial_layout: circuit_layout.current().clone(),
                    accepted: true,
                }],
                base_initial,
                circuit_layout.current().clone(),
                1,
                forward_swaps,
                forward_depth,
                forward_cost,
            );

            let report = SabreRouterReport {
                original_operations: circuit.num_operations(),
                routed_operations: routed.num_operations(),
                swaps_inserted: forward_swaps,
                total_iterations: fwd_out.iterations,
                total_swaps_executed: forward_swaps,
                layout: circuit_layout,
                provenance,
                metrics: fwd_out.metrics,
                refinement: summary,
            };

            self.validate_report(circuit, &routed, &report, target)?;
            return Ok((routed, report));
        }

        // 2. Multi-round bidirectional refinement (deferred CircuitGraph materialization + PassScratch reuse)
        let reversed_circuit = reverse_circuit(circuit)?;
        let rev_indexed = FastIndexedCircuit::from_circuit_with_commutation(
            &reversed_circuit,
            &mut cache,
            target,
            use_commutation,
        )?;

        let run_internal_multi_trial = self.config.internal_trials > 1
            && fidelity_matrix.is_none()
            && !is_zero_swap_layout(circuit, &cache.distances, &base_initial);

        let (
            winning_events,
            winning_layout,
            winning_metrics,
            winning_round,
            rounds_history,
            total_iterations,
            total_swaps_executed,
        ) = if run_internal_multi_trial {
            let trial_specs = build_internal_trial_specs(
                circuit,
                &cache,
                &base_initial,
                &self.config,
                self.config.internal_trials,
            )?;
            let run_trial =
                |(trial_id, init_l, trial_cfg): &(usize, LayoutMap, SabreRouterConfig)| {
                    run_bidirectional_trial(
                        circuit,
                        &reversed_circuit,
                        &fwd_indexed,
                        &rev_indexed,
                        &cache,
                        target,
                        init_l,
                        trial_cfg,
                        None,
                    )
                    .map(|out| (*trial_id, out))
                };

            #[cfg(feature = "parallel")]
            let trial_results: Vec<Result<(usize, TrialOutcome), RoutingError>> = {
                let use_par = trial_specs.len() >= 2 && self.config.threads != Some(1);
                if use_par {
                    use rayon::prelude::*;
                    crate::routing::parallel::run_in_thread_pool(self.config.threads, || {
                        trial_specs.par_iter().map(run_trial).collect()
                    })
                } else {
                    trial_specs.iter().map(run_trial).collect()
                }
            };
            #[cfg(not(feature = "parallel"))]
            let trial_results: Vec<Result<(usize, TrialOutcome), RoutingError>> =
                trial_specs.iter().map(run_trial).collect();

            let mut best: Option<(usize, TrialOutcome)> = None;
            let mut sum_iters = 0usize;
            let mut sum_swaps = 0usize;
            let mut first_err: Option<RoutingError> = None;

            for res in trial_results {
                match res {
                    Ok((tid, out)) => {
                        sum_iters += out.total_iterations;
                        sum_swaps += out.total_swaps_executed;
                        let key = (
                            out.metrics.routing_swaps_count,
                            out.metrics.two_qubit_depth,
                            out.metrics.circuit_depth,
                            tid,
                        );
                        let take = match &best {
                            None => true,
                            Some((btid, bout)) => {
                                key < (
                                    bout.metrics.routing_swaps_count,
                                    bout.metrics.two_qubit_depth,
                                    bout.metrics.circuit_depth,
                                    *btid,
                                )
                            }
                        };
                        if take {
                            best = Some((tid, out));
                        }
                    }
                    Err(e) => {
                        if first_err.is_none() {
                            first_err = Some(e);
                        }
                    }
                }
            }

            let (_, win) =
                best.ok_or_else(|| first_err.expect("at least one trial error when no winner"))?;
            (
                win.events,
                win.layout,
                win.metrics,
                win.winning_round,
                win.rounds_history,
                sum_iters,
                sum_swaps,
            )
        } else {
            let out = run_bidirectional_trial(
                circuit,
                &reversed_circuit,
                &fwd_indexed,
                &rev_indexed,
                &cache,
                target,
                &base_initial,
                &self.config,
                fidelity_matrix.as_ref(),
            )?;
            (
                out.events,
                out.layout,
                out.metrics,
                out.winning_round,
                out.rounds_history,
                out.total_iterations,
                out.total_swaps_executed,
            )
        };

        // Materialize CircuitGraph + RouteProvenanceTracker ONCE for the winning round.
        let (winning_routed, winning_prov) = materialize_routed_circuit(
            circuit,
            &fwd_indexed,
            &winning_events,
            &cache,
            winning_layout.initial(),
        )?;

        let winning_swaps = winning_metrics.routing_swaps_count;
        let winning_depth = winning_metrics.circuit_depth;
        let winning_cost = winning_metrics.weighted_cost;

        let summary = RefinementSummary::new(
            rounds_history,
            winning_layout.initial().clone(),
            winning_layout.final_layout().clone(),
            winning_round,
            winning_swaps,
            winning_depth,
            winning_cost,
        );

        let report = SabreRouterReport {
            original_operations: circuit.num_operations(),
            routed_operations: winning_routed.num_operations(),
            swaps_inserted: winning_swaps,
            total_iterations,
            total_swaps_executed,
            layout: winning_layout,
            provenance: winning_prov,
            metrics: winning_metrics,
            refinement: summary,
        };

        self.validate_report(circuit, &winning_routed, &report, target)?;
        Ok((winning_routed, report))
    }

    /// Performs post-routing validation (target legality and semantic layout equivalence).
    fn validate_report(
        &self,
        logical_circuit: &Circuit,
        routed_circuit: &Circuit,
        report: &SabreRouterReport,
        target: &Target,
    ) -> Result<(), RoutingError> {
        if self.config.validate_target_legality {
            let validator = TargetLegalityValidator::new(target.clone());
            let leg_report = validator
                .check_circuit(routed_circuit)
                .map_err(|e| RoutingError::TargetLegality(e.to_string()))?;
            if !leg_report.is_valid() {
                return Err(RoutingError::TargetLegality(leg_report.summary()));
            }
        }

        if self.config.verify_equivalence && target.num_qubits() <= 16 {
            let checker = LayoutEquivalenceChecker::default();
            let verdict = checker
                .check_layout_equivalence(logical_circuit, routed_circuit, &report.layout)
                .map_err(|e| {
                    RoutingError::TargetLegality(format!("equivalence check error: {e}"))
                })?;
            if !verdict.is_equivalent {
                return Err(RoutingError::TargetLegality(format!(
                    "routed circuit is not semantically equivalent to logical circuit: max diff = {}",
                    verdict.max_amplitude_difference
                )));
            }
        }

        Ok(())
    }
}
