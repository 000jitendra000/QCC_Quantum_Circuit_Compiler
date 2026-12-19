//! Core SABRE Heuristic evaluation, candidate scoring, and decay coordination.
//!
//! Evaluates candidate physical SWAPs against hypothetical layouts without mutating
//! active compiler state, scoring resulting front-layer distances, extended-lookahead
//! distances, and physical decay multipliers with deterministic tie-breaking.
//!
//! # Mathematical Formulation (ASPLOS 2019, Li et al.)
//! For each candidate physical SWAP $(u, v)$ on a coupling edge adjacent to
//! unresolved front-layer operands:
//! 1. Hypothetical Layout $\pi'$:
//!    $$\pi' = \text{swap}(\pi, u, v)$$
//! 2. Normalized Front-Layer Distance Cost ($H_F$):
//!    $$H_F(\pi') = \frac{1}{|F|} \sum_{g=(q_1, q_2) \in F} D(\pi'(q_1), \pi'(q_2))$$
//! 3. Normalized Extended-Lookahead Distance Cost ($H_E$):
//!    $$H_E(\pi') = \begin{cases} \frac{1}{|E|} \sum_{g=(q_1, q_2) \in E} D(\pi'(q_1), \pi'(q_2)) & |E| > 0 \\ 0.0 & |E| = 0 \end{cases}$$
//! 4. Combined Basic Distance Cost:
//!    $$\text{Cost}(\pi') = H_F(\pi') + W \cdot H_E(\pi')$$
//! 5. Decay-Scaled Candidate Score:
//!    $$\text{Score}(\text{SWAP}) = \max(\text{decay}(u), \text{decay}(v)) \times \text{Cost}(\pi')$$
//!
//! The candidate with the minimum score is selected. Ties are broken deterministically.

use serde::{Deserialize, Serialize};

use crate::routing::pathfinding::RoutingError;
use crate::routing::placement::distance::{LogInfidelityDistanceMatrix, TopologyDistances};
use crate::routing::sabre::candidate::{CandidateGenerator, CandidateSwap};
use crate::routing::sabre::decay::{DecayTable, DEFAULT_DECAY_DELTA};
use crate::routing::sabre::scoring::ScoreComponents;
use crate::routing::sabre::SabreFrontierState;
use crate::target::connectivity::CouplingGraph;
use crate::target::model::Target;
use crate::target::operation::PhysicalQubitId;

/// Default lookahead weight multiplier ($W$) in SABRE literature.
pub const DEFAULT_LOOKAHEAD_WEIGHT: f64 = 0.5;

/// Configuration parameters for the SABRE distance heuristic and decay.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SabreHeuristicConfig {
    /// Extended lookahead weight multiplier ($W \ge 0$).
    ///
    /// Controls the influence of upcoming lookahead operations relative to
    /// immediate front-layer operations. Default: 0.5.
    pub lookahead_weight: f64,

    /// Decay increment $\delta \ge 0$ added to physical qubits when swapped.
    ///
    /// Penalizes repeated swapping of the same physical qubits to avoid oscillation.
    /// Default: 0.001.
    pub decay_delta: f64,
}

impl Default for SabreHeuristicConfig {
    fn default() -> Self {
        Self {
            lookahead_weight: DEFAULT_LOOKAHEAD_WEIGHT,
            decay_delta: DEFAULT_DECAY_DELTA,
        }
    }
}

impl SabreHeuristicConfig {
    /// Creates a new configuration with default parameters.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the lookahead weight parameter $W$.
    ///
    /// # Errors
    /// Returns [`RoutingError::InvalidConfig`] if `weight < 0.0` or is non-finite.
    pub fn with_lookahead_weight(mut self, weight: f64) -> Result<Self, RoutingError> {
        if !weight.is_finite() || weight < 0.0 {
            return Err(RoutingError::InvalidConfig(format!(
                "lookahead weight must be finite and non-negative, got {weight}"
            )));
        }
        self.lookahead_weight = weight;
        Ok(self)
    }

