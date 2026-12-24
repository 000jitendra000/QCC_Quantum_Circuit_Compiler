//! Initial physical qubit placement algorithms for quantum circuits.
//!
//! Provides deterministic strategies to compute an initial physical layout
//! ($L_{\text{initial}}$) mapping logical program qubits onto device physical sites
//! before routing:
//! - **Identity**: Straightforward $q_i \to p_i$ baseline placement.
//! - **Random**: Deterministic seeded randomized exploration.
//! - **Degree**: Matches logical interaction degrees to physical topology degrees.
//! - **Weighted**: Optimizes heavy interaction edges and minimizes weighted physical distances.

pub mod degree;
pub mod distance;
pub mod interaction_graph;
pub mod score;
pub mod strategy;
pub mod trivial;
pub mod vf2;
pub mod vf2_post;
pub mod weighted;

pub use degree::DegreePlacer;
pub use distance::{FidelityDistanceError, LogInfidelityDistanceMatrix, TopologyDistances};
pub use interaction_graph::InteractionGraph;
pub use score::PlacementScore;
pub use strategy::{PlacementError, PlacementResult, PlacementStrategy};
pub use trivial::{IdentityPlacer, RandomPlacer};
pub(crate) use vf2::{
    find_best_vf2_layout_for_calibrated_target, find_vf2_layout_for_circuit_with_distances,
};
pub use vf2::{
    find_vf2_layout, find_vf2_layout_for_circuit, is_zero_swap_layout, Vf2Config, Vf2MatchResult,
    Vf2MultiMatchResult, Vf2Outcome, DEFAULT_VF2_CALL_LIMIT, DEFAULT_VF2_MAX_TRIALS,
};
pub use vf2_post::{
    apply_vf2_post_layout, SubgraphScore, Vf2PostLayoutConfig, Vf2PostLayoutReport,
    DEFAULT_VF2_POST_CALL_LIMIT, DEFAULT_VF2_POST_MAX_TRIALS,
};
pub use weighted::WeightedPlacer;

use crate::ir::circuit::Circuit;
use crate::target::connectivity::CouplingGraph;
use crate::target::model::Target;

/// Computes an initial physical layout for `circuit` on `target` using the specified `strategy`.
pub fn place_circuit(
    circuit: &Circuit,
    target: &Target,
    strategy: PlacementStrategy,
) -> Result<PlacementResult, PlacementError> {
    if target.num_qubits() == 0 {
        return Err(PlacementError::ZeroPhysicalQubits);
    }
    let coupling = target.combined_coupling_graph();
    place_circuit_with_coupling(circuit, &coupling, strategy)
}

/// Computes an initial physical layout for `circuit` using an explicit physical [`CouplingGraph`].
pub fn place_circuit_with_coupling(
    circuit: &Circuit,
    coupling: &CouplingGraph,
    strategy: PlacementStrategy,
) -> Result<PlacementResult, PlacementError> {
    if coupling.num_qubits == 0 {
        return Err(PlacementError::ZeroPhysicalQubits);
    }

    let interactions = InteractionGraph::from_circuit(circuit);
    let distances = TopologyDistances::from_coupling_graph(coupling);
    place_with_graph_and_distances(&interactions, &distances, strategy)
}

/// Computes an initial physical layout reusing a precomputed [`TopologyDistances`] matrix
/// and honoring the optional worker thread count policy.
pub(crate) fn place_circuit_with_distances_and_threads(
    circuit: &Circuit,
    distances: &TopologyDistances,
    strategy: PlacementStrategy,
    threads: Option<usize>,
) -> Result<PlacementResult, PlacementError> {
    if distances.num_qubits() == 0 {
        return Err(PlacementError::ZeroPhysicalQubits);
    }
    let interactions = InteractionGraph::from_circuit(circuit);
    match strategy {
        PlacementStrategy::Weighted => {
            WeightedPlacer::new().place_with_threads(&interactions, distances, threads)
        }
        PlacementStrategy::Vf2 { call_limit } => {
            let vf2_cfg = Vf2Config {
                call_limit,
                max_trials: 1,
                strict_direction: false,
            };
            match find_vf2_layout(&interactions, distances, None, &vf2_cfg)? {
                Vf2Outcome::Found(matched) => {
                    let score = PlacementScore::evaluate(&matched.layout, &interactions, distances);
                    Ok(PlacementResult {
                        logical_qubits: matched.layout.num_logical(),
                        physical_qubits: matched.layout.num_physical(),
                        layout: matched.layout,
                        strategy: PlacementStrategy::Vf2 { call_limit },
                        score,
                    })
                }
                Vf2Outcome::NotEmbeddable { .. } | Vf2Outcome::CallLimitReached { .. } => {
                    WeightedPlacer::new().place_with_threads(&interactions, distances, threads)
                }
            }
        }
        other => place_with_graph_and_distances(&interactions, distances, other),
    }
}

fn place_with_graph_and_distances(
    interactions: &InteractionGraph,
    distances: &TopologyDistances,
    strategy: PlacementStrategy,
) -> Result<PlacementResult, PlacementError> {
    match strategy {
        PlacementStrategy::Identity => IdentityPlacer::new().place(interactions, distances),
        PlacementStrategy::Random { seed } => {
            RandomPlacer::new(seed).place(interactions, distances)
        }
        PlacementStrategy::Degree => DegreePlacer::new().place(interactions, distances),
        PlacementStrategy::Weighted => WeightedPlacer::new().place(interactions, distances),
        PlacementStrategy::Vf2 { call_limit } => {
            let vf2_cfg = Vf2Config {
                call_limit,
                max_trials: 1,
                strict_direction: false,
            };
            match find_vf2_layout(interactions, distances, None, &vf2_cfg)? {
                Vf2Outcome::Found(matched) => {
                    let score = PlacementScore::evaluate(&matched.layout, interactions, distances);
                    Ok(PlacementResult {
                        logical_qubits: matched.layout.num_logical(),
                        physical_qubits: matched.layout.num_physical(),
                        layout: matched.layout,
                        strategy: PlacementStrategy::Vf2 { call_limit },
                        score,
                    })
                }
                Vf2Outcome::NotEmbeddable { .. } | Vf2Outcome::CallLimitReached { .. } => {
                    WeightedPlacer::new().place(interactions, distances)
                }
            }
        }
    }
}

/// Evaluates a list of candidate strategies and returns the placement result with the best score.
pub fn place_best_of(
    circuit: &Circuit,
    target: &Target,
    strategies: &[PlacementStrategy],
) -> Result<PlacementResult, PlacementError> {
    if strategies.is_empty() {
        return place_circuit(circuit, target, PlacementStrategy::default());
    }

    let mut best_result: Option<PlacementResult> = None;

    for &strat in strategies {
        let res = place_circuit(circuit, target, strat)?;
        match &best_result {
            None => best_result = Some(res),
            Some(curr) => {
                if res.score < curr.score {
                    best_result = Some(res);
                }
            }
        }
    }

    Ok(best_result.expect("strategies list was non-empty"))
}
