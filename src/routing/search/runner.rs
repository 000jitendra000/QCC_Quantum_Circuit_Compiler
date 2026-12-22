//! Multi-run SABRE candidate generation and execution engine (Phase 75).
//!
//! Orchestrates bounded, deterministic multi-candidate routing search over SABRE seeds
//! and initial layout configurations with candidate isolation, cumulative budget enforcement,
//! independent validation evidence, and fallback handling.

use crate::portable_time::MonotonicInstant as Instant;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::ir::circuit::Circuit;
use crate::ir::operation::Operation;
#[cfg(feature = "parallel")]
use crate::routing::pathfinding::RoutingError;
use crate::routing::placement::PlacementStrategy;
use crate::routing::sabre::{SabreBidirectionalRouter, SabreRouterConfig, SabreRouterReport};
use crate::routing::search::candidate::CandidateDescriptor;
use crate::routing::search::config::{FallbackPolicy, MultiCandidateRoutingConfig};
use crate::routing::search::error::RoutingSearchExecutionError;
use crate::routing::search::ranking::{CandidateEvaluationRecord, RankingEngine, RankingReport};
use crate::target::legality::TargetLegalityValidator;
use crate::target::model::Target;
use crate::verification::layout_equivalence::LayoutEquivalenceChecker;

/// Detailed outcome of a single validation check.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CheckStatus {
    /// Check was executed and passed with full verification evidence.
    Passed,
    /// Check was executed and explicitly failed.
    Failed {
        /// Reason or diagnostic message for the failure.
        reason: String,
    },
    /// Check was not executed / skipped due to documented hardware or boundary limits.
    Unexecuted {
        /// Explanation why the check was unexecuted (e.g. missing required verifier run).
        reason: String,
    },
    /// Check was skipped because the target or circuit exceeds a documented verifier capability limit
    /// (for example `> 16` physical qubits for dense statevector verification).
    SkippedUnsupported {
        /// Explanation why the check is unsupported at this scale or circuit class.
        reason: String,
    },
}

impl CheckStatus {
    /// Returns `true` if this check explicitly passed with verification evidence.
    #[inline]
    pub fn is_passed(&self) -> bool {
        matches!(self, Self::Passed)
    }
}

/// Independent validation record for all three mandatory hard constraints established in Phase 74.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CandidateValidationRecord {
    /// Target physical gate legality and coupling directionality (`TargetLegalityValidator`).
    pub target_legality: CheckStatus,
    /// Layout-aware statevector unitary equivalence under a common global phase.
    pub semantic_equivalence: CheckStatus,
    /// ADR-0001 clean ancilla zero-state preservation on all unused physical qubits.
    pub ancilla_zero_state: CheckStatus,
}

impl CandidateValidationRecord {
    /// A candidate is fully validated ONLY when all three mandatory checks are genuinely `Passed`.
    ///
    /// If any check is `Failed`, `Unexecuted`, or `SkippedUnsupported`, returns `false`.
    #[inline]
    pub fn is_fully_validated(&self) -> bool {
        matches!(
            (
                &self.target_legality,
                &self.semantic_equivalence,
                &self.ancilla_zero_state
            ),
            (
                CheckStatus::Passed,
                CheckStatus::Passed,
                CheckStatus::Passed
            )
        )
    }

    /// Returns `true` if the candidate satisfies mandatory hard eligibility for `target`.
    ///
    /// - `target_legality` MUST be `CheckStatus::Passed` on all targets.
    /// - When `target.num_qubits() <= 16`, `semantic_equivalence` and `ancilla_zero_state`
    ///   MUST also be `CheckStatus::Passed`.
    /// - When `target.num_qubits() > 16`, `SkippedUnsupported` is accepted for statevector
    ///   equivalence and ADR-0001 ancilla checks without falsifying `is_fully_validated()`.
    #[inline]
    pub fn is_eligible_for_target(&self, target: &Target) -> bool {
        if !self.target_legality.is_passed() {
            return false;
        }
        if target.num_qubits() <= 16 {
            self.semantic_equivalence.is_passed() && self.ancilla_zero_state.is_passed()
        } else {
            matches!(
                self.semantic_equivalence,
                CheckStatus::Passed | CheckStatus::SkippedUnsupported { .. }
            ) && matches!(
                self.ancilla_zero_state,
                CheckStatus::Passed | CheckStatus::SkippedUnsupported { .. }
            )
        }
    }