    /// Sets the decay increment parameter $\delta$.
    ///
    /// # Errors
    /// Returns [`RoutingError::InvalidConfig`] if `delta < 0.0` or is non-finite.
    pub fn with_decay_delta(mut self, delta: f64) -> Result<Self, RoutingError> {
        if !delta.is_finite() || delta < 0.0 {
            return Err(RoutingError::InvalidConfig(format!(
                "decay delta must be finite and non-negative, got {delta}"
            )));
        }
        self.decay_delta = delta;
        Ok(self)
    }

    /// Validates configuration parameters.
    pub fn validate(&self) -> Result<(), RoutingError> {
        if !self.lookahead_weight.is_finite() || self.lookahead_weight < 0.0 {
            return Err(RoutingError::InvalidConfig(format!(
                "lookahead weight must be finite and non-negative, got {}",
                self.lookahead_weight
            )));
        }
        if !self.decay_delta.is_finite() || self.decay_delta < 0.0 {
            return Err(RoutingError::InvalidConfig(format!(
                "decay delta must be finite and non-negative, got {}",
                self.decay_delta
            )));
        }
        Ok(())
    }
}

/// The SABRE Heuristic evaluation engine.
#[derive(Clone, Debug)]
pub struct SabreHeuristic {
    /// Heuristic configuration (lookahead weight and decay delta).
    config: SabreHeuristicConfig,
    /// Precomputed all-pairs shortest paths on the hardware coupling graph.
    distances: TopologyDistances,
    /// Dynamic physical qubit decay table tracking swap frequency.
    decay: DecayTable,
    /// Optional random seed for tie-breaking.
    seed: Option<u64>,
    /// Optional calibration-aware log-infidelity distance matrix for `max-fidelity` mode (ADR-0010).
    log_infidelity_distances: Option<LogInfidelityDistanceMatrix>,
}

impl SabreHeuristic {
    /// Constructs a new SABRE heuristic engine from a hardware [`Target`] with no seed.
    pub fn new(target: &Target, config: SabreHeuristicConfig) -> Result<Self, RoutingError> {
        Self::with_seed(target, config, None)
    }

    /// Constructs a new SABRE heuristic engine from a hardware [`Target`] with an optional seed.
    pub fn with_seed(
        target: &Target,
        config: SabreHeuristicConfig,
        seed: Option<u64>,
    ) -> Result<Self, RoutingError> {
        config.validate()?;
        let coupling = target.combined_coupling_graph();
        let distances = TopologyDistances::from_coupling_graph(&coupling);
        let decay = DecayTable::with_delta(target.num_qubits(), config.decay_delta)?;
        Ok(Self {
            config,
            distances,
            decay,
            seed,
            log_infidelity_distances: None,
        })
    }

    /// Constructs a calibration-aware SABRE heuristic engine backed by a precomputed
    /// [`LogInfidelityDistanceMatrix`] (ADR-0010) for strict `fast.rs` ↔ reference parity.
    pub fn with_seed_and_fidelity(
        target: &Target,
        config: SabreHeuristicConfig,
        seed: Option<u64>,
        fidelity_distances: LogInfidelityDistanceMatrix,
    ) -> Result<Self, RoutingError> {
        config.validate()?;
        let coupling = target.combined_coupling_graph();
        let distances = TopologyDistances::from_coupling_graph(&coupling);
        let decay = DecayTable::with_delta(target.num_qubits(), config.decay_delta)?;
        Ok(Self {
            config,
            distances,
            decay,
            seed,
            log_infidelity_distances: Some(fidelity_distances),
        })
    }

    /// Returns a reference to the optional log-infidelity distance matrix.
    #[inline]
    pub fn log_infidelity_distances(&self) -> Option<&LogInfidelityDistanceMatrix> {
        self.log_infidelity_distances.as_ref()
    }

    /// Constructs a new SABRE heuristic engine directly from a [`CouplingGraph`] with no seed.
    pub fn from_coupling_graph(
        coupling: &CouplingGraph,
        config: SabreHeuristicConfig,
    ) -> Result<Self, RoutingError> {
        Self::from_coupling_graph_with_seed(coupling, config, None)
    }

