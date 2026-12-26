//! The integrated end-to-end compiler pipeline implementation.
//!
//! Connects logical circuit optimization, target basis translation, initial placement,
//! circuit routing, final target-specific translation, final target legality validation,
//! post-routing physical scheduling, and layout-aware semantic verification.

use crate::portable_time::MonotonicInstant as Instant;
use std::collections::BTreeMap;

use thiserror::Error;

use crate::compiler::config::{CompilerConfig, RouterChoice, SchedulerChoice};
use crate::compiler::pass_diagnostic::{
    build_ran_pass_report, build_skipped_pass_report, PassDiagnosticReport, PassVerification,
};
use crate::compiler::result::{
    CompilationReport, CompilationResult, CompilerConfigSummary, LegalityStageReport,
    OptimizationStageReport, PipelineMetricsSummary, PostKakCandidateScore,
    PostRoutingTranslationReport, RoutingStageReport, SchedulingStageReport,
    VerificationStageReport, VerificationStatus,
};
use crate::ir::circuit::Circuit;
use crate::ir::control_flow::{ControlFlowOp, SwitchCaseArm};
use crate::ir::operation::Operation;
use crate::opt::context::PassContext;
use crate::opt::pass::{CompilerPass, PassId};
use crate::optimizer::config::OptimizationLevel;
use crate::optimizer::passes::{
    elide_logical_swaps, KakResynthesisConfig, KakResynthesisPass, KakResynthesisStats,
    OneQubitFusionPass, RotationMergePass,
};
use crate::optimizer::pipeline::{is_unitary_eligible, OptimizerError, OptimizerPipeline};
use crate::optimizer::report::CircuitMetrics;
use crate::routing::greedy::BaselineRouter;
use crate::routing::layout_map::LayoutError;
use crate::routing::pathfinding::RoutingError;
use crate::routing::placement::{
    apply_vf2_post_layout, PlacementError, PlacementStrategy, Vf2PostLayoutConfig,
    DEFAULT_VF2_POST_CALL_LIMIT, DEFAULT_VF2_POST_MAX_TRIALS,
};
use crate::routing::sabre::SabreBidirectionalRouter;
use crate::routing::search::MultiCandidateSearchRunner;
use crate::scheduler::alap::AlapScheduler;
use crate::scheduler::asap::AsapScheduler;
use crate::scheduler::dynamical_decoupling::{
    DdSequence, DynamicalDecouplingPass, DynamicalDecouplingReport,
};
use crate::scheduler::resource_constraints::{
    ResourceConstrainedScheduler, ResourceConstraintManager,
};
use crate::scheduler::validator::ScheduleValidator;
use crate::scheduler::ScheduleError;
use crate::target::connectivity::OperationConnectivity;
use crate::target::direction::DirectionError;
use crate::target::legality::{TargetLegalityError, TargetLegalityValidator};
use crate::target::model::Target;
use crate::target::operation::{PhysicalQubitId, TargetOpId, TargetOperationBuilder};
use crate::translation::direction::TwoQubitDirectionCorrector;
use crate::translation::engine::BasisTranslationEngine;
use crate::translation::TranslationError;
use crate::verification::layout_equivalence::LayoutEquivalenceChecker;
use crate::verification::VerificationError;

/// Structured error produced during end-to-end compilation.
#[derive(Debug, Error)]
pub enum CompilerError {
    /// Input circuit or target model failed structural invariant validation.
    #[error("input validation failed: {0}")]
    InvalidInput(String),

    /// Logical optimization stage failed.
    #[error("logical optimization failed: {source}")]
    Optimization {
        /// Underlying optimizer pipeline error.
        #[source]
        source: Box<OptimizerError>,
        /// Accumulated pass diagnostic reports up to and including the failed pass.
        diagnostics: Vec<PassDiagnosticReport>,
    },