    /// Creates an empty validation record where all checks are unexecuted.
    pub fn unexecuted(reason: impl Into<String>) -> Self {
        let r = reason.into();
        Self {
            target_legality: CheckStatus::Unexecuted { reason: r.clone() },
            semantic_equivalence: CheckStatus::Unexecuted { reason: r.clone() },
            ancilla_zero_state: CheckStatus::Unexecuted { reason: r },
        }
    }

    /// Creates a validation record where all checks are failed.
    pub fn failed(reason: impl Into<String>) -> Self {
        let r = reason.into();
        Self {
            target_legality: CheckStatus::Failed { reason: r.clone() },
            semantic_equivalence: CheckStatus::Failed { reason: r.clone() },
            ancilla_zero_state: CheckStatus::Failed { reason: r },
        }
    }
}

/// Structured exhaustion reasons for multi-candidate search budgets.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BudgetExhaustionReason {
    /// Reached the maximum configured candidate count.
    MaxCandidatesReached(usize),
    /// Cumulative physical SWAP insertions exceeded `max_total_swaps`.
    MaxTotalSwapsExceeded {
        /// Configured limit.
        limit: usize,
        /// Actual cumulative swaps attempted or reached.
        actual: usize,
    },
    /// Cumulative scheduling iterations exceeded `max_total_iterations`.
    MaxTotalIterationsExceeded {
        /// Configured limit.
        limit: usize,
        /// Actual cumulative iterations reached.
        actual: usize,
    },
    /// Cooperative wall-clock timeout elapsed between candidate executions.
    Timeout {
        /// Configured timeout in milliseconds.
        timeout_ms: u64,
        /// Actual elapsed wall-clock milliseconds.
        elapsed_ms: u64,
    },
}

/// Execution outcome of an individual routing candidate.
#[derive(Clone, Debug, PartialEq)]
pub enum CandidateExecutionStatus {
    /// Candidate executed successfully to circuit completion.
    Success {
        /// Resulting routed physical circuit.
        routed_circuit: Box<Circuit>,
        /// Detailed SABRE report from this run.
        report: Box<SabreRouterReport>,
    },
    /// Candidate routing failed (e.g. swap limit, iteration limit, disconnected topology).
    Failed {
        /// Diagnostic error description.
        error: String,
        /// Partial physical SWAP operations emitted before failure occurred.
        partial_swaps: usize,
        /// Partial scheduling iterations executed before failure occurred.
        partial_iterations: usize,
    },
    /// Candidate execution was skipped because a search budget or timeout was exhausted before starting.
    SkippedBudgetExceeded {
        /// Reason why this candidate was skipped.
        reason: BudgetExhaustionReason,
    },
}

impl CandidateExecutionStatus {
    /// Returns `true` if this candidate completed successfully.
    #[inline]
    pub fn is_success(&self) -> bool {
        matches!(self, Self::Success { .. })
    }
}

/// Full execution record and provenance for a single routing candidate.
#[derive(Clone, Debug, PartialEq)]
pub struct CandidateExecutionRecord {
    /// Candidate descriptor and identity from Phase 74.
    pub descriptor: CandidateDescriptor,
    /// Whether this candidate is the designated deterministic baseline candidate.
    pub is_baseline: bool,
    /// Execution status (Success, Failed, Skipped).
    pub status: CandidateExecutionStatus,
    /// Independent validation outcomes for the three mandatory hard constraints.
    pub validation: CandidateValidationRecord,
    /// Wall-clock time spent executing this candidate.
    pub duration: Duration,
    /// Swaps inserted in the winning forward pass (0 if failed/skipped).
    pub swaps_inserted: usize,
    /// Total swaps executed during this candidate's run (including reverse passes).
    pub total_swaps_executed: usize,
    /// Cumulative swaps across all candidates completed up to and including this one.
    pub cumulative_swaps: usize,
    /// Total scheduling iterations executed during this candidate's run.
    pub total_iterations: usize,
    /// Cumulative scheduling iterations across all candidates up to and including this one.
    pub cumulative_iterations: usize,
}