    /// Constructs a new SABRE heuristic engine directly from a [`CouplingGraph`] with an optional seed.
    pub fn from_coupling_graph_with_seed(
        coupling: &CouplingGraph,
        config: SabreHeuristicConfig,
        seed: Option<u64>,
    ) -> Result<Self, RoutingError> {
        config.validate()?;
        let distances = TopologyDistances::from_coupling_graph(coupling);
        let decay = DecayTable::with_delta(coupling.num_qubits, config.decay_delta)?;
        Ok(Self {
            config,
            distances,
            decay,
            seed,
            log_infidelity_distances: None,
        })
    }

    /// Returns the optional tie-breaking seed.
    #[inline]
    pub fn seed(&self) -> Option<u64> {
        self.seed
    }

    /// Returns a reference to the heuristic configuration.
    #[inline]
    pub fn config(&self) -> &SabreHeuristicConfig {
        &self.config
    }

    /// Returns a reference to the topology distance matrix.
    #[inline]
    pub fn distances(&self) -> &TopologyDistances {
        &self.distances
    }

    /// Returns a reference to the decay table.
    #[inline]
    pub fn decay(&self) -> &DecayTable {
        &self.decay
    }

    /// Returns a mutable reference to the decay table.
    #[inline]
    pub fn decay_mut(&mut self) -> &mut DecayTable {
        &mut self.decay
    }

    /// Evaluates a candidate SWAP $(u, v)$ against a hypothetical layout mutation.
    ///
    /// # Safety and Immutability
    /// Does NOT mutate `state`, its active layout, or the heuristic's decay table.
    /// Computes scores identically to swapping `(u, v)` on a cloned layout without allocating.
    pub fn score_candidate(
        &self,
        candidate: CandidateSwap,
        state: &SabreFrontierState,
    ) -> Result<ScoreComponents, RoutingError> {
        let front_pairs = Self::resolve_op_physical_pairs(
            state
                .front_layer()
                .operations()
                .iter()
                .map(|op| op.logical_operands()),
            state,
        )?;
        let lookahead_pairs = Self::resolve_op_physical_pairs(
            state
                .lookahead()
                .operations()
                .iter()
                .map(|op| op.logical_operands()),
            state,
        )?;
        self.score_candidate_with_pairs(candidate, &front_pairs, &lookahead_pairs, state)
    }

    #[inline]
    fn resolve_op_physical_pairs<I>(
        logical_pairs: I,
        state: &SabreFrontierState,
    ) -> Result<Vec<(PhysicalQubitId, PhysicalQubitId)>, RoutingError>
    where
        I: IntoIterator<Item = (crate::ir::wire::QubitId, crate::ir::wire::QubitId)>,
    {
        let mut pairs = Vec::new();
        let layout = state.layout();
        for (q1, q2) in logical_pairs {
            let p1 = layout
                .get_physical(q1)
                .ok_or_else(|| RoutingError::Layout(format!("qubit {q1} not assigned")))?;
            let p2 = layout
                .get_physical(q2)
                .ok_or_else(|| RoutingError::Layout(format!("qubit {q2} not assigned")))?;
            pairs.push((p1, p2));
        }
        Ok(pairs)
    }