    /// Pre-routing or post-routing basis translation failed.
    #[error("basis translation failed: {0}")]
    BasisTranslation(#[from] TranslationError),

    /// Initial placement failed.
    #[error("initial placement failed: {0}")]
    Placement(#[from] PlacementError),

    /// Circuit routing failed.
    #[error("circuit routing failed: {0}")]
    Routing(#[from] RoutingError),

    /// Layout representation or invariant failure.
    #[error("layout error: {0}")]
    Layout(#[from] LayoutError),

    /// Post-routing two-qubit direction correction failed.
    #[error("post-routing direction correction failed: {0}")]
    DirectionCorrection(#[from] DirectionError),

    /// Final target legality validation failed.
    #[error("final target legality validation failed: {0}")]
    TargetLegality(#[from] TargetLegalityError),

    /// Post-routing physical scheduling failed.
    #[error("post-routing scheduling failed: {0}")]
    Scheduling(#[from] ScheduleError),

    /// Post-routing schedule validation failed against hardware constraints.
    #[error("schedule validation failed: {0}")]
    ScheduleValidation(String),

    /// Layout-aware semantic verification engine failed.
    #[error("semantic verification engine error: {0}")]
    Verification(#[from] VerificationError),

    /// Circuit failed layout-aware unitary equivalence against the logical reference.
    #[error("semantic equivalence verification failed: {reason}")]
    SemanticEquivalenceFailed {
        /// Detailed mismatch reason.
        reason: String,
    },
}

impl From<OptimizerError> for CompilerError {
    fn from(source: OptimizerError) -> Self {
        CompilerError::Optimization {
            source: Box::new(source),
            diagnostics: Vec::new(),
        }
    }
}

impl From<crate::routing::search::RoutingSearchConfigError> for CompilerError {
    fn from(err: crate::routing::search::RoutingSearchConfigError) -> Self {
        CompilerError::Routing(crate::routing::pathfinding::RoutingError::SearchConfig(err))
    }
}

impl CompilerError {
    /// Returns any pass diagnostic reports accumulated before the compilation error occurred.
    pub fn pass_diagnostics(&self) -> &[PassDiagnosticReport] {
        match self {
            CompilerError::Optimization { diagnostics, .. } => diagnostics,
            _ => &[],
        }
    }
}

/// The integrated QCC end-to-end compilation pipeline.
#[derive(Clone, Debug)]
pub struct CompilerPipeline {
    config: CompilerConfig,
}

impl Default for CompilerPipeline {
    fn default() -> Self {
        Self::new(CompilerConfig::default())
    }
}

impl CompilerPipeline {
    /// Creates a new compilation pipeline with the given configuration.
    pub fn new(config: CompilerConfig) -> Self {
        Self { config }
    }

    /// Creates a compilation pipeline for a given optimization level with standard settings.
    pub fn for_level(level: OptimizationLevel) -> Self {
        Self::new(CompilerConfig::for_level(level))
    }

    /// Returns a reference to the active pipeline configuration.
    #[inline]
    pub fn config(&self) -> &CompilerConfig {
        &self.config
    }

    /// Returns a mutable reference to the active pipeline configuration.
    #[inline]
    pub fn config_mut(&mut self) -> &mut CompilerConfig {
        &mut self.config
    }

    /// Compiles a logical [`Circuit`] for a hardware [`Target`].
    ///
    /// Executes the full sequence of compilation stages:
    /// 1. Logical circuit optimization.
    /// 2. Target basis translation into the device's native entangling and single-qubit basis.
    /// 3. Physical placement and routing along coupling edges with layout tracking.
    /// 4. Post-routing direction correction and final target translation.
    /// 5. Final target legality validation.
    /// 6. Optional post-routing physical scheduling (ASAP, ALAP, or resource-constrained).
    /// 7. Layout-aware semantic verification enforcing ADR-0001 strict ancilla zero-state policies.
    pub fn compile(
        &self,
        circuit: &Circuit,
        target: &Target,
    ) -> Result<CompilationResult, CompilerError> {
        let wall_start = Instant::now();

        // --------------------------------------------------------------------
        // 0. Pre-Flight Validation
        // --------------------------------------------------------------------
        circuit
            .validate()
            .map_err(|e| CompilerError::InvalidInput(format!("input circuit invalid: {e}")))?;
        target
            .validate()
            .map_err(|e| CompilerError::InvalidInput(format!("target model invalid: {e}")))?;
        if self.config.threads == Some(0) {
            return Err(CompilerError::InvalidInput(
                "compiler thread count must be >= 1 (or None for auto)".to_string(),
            ));
        }
        if self.config.post_kak_top_k == 0 {
            return Err(CompilerError::InvalidInput(
                "post_kak_top_k must be >= 1".to_string(),
            ));
        }

        let num_logical = circuit.num_qubits();
        let num_physical = target.num_qubits();

        if num_physical < num_logical {
            return Err(CompilerError::Routing(RoutingError::InsufficientCapacity {
                required: num_logical,
                capacity: num_physical,
            }));
        }

        if circuit.contains_control_flow() {
            return self.compile_dynamic(circuit, target, wall_start);
        }

        let initial_gate_count = circuit.num_operations();
        let initial_depth = CircuitMetrics::compute(circuit).circuit_depth;
        let original_swaps = count_circuit_swaps(circuit);

        // --------------------------------------------------------------------
        // 1. Logical Circuit Optimization
        // --------------------------------------------------------------------
        let mut opt_context =
            PassContext::new().with_debug_verification(self.config.optimization.verify_graph);
        let (mut opt_circuit, opt_report) = if self.config.optimization.level
            == OptimizationLevel::O0
        {
            if self.config.diagnostics.enabled {
                let mut opt_cfg = self.config.optimization.clone();
                opt_cfg.diagnostics = self.config.diagnostics.clone();
                let opt_pipeline = OptimizerPipeline::new(opt_cfg);
                let mut opt_c = circuit.clone();
                let report = match opt_pipeline.optimize_with_context(&mut opt_c, &mut opt_context)
                {
                    Ok(rep) => rep,
                    Err(e) => {
                        return Err(CompilerError::Optimization {
                            source: Box::new(e),
                            diagnostics: opt_context.diagnostic_reports().to_vec(),
                        });
                    }
                };
                (opt_c, Some(report))
            } else {
                (circuit.clone(), None)
            }
        } else {
            let mut opt_cfg = self.config.optimization.clone();
            if self.config.diagnostics.enabled {
                opt_cfg.diagnostics = self.config.diagnostics.clone();
            }
            let opt_pipeline = OptimizerPipeline::new(opt_cfg);
            let mut opt_c = circuit.clone();
            let report = match opt_pipeline.optimize_with_context(&mut opt_c, &mut opt_context) {
                Ok(rep) => rep,
                Err(e) => {
                    return Err(CompilerError::Optimization {
                        source: Box::new(e),
                        diagnostics: opt_context.diagnostic_reports().to_vec(),
                    });
                }
            };
            (opt_c, Some(report))
        };

        if self.config.verify_each_stage {
            opt_circuit.validate().map_err(|e| {
                CompilerError::InvalidInput(format!("graph invalid after optimization: {e}"))
            })?;
        }

        let optimized_gate_count = opt_circuit.num_operations();

        // --------------------------------------------------------------------
        // 1.25 Opt-In Causal-Cone MCMR Active Qubit Reuse (ADR-0012, V4-S05.P113)
        // --------------------------------------------------------------------
        let mcmr_reuse_stats = if self.config.mcmr_reuse {
            let rep = crate::optimizer::passes::McmrQubitReusePass::new()
                .run(&mut opt_circuit)
                .map_err(|reason| CompilerError::Optimization {
                    source: Box::new(OptimizerError::PassExecution {
                        pass_id: PassId::new("mcmr_reuse"),
                        reason,
                    }),
                    diagnostics: opt_context.diagnostic_reports().to_vec(),
                })?;
            Some(rep.stats)
        } else {
            None
        };
        let num_logical = opt_circuit.num_qubits();

        // --------------------------------------------------------------------
        // 1.5 Logical SWAP Elision (ADR-0006)
        // --------------------------------------------------------------------
        let elision_start = if self.config.diagnostics.enabled {
            Some(Instant::now())
        } else {
            None
        };

        let (circuit_for_basis_trans, elided_permutation, elision_diag) = if self.config.elide_swaps
        {
            let (elided_c, perm) = elide_logical_swaps(&opt_circuit).map_err(|e| {
                CompilerError::InvalidInput(format!("logical SWAP elision failed: {e}"))
            })?;
            let swaps_elided = perm.swaps_elided();
            let duration_ms = elision_start.map(|s| s.elapsed().as_secs_f64() * 1000.0);

            let diag = if self.config.diagnostics.enabled {
                if swaps_elided > 0 {
                    let mut pass_config = BTreeMap::new();
                    pass_config.insert("elide_swaps".to_string(), serde_json::json!(true));
                    pass_config.insert("swaps_elided".to_string(), serde_json::json!(swaps_elided));
                    Some(build_ran_pass_report(
                        "logical_swap_elision",
                        "Logical SWAP Elision",
                        0,
                        pass_config,
                        &opt_circuit,
                        &elided_c,
                        duration_ms,
                        vec!["wire_layout".to_string()],
                        PassVerification::not_run(),
                        &self.config.diagnostics,
                    ))
                } else {
                    let mut pass_config = BTreeMap::new();
                    pass_config.insert("elide_swaps".to_string(), serde_json::json!(true));
                    pass_config.insert("swaps_elided".to_string(), serde_json::json!(0));
                    Some(build_skipped_pass_report(
                        "logical_swap_elision",
                        "Logical SWAP Elision",
                        0,
                        pass_config,
                        Some(&opt_circuit),
                        &self.config.diagnostics,
                    ))
                }
            } else {
                None
            };
            (elided_c, Some(perm), diag)
        } else {
            (opt_circuit, None, None)
        };

        // --------------------------------------------------------------------
        // 2. Target Basis Translation (Pre-Routing)
        // --------------------------------------------------------------------
        // Translate high-level and unsupported operations into the target's native
        // routing basis (e.g. CX or CZ + native 1Q rotations) with relaxed all-to-all connectivity.
        // Preserve atomic Z-diagonal 2Q gates (`cp`, `crz`, `rzz`) through routing when Stage 4
        // final lowering is enabled so SABRE sees 1 atomic `CommuteAxis::Z` gate instead of 2 CXs.
        let preserve_z_diag = self.config.translation.enable_final_lowering;
        let routing_target = make_routing_basis_target(target, preserve_z_diag);
        let basis_engine = BasisTranslationEngine::new(routing_target)
            .with_max_depth(self.config.translation.max_depth)
            .with_verify_equivalence(self.config.translation.verify_local_equivalence);

        let (mut translated_circuit, basis_report) =
            basis_engine.translate_circuit(&circuit_for_basis_trans)?;
        cleanup_consecutive_rotations(&mut translated_circuit)?;

        if self.config.verify_each_stage {
            translated_circuit.validate().map_err(|e| {
                CompilerError::InvalidInput(format!("graph invalid after basis translation: {e}"))
            })?;
        }

        let translated_gate_count = translated_circuit.num_operations();

        // --------------------------------------------------------------------
        // 3. Placement & Circuit Routing
        // --------------------------------------------------------------------
        let initial_layout_input = self.config.explicit_initial_layout.clone();
        let routing_target = make_routing_connectivity_target(
            target,
            self.config.translation.enable_direction_correction,
            preserve_z_diag,
        );

        let effective_placement_strategy = if self.config.use_vf2_layout {
            PlacementStrategy::Vf2 {
                call_limit: self.config.vf2_call_limit,
            }
        } else {
            self.config.placement_strategy
        };

        let auto_cal_active =
            self.config.auto_calibration_aware && target.has_non_uniform_calibration_error();
        let auto_cal_sabre = auto_cal_active && target.has_usable_2q_calibration_edges();

        let mut precomputed_lowered: Option<LoweredCandidate> = None;
        let (routed_circuit, mut circuit_layout, routing_report) = if has_mid_circuit_non_unitary(
            &translated_circuit,
        ) {
            // Straight-line circuits with mid-circuit Measure/Reset (no ControlFlow) fall back
            // cleanly to single-pass forward SABRE so O1–O3 succeed without reverse traversal.
            // Direct `SabreBidirectionalRouter` calls with `refinement_rounds > 1` stay fail-closed.
            let mut cfg = match &self.config.router {
                RouterChoice::Sabre(sabre_config) => sabre_config.clone(),
                RouterChoice::MultiCandidate(search_config) => {
                    search_config.baseline_sabre_config()
                }
                RouterChoice::Baseline(_) => crate::routing::SabreRouterConfig::default(),
            };
            cfg.placement_strategy = effective_placement_strategy;
            cfg.threads = self.config.threads;
            cfg.refinement_rounds = 1;
            cfg.internal_trials = 1;
            cfg.verify_equivalence = false;
            if auto_cal_sabre {
                cfg.fidelity_aware = true;
            }
            let router = SabreBidirectionalRouter::with_config(cfg);
            let (routed, rep) =
                router.route_circuit(&translated_circuit, &routing_target, initial_layout_input)?;
            let stage_rep = RoutingStageReport {
                router_name: "SabreBidirectionalRouter [ForwardOnlyMidCircuit]".to_string(),
                placement_strategy: format!("{effective_placement_strategy:?}"),
                swaps_inserted: rep.swaps_inserted,
                original_operations: rep.original_operations,
                routed_operations: rep.routed_operations,
                metrics: rep.metrics,
                post_kak_candidates: Vec::new(),
            };
            (routed, rep.layout, stage_rep)
        } else {
            match &self.config.router {
                RouterChoice::Sabre(sabre_config) => {
                    let mut cfg = sabre_config.clone();
                    cfg.placement_strategy = effective_placement_strategy;
                    cfg.threads = self.config.threads;
                    if auto_cal_sabre {
                        cfg.fidelity_aware = true;
                    }
                    let router = SabreBidirectionalRouter::with_config(cfg);
                    let (routed, rep) = router.route_circuit(
                        &translated_circuit,
                        &routing_target,
                        initial_layout_input,
                    )?;

                    let stage_rep = RoutingStageReport {
                        router_name: "SabreBidirectionalRouter".to_string(),
                        placement_strategy: format!("{effective_placement_strategy:?}"),
                        swaps_inserted: rep.swaps_inserted,
                        original_operations: rep.original_operations,
                        routed_operations: rep.routed_operations,
                        metrics: rep.metrics,
                        post_kak_candidates: Vec::new(),
                    };

                    (routed, rep.layout, stage_rep)
                }
                RouterChoice::Baseline(baseline_config) => {
                    let mut cfg = baseline_config.clone();
                    cfg.placement_strategy = self.config.placement_strategy;
                    let router = BaselineRouter::with_config(cfg);
                    let (routed, rep) = router.route_circuit(
                        &translated_circuit,
                        &routing_target,
                        initial_layout_input,
                    )?;

                    let stage_rep = RoutingStageReport {
                        router_name: "BaselineRouter".to_string(),
                        placement_strategy: format!("{:?}", self.config.placement_strategy),
                        swaps_inserted: rep.swaps_inserted,
                        original_operations: rep.original_operations,
                        routed_operations: rep.routed_operations,
                        metrics: rep.metrics,
                        post_kak_candidates: Vec::new(),
                    };

                    (routed, rep.layout, stage_rep)
                }
                RouterChoice::MultiCandidate(search_config) => {
                    // Phase 74: Validate search configuration against target
                    search_config.validate_with_target(target)?;

                    if search_config.is_single_candidate() {
                        // Single-candidate fast path: 100% backward compatible with baseline SABRE
                        let mut cfg = search_config.baseline_sabre_config();
                        cfg.placement_strategy = effective_placement_strategy;
                        if self.config.threads.is_some() {
                            cfg.threads = self.config.threads;
                        }
                        if search_config.objective.requires_calibration() || auto_cal_sabre {
                            cfg.fidelity_aware = true;
                        }
                        let router = SabreBidirectionalRouter::with_config(cfg);
                        let (routed, rep) = router.route_circuit(
                            &translated_circuit,
                            &routing_target,
                            initial_layout_input,
                        )?;

                        let stage_rep = RoutingStageReport {
                            router_name: "SabreBidirectionalRouter [MultiCandidate Baseline]"
                                .to_string(),
                            placement_strategy: format!("{effective_placement_strategy:?}"),
                            swaps_inserted: rep.swaps_inserted,
                            original_operations: rep.original_operations,
                            routed_operations: rep.routed_operations,
                            metrics: rep.metrics,
                            post_kak_candidates: Vec::new(),
                        };

                        (routed, rep.layout, stage_rep)
                    } else {
                        // Phase 75: Multi-candidate generation engine
                        let owned_search_cfg;
                        let effective_search_cfg = {
                            let need_threads = self
                                .config
                                .threads
                                .is_some_and(|t| search_config.threads != Some(t));
                            let need_cal_obj = auto_cal_sabre
                                && !search_config.objective.requires_calibration()
                                && search_config.objective
                                    == crate::routing::search::RoutingObjective::minimize_swaps();
                            if need_threads || need_cal_obj {
                                let mut c = (**search_config).clone();
                                if let Some(t) = self.config.threads {
                                    c.threads = Some(t);
                                }
                                if need_cal_obj {
                                    c.objective =
                                        crate::routing::search::RoutingObjective::maximize_fidelity(
                                        );
                                }
                                owned_search_cfg = c;
                                &owned_search_cfg
                            } else {
                                search_config
                            }
                        };
                        let runner = MultiCandidateSearchRunner::new(
                            &translated_circuit,
                            &routing_target,
                            effective_search_cfg,
                        );
                        let execution_report = if self.config.optimization.level
                            == OptimizationLevel::O2
                            || self.config.optimization.level == OptimizationLevel::O3
                            || (initial_layout_input.is_none()
                                && matches!(
                                    effective_placement_strategy,
                                    PlacementStrategy::Vf2 { .. }
                                )
                                && matches!(
                                    effective_search_cfg.layout_strategy,
                                    crate::routing::search::LayoutStrategy::Single(
                                        PlacementStrategy::Weighted
                                    ) | crate::routing::search::LayoutStrategy::Diversified
                                )) {
                            // Always propagate `depth_aware_tiebreak = true` on O2/O3 across ALL
                            // multi-candidate descriptors (both VF2 and non-VF2), anchor Candidate 0
                            // with VF2 (when applicable) and B=1's `internal_trials = 8` budget, and
                            // keep Candidates 1.. at `internal_trials = 1` to avoid naive 4x8=32x cost.
                            let mut descriptors = effective_search_cfg
                                .derive_candidate_descriptors(&routing_target)
                                .map_err(|e| {
                                    CompilerError::Routing(RoutingError::SearchConfig(e))
                                })?;
                            let anchor_vf2 = initial_layout_input.is_none()
                                && matches!(
                                    effective_placement_strategy,
                                    PlacementStrategy::Vf2 { .. }
                                )
                                && matches!(
                                    effective_search_cfg.layout_strategy,
                                    crate::routing::search::LayoutStrategy::Single(
                                        PlacementStrategy::Weighted
                                    ) | crate::routing::search::LayoutStrategy::Diversified
                                );
                            if anchor_vf2 {
                                if let Some(c0) = descriptors.first_mut() {
                                    c0.config.placement_strategy = effective_placement_strategy;
                                    c0.identity.placement_strategy = effective_placement_strategy;
                                }
                            }
                            if self.config.optimization.level == OptimizationLevel::O2
                                || self.config.optimization.level == OptimizationLevel::O3
                            {
                                for (idx, d) in descriptors.iter_mut().enumerate() {
                                    d.config.depth_aware_tiebreak = true;
                                    if idx == 0 && d.config.internal_trials < 8 {
                                        d.config.internal_trials = 8;
                                    }
                                }
                            }
                            runner.run_with_descriptors(descriptors).map_err(|e| {
                                CompilerError::Routing(RoutingError::TargetLegality(e.to_string()))
                            })?
                        } else {
                            runner.run().map_err(|e| {
                                CompilerError::Routing(RoutingError::TargetLegality(e.to_string()))
                            })?
                        };

                        let want_post_kak = (self.config.score_after_kak
                            || effective_search_cfg.score_after_kak)
                            && self.config.kak_resynthesis;

                        if want_post_kak {
                            let top_k = if self.config.score_after_kak {
                                self.config.post_kak_top_k
                            } else {
                                effective_search_cfg.post_kak_top_k
                            };

                            let eligible_ids: Vec<String> = execution_report
                                .ranking
                                .as_ref()
                                .map(|r| {
                                    r.candidates
                                        .iter()
                                        .filter(|c| c.eligibility.is_eligible())
                                        .map(|c| c.candidate_id.clone())
                                        .collect()
                                })
                                .unwrap_or_default();

                            let mut work: Vec<PostKakWorkItem> = Vec::new();
                            let mut selected_ids: Vec<(usize, String)> = eligible_ids
                                .iter()
                                .take(top_k)
                                .enumerate()
                                .map(|(r, id)| (r, id.clone()))
                                .collect();
                            // Ensure the baseline Candidate 0 is always evaluated post-KAK when
                            // eligible so B=4+skak never drops B=1's winning route before KAK.
                            if let Some((base_rank, base_id)) =
                                eligible_ids.iter().enumerate().find(|(_, id)| {
                                    execution_report.candidates.iter().any(|c| {
                                        c.descriptor.identity.id == **id && c.descriptor.is_baseline
                                    })
                                })
                            {
                                if base_rank >= top_k {
                                    selected_ids.push((base_rank, base_id.clone()));
                                }
                            }
                            for (pre_rank, cid) in selected_ids {
                                if let Some(rec) = execution_report
                                    .candidates
                                    .iter()
                                    .find(|c| c.descriptor.identity.id == cid)
                                {
                                    if let crate::routing::search::CandidateExecutionStatus::Success {
                                    routed_circuit,
                                    report,
                                } = &rec.status
                                {
                                    work.push(PostKakWorkItem {
                                        pre_rank,
                                        candidate_id: cid,
                                        circuit: (**routed_circuit).clone(),
                                        layout: report.layout.clone(),
                                        placement_strategy: format!(
                                            "{:?}",
                                            rec.descriptor.identity.placement_strategy
                                        ),
                                        swaps_inserted: report.swaps_inserted,
                                        original_operations: report.original_operations,
                                        routed_operations: report.routed_operations,
                                        metrics: report.metrics.clone(),
                                    });
                                }
                                }
                            }

                            if work.is_empty() {
                                return Err(CompilerError::Routing(RoutingError::TargetLegality(
                                    "no eligible candidates available for post-KAK scoring"
                                        .to_string(),
                                )));
                            }

                            let total_2q_ops = translated_circuit
                                .graph
                                .nodes()
                                .filter(|n| {
                                    matches!(
                                        &n.operation,
                                        Operation::Gate { qubits, .. } if qubits.len() == 2
                                    )
                                })
                                .count();
                            let diag_enabled = self.config.diagnostics.enabled;
                            let evaluated_results: Vec<Result<LoweredCandidate, CompilerError>> = {
                                #[cfg(feature = "parallel")]
                                let use_parallel = work.len() >= 2
                                    && self.config.threads != Some(1)
                                    && (target.num_qubits() >= 12 || total_2q_ops >= 32);
                                #[cfg(not(feature = "parallel"))]
                                let _ = total_2q_ops;

                                #[cfg(feature = "parallel")]
                                if use_parallel {
                                    use rayon::prelude::*;
                                    let circuits: Vec<Circuit> =
                                        work.iter().map(|w| w.circuit.clone()).collect();
                                    crate::routing::parallel::run_in_thread_pool(
                                        self.config.threads,
                                        || {
                                            circuits
                                                .into_par_iter()
                                                .map(|c| {
                                                    self.lower_and_resynthesize_candidate(
                                                        c,
                                                        target,
                                                        diag_enabled,
                                                        opt_context.diagnostic_reports(),
                                                    )
                                                })
                                                .collect()
                                        },
                                    )
                                } else {
                                    work.iter()
                                        .map(|w| {
                                            self.lower_and_resynthesize_candidate(
                                                w.circuit.clone(),
                                                target,
                                                diag_enabled,
                                                opt_context.diagnostic_reports(),
                                            )
                                        })
                                        .collect()
                                }

                                #[cfg(not(feature = "parallel"))]
                                {
                                    work.iter()
                                        .map(|w| {
                                            self.lower_and_resynthesize_candidate(
                                                w.circuit.clone(),
                                                target,
                                                diag_enabled,
                                                opt_context.diagnostic_reports(),
                                            )
                                        })
                                        .collect()
                                }
                            };

                            let mut lowered_vec: Vec<LoweredCandidate> =
                                Vec::with_capacity(evaluated_results.len());
                            for res in evaluated_results {
                                lowered_vec.push(res?);
                            }

                            // Select strictly best target-legal candidate by lexicographic
                            // (post_kak_2q_count, post_kak_depth, post_kak_total_gates, pre_kak_rank_index).
                            let winner_idx = lowered_vec
                                .iter()
                                .enumerate()
                                .filter(|(_, l)| l.legality_report.is_valid())
                                .min_by_key(|(idx, l)| {
                                    (
                                        l.post_kak_2q_count,
                                        l.post_kak_depth,
                                        l.post_kak_total_gates,
                                        work[*idx].pre_rank,
                                    )
                                })
                                .map(|(idx, _)| idx)
                                .unwrap_or(0);

                            let mut post_kak_candidates = Vec::with_capacity(work.len());
                            for (idx, w) in work.iter().enumerate() {
                                let l = &lowered_vec[idx];
                                post_kak_candidates.push(PostKakCandidateScore {
                                    candidate_id: w.candidate_id.clone(),
                                    pre_kak_rank_index: w.pre_rank,
                                    is_legal: l.legality_report.is_valid(),
                                    post_kak_2q_count: l.post_kak_2q_count,
                                    post_kak_depth: l.post_kak_depth,
                                    post_kak_total_gates: l.post_kak_total_gates,
                                    selected: idx == winner_idx,
                                });
                            }

                            let winning_meta = work.swap_remove(winner_idx);
                            let winning_lowered = lowered_vec.swap_remove(winner_idx);

                            let stage_rep = RoutingStageReport {
                                router_name: format!(
                                    "SabreBidirectionalRouter [MultiCandidate PostKAK: {}]",
                                    winning_meta.candidate_id
                                ),
                                placement_strategy: winning_meta.placement_strategy,
                                swaps_inserted: winning_meta.swaps_inserted,
                                original_operations: winning_meta.original_operations,
                                routed_operations: winning_meta.routed_operations,
                                metrics: winning_meta.metrics,
                                post_kak_candidates,
                            };

                            precomputed_lowered = Some(winning_lowered);
                            (winning_meta.circuit, winning_meta.layout, stage_rep)
                        } else {
                            let selection = execution_report
                                .select_provisional_candidate()
                                .map_err(|e| {
                                    CompilerError::Routing(RoutingError::TargetLegality(
                                        e.to_string(),
                                    ))
                                })?;

                            let stage_rep = RoutingStageReport {
                                router_name: format!(
                                    "SabreBidirectionalRouter [MultiCandidate Provisional: {}]",
                                    selection.candidate_id
                                ),
                                placement_strategy: format!(
                                    "{:?}",
                                    selection.descriptor.identity.placement_strategy
                                ),
                                swaps_inserted: selection.sabre_report.swaps_inserted,
                                original_operations: selection.sabre_report.original_operations,
                                routed_operations: selection.sabre_report.routed_operations,
                                metrics: selection.sabre_report.metrics.clone(),
                                post_kak_candidates: Vec::new(),
                            };

                            (
                                selection.routed_circuit.clone(),
                                selection.sabre_report.layout.clone(),
                                stage_rep,
                            )
                        }
                    }
                }
            }
        };

        if let Some(ref elided_perm) = elided_permutation {
            if !elided_perm.is_identity() {
                circuit_layout = elided_perm.compose_with_circuit_layout(&circuit_layout)?;
            }
        }

        if self.config.verify_each_stage {
            routed_circuit.validate().map_err(|e| {
                CompilerError::InvalidInput(format!("graph invalid after routing: {e}"))
            })?;
        }

        let routed_gate_count = routed_circuit.num_operations();

        // --------------------------------------------------------------------
        // 4. Final Target-Specific Translation (Post-Routing) & 4.5 KAK
        // --------------------------------------------------------------------
        // When `--score-after-kak` already ran Stages 4 & 4.5 for the winning candidate,
        // consume its lowered physical circuit directly (zero duplicate work).
        let (
            mut final_phys_circuit,
            directions_examined,
            directions_corrected,
            post_trans_report,
            kak_diag,
        ) = if let Some(lowered) = precomputed_lowered {
            let diag = if self.config.diagnostics.enabled {
                let mut pass_config = BTreeMap::new();
                pass_config.insert("kak_resynthesis".to_string(), serde_json::json!(true));
                pass_config.insert("score_after_kak".to_string(), serde_json::json!(true));
                if let Some(stats) = lowered.kak_stats.as_ref() {
                    pass_config.insert(
                        "blocks_examined".to_string(),
                        serde_json::json!(stats.blocks_examined),
                    );
                    pass_config.insert(
                        "blocks_resynthesized".to_string(),
                        serde_json::json!(stats.blocks_resynthesized),
                    );
                    pass_config.insert("cx_before".to_string(), serde_json::json!(stats.cx_before));
                    pass_config.insert("cx_after".to_string(), serde_json::json!(stats.cx_after));
                }
                let before_ref = lowered
                    .circuit_before_kak
                    .as_ref()
                    .expect("captured when diagnostics enabled");
                Some(build_ran_pass_report(
                    "kak_resynthesis",
                    "KAK Two-Qubit Block Resynthesis",
                    0,
                    pass_config,
                    before_ref,
                    &lowered.circuit,
                    lowered.kak_duration_ms,
                    vec![],
                    PassVerification::not_run(),
                    &self.config.diagnostics,
                ))
            } else {
                None
            };
            (
                lowered.circuit,
                lowered.directions_examined,
                lowered.directions_corrected,
                lowered.post_trans_report,
                diag,
            )
        } else {
            let mut phys = routed_circuit;
            let (dir_exam, dir_corr, post_rep) =
                lower_and_correct_stage4(&mut phys, target, &self.config.translation)?;
            cleanup_consecutive_rotations(&mut phys)?;

            if self.config.verify_each_stage {
                phys.validate().map_err(|e| {
                    CompilerError::InvalidInput(format!(
                        "graph invalid after post-routing translation: {e}"
                    ))
                })?;
            }

            // 4.5 Post-Routing KAK Two-Qubit Block Consolidation (ADR-0007)
            let diag = if self.config.kak_resynthesis {
                let kak_start = if self.config.diagnostics.enabled {
                    Some(Instant::now())
                } else {
                    None
                };
                let circuit_before_kak = if self.config.diagnostics.enabled {
                    Some(phys.clone())
                } else {
                    None
                };

                let kak_cfg = KakResynthesisConfig {
                    symbol_env: self.config.optimization.symbol_env.clone(),
                    ..Default::default()
                };
                let kak_stats = KakResynthesisPass::with_config(kak_cfg)
                    .run(&mut phys, target)
                    .map_err(|reason| CompilerError::Optimization {
                        source: Box::new(OptimizerError::PassExecution {
                            pass_id: PassId::new("kak_resynthesis"),
                            reason,
                        }),
                        diagnostics: opt_context.diagnostic_reports().to_vec(),
                    })?;

                cleanup_native_single_qubit_chains(
                    &mut phys,
                    target,
                    &self.config.optimization.symbol_env,
                )?;
                cleanup_consecutive_rotations(&mut phys)?;

                if self.config.verify_each_stage {
                    phys.validate().map_err(|e| {
                        CompilerError::InvalidInput(format!(
                            "graph invalid after Stage 4.5 KAK resynthesis: {e}"
                        ))
                    })?;
                }

                let duration_ms = kak_start.map(|s| s.elapsed().as_secs_f64() * 1000.0);
                if self.config.diagnostics.enabled {
                    let mut pass_config = BTreeMap::new();
                    pass_config.insert("kak_resynthesis".to_string(), serde_json::json!(true));
                    pass_config.insert(
                        "blocks_examined".to_string(),
                        serde_json::json!(kak_stats.blocks_examined),
                    );
                    pass_config.insert(
                        "blocks_resynthesized".to_string(),
                        serde_json::json!(kak_stats.blocks_resynthesized),
                    );
                    pass_config.insert(
                        "cx_before".to_string(),
                        serde_json::json!(kak_stats.cx_before),
                    );
                    pass_config.insert(
                        "cx_after".to_string(),
                        serde_json::json!(kak_stats.cx_after),
                    );
                    let before_ref = circuit_before_kak
                        .as_ref()
                        .expect("captured when diagnostics enabled");
                    Some(build_ran_pass_report(
                        "kak_resynthesis",
                        "KAK Two-Qubit Block Resynthesis",
                        0,
                        pass_config,
                        before_ref,
                        &phys,
                        duration_ms,
                        vec![],
                        PassVerification::not_run(),
                        &self.config.diagnostics,
                    ))
                } else {
                    None
                }
            } else if self.config.diagnostics.enabled {
                let mut pass_config = BTreeMap::new();
                pass_config.insert("kak_resynthesis".to_string(), serde_json::json!(false));
                Some(build_skipped_pass_report(
                    "kak_resynthesis",
                    "KAK Two-Qubit Block Resynthesis",
                    0,
                    pass_config,
                    Some(&phys),
                    &self.config.diagnostics,
                ))
            } else {
                None
            };

            normalize_terminal_measure_order(&mut phys)?;

            (phys, dir_exam, dir_corr, post_rep, diag)
        };

        // --------------------------------------------------------------------
        // 4.6 Post-Routing VF2PostLayout Physical Subgraph Remapping (V4-S01.P088 / v1.1-S4)
        // --------------------------------------------------------------------
        let has_control_flow = final_phys_circuit
            .graph
            .nodes()
            .any(|n| matches!(n.operation, Operation::ControlFlow { .. }));
        let run_vf2_post = self.config.vf2_post_layout || (auto_cal_active && !has_control_flow);
        let vf2_post_diag = if run_vf2_post {
            let vf2_start = if self.config.diagnostics.enabled {
                Some(Instant::now())
            } else {
                None
            };
            let circuit_before_vf2 = if self.config.diagnostics.enabled {
                Some(final_phys_circuit.clone())
            } else {
                None
            };

            let vf2_post_cfg = Vf2PostLayoutConfig {
                call_limit: self.config.vf2_call_limit.min(DEFAULT_VF2_POST_CALL_LIMIT),
                max_trials: DEFAULT_VF2_POST_MAX_TRIALS,
                strict_direction: true,
                prefer_lower_index_when_uncalibrated: false,
            };
            let vf2_rep = apply_vf2_post_layout(
                &mut final_phys_circuit,
                &mut circuit_layout,
                target,
                &vf2_post_cfg,
            )?;

            if self.config.verify_each_stage {
                final_phys_circuit.validate().map_err(|e| {
                    CompilerError::InvalidInput(format!(
                        "graph invalid after Stage 4.6 VF2PostLayout: {e}"
                    ))
                })?;
            }

            let duration_ms = vf2_start.map(|s| s.elapsed().as_secs_f64() * 1000.0);
            if self.config.diagnostics.enabled {
                let mut pass_config = BTreeMap::new();
                pass_config.insert("vf2_post_layout".to_string(), serde_json::json!(true));
                pass_config.insert("remapped".to_string(), serde_json::json!(vf2_rep.remapped));
                pass_config.insert(
                    "candidates_evaluated".to_string(),
                    serde_json::json!(vf2_rep.candidates_evaluated),
                );
                pass_config.insert(
                    "calls_used".to_string(),
                    serde_json::json!(vf2_rep.calls_used),
                );
                pass_config.insert(
                    "exhausted_limit".to_string(),
                    serde_json::json!(vf2_rep.exhausted_limit),
                );
                let before_ref = circuit_before_vf2
                    .as_ref()
                    .expect("captured when diagnostics enabled");
                Some(build_ran_pass_report(
                    "vf2_post_layout",
                    "VF2 Post-Routing Subgraph Remapping",
                    0,
                    pass_config,
                    before_ref,
                    &final_phys_circuit,
                    duration_ms,
                    vec![],
                    PassVerification::not_run(),
                    &self.config.diagnostics,
                ))
            } else {
                None
            }
        } else if self.config.diagnostics.enabled {
            let mut pass_config = BTreeMap::new();
            pass_config.insert("vf2_post_layout".to_string(), serde_json::json!(false));
            Some(build_skipped_pass_report(
                "vf2_post_layout",
                "VF2 Post-Routing Subgraph Remapping",
                0,
                pass_config,
                Some(&final_phys_circuit),
                &self.config.diagnostics,
            ))
        } else {
            None
        };

        let post_routing_report = PostRoutingTranslationReport {
            directions_examined,
            directions_corrected,
            lowered_operations: post_trans_report
                .as_ref()
                .map(|r| r.operations_decomposed)
                .unwrap_or(0),
        };

        let final_gate_count = final_phys_circuit.num_operations();
        let final_depth = CircuitMetrics::compute(&final_phys_circuit).circuit_depth;

        // --------------------------------------------------------------------
        // 5. Final Target Legality Validation
        // --------------------------------------------------------------------
        // Validate the final physical circuit against the selected target.
        // Fail closed immediately if any physical gate, operand tuple, or parameter violates hardware constraints.
        let legality_validator = TargetLegalityValidator::new(target.clone());
        let legality_report = legality_validator.validate_circuit(&final_phys_circuit)?;

        if self.config.validate_target_legality && !legality_report.is_valid() {
            let details = legality_report.summary();
            return Err(CompilerError::TargetLegality(
                TargetLegalityError::ValidationFailed {
                    circuit: final_phys_circuit.name.clone(),
                    target: target.name.clone(),
                    violation_count: legality_report.violations.len(),
                    details,
                    violations: legality_report.violations,
                },
            ));
        }

        // --------------------------------------------------------------------
        // 6. Post-Routing Scheduling
        // --------------------------------------------------------------------
        // Operates strictly and exclusively on the final routed, translated physical DAG.
        let (schedule, schedule_output, timeline, scheduling_report) = match &self.config.scheduler
        {
            SchedulerChoice::Disabled => (None, None, None, None),
            SchedulerChoice::Asap(sched_cfg) => {
                let scheduler = AsapScheduler::with_config(sched_cfg.clone());
                let sched = scheduler.schedule(&final_phys_circuit, target)?;

                let val_rep =
                    ScheduleValidator::new().validate(&sched, &final_phys_circuit, target);
                if !val_rep.is_valid() {
                    return Err(CompilerError::ScheduleValidation(val_rep.summary()));
                }

                let out = sched.to_output(Some(target));
                let tl = sched.generate_timeline();
                let rep = SchedulingStageReport {
                    scheduler_name: "AsapScheduler".to_string(),
                    makespan_ns: sched.makespan,
                    total_scheduled_operations: sched.operations.len(),
                    critical_path_operations: out.summary.critical_path_operations.len(),
                    peak_concurrency: out.summary.peak_concurrency,
                    dd_report: None,
                };

                (Some(sched), Some(out), Some(tl), Some(rep))
            }
            SchedulerChoice::Alap(sched_cfg, policy) => {
                let scheduler = AlapScheduler::new()
                    .with_config(sched_cfg.clone())
                    .with_policy(*policy);
                let sched = scheduler.schedule(&final_phys_circuit, target)?;

                let val_rep =
                    ScheduleValidator::new().validate(&sched, &final_phys_circuit, target);
                if !val_rep.is_valid() {
                    return Err(CompilerError::ScheduleValidation(val_rep.summary()));
                }

                let out = sched.to_output(Some(target));
                let tl = sched.generate_timeline();
                let rep = SchedulingStageReport {
                    scheduler_name: "AlapScheduler".to_string(),
                    makespan_ns: sched.makespan,
                    total_scheduled_operations: sched.operations.len(),
                    critical_path_operations: out.summary.critical_path_operations.len(),
                    peak_concurrency: out.summary.peak_concurrency,
                    dd_report: None,
                };

                (Some(sched), Some(out), Some(tl), Some(rep))
            }
            SchedulerChoice::ResourceConstrained => {
                let mgr = ResourceConstraintManager::from_target(target)?;
                let scheduler = ResourceConstrainedScheduler::new(mgr);
                let res = scheduler.schedule(&final_phys_circuit, target)?;

                let val_rep =
                    ScheduleValidator::new().validate(&res.schedule, &final_phys_circuit, target);
                if !val_rep.is_valid() {
                    return Err(CompilerError::ScheduleValidation(val_rep.summary()));
                }

                let out = res.schedule.to_output(Some(target));
                let tl = res.schedule.generate_timeline();
                let rep = SchedulingStageReport {
                    scheduler_name: "ResourceConstrainedScheduler".to_string(),
                    makespan_ns: res.schedule.makespan,
                    total_scheduled_operations: res.schedule.operations.len(),
                    critical_path_operations: out.summary.critical_path_operations.len(),
                    peak_concurrency: out.summary.peak_concurrency,
                    dd_report: None,
                };

                (Some(res.schedule), Some(out), Some(tl), Some(rep))
            }
        };

        // --------------------------------------------------------------------
        // 6.5 Scheduled Idle-Window Dynamical Decoupling (V4-S03.P102)
        // --------------------------------------------------------------------
        let mut schedule = schedule;
        let mut schedule_output = schedule_output;
        let mut timeline = timeline;
        let mut scheduling_report = scheduling_report;
        let mut legality_report = legality_report;
        let mut final_gate_count = final_gate_count;
        let mut final_depth = final_depth;
        let dd_report: Option<DynamicalDecouplingReport> = if let Some(dd_cfg) =
            &self.config.dd_config
        {
            if dd_cfg.sequence == DdSequence::None {
                Some(DynamicalDecouplingReport::skipped(
                    DdSequence::None,
                    "dynamical decoupling disabled (sequence=none)",
                ))
            } else if let Some(current_sched) = schedule.as_ref() {
                let dd_res = DynamicalDecouplingPass::new(dd_cfg.clone()).run(
                    &final_phys_circuit,
                    current_sched,
                    target,
                )?;
                if dd_res.report.dd_pulses_inserted > 0 {
                    final_phys_circuit = dd_res.circuit;
                    final_gate_count = final_phys_circuit.num_operations();
                    final_depth = CircuitMetrics::compute(&final_phys_circuit).circuit_depth;

                    // Re-verify target legality strictly after splicing DD pulses.
                    legality_report = legality_validator.validate_circuit(&final_phys_circuit)?;
                    if self.config.validate_target_legality && !legality_report.is_valid() {
                        let details = legality_report.summary();
                        return Err(CompilerError::TargetLegality(
                            TargetLegalityError::ValidationFailed {
                                circuit: final_phys_circuit.name.clone(),
                                target: target.name.clone(),
                                violation_count: legality_report.violations.len(),
                                details,
                                violations: legality_report.violations,
                            },
                        ));
                    }

                    let out = dd_res.schedule.to_output(Some(target));
                    let tl = dd_res.schedule.generate_timeline();
                    if let Some(ref mut srep) = scheduling_report {
                        srep.makespan_ns = dd_res.schedule.makespan;
                        srep.total_scheduled_operations = dd_res.schedule.operations.len();
                        srep.critical_path_operations = out.summary.critical_path_operations.len();
                        srep.peak_concurrency = out.summary.peak_concurrency;
                    }
                    schedule = Some(dd_res.schedule);
                    schedule_output = Some(out);
                    timeline = Some(tl);
                }
                if let Some(ref mut srep) = scheduling_report {
                    srep.dd_report = Some(dd_res.report.clone());
                }
                Some(dd_res.report)
            } else {
                Some(DynamicalDecouplingReport::skipped(
                    dd_cfg.sequence,
                    "post-routing scheduling is disabled; cannot identify idle windows",
                ))
            }
        } else {
            None
        };

        // --------------------------------------------------------------------
        // 7. Layout-Aware Semantic Verification
        // --------------------------------------------------------------------
        // Verifies the final physical result against the original logical reference
        // using LayoutEquivalenceChecker under initial and final layouts.
        // Enforces ADR-0001: all unused physical qubits must start and end in |0⟩.
        let verification_report = if !self.config.verification.enabled {
            VerificationStageReport {
                status: VerificationStatus::Disabled,
                is_equivalent: false,
                phase_difference: None,
                max_amplitude_diff: None,
            }
        } else if !is_unitary_eligible(circuit) || !is_unitary_eligible(&final_phys_circuit) {
            // Milestone M7 scope: dynamic/measurement verification
            VerificationStageReport {
                status: VerificationStatus::SkippedNonUnitary,
                is_equivalent: false,
                phase_difference: None,
                max_amplitude_diff: None,
            }
        } else if num_physical > self.config.verification.max_qubits {
            VerificationStageReport {
                status: VerificationStatus::SkippedExceedsQubitLimit {
                    qubit_count: num_physical,
                    max_allowed: self.config.verification.max_qubits,
                },
                is_equivalent: false,
                phase_difference: None,
                max_amplitude_diff: None,
            }
        } else {
            let checker = LayoutEquivalenceChecker::new()
                .with_tolerances(self.config.verification.tolerances);

            let verdict =
                checker.check_layout_equivalence(circuit, &final_phys_circuit, &circuit_layout)?;

            if verdict.is_equivalent {
                VerificationStageReport {
                    status: VerificationStatus::VerifiedEquivalent,
                    is_equivalent: true,
                    phase_difference: verdict.estimated_phase,
                    max_amplitude_diff: Some(verdict.max_amplitude_difference),
                }
            } else {
                let reason = verdict
                    .worst_mismatch
                    .as_ref()
                    .map(|m| {
                        format!(
                            "amplitude discrepancy at output index {} (diff: {:.2e})",
                            m.output_amplitude_index, m.amplitude_difference
                        )
                    })
                    .unwrap_or_else(|| "unitary equivalence check failed".to_string());

                if self.config.verification.fail_on_mismatch {
                    return Err(CompilerError::SemanticEquivalenceFailed { reason });
                } else {
                    VerificationStageReport {
                        status: VerificationStatus::VerifiedNotEquivalent { reason },
                        is_equivalent: false,
                        phase_difference: verdict.estimated_phase,
                        max_amplitude_diff: Some(verdict.max_amplitude_difference),
                    }
                }
            }
        };

        let total_duration_ms = wall_start.elapsed().as_secs_f64() * 1000.0;

        // --------------------------------------------------------------------
        // 8. Compile Comprehensive Audit Report
        // --------------------------------------------------------------------
        let config_summary = CompilerConfigSummary {
            optimization_level: format!("{:?}", self.config.optimization.level),
            router: match &self.config.router {
                RouterChoice::Sabre(_) => "Sabre".to_string(),
                RouterChoice::Baseline(_) => "Baseline".to_string(),
                RouterChoice::MultiCandidate(_) => "MultiCandidate".to_string(),
            },
            placement_strategy: format!("{:?}", self.config.placement_strategy),
            scheduler: match &self.config.scheduler {
                SchedulerChoice::Disabled => "Disabled".to_string(),
                SchedulerChoice::Asap(_) => "Asap".to_string(),
                SchedulerChoice::Alap(_, _) => "Alap".to_string(),
                SchedulerChoice::ResourceConstrained => "ResourceConstrained".to_string(),
            },
            verification_enabled: self.config.verification.enabled,
            validate_target_legality: self.config.validate_target_legality,
        };

        let final_swaps = count_circuit_swaps(&final_phys_circuit);

        let estimated_fidelity = target.calibration.as_ref().and_then(|_| {
            crate::routing::fidelity::AnalyticalFidelityEstimator::estimate(
                &final_phys_circuit,
                target,
                schedule.as_ref(),
            )
            .total
        });
        let mut routing_report = routing_report;
        routing_report.metrics.estimated_fidelity = estimated_fidelity;

        let metrics_summary = PipelineMetricsSummary {
            initial_gate_count,
            optimized_gate_count,
            translated_gate_count,
            routed_gate_count,
            final_gate_count,
            swaps_inserted: routing_report.swaps_inserted,
            original_swaps,
            router_swaps_inserted: routing_report.swaps_inserted,
            final_swaps,
            initial_depth,
            final_depth,
            makespan_ns: scheduling_report.as_ref().map(|s| s.makespan_ns),
            estimated_fidelity,
            is_legal: legality_report.is_valid(),
            is_verified: matches!(
                verification_report.status,
                VerificationStatus::VerifiedEquivalent
            ),
        };

        let opt_stage_report = opt_report.as_ref().map(|r| OptimizationStageReport {
            initial_gate_count: r.initial_metrics.total_operations,
            optimized_gate_count: r.final_metrics.total_operations,
            passes_executed: r.passes.len(),
            iterations: r.iterations_executed,
        });

        let legality_stage_report = LegalityStageReport {
            is_legal: legality_report.is_valid(),
            operations_examined: legality_report.operations_examined,
            violation_count: legality_report.violations.len(),
            summary: legality_report.summary(),
        };

        let report = CompilationReport {
            circuit_name: circuit.name.clone(),
            target_name: target.name.clone(),
            logical_qubits: num_logical,
            physical_qubits: num_physical,
            config: config_summary,
            initial_layout: circuit_layout.initial().clone(),
            final_layout: circuit_layout.final_layout().clone(),
            optimization: opt_stage_report,
            basis_translation: Some(basis_report),
            routing: routing_report,
            post_routing_translation: Some(post_routing_report),
            legality: legality_stage_report,
            scheduling: scheduling_report,
            verification: verification_report,
            metrics: metrics_summary,
            total_duration_ms,
        };

        let mut pass_diagnostics = opt_report
            .as_ref()
            .map(|r| r.pass_diagnostics.clone())
            .unwrap_or_default();

        if let Some(mut diag) = elision_diag {
            diag.execution_order = pass_diagnostics.len();
            pass_diagnostics.push(diag.clone());
            opt_context.push_diagnostic_report(diag);
        }

        if let Some(mut diag) = kak_diag {
            diag.execution_order = pass_diagnostics.len();
            pass_diagnostics.push(diag.clone());
            opt_context.push_diagnostic_report(diag);
        }

        if let Some(mut diag) = vf2_post_diag {
            diag.execution_order = pass_diagnostics.len();
            pass_diagnostics.push(diag.clone());
            opt_context.push_diagnostic_report(diag);
        }

        Ok(CompilationResult {
            physical_circuit: final_phys_circuit,
            layout: circuit_layout,
            target: target.clone(),
            input_global_phase: circuit.global_phase.clone(),
            schedule,
            schedule_output,
            timeline,
            legality_report,
            optimization_report: opt_report,
            report,
            pass_diagnostics,
            estimated_fidelity,
            dd_report,
            mcmr_reuse_stats,
        })
    }

    /// Recursively applies Stage 4.5 KAK resynthesis and native 1Q cleanup inside every branch
    /// body of a routed physical dynamic circuit (plus straight-line top-level segments).
    fn apply_stage45_recursive(
        &self,
        circuit: &mut Circuit,
        target: &Target,
        opt_diagnostics: &[PassDiagnosticReport],
    ) -> Result<(), CompilerError> {
        if !circuit.contains_control_flow() {
            if self.config.kak_resynthesis {
                let kak_cfg = KakResynthesisConfig {
                    symbol_env: self.config.optimization.symbol_env.clone(),
                    ..Default::default()
                };
                KakResynthesisPass::with_config(kak_cfg)
                    .run(circuit, target)
                    .map_err(|reason| CompilerError::Optimization {
                        source: Box::new(OptimizerError::PassExecution {
                            pass_id: PassId::new("kak_resynthesis"),
                            reason,
                        }),
                        diagnostics: opt_diagnostics.to_vec(),
                    })?;
                cleanup_native_single_qubit_chains(
                    circuit,
                    target,
                    &self.config.optimization.symbol_env,
                )?;
            }
            cleanup_consecutive_rotations(circuit)?;
            return Ok(());
        }

        let ordered = circuit
            .graph
            .ordered_nodes()
            .map_err(|e| CompilerError::InvalidInput(format!("DAG order failed: {e}")))?;

        let mut new_circuit = Circuit::new(circuit.name.clone());
        for qreg in &circuit.quantum_registers {
            new_circuit
                .add_quantum_register(&qreg.name, qreg.size)
                .map_err(|e| CompilerError::InvalidInput(e.to_string()))?;
        }
        for creg in &circuit.classical_registers {
            new_circuit
                .add_classical_register(&creg.name, creg.size)
                .map_err(|e| CompilerError::InvalidInput(e.to_string()))?;
        }
        new_circuit.set_global_phase(circuit.global_phase().clone());

        for node in ordered {
            match node.operation {
                Operation::ControlFlow { op, .. } => {
                    let new_cf = self.apply_stage45_cf(*op, target, opt_diagnostics)?;
                    new_circuit
                        .add_operation(Operation::control_flow(new_cf))
                        .map_err(|e| CompilerError::InvalidInput(e.to_string()))?;
                }
                other => {
                    new_circuit
                        .add_operation(other)
                        .map_err(|e| CompilerError::InvalidInput(e.to_string()))?;
                }
            }
        }
        *circuit = new_circuit;
        Ok(())
    }

    fn apply_stage45_cf(
        &self,
        cf: ControlFlowOp,
        target: &Target,
        opt_diagnostics: &[PassDiagnosticReport],
    ) -> Result<ControlFlowOp, CompilerError> {
        match cf {
            ControlFlowOp::IfElse {
                condition,
                mut then_body,
                else_body,
            } => {
                self.apply_stage45_recursive(&mut then_body, target, opt_diagnostics)?;
                let new_else = match else_body {
                    Some(mut eb) => {
                        self.apply_stage45_recursive(&mut eb, target, opt_diagnostics)?;
                        Some(eb)
                    }
                    None => None,
                };
                Ok(ControlFlowOp::IfElse {
                    condition,
                    then_body,
                    else_body: new_else,
                })
            }
            ControlFlowOp::WhileLoop {
                condition,
                mut body,
                max_iterations,
            } => {
                self.apply_stage45_recursive(&mut body, target, opt_diagnostics)?;
                Ok(ControlFlowOp::WhileLoop {
                    condition,
                    body,
                    max_iterations,
                })
            }
            ControlFlowOp::SwitchCase {
                register,
                cases,
                default_body,
            } => {
                let mut new_cases = Vec::with_capacity(cases.len());
                for mut arm in cases {
                    self.apply_stage45_recursive(&mut arm.body, target, opt_diagnostics)?;
                    new_cases.push(SwitchCaseArm {
                        labels: arm.labels,
                        body: arm.body,
                    });
                }
                let new_default = match default_body {
                    Some(mut db) => {
                        self.apply_stage45_recursive(&mut db, target, opt_diagnostics)?;
                        Some(db)
                    }
                    None => None,
                };
                Ok(ControlFlowOp::SwitchCase {
                    register,
                    cases: new_cases,
                    default_body: new_default,
                })
            }
        }
    }

    /// Block-aware compilation path for dynamic circuits containing `Operation::ControlFlow`
    /// (`ADR-0012`, `V4-S05.P112`). Static circuits never enter this function.
    fn compile_dynamic(
        &self,
        circuit: &Circuit,
        target: &Target,
        wall_start: Instant,
    ) -> Result<CompilationResult, CompilerError> {
        // Fail closed immediately on static targets or missing dynamic capabilities.
        crate::routing::validate_dynamic_capabilities(circuit, target)?;

        let num_logical = circuit.num_qubits();
        let num_physical = target.num_qubits();
        let initial_gate_count = circuit.num_operations();
        let initial_depth = CircuitMetrics::compute(circuit).circuit_depth;
        let original_swaps = count_circuit_swaps(circuit);

        // Stage 1: Recursive intra-block O1–O3 optimization (each nested body optimized
        // independently without crossing ControlFlow boundaries; O0 skips identically to static).
        let mut opt_context =
            PassContext::new().with_debug_verification(self.config.optimization.verify_graph);
        let (opt_circuit, opt_report) = if self.config.optimization.level == OptimizationLevel::O0 {
            (circuit.clone(), None)
        } else {
            let mut opt_cfg = self.config.optimization.clone();
            if self.config.diagnostics.enabled {
                opt_cfg.diagnostics = self.config.diagnostics.clone();
            }
            let opt_pipeline = OptimizerPipeline::new(opt_cfg);
            let mut opt_c = circuit.clone();
            let report = opt_pipeline
                .optimize_with_context(&mut opt_c, &mut opt_context)
                .map_err(|e| CompilerError::Optimization {
                    source: Box::new(e),
                    diagnostics: opt_context.diagnostic_reports().to_vec(),
                })?;
            optimize_control_flow_bodies_recursive(&mut opt_c, &opt_pipeline, 0, &mut opt_context)?;
            (opt_c, Some(report))
        };
        let optimized_gate_count = opt_circuit.num_operations();

        // Stage 2: Recursive pre-routing basis translation (relaxed connectivity).
        let preserve_z_diag = self.config.translation.enable_final_lowering;
        let pre_routing_target = make_routing_basis_target(target, preserve_z_diag);
        let basis_engine = BasisTranslationEngine::new(pre_routing_target)
            .with_max_depth(self.config.translation.max_depth)
            .with_verify_equivalence(self.config.translation.verify_local_equivalence);
        let (translated_circuit, basis_report) = basis_engine.translate_circuit(&opt_circuit)?;
        let translated_gate_count = translated_circuit.num_operations();

        // Stage 3: Block-aware dynamic routing & branch-layout reconciliation.
        let routing_target = make_routing_connectivity_target(
            target,
            self.config.translation.enable_direction_correction,
            preserve_z_diag,
        );
        let effective_placement = if self.config.use_vf2_layout {
            PlacementStrategy::Vf2 {
                call_limit: self.config.vf2_call_limit,
            }
        } else {
            self.config.placement_strategy
        };
        let mut sabre_cfg = match &self.config.router {
            RouterChoice::Sabre(cfg) => cfg.clone(),
            RouterChoice::MultiCandidate(sc) => sc.baseline_sabre_config(),
            RouterChoice::Baseline(_) => crate::routing::SabreRouterConfig::default(),
        };
        sabre_cfg.placement_strategy = effective_placement;
        sabre_cfg.threads = self.config.threads;
        if self.config.auto_calibration_aware
            && target.has_non_uniform_calibration_error()
            && target.has_usable_2q_calibration_edges()
        {
            sabre_cfg.fidelity_aware = true;
        }

        let dyn_router = crate::routing::DynamicCircuitRouter::with_config(sabre_cfg);
        let (mut final_phys_circuit, circuit_layout, dyn_stats) = dyn_router.route_circuit(
            &translated_circuit,
            &routing_target,
            target,
            self.config.explicit_initial_layout.clone(),
        )?;
        let routed_gate_count = final_phys_circuit.num_operations();

        // Stage 4: Recursive direction correction & final native basis lowering.
        let (directions_examined, directions_corrected, post_trans_report) =
            lower_and_correct_stage4(&mut final_phys_circuit, target, &self.config.translation)?;

        // Stage 4.5: Recursive local KAK resynthesis & native 1Q cleanup inside nested branches.
        self.apply_stage45_recursive(
            &mut final_phys_circuit,
            target,
            opt_context.diagnostic_reports(),
        )?;

        // Stage 5: Recursive final target legality validation.
        let legality_validator = TargetLegalityValidator::new(target.clone());
        let legality_report = legality_validator.validate_circuit(&final_phys_circuit)?;
        if self.config.validate_target_legality && !legality_report.is_valid() {
            let details = legality_report.summary();
            return Err(CompilerError::TargetLegality(
                TargetLegalityError::ValidationFailed {
                    circuit: final_phys_circuit.name.clone(),
                    target: target.name.clone(),
                    violation_count: legality_report.violations.len(),
                    details,
                    violations: legality_report.violations,
                },
            ));
        }

        let final_gate_count = final_phys_circuit.num_operations();
        let final_depth = CircuitMetrics::compute(&final_phys_circuit).circuit_depth;
        let final_swaps = count_circuit_swaps(&final_phys_circuit);
        let total_swaps_inserted =
            dyn_stats.routing_swaps_inserted + dyn_stats.reconciliation_swaps_inserted;

        let empty_prov = crate::routing::RouteProvenanceTracker::new();
        let routing_metrics = crate::routing::RoutingMetrics::evaluate(
            &final_phys_circuit,
            target,
            &circuit_layout,
            &empty_prov,
            None,
            None,
        );
        let routing_report = RoutingStageReport {
            router_name: "DynamicCircuitRouter".to_string(),
            placement_strategy: format!("{effective_placement:?}"),
            swaps_inserted: total_swaps_inserted,
            original_operations: initial_gate_count,
            routed_operations: routed_gate_count,
            metrics: routing_metrics,
            post_kak_candidates: Vec::new(),
        };

        let post_routing_report = PostRoutingTranslationReport {
            directions_examined,
            directions_corrected,
            lowered_operations: post_trans_report
                .as_ref()
                .map(|r| r.operations_decomposed)
                .unwrap_or(0),
        };

        let verification_report = if !self.config.verification.enabled {
            VerificationStageReport {
                status: VerificationStatus::Disabled,
                is_equivalent: false,
                phase_difference: None,
                max_amplitude_diff: None,
            }
        } else if num_physical <= 6 {
            let sim_cfg = crate::simulator::DynamicSimulationConfig::default();
            match (
                crate::simulator::enumerate_dynamic_branches(circuit, &sim_cfg),
                crate::simulator::enumerate_dynamic_branches(&final_phys_circuit, &sim_cfg),
            ) {
                (Ok(ref_dist), Ok(phys_dist)) => {
                    let fid = crate::simulator::classical_fidelity_1_minus_tvd(
                        &ref_dist.probabilities,
                        &phys_dist.probabilities,
                    );
                    let tvd = (1.0 - fid).max(0.0);
                    if fid >= 1.0 - 1e-9 {
                        VerificationStageReport {
                            status: VerificationStatus::VerifiedEquivalent,
                            is_equivalent: true,
                            phase_difference: None,
                            max_amplitude_diff: Some(tvd),
                        }
                    } else {
                        VerificationStageReport {
                            status: VerificationStatus::VerifiedNotEquivalent {
                                reason: format!(
                                    "dynamic branch distribution mismatch: 1 - TVD = {fid:.12} < 1 - 1e-9 (TVD = {tvd:.3e})"
                                ),
                            },
                            is_equivalent: false,
                            phase_difference: None,
                            max_amplitude_diff: Some(tvd),
                        }
                    }
                }
                _ => VerificationStageReport {
                    status: VerificationStatus::SkippedNonUnitary,
                    is_equivalent: false,
                    phase_difference: None,
                    max_amplitude_diff: None,
                },
            }
        } else {
            VerificationStageReport {
                status: VerificationStatus::SkippedExceedsQubitLimit {
                    qubit_count: num_physical,
                    max_allowed: 6,
                },
                is_equivalent: false,
                phase_difference: None,
                max_amplitude_diff: None,
            }
        };

        let config_summary = CompilerConfigSummary {
            optimization_level: format!("{:?}", self.config.optimization.level),
            router: "DynamicCircuitRouter".to_string(),
            placement_strategy: format!("{effective_placement:?}"),
            scheduler: "Disabled".to_string(),
            verification_enabled: self.config.verification.enabled,
            validate_target_legality: self.config.validate_target_legality,
        };

        let metrics_summary = PipelineMetricsSummary {
            initial_gate_count,
            optimized_gate_count,
            translated_gate_count,
            routed_gate_count,
            final_gate_count,
            swaps_inserted: total_swaps_inserted,
            original_swaps,
            router_swaps_inserted: total_swaps_inserted,
            final_swaps,
            initial_depth,
            final_depth,
            makespan_ns: None,
            estimated_fidelity: None,
            is_legal: legality_report.is_valid(),
            is_verified: false,
        };

        let opt_stage_report = opt_report.as_ref().map(|r| OptimizationStageReport {
            initial_gate_count: r.initial_metrics.total_operations,
            optimized_gate_count: r.final_metrics.total_operations,
            passes_executed: r.passes.len(),
            iterations: r.iterations_executed,
        });

        let legality_stage_report = LegalityStageReport {
            is_legal: legality_report.is_valid(),
            operations_examined: legality_report.operations_examined,
            violation_count: legality_report.violations.len(),
            summary: legality_report.summary(),
        };

        let total_duration_ms = wall_start.elapsed().as_secs_f64() * 1000.0;
        let report = CompilationReport {
            circuit_name: circuit.name.clone(),
            target_name: target.name.clone(),
            logical_qubits: num_logical,
            physical_qubits: num_physical,
            config: config_summary,
            initial_layout: circuit_layout.initial().clone(),
            final_layout: circuit_layout.final_layout().clone(),
            optimization: opt_stage_report,
            basis_translation: Some(basis_report),
            routing: routing_report,
            post_routing_translation: Some(post_routing_report),
            legality: legality_stage_report,
            scheduling: None,
            verification: verification_report,
            metrics: metrics_summary,
            total_duration_ms,
        };

        let pass_diagnostics = opt_report
            .as_ref()
            .map(|r| r.pass_diagnostics.clone())
            .unwrap_or_default();

        Ok(CompilationResult {
            physical_circuit: final_phys_circuit,
            layout: circuit_layout,
            target: target.clone(),
            input_global_phase: circuit.global_phase.clone(),
            schedule: None,
            schedule_output: None,
            timeline: None,
            legality_report,
            optimization_report: opt_report,
            report,
            pass_diagnostics,
            estimated_fidelity: None,
            dd_report: None,
            mcmr_reuse_stats: None,
        })
    }

    /// Runs Stage 4 lowering + Stage 4.5 KAK consolidation + compact native-1Q fusion +
    /// Stage 5 legality validation on an isolated candidate physical circuit.
    fn lower_and_resynthesize_candidate(
        &self,
        mut phys: Circuit,
        target: &Target,
        capture_diagnostics: bool,
        opt_diagnostics: &[PassDiagnosticReport],
    ) -> Result<LoweredCandidate, CompilerError> {
        let (directions_examined, directions_corrected, post_trans_report) =
            lower_and_correct_stage4(&mut phys, target, &self.config.translation)?;
        cleanup_consecutive_rotations(&mut phys)?;

        let kak_start = if capture_diagnostics {
            Some(Instant::now())
        } else {
            None
        };
        let circuit_before_kak = if capture_diagnostics {
            Some(phys.clone())
        } else {
            None
        };

        let kak_cfg = KakResynthesisConfig {
            symbol_env: self.config.optimization.symbol_env.clone(),
            ..Default::default()
        };
        let kak_stats = KakResynthesisPass::with_config(kak_cfg)
            .run(&mut phys, target)
            .map_err(|reason| CompilerError::Optimization {
                source: Box::new(OptimizerError::PassExecution {
                    pass_id: PassId::new("kak_resynthesis"),
                    reason,
                }),
                diagnostics: opt_diagnostics.to_vec(),
            })?;

        cleanup_native_single_qubit_chains(
            &mut phys,
            target,
            &self.config.optimization.symbol_env,
        )?;
        cleanup_consecutive_rotations(&mut phys)?;
        normalize_terminal_measure_order(&mut phys)?;

        let kak_duration_ms = kak_start.map(|s| s.elapsed().as_secs_f64() * 1000.0);
        let legality_report =
            TargetLegalityValidator::new(target.clone()).validate_circuit(&phys)?;

        let post_kak_2q_count = phys
            .graph
            .nodes()
            .filter(|n| matches!(&n.operation, Operation::Gate { qubits, .. } if qubits.len() == 2))
            .count();
        let post_kak_depth = CircuitMetrics::compute(&phys).circuit_depth;
        let post_kak_total_gates = phys.num_operations();

        Ok(LoweredCandidate {
            circuit: phys,
            directions_examined,
            directions_corrected,
            post_trans_report,
            kak_stats: Some(kak_stats),
            circuit_before_kak,
            kak_duration_ms,
            legality_report,
            post_kak_2q_count,
            post_kak_depth,
            post_kak_total_gates,
        })
    }
}

struct PostKakWorkItem {
    pre_rank: usize,
    candidate_id: String,
    circuit: Circuit,
    layout: crate::routing::layout::CircuitLayout,
    placement_strategy: String,
    swaps_inserted: usize,
    original_operations: usize,
    routed_operations: usize,
    metrics: crate::routing::metrics::RoutingMetrics,
}

struct LoweredCandidate {
    circuit: Circuit,
    directions_examined: usize,
    directions_corrected: usize,
    post_trans_report: Option<crate::translation::TranslationReport>,
    kak_stats: Option<KakResynthesisStats>,
    circuit_before_kak: Option<Circuit>,
    kak_duration_ms: Option<f64>,
    legality_report: crate::target::legality::TargetLegalityReport,
    post_kak_2q_count: usize,
    post_kak_depth: usize,
    post_kak_total_gates: usize,
}

const Z_DIAG_ROUTING_GATES: [&str; 4] = ["cp", "crz", "rzz", "rxx"];

fn target_has_entangling_2q(target: &Target) -> bool {
    target.is_operation_supported("cx")
        || target.is_operation_supported("cz")
        || target.is_operation_supported("rzz")
        || target.is_operation_supported("rxx")
        || target.is_operation_supported("iswap")
        || target.is_operation_supported("ecr")
}

/// Selects atomic 2Q gates preserved through Stage 2 -> Stage 3 routing without injecting
/// synthetic `rzz`/`rxx` onto targets whose native entangler is `rxx`/`iswap`/`ecr` (which would
/// otherwise shadow `CxToRxxRule`, `CxToIswapRule`, or `CxToEcrRule` in Stage 2).
fn synthetic_routing_gates(target: &Target) -> impl Iterator<Item = &'static str> {
    let has_cx_or_cz = target.is_operation_supported("cx") || target.is_operation_supported("cz");
    let has_any = target_has_entangling_2q(target);
    [
        has_any.then_some("cp"),
        has_any.then_some("crz"),
        (has_cx_or_cz || target.is_operation_supported("rzz")).then_some("rzz"),
        (has_cx_or_cz || target.is_operation_supported("rxx")).then_some("rxx"),
    ]
    .into_iter()
    .flatten()
}

fn has_non_native_z_diag_in_circuit(circuit: &Circuit, target: &Target) -> bool {
    for node in circuit.graph.nodes() {
        match &node.operation {
            Operation::Gate { gate_name, .. } => {
                if (Z_DIAG_ROUTING_GATES
                    .iter()
                    .any(|&g| gate_name.eq_ignore_ascii_case(g))
                    || gate_name.eq_ignore_ascii_case("swap"))
                    && !target.is_operation_supported(gate_name)
                {
                    return true;
                }
            }
            Operation::ControlFlow { op, .. } => match &**op {
                ControlFlowOp::IfElse {
                    then_body,
                    else_body,
                    ..
                } => {
                    if has_non_native_z_diag_in_circuit(then_body, target)
                        || else_body
                            .as_deref()
                            .is_some_and(|b| has_non_native_z_diag_in_circuit(b, target))
                    {
                        return true;
                    }
                }
                ControlFlowOp::WhileLoop { body, .. } => {
                    if has_non_native_z_diag_in_circuit(body, target) {
                        return true;
                    }
                }
                ControlFlowOp::SwitchCase {
                    cases,
                    default_body,
                    ..
                } => {
                    if cases
                        .iter()
                        .any(|arm| has_non_native_z_diag_in_circuit(&arm.body, target))
                        || default_body
                            .as_deref()
                            .is_some_and(|b| has_non_native_z_diag_in_circuit(b, target))
                    {
                        return true;
                    }
                }
            },
            _ => {}
        }
    }
    false
}

/// Stage 4 lowering and direction correction helper.
///
/// When non-native atomic Z-diagonal 2Q gates (`cp`, `crz`, `rzz`) survived routing,
/// lowers them to the target's native 2Q basis on physical coupling edges *before*
/// running `TwoQubitDirectionCorrector` so directed targets and cost-model direction
/// stats remain 100% exact.
fn lower_and_correct_stage4(
    phys: &mut Circuit,
    target: &Target,
    translation: &crate::compiler::config::TranslationConfig,
) -> Result<(usize, usize, Option<crate::translation::TranslationReport>), CompilerError> {
    let pre_rep =
        if translation.enable_final_lowering && has_non_native_z_diag_in_circuit(phys, target) {
            let relaxed_target = make_routing_connectivity_target(
                target,
                translation.enable_direction_correction,
                false,
            );
            let pre_engine = BasisTranslationEngine::new(relaxed_target)
                .with_max_depth(translation.max_depth)
                .with_verify_equivalence(translation.verify_local_equivalence);
            pre_engine.translate_circuit_in_place_if_needed(phys)?
        } else {
            None
        };

    let (dir_exam, dir_corr) = if translation.enable_direction_correction {
        let corrector = TwoQubitDirectionCorrector::new(target.clone());
        corrector.correct_circuit_in_place_if_needed(phys)?
    } else {
        (0, 0)
    };

    let post_rep = if translation.enable_final_lowering {
        let phys_engine = BasisTranslationEngine::new(target.clone())
            .with_max_depth(translation.max_depth)
            .with_verify_equivalence(translation.verify_local_equivalence);
        phys_engine.translate_circuit_in_place_if_needed(phys)?
    } else {
        None
    };

    let merged_rep = match (pre_rep, post_rep) {
        (Some(mut a), Some(b)) => {
            a.operations_decomposed += b.operations_decomposed;
            a.total_emitted_operations = b.total_emitted_operations;
            a.global_phase_delta += b.global_phase_delta;
            a.final_cost = b.final_cost;
            Some(a)
        }
        (Some(a), None) => Some(a),
        (None, b) => b,
    };
    Ok((dir_exam, dir_corr, merged_rep))
}

/// Helper deriving a pre-routing basis target with relaxed AllToAll connectivity.
///
/// When `preserve_z_diag` is enabled (whenever Stage 4 final lowering is active),
/// atomic Z-diagonal 2Q gates (`cp`, `crz`, `rzz`) are admitted with `AllToAll`
/// connectivity so SABRE routes them as single `CommuteAxis::Z` gates before Stage 4
/// lowers them into the target's native basis.
fn make_routing_basis_target(target: &Target, preserve_z_diag: bool) -> Target {
    let mut routing_target = target.clone();
    routing_target.name = format!("{}_routing_basis", target.name());

    let mut relaxed_ops = BTreeMap::new();
    for (op_id, desc) in target.operations() {
        let mut relaxed = desc.clone();
        if desc.quantum_arity == 1 {
            relaxed.connectivity = OperationConnectivity::all_single_qubits(target.num_qubits());
        } else if desc.quantum_arity == 2 {
            relaxed.connectivity = OperationConnectivity::AllToAll;
        }
        relaxed_ops.insert(op_id.clone(), relaxed);
    }
    if preserve_z_diag && target_has_entangling_2q(target) {
        for g in synthetic_routing_gates(target) {
            let key = TargetOpId(g.to_string());
            relaxed_ops.entry(key).or_insert_with(|| {
                TargetOperationBuilder::new(g, 2)
                    .add_parameter_domain(crate::gate_signature::ParameterDomain::UnconstrainedReal)
                    .connectivity(OperationConnectivity::AllToAll)
                    .build()
            });
        }
    }
    routing_target.operations = relaxed_ops;

    routing_target
}

/// Helper deriving a routing target where 2-qubit operations that can be direction-corrected
/// have undirected connectivity along their physical coupling edges.
///
/// When `preserve_z_diag` is enabled, synthetic atomic `cp`, `crz`, and `rzz` entries are
/// attached on the target's physical 2Q coupling graph (undirected if direction correction is
/// enabled, directed otherwise).
fn make_routing_connectivity_target(
    target: &Target,
    enable_direction_correction: bool,
    preserve_z_diag: bool,
) -> Target {
    if !enable_direction_correction && !preserve_z_diag {
        return target.clone();
    }
    let mut routing_target = target.clone();
    routing_target.name = format!("{}_undirected_routing", target.name());

    let mut updated_ops = BTreeMap::new();
    let mut z_diag_edges: Vec<(PhysicalQubitId, PhysicalQubitId)> = Vec::new();
    for (op_id, desc) in target.operations() {
        let mut desc = desc.clone();
        if desc.is_two_qubit() {
            let tuples = desc.connectivity.allowed_tuples(target.num_qubits(), 2);
            if matches!(
                op_id.as_str(),
                "cx" | "cz" | "rzz" | "rxx" | "iswap" | "ecr"
            ) {
                for t in &tuples {
                    if t.len() == 2 {
                        z_diag_edges.push((t[0], t[1]));
                    }
                }
            }
            if enable_direction_correction {
                let mut undirected_edges = Vec::new();
                for t in tuples {
                    if t.len() == 2 {
                        undirected_edges.push((t[0], t[1]));
                    }
                }
                if !undirected_edges.is_empty() {
                    desc.connectivity =
                        OperationConnectivity::undirected_two_qubit(undirected_edges);
                }
            }
        }
        updated_ops.insert(op_id.clone(), desc);
    }
    if preserve_z_diag && !z_diag_edges.is_empty() {
        z_diag_edges.sort();
        z_diag_edges.dedup();
        let conn = if enable_direction_correction {
            OperationConnectivity::undirected_two_qubit(z_diag_edges)
        } else {
            OperationConnectivity::directed_two_qubit(z_diag_edges)
        };
        for g in synthetic_routing_gates(target) {
            let key = TargetOpId(g.to_string());
            updated_ops.entry(key).or_insert_with(|| {
                TargetOperationBuilder::new(g, 2)
                    .add_parameter_domain(crate::gate_signature::ParameterDomain::UnconstrainedReal)
                    .connectivity(conn.clone())
                    .build()
            });
        }
        // On targets with native `iswap`, admit `iswap_dg` on the same physical edges so
        // bidirectional SABRE's reverse dry-run pass (which inverts `iswap` -> `iswap_dg`)
        // resolves connectivity cleanly without touching the real target.
        if let Some(iswap_desc) = updated_ops.get(&TargetOpId("iswap".to_string())).cloned() {
            updated_ops
                .entry(TargetOpId("iswap_dg".to_string()))
                .or_insert_with(|| {
                    TargetOperationBuilder::new("iswap_dg", 2)
                        .connectivity(iswap_desc.connectivity)
                        .build()
                });
        }
        // On targets lacking native `cx`/`cz`/`swap` (e.g., `iswap`, `ecr`, `rxx` targets),
        // admit atomic `swap` during routing so Stage 4 lowers and Stage 4.5 KAK consolidates it.
        if !target.is_operation_supported("swap")
            && !target.is_operation_supported("cx")
            && !target.is_operation_supported("cz")
        {
            updated_ops
                .entry(TargetOpId("swap".to_string()))
                .or_insert_with(|| {
                    TargetOperationBuilder::new("swap", 2)
                        .connectivity(conn)
                        .build()
                });
        }
    }
    routing_target.operations = updated_ops;

    routing_target
}

/// Helper counting total `swap` operations in a circuit.
fn count_circuit_swaps(circuit: &Circuit) -> usize {
    circuit
        .graph
        .ordered_nodes()
        .map(|nodes| {
            nodes
                .iter()
                .filter(|n| n.operation.name().eq_ignore_ascii_case("swap"))
                .count()
        })
        .unwrap_or(0)
}

/// Helper executing batched native-basis 1Q fusion after Stage 4.5 KAK consolidation.
fn cleanup_native_single_qubit_chains(
    circuit: &mut Circuit,
    target: &Target,
    symbol_env: &std::collections::HashMap<String, f64>,
) -> Result<(), CompilerError> {
    let mut pass = OneQubitFusionPass::new()
        .with_target(target.clone())
        .with_min_window_size(1)
        .with_symbol_env(symbol_env.clone());
    let mut context = PassContext::new();
    pass.run(circuit, &mut context)
        .map_err(|e| CompilerError::Optimization {
            source: Box::new(OptimizerError::PassExecution {
                pass_id: PassId::new("one_qubit_fusion"),
                reason: e.to_string(),
            }),
            diagnostics: Vec::new(),
        })?;
    Ok(())
}

/// Helper executing a cleanup pass to merge consecutive same-wire rotations
/// and eliminate zero-rotation identities while preserving exact global phase.
fn cleanup_consecutive_rotations(circuit: &mut Circuit) -> Result<(), CompilerError> {
    let mut pass = RotationMergePass::new();
    let mut context = PassContext::new();
    pass.run(circuit, &mut context)
        .map_err(|e| CompilerError::Optimization {
            source: Box::new(OptimizerError::PassExecution {
                pass_id: PassId::new("rotation_merge"),
                reason: e.to_string(),
            }),
            diagnostics: Vec::new(),
        })?;
    Ok(())
}

/// Ensures disjoint terminal measurements always receive higher `OperationId`s
/// than any preceding reversible gate.
///
/// Stage 4/4.5 direction correction, final lowering, and KAK resynthesis can
/// allocate fresh `OperationId`s for newly rewritten gates on disjoint qubits.
/// Because `CircuitGraph::deterministic_topological_order` breaks ties by
/// `OperationId`, a newly rewritten gate could otherwise be ordered after an
/// unrelated terminal `Measure`, causing QIR Base Profile emission to reject
/// an otherwise purely terminal-measurement circuit.
///
/// This is a strict no-op when there are no measurements, when measurements are
/// already strictly ordered after all non-measurement operations, or when any
/// measurement is non-terminal (repeated on the same qubit/clbit, followed by an
/// operation touching the same qubit or clbit, or accompanied by control flow).
fn normalize_terminal_measure_order(circuit: &mut Circuit) -> Result<(), CompilerError> {
    use std::collections::HashSet;

    let nodes = circuit
        .graph
        .ordered_nodes()
        .map_err(|e| CompilerError::InvalidInput(format!("cannot order physical DAG: {e}")))?;

    let mut measured_qubits = HashSet::new();
    let mut written_clbits = HashSet::new();
    let mut seen_measure = false;
    let mut needs_reorder = false;

    for node in &nodes {
        match &node.operation {
            Operation::ControlFlow { .. } => return Ok(()),
            Operation::Measure { qubit, destination } => {
                if !measured_qubits.insert(*qubit) || !written_clbits.insert(*destination) {
                    return Ok(());
                }
                seen_measure = true;
            }
            op => {
                if seen_measure {
                    needs_reorder = true;
                }
                let effects = op.wire_effects();
                if effects
                    .quantum_writes
                    .iter()
                    .any(|q| measured_qubits.contains(q))
                    || effects
                        .classical_reads
                        .iter()
                        .chain(&effects.classical_writes)
                        .any(|c| written_clbits.contains(c))
                {
                    return Ok(());
                }
            }
        }
    }

    if !seen_measure || !needs_reorder {
        return Ok(());
    }

    let mut rebuilt = Circuit::new(circuit.name.clone());
    rebuilt.set_global_phase(circuit.global_phase.clone());
    rebuilt.quantum_registers = circuit.quantum_registers.clone();
    rebuilt.classical_registers = circuit.classical_registers.clone();
    rebuilt.metadata = circuit.metadata.clone();

    let mut deferred_measures = Vec::with_capacity(measured_qubits.len());
    for node in nodes {
        if matches!(node.operation, Operation::Measure { .. }) {
            deferred_measures.push(node);
        } else {
            rebuilt
                .add_operation_with_provenance(node.operation, node.provenance)
                .map_err(|e| {
                    CompilerError::InvalidInput(format!(
                        "failed to rebuild gate during terminal measurement normalization: {e}"
                    ))
                })?;
        }
    }
    for node in deferred_measures {
        rebuilt
            .add_operation_with_provenance(node.operation, node.provenance)
            .map_err(|e| {
                CompilerError::InvalidInput(format!(
                    "failed to rebuild measure during terminal measurement normalization: {e}"
                ))
            })?;
    }

    *circuit = rebuilt;
    Ok(())
}

/// Returns `true` iff `circuit` contains any mid-circuit non-unitary operation (`Reset`,
/// `Classical`, or a `Measure` that is not part of a strictly terminal unique-qubit tail).
fn has_mid_circuit_non_unitary(circuit: &Circuit) -> bool {
    let Ok(order) = circuit.graph.deterministic_topological_order() else {
        return false;
    };
    let mut seen_measure = false;
    let mut measured_qubits = std::collections::BTreeSet::new();
    for id in order {
        let Some(node) = circuit.graph.get_node(id) else {
            continue;
        };
        match &node.operation {
            Operation::Reset { .. } | Operation::Classical { .. } => return true,
            Operation::Measure { qubit, .. } => {
                seen_measure = true;
                if !measured_qubits.insert(*qubit) {
                    return true;
                }
            }
            Operation::Gate { qubits, .. } if seen_measure => {
                if qubits.iter().any(|q| measured_qubits.contains(q)) {
                    return true;
                }
                // Any gate after a measurement makes it non-terminal for bidirectional reverse.
                return true;
            }
            _ => {}
        }
    }
    false
}

/// Recursively runs `opt_pipeline` independently inside every nested `ControlFlow` body
/// (`IfElse`, `WhileLoop`, `SwitchCase`) up to `MAX_CONTROL_FLOW_DEPTH`, without crossing
/// control-flow boundaries.
fn optimize_control_flow_bodies_recursive(
    circuit: &mut Circuit,
    opt_pipeline: &OptimizerPipeline,
    depth: usize,
    opt_context: &mut PassContext,
) -> Result<(), CompilerError> {
    if depth >= crate::ir::control_flow::MAX_CONTROL_FLOW_DEPTH || !circuit.contains_control_flow()
    {
        return Ok(());
    }
    let nodes = circuit.graph.ordered_nodes().map_err(|e| {
        CompilerError::InvalidInput(format!(
            "failed to traverse DAG for intra-block optimization: {e}"
        ))
    })?;

    let mut rebuilt = Circuit::new(circuit.name.clone());
    rebuilt.set_global_phase(circuit.global_phase.clone());
    rebuilt.quantum_registers = circuit.quantum_registers.clone();
    rebuilt.classical_registers = circuit.classical_registers.clone();
    rebuilt.metadata = circuit.metadata.clone();

    let optimize_body =
        |mut body: Circuit, ctx: &mut PassContext| -> Result<Circuit, CompilerError> {
            let mut body_ctx =
                PassContext::new().with_debug_verification(opt_pipeline.config().verify_graph);
            let _ = opt_pipeline
                .optimize_with_context(&mut body, &mut body_ctx)
                .map_err(|e| CompilerError::Optimization {
                    source: Box::new(e),
                    diagnostics: ctx.diagnostic_reports().to_vec(),
                })?;
            optimize_control_flow_bodies_recursive(&mut body, opt_pipeline, depth + 1, ctx)?;
            Ok(body)
        };

    for node in nodes {
        let new_op = match node.operation {
            Operation::ControlFlow { op, qubits } => {
                let new_cf = match *op {
                    ControlFlowOp::IfElse {
                        condition,
                        then_body,
                        else_body,
                    } => ControlFlowOp::IfElse {
                        condition,
                        then_body: Box::new(optimize_body(*then_body, opt_context)?),
                        else_body: match else_body {
                            Some(eb) => Some(Box::new(optimize_body(*eb, opt_context)?)),
                            None => None,
                        },
                    },
                    ControlFlowOp::WhileLoop {
                        condition,
                        body,
                        max_iterations,
                    } => ControlFlowOp::WhileLoop {
                        condition,
                        body: Box::new(optimize_body(*body, opt_context)?),
                        max_iterations,
                    },
                    ControlFlowOp::SwitchCase {
                        register,
                        cases,
                        default_body,
                    } => {
                        let mut new_cases = Vec::with_capacity(cases.len());
                        for arm in cases {
                            new_cases.push(SwitchCaseArm {
                                labels: arm.labels,
                                body: Box::new(optimize_body(*arm.body, opt_context)?),
                            });
                        }
                        let new_default = match default_body {
                            Some(db) => Some(Box::new(optimize_body(*db, opt_context)?)),
                            None => None,
                        };
                        ControlFlowOp::SwitchCase {
                            register,
                            cases: new_cases,
                            default_body: new_default,
                        }
                    }
                };
                Operation::ControlFlow {
                    op: Box::new(new_cf),
                    qubits,
                }
            }
            other => other,
        };
        rebuilt
            .add_operation_with_provenance(new_op, node.provenance)
            .map_err(|e| {
                CompilerError::InvalidInput(format!(
                    "failed to rebuild DAG during intra-block optimization: {e}"
                ))
            })?;
    }

    *circuit = rebuilt;
    Ok(())
}