/// Aggregated report of the entire multi-candidate execution batch.
#[derive(Clone, Debug, PartialEq)]
pub struct MultiCandidateExecutionReport {
    /// All candidate records in deterministic execution order.
    pub candidates: Vec<CandidateExecutionRecord>,
    /// Total candidate count requested.
    pub total_requested: usize,
    /// Count of candidates actually executed (successful or failed).
    pub total_executed: usize,
    /// Count of candidates that successfully completed routing.
    pub total_succeeded: usize,
    /// Count of candidates that passed all mandatory validation checks.
    pub total_validated: usize,
    /// Cumulative physical SWAP gates executed across all candidate passes combined.
    pub cumulative_swaps: usize,
    /// Cumulative scheduling loop iterations executed across all candidate passes combined.
    pub cumulative_iterations: usize,
    /// Total wall-clock time spent across the search batch.
    pub total_duration: Duration,
    /// Budget exhaustion details if the search was curtailed early.
    pub budget_exhaustion: Option<BudgetExhaustionReason>,
    /// Fallback policy that governed this search.
    pub fallback_policy: FallbackPolicy,
    /// Candidate ID of the candidate selected for pipeline compilation, if any.
    pub provisional_candidate_id: Option<String>,
    /// Detailed multi-objective candidate ranking and explainability report (Phase 76).
    pub ranking: Option<RankingReport>,
}

/// Candidate selection record for compilation pipelines.
#[derive(Clone, Debug, PartialEq)]
pub struct CandidateSelection<'a> {
    /// Canonical stable candidate ID of the selected candidate.
    pub candidate_id: &'a str,
    /// Reference to candidate descriptor and configuration.
    pub descriptor: &'a CandidateDescriptor,
    /// Reference to the routed physical circuit.
    pub routed_circuit: &'a Circuit,
    /// Reference to the SABRE router report.
    pub sabre_report: &'a SabreRouterReport,
    /// Full candidate execution record.
    pub record: &'a CandidateExecutionRecord,
    /// Detailed candidate evaluation and ranking record, if available.
    pub evaluation: Option<&'a CandidateEvaluationRecord>,
}

impl<'a> CandidateSelection<'a> {
    /// Returns the human-readable explanation for why this candidate was selected.
    pub fn selection_reason(&self) -> &str {
        self.evaluation
            .map(|e| e.explanation.as_str())
            .unwrap_or("Selected valid routing candidate")
    }
}

/// Backwards-compatible alias for [`CandidateSelection`].
pub type ProvisionalCandidateSelection<'a> = CandidateSelection<'a>;

impl MultiCandidateExecutionReport {
    /// Selects the winning candidate according to the Phase 76 ranking report and fallback policy.
    ///
    /// Returns the selected candidate reference explicitly keyed by stable `candidate_id`.
    pub fn select_candidate(&self) -> Result<CandidateSelection<'_>, RoutingSearchExecutionError> {
        let selected_id = self.provisional_candidate_id.as_deref().ok_or_else(|| {
            RoutingSearchExecutionError::NoValidCandidates {
                total_executed: self.total_executed,
                report: Box::new(self.clone()),
            }
        })?;

        let selected_record = self
            .candidates
            .iter()
            .find(|c| c.descriptor.identity.id == selected_id)
            .ok_or_else(|| RoutingSearchExecutionError::NoValidCandidates {
                total_executed: self.total_executed,
                report: Box::new(self.clone()),
            })?;

        let eval_record = self
            .ranking
            .as_ref()
            .and_then(|r| r.find_candidate(selected_id));

        match &selected_record.status {
            CandidateExecutionStatus::Success {
                routed_circuit,
                report,
            } => Ok(CandidateSelection {
                candidate_id: &selected_record.descriptor.identity.id,
                descriptor: &selected_record.descriptor,
                routed_circuit,
                sabre_report: report,
                record: selected_record,
                evaluation: eval_record,
            }),
            _ => Err(RoutingSearchExecutionError::NoValidCandidates {
                total_executed: self.total_executed,
                report: Box::new(self.clone()),
            }),
        }
    }

    /// Selects candidate (backwards-compatible alias for [`Self::select_candidate`]).
    #[inline]
    pub fn select_provisional_candidate(
        &self,
    ) -> Result<CandidateSelection<'_>, RoutingSearchExecutionError> {
        self.select_candidate()
    }
}