    fn score_candidate_with_pairs(
        &self,
        candidate: CandidateSwap,
        front_pairs: &[(PhysicalQubitId, PhysicalQubitId)],
        lookahead_pairs: &[(PhysicalQubitId, PhysicalQubitId)],
        state: &SabreFrontierState,
    ) -> Result<ScoreComponents, RoutingError> {
        let n_phys = state.layout().num_physical();
        let u = candidate.u;
        let v = candidate.v;
        if u.index() >= n_phys || v.index() >= n_phys {
            let bad = if u.index() >= n_phys { u } else { v };
            return Err(RoutingError::Layout(format!(
                "physical qubit {bad} is out of bounds for physical capacity {n_phys}"
            )));
        }

        let penalty = self.distances.disconnected_penalty();

        #[inline]
        fn apply_virtual_swap(
            p: PhysicalQubitId,
            u: PhysicalQubitId,
            v: PhysicalQubitId,
        ) -> PhysicalQubitId {
            if p == u {
                v
            } else if p == v {
                u
            } else {
                p
            }
        }

        let (front_cost, lookahead_cost, swap_edge_cost) =
            if let Some(fmat) = &self.log_infidelity_distances {
                const FID_PENALTY: f64 = 1.0e6;
                let fc = if front_pairs.is_empty() {
                    0.0
                } else {
                    let mut sum = 0.0f64;
                    for &(p1, p2) in front_pairs {
                        let mp1 = apply_virtual_swap(p1, u, v);
                        let mp2 = apply_virtual_swap(p2, u, v);
                        let d = fmat.distance(mp1, mp2);
                        sum += if d.is_finite() { d } else { FID_PENALTY };
                    }
                    sum / front_pairs.len() as f64
                };
                let lc = if lookahead_pairs.is_empty() {
                    0.0
                } else {
                    let mut sum = 0.0f64;
                    for &(p1, p2) in lookahead_pairs {
                        let mp1 = apply_virtual_swap(p1, u, v);
                        let mp2 = apply_virtual_swap(p2, u, v);
                        let d = fmat.distance(mp1, mp2);
                        sum += if d.is_finite() { d } else { FID_PENALTY };
                    }
                    sum / lookahead_pairs.len() as f64
                };
                let sw = fmat.swap_edge_weight(u, v);
                let sw_eff = if sw.is_finite() {
                    sw / (front_pairs.len().max(1) as f64 * 4.0)
                } else {
                    FID_PENALTY
                };
                (fc, lc, sw_eff)
            } else {
                // Compute normalized Front-Layer distance under virtual swap (u, v)
                let fc = if front_pairs.is_empty() {
                    0.0
                } else {
                    let mut sum = 0usize;
                    for &(p1, p2) in front_pairs {
                        let mp1 = apply_virtual_swap(p1, u, v);
                        let mp2 = apply_virtual_swap(p2, u, v);
                        sum += self.distances.distance_or(mp1, mp2, penalty);
                    }
                    sum as f64 / front_pairs.len() as f64
                };

                // Compute normalized Extended-Lookahead distance under virtual swap (u, v)
                let lc = if lookahead_pairs.is_empty() {
                    0.0
                } else {
                    let mut sum = 0usize;
                    for &(p1, p2) in lookahead_pairs {
                        let mp1 = apply_virtual_swap(p1, u, v);
                        let mp2 = apply_virtual_swap(p2, u, v);
                        sum += self.distances.distance_or(mp1, mp2, penalty);
                    }
                    sum as f64 / lookahead_pairs.len() as f64
                };
                (fc, lc, 0.0)
            };

        // Combine basic distance cost (plus immediate SWAP edge log-infidelity in max-fidelity mode)
        let w = self.config.lookahead_weight;
        let weighted_lookahead_cost = w * lookahead_cost;
        let basic_cost = front_cost + weighted_lookahead_cost + swap_edge_cost;

        // Apply decay factor for candidate physical qubits
        let decay_factor = self.decay.decay_factor(candidate);
        let total_score = decay_factor * basic_cost;

        Ok(ScoreComponents::new(
            candidate,
            front_cost,
            lookahead_cost,
            w,
            weighted_lookahead_cost,
            basic_cost,
            decay_factor,
            total_score,
        ))
    }