/// Execution engine for multi-candidate routing search.
pub struct MultiCandidateSearchRunner<'a> {
    circuit: &'a Circuit,
    target: &'a Target,
    config: &'a MultiCandidateRoutingConfig,
}

impl<'a> MultiCandidateSearchRunner<'a> {
    /// Constructs a new runner for the given circuit, target, and configuration.
    pub fn new(
        circuit: &'a Circuit,
        target: &'a Target,
        config: &'a MultiCandidateRoutingConfig,
    ) -> Self {
        Self {
            circuit,
            target,
            config,
        }
    }

    /// Executes multi-candidate routing search, returning the complete batch report.
    ///
    /// # Errors
    /// Returns [`RoutingSearchExecutionError`] on budget exhaustion with `Abort`, invalid baseline
    /// fallback, or when zero candidates can be validated, preserving the full batch execution report.
    pub fn run(&self) -> Result<MultiCandidateExecutionReport, RoutingSearchExecutionError> {
        self.config
            .validate_with_target(self.target)
            .map_err(RoutingSearchExecutionError::Config)?;

        let descriptors = self
            .config
            .derive_candidate_descriptors(self.target)
            .map_err(RoutingSearchExecutionError::Config)?;

        self.run_with_descriptors(descriptors)
    }

    /// Executes multi-candidate routing search over the explicitly supplied candidate descriptors.
    ///
    /// Enables deterministic reordering, filtering, or manual descriptor injection while
    /// preserving candidate isolation, budget enforcement, and provenance.
    pub fn run_with_descriptors(
        &self,
        descriptors: Vec<CandidateDescriptor>,
    ) -> Result<MultiCandidateExecutionReport, RoutingSearchExecutionError> {
        let total_requested = descriptors.len();
        let start_time = Instant::now();

        let mut cumulative_swaps = 0usize;
        let mut cumulative_iterations = 0usize;
        let mut candidates = Vec::with_capacity(total_requested);
        let mut budget_exhaustion: Option<BudgetExhaustionReason> = None;

        // Sequential-only guards:
        // - Fewer than 2 candidates or explicit `--threads 1`
        // - Below measured crossover threshold (`target.num_qubits() < 12 && total_2q_ops < 32`)
        // - Cumulative wall-clock / swap / iteration caps require ordered inter-candidate stopping
        let has_cumulative_budget = self.config.budget.max_total_swaps.is_some()
            || self.config.budget.max_total_iterations.is_some()
            || self.config.budget.timeout_ms.is_some();
        let total_2q_ops = self
            .circuit
            .graph
            .nodes()
            .filter(|n| matches!(&n.operation, Operation::Gate { qubits, .. } if qubits.len() == 2))
            .count();
        #[cfg(feature = "parallel")]
        let use_parallel = descriptors.len() >= 2
            && self.config.threads != Some(1)
            && (self.target.num_qubits() >= 12 || total_2q_ops >= 32)
            && !has_cumulative_budget;
        #[cfg(not(feature = "parallel"))]
        let _ = (total_2q_ops, has_cumulative_budget);

        #[cfg(feature = "parallel")]
        if use_parallel {
            use rayon::prelude::*;
            let raw_results =
                crate::routing::parallel::run_in_thread_pool(self.config.threads, || {
                    descriptors
                        .into_par_iter()
                        .map(|desc| self.execute_single_candidate_parallel(desc))
                        .collect::<Vec<_>>()
                });

            for (desc, is_baseline, route_res, validation, cand_duration) in raw_results {
                match route_res {
                    Ok((routed, rep)) => {
                        let cand_swaps_inserted = rep.swaps_inserted;
                        let cand_swaps_executed = rep.total_swaps_executed;
                        let cand_iters = rep.total_iterations;

                        cumulative_swaps += cand_swaps_executed;
                        cumulative_iterations += cand_iters;

                        candidates.push(CandidateExecutionRecord {
                            descriptor: desc,
                            is_baseline,
                            status: CandidateExecutionStatus::Success {
                                routed_circuit: Box::new(routed),
                                report: Box::new(rep),
                            },
                            validation,
                            duration: cand_duration,
                            swaps_inserted: cand_swaps_inserted,
                            total_swaps_executed: cand_swaps_executed,
                            cumulative_swaps,
                            total_iterations: cand_iters,
                            cumulative_iterations,
                        });
                    }
                    Err(err) => {
                        let (p_swaps, p_iters) = err.partial_work();

                        cumulative_swaps += p_swaps;
                        cumulative_iterations += p_iters;

                        candidates.push(CandidateExecutionRecord {
                            descriptor: desc,
                            is_baseline,
                            status: CandidateExecutionStatus::Failed {
                                error: err.to_string(),
                                partial_swaps: p_swaps,
                                partial_iterations: p_iters,
                            },
                            validation,
                            duration: cand_duration,
                            swaps_inserted: 0,
                            total_swaps_executed: p_swaps,
                            cumulative_swaps,
                            total_iterations: p_iters,
                            cumulative_iterations,
                        });
                    }
                }
            }
        } else {
            self.run_candidates_sequential(
                descriptors,
                start_time,
                &mut cumulative_swaps,
                &mut cumulative_iterations,
                &mut candidates,
                &mut budget_exhaustion,
            );
        }

        #[cfg(not(feature = "parallel"))]
        self.run_candidates_sequential(
            descriptors,
            start_time,
            &mut cumulative_swaps,
            &mut cumulative_iterations,
            &mut candidates,
            &mut budget_exhaustion,
        );

        let total_executed = candidates
            .iter()
            .filter(|c| {
                !matches!(
                    c.status,
                    CandidateExecutionStatus::SkippedBudgetExceeded { .. }
                )
            })
            .count();
        let total_succeeded = candidates.iter().filter(|c| c.status.is_success()).count();
        let total_validated = candidates
            .iter()
            .filter(|c| c.validation.is_fully_validated())
            .count();
        let total_duration = start_time.elapsed();

        // Phase 76: Multi-objective candidate ranking and Pareto dominance analysis
        let ranking =
            RankingEngine::evaluate_and_rank(&candidates, &self.config.objective, self.target);

        let mut report = MultiCandidateExecutionReport {
            candidates,
            total_requested,
            total_executed,
            total_succeeded,
            total_validated,
            cumulative_swaps,
            cumulative_iterations,
            total_duration,
            budget_exhaustion,
            fallback_policy: self.config.fallback_policy,
            provisional_candidate_id: None,
            ranking: Some(ranking),
        };

        // Fallback Resolution
        match self.config.fallback_policy {
            FallbackPolicy::Abort => {
                if report.budget_exhaustion.is_some()
                    || report.total_succeeded < report.total_requested
                {
                    let reason = if let Some(b) = &report.budget_exhaustion {
                        format!("budget exhausted: {b:?}")
                    } else {
                        format!(
                            "{}/{} candidates failed routing execution",
                            report.total_requested - report.total_succeeded,
                            report.total_requested
                        )
                    };
                    return Err(RoutingSearchExecutionError::Aborted {
                        reason,
                        report: Box::new(report),
                    });
                }
                // All succeeded: set winner from ranking
                if let Some(winner_id) = report
                    .ranking
                    .as_ref()
                    .and_then(|r| r.selected_candidate_id.clone())
                {
                    report.provisional_candidate_id = Some(winner_id);
                    Ok(report)
                } else {
                    Err(RoutingSearchExecutionError::NoValidCandidates {
                        total_executed: report.total_executed,
                        report: Box::new(report),
                    })
                }
            }
            FallbackPolicy::DeterministicBaseline => {
                // Must find and validate the designated baseline candidate
                let baseline = report.candidates.iter().find(|c| c.is_baseline);
                match baseline {
                    Some(b) if b.validation.is_eligible_for_target(self.target) => {
                        let id = b.descriptor.identity.id.clone();
                        report.provisional_candidate_id = Some(id.clone());
                        if let Some(r) = report.ranking.as_mut() {
                            r.selected_candidate_id = Some(id);
                            r.selection_reason = Some(
                                "Selected designated deterministic baseline candidate".to_string(),
                            );
                        }
                        Ok(report)
                    }
                    Some(b) => Err(RoutingSearchExecutionError::InvalidBaselineFallback {
                        reason: match &b.status {
                            CandidateExecutionStatus::Success { .. } => {
                                "baseline candidate completed routing but failed mandatory validation constraints"
                                    .to_string()
                            }
                            CandidateExecutionStatus::Failed { error, .. } => {
                                format!("baseline candidate routing failed: {error}")
                            }
                            CandidateExecutionStatus::SkippedBudgetExceeded { reason } => {
                                format!("baseline candidate was skipped due to budget exhaustion: {reason:?}")
                            }
                        },
                        report: Box::new(report),
                    }),
                    None => Err(RoutingSearchExecutionError::InvalidBaselineFallback {
                        reason: "no deterministic baseline candidate was generated in candidate batch"
                            .to_string(),
                        report: Box::new(report),
                    }),
                }
            }
            FallbackPolicy::BestValidSoFar => {
                if let Some(winner_id) = report
                    .ranking
                    .as_ref()
                    .and_then(|r| r.selected_candidate_id.clone())
                {
                    report.provisional_candidate_id = Some(winner_id);
                    Ok(report)
                } else if report.total_succeeded == 0 {
                    Err(RoutingSearchExecutionError::AllCandidatesFailed {
                        total: report.total_executed,
                        details: format!("all {total_executed} executed candidates failed routing"),
                        report: Box::new(report),
                    })
                } else {
                    Err(RoutingSearchExecutionError::NoValidCandidates {
                        total_executed: report.total_executed,
                        report: Box::new(report),
                    })
                }
            }
        }
    }

    /// Prepares and executes a single candidate on its assigned worker thread without nested parallelism.
    #[cfg(feature = "parallel")]
    #[allow(clippy::type_complexity)]
    fn execute_single_candidate_parallel(
        &self,
        desc: CandidateDescriptor,
    ) -> (
        CandidateDescriptor,
        bool,
        Result<(Circuit, SabreRouterReport), RoutingError>,
        CandidateValidationRecord,
        Duration,
    ) {
        let is_baseline = desc.is_baseline;
        let mut cand_cfg = desc.config.clone();
        cand_cfg.validate_target_legality = false;
        cand_cfg.verify_equivalence = false;
        // Avoid nested thread-pool creation inside parallel candidate workers.
        cand_cfg.threads = Some(1);
        if self.config.objective.requires_calibration() {
            cand_cfg.fidelity_aware = true;
        }

        self.maybe_diversify_candidate_1(&desc, &mut cand_cfg);

        let cand_start = Instant::now();
        let router = SabreBidirectionalRouter::with_config(cand_cfg);
        let route_res = router.route_circuit(
            self.circuit,
            self.target,
            desc.explicit_initial_layout.clone(),
        );
        let cand_duration = cand_start.elapsed();

        let validation = match &route_res {
            Ok((routed, rep)) => self.validate_candidate(routed, rep),
            Err(err) => CandidateValidationRecord::failed(err.to_string()),
        };

        (desc, is_baseline, route_res, validation, cand_duration)
    }