    /// Evaluates and ranks all candidate SWAPs for the current front layer.
    ///
    /// Generates candidate SWAPs along coupling edges incident to front-layer operands,
    /// scores each candidate under its hypothetical layout, and sorts the results
    /// deterministically.
    ///
    /// Returns an ordered list of scored candidates where index 0 is the best (lowest score) candidate.
    pub fn evaluate_and_rank_candidates(
        &self,
        state: &SabreFrontierState,
        _target: &Target,
    ) -> Result<Vec<ScoreComponents>, RoutingError> {
        for op in state.front_layer().operations() {
            let (p1, p2) = op.physical_operands();
            if self.distances.distance(p1, p2).is_none() {
                return Err(RoutingError::DisconnectedTopology { src: p1, dst: p2 });
            }
        }

        // `self.distances` was precomputed directly from the target's undirected coupling edges,
        // so generating candidates via `self.distances.neighbors` is identical to `combined_coupling_graph()`
        // without rebuilding the coupling edge set on every SWAP iteration.
        let mut candidate_set = std::collections::BTreeSet::new();
        for op in state.front_layer().operations() {
            let (p1, p2) = op.physical_operands();
            let dist = self.distances.distance(p1, p2);
            if dist == Some(1) || dist == Some(0) || dist.is_none() {
                continue;
            }
            for &neighbor in self.distances.neighbors(p1) {
                candidate_set.insert(CandidateSwap::new(p1, neighbor));
            }
            for &neighbor in self.distances.neighbors(p2) {
                candidate_set.insert(CandidateSwap::new(p2, neighbor));
            }
        }

        let front_pairs = Self::resolve_op_physical_pairs(
            state
                .front_layer()
                .operations()
                .iter()
                .map(|op| op.logical_operands()),
            state,
        )?;
        let lookahead_pairs = Self::resolve_op_physical_pairs(
            state
                .lookahead()
                .operations()
                .iter()
                .map(|op| op.logical_operands()),
            state,
        )?;

        let mut scored = Vec::with_capacity(candidate_set.len());
        for cand in candidate_set {
            let score =
                self.score_candidate_with_pairs(cand, &front_pairs, &lookahead_pairs, state)?;
            scored.push(score);
        }

        let seed = self.seed;
        scored.sort_unstable_by(|a, b| a.cmp_deterministic_with_seed(b, seed));
        Ok(scored)
    }

    /// Evaluates and ranks candidate SWAPs using a standalone [`CouplingGraph`].
    ///
    /// # Errors
    /// Returns [`RoutingError::DisconnectedTopology`] if any operation in the front layer
    /// has physical operands residing in disconnected components of the coupling graph,
    /// where physical routing is impossible.
    pub fn evaluate_and_rank_candidates_with_coupling(
        &self,
        state: &SabreFrontierState,
        coupling: &CouplingGraph,
    ) -> Result<Vec<ScoreComponents>, RoutingError> {
        // Fail fast if any front-layer operation is impossible to route due to disconnected physical components
        for op in state.front_layer().operations() {
            let (p1, p2) = op.physical_operands();
            if self.distances.distance(p1, p2).is_none() {
                return Err(RoutingError::DisconnectedTopology { src: p1, dst: p2 });
            }
        }

        let candidates = CandidateGenerator::generate_candidates_with_coupling(
            state.front_layer(),
            coupling,
            &self.distances,
        );

        let front_pairs = Self::resolve_op_physical_pairs(
            state
                .front_layer()
                .operations()
                .iter()
                .map(|op| op.logical_operands()),
            state,
        )?;
        let lookahead_pairs = Self::resolve_op_physical_pairs(
            state
                .lookahead()
                .operations()
                .iter()
                .map(|op| op.logical_operands()),
            state,
        )?;

        let mut scored = Vec::with_capacity(candidates.len());
        for cand in candidates {
            let score =
                self.score_candidate_with_pairs(cand, &front_pairs, &lookahead_pairs, state)?;
            scored.push(score);
        }

        let seed = self.seed;
        scored.sort_unstable_by(|a, b| a.cmp_deterministic_with_seed(b, seed));
        Ok(scored)
    }

    /// Evaluates candidate SWAPs and returns the single best candidate, if any viable candidate exists.
    pub fn best_candidate(
        &self,
        state: &SabreFrontierState,
        target: &Target,
    ) -> Result<Option<ScoreComponents>, RoutingError> {
        let ranked = self.evaluate_and_rank_candidates(state, target)?;
        Ok(ranked.into_iter().next())
    }

    /// Records the execution of candidate SWAP $(u, v)$ in the decay table.
    ///
    /// # Errors
    /// Returns [`RoutingError::QubitOutOfBounds`] if either qubit is out of bounds.
    #[inline]
    pub fn record_swap(&mut self, candidate: CandidateSwap) -> Result<(), RoutingError> {
        self.decay.record_swap(candidate)
    }

    /// Resets all decay factors back to baseline ($1.0$).
    ///
    /// Must be invoked whenever any front-layer gate is satisfied and executed.
    #[inline]
    pub fn reset_decay(&mut self) {
        self.decay.reset();
    }
}