    fn maybe_diversify_candidate_1(
        &self,
        desc: &CandidateDescriptor,
        cand_cfg: &mut SabreRouterConfig,
    ) {
        // If Candidate 1 uses Trivial (Identity) placement and no explicit layout override was provided,
        // check whether Trivial placement duplicates Weighted placement on this circuit and target.
        // If it duplicates Weighted, switch to seeded random placement to guarantee initial layout diversity.
        if desc.identity.candidate_index == 1
            && cand_cfg.placement_strategy == PlacementStrategy::Identity
            && desc.explicit_initial_layout.is_none()
        {
            let coupling = self.target.combined_coupling_graph();
            if coupling.num_qubits > 0 {
                let interactions =
                    crate::routing::placement::InteractionGraph::from_circuit(self.circuit);
                let distances =
                    crate::routing::placement::TopologyDistances::from_coupling_graph(&coupling);
                if let (Ok(weighted_res), Ok(ident_res)) = (
                    crate::routing::placement::WeightedPlacer::new().place_with_threads(
                        &interactions,
                        &distances,
                        cand_cfg.threads,
                    ),
                    crate::routing::placement::IdentityPlacer::new()
                        .place(&interactions, &distances),
                ) {
                    if weighted_res.layout == ident_res.layout {
                        let fallback_seed = cand_cfg.random_seed.unwrap_or(42);
                        cand_cfg.placement_strategy = PlacementStrategy::Random {
                            seed: fallback_seed,
                        };
                    }
                }
            }
        }
    }

    fn run_candidates_sequential(
        &self,
        descriptors: Vec<CandidateDescriptor>,
        start_time: Instant,
        cumulative_swaps: &mut usize,
        cumulative_iterations: &mut usize,
        candidates: &mut Vec<CandidateExecutionRecord>,
        budget_exhaustion: &mut Option<BudgetExhaustionReason>,
    ) {
        for desc in descriptors {
            let is_baseline = desc.is_baseline;

            // 1. Cooperative between-candidate timeout check
            if let Some(timeout_ms) = self.config.budget.timeout_ms {
                let elapsed_ms = start_time.elapsed().as_millis() as u64;
                if elapsed_ms >= timeout_ms {
                    *budget_exhaustion = Some(BudgetExhaustionReason::Timeout {
                        timeout_ms,
                        elapsed_ms,
                    });
                }
            }

            // 2. Cumulative swap budget check
            if budget_exhaustion.is_none() {
                if let Some(max_swaps) = self.config.budget.max_total_swaps {
                    if *cumulative_swaps >= max_swaps {
                        *budget_exhaustion = Some(BudgetExhaustionReason::MaxTotalSwapsExceeded {
                            limit: max_swaps,
                            actual: *cumulative_swaps,
                        });
                    }
                }
            }

            // 3. Cumulative iteration budget check
            if budget_exhaustion.is_none() {
                if let Some(max_iters) = self.config.budget.max_total_iterations {
                    if *cumulative_iterations >= max_iters {
                        *budget_exhaustion =
                            Some(BudgetExhaustionReason::MaxTotalIterationsExceeded {
                                limit: max_iters,
                                actual: *cumulative_iterations,
                            });
                    }
                }
            }

            // If budget was exhausted before this candidate started, record as skipped
            if let Some(reason) = budget_exhaustion.as_ref() {
                candidates.push(CandidateExecutionRecord {
                    descriptor: desc,
                    is_baseline,
                    status: CandidateExecutionStatus::SkippedBudgetExceeded {
                        reason: reason.clone(),
                    },
                    validation: CandidateValidationRecord::unexecuted(format!(
                        "skipped due to budget exhaustion: {reason:?}"
                    )),
                    duration: Duration::ZERO,
                    swaps_inserted: 0,
                    total_swaps_executed: 0,
                    cumulative_swaps: *cumulative_swaps,
                    total_iterations: 0,
                    cumulative_iterations: *cumulative_iterations,
                });
                continue;
            }

            // Prepare specialized SABRE configuration clamped to remaining cumulative budgets
            let mut cand_cfg = desc.config.clone();
            if let Some(max_swaps) = self.config.budget.max_total_swaps {
                let rem_swaps = max_swaps.saturating_sub(*cumulative_swaps);
                cand_cfg.max_swaps = cand_cfg.max_swaps.min(rem_swaps);
            }
            if let Some(max_iters) = self.config.budget.max_total_iterations {
                let rem_iters = max_iters.saturating_sub(*cumulative_iterations);
                cand_cfg.max_iterations = cand_cfg.max_iterations.min(rem_iters);
            }
            cand_cfg.validate_target_legality = false;
            cand_cfg.verify_equivalence = false;
            cand_cfg.threads = self.config.threads;
            if self.config.objective.requires_calibration() {
                cand_cfg.fidelity_aware = true;
            }

            self.maybe_diversify_candidate_1(&desc, &mut cand_cfg);

            // Execute candidate on isolated copy of circuit & target
            let cand_start = Instant::now();
            let router = SabreBidirectionalRouter::with_config(cand_cfg);
            let route_res = router.route_circuit(
                self.circuit,
                self.target,
                desc.explicit_initial_layout.clone(),
            );
            let cand_duration = cand_start.elapsed();

            match route_res {
                Ok((routed, rep)) => {
                    let cand_swaps_inserted = rep.swaps_inserted;
                    let cand_swaps_executed = rep.total_swaps_executed;
                    let cand_iters = rep.total_iterations;

                    *cumulative_swaps += cand_swaps_executed;
                    *cumulative_iterations += cand_iters;

                    // Independent verification of the three mandatory constraints
                    let validation = self.validate_candidate(&routed, &rep);

                    candidates.push(CandidateExecutionRecord {
                        descriptor: desc,
                        is_baseline,
                        status: CandidateExecutionStatus::Success {
                            routed_circuit: Box::new(routed),
                            report: Box::new(rep),
                        },
                        validation,
                        duration: cand_duration,
                        swaps_inserted: cand_swaps_inserted,
                        total_swaps_executed: cand_swaps_executed,
                        cumulative_swaps: *cumulative_swaps,
                        total_iterations: cand_iters,
                        cumulative_iterations: *cumulative_iterations,
                    });
                }
                Err(err) => {
                    // Extract exact partial work from error
                    let (p_swaps, p_iters) = err.partial_work();

                    *cumulative_swaps += p_swaps;
                    *cumulative_iterations += p_iters;

                    candidates.push(CandidateExecutionRecord {
                        descriptor: desc,
                        is_baseline,
                        status: CandidateExecutionStatus::Failed {
                            error: err.to_string(),
                            partial_swaps: p_swaps,
                            partial_iterations: p_iters,
                        },
                        validation: CandidateValidationRecord::failed(err.to_string()),
                        duration: cand_duration,
                        swaps_inserted: 0,
                        total_swaps_executed: p_swaps,
                        cumulative_swaps: *cumulative_swaps,
                        total_iterations: p_iters,
                        cumulative_iterations: *cumulative_iterations,
                    });
                }
            }

            // Check if limits were breached by this candidate's execution
            if let Some(max_swaps) = self.config.budget.max_total_swaps {
                if *cumulative_swaps >= max_swaps && budget_exhaustion.is_none() {
                    *budget_exhaustion = Some(BudgetExhaustionReason::MaxTotalSwapsExceeded {
                        limit: max_swaps,
                        actual: *cumulative_swaps,
                    });
                }
            }
            if let Some(max_iters) = self.config.budget.max_total_iterations {
                if *cumulative_iterations >= max_iters && budget_exhaustion.is_none() {
                    *budget_exhaustion = Some(BudgetExhaustionReason::MaxTotalIterationsExceeded {
                        limit: max_iters,
                        actual: *cumulative_iterations,
                    });
                }
            }
        }
    }

    /// Validates a routed physical circuit against all three mandatory constraints independently.
    fn validate_candidate(
        &self,
        routed_circuit: &Circuit,
        report: &SabreRouterReport,
    ) -> CandidateValidationRecord {
        // 1. Target Legality
        let validator = TargetLegalityValidator::new(self.target.clone());
        let target_legality = match validator.check_circuit(routed_circuit) {
            Ok(leg_rep) => {
                if leg_rep.is_valid() {
                    CheckStatus::Passed
                } else {
                    CheckStatus::Failed {
                        reason: leg_rep.summary(),
                    }
                }
            }
            Err(e) => CheckStatus::Failed {
                reason: e.to_string(),
            },
        };

        // 2 & 3. Semantic Equivalence and ADR-0001 Clean Ancillae
        let (semantic_equivalence, ancilla_zero_state) = if self.target.num_qubits() <= 16 {
            let checker = LayoutEquivalenceChecker::default();
            match checker.check_layout_equivalence_detailed(
                self.circuit,
                routed_circuit,
                &report.layout,
            ) {
                Ok(eq_rep) => {
                    let sem_stat = if eq_rep.logical_equivalence_passed {
                        CheckStatus::Passed
                    } else {
                        CheckStatus::Failed {
                            reason: format!(
                                "logical statevector mismatch: max diff = {}",
                                eq_rep.verdict.max_amplitude_difference
                            ),
                        }
                    };
                    let anc_stat = if eq_rep.ancilla_zero_state_passed {
                        CheckStatus::Passed
                    } else {
                        CheckStatus::Failed {
                            reason: format!(
                                "ADR-0001 ancilla zero-state violation: max leakage = {:.3e}",
                                eq_rep.max_ancilla_leakage
                            ),
                        }
                    };
                    (sem_stat, anc_stat)
                }
                Err(e) => {
                    let r = format!("equivalence check error: {e}");
                    (
                        CheckStatus::Failed { reason: r.clone() },
                        CheckStatus::Failed { reason: r },
                    )
                }
            }
        } else {
            let r = format!(
                "exceeds max_statevector_qubits ({} > 16)",
                self.target.num_qubits()
            );
            (
                CheckStatus::SkippedUnsupported { reason: r.clone() },
                CheckStatus::SkippedUnsupported { reason: r },
            )
        };

        CandidateValidationRecord {
            target_legality,
            semantic_equivalence,
            ancilla_zero_state,
        }
    }
}
