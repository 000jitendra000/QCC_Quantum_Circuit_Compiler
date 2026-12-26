//! Compiler configuration model and preset options.
//!
//! Provides comprehensive, reproducible configuration across all compiler pipeline stages:
//! logical optimization, basis translation, placement, routing, post-routing scheduling,
//! and layout-aware verification.

use crate::compiler::pass_diagnostic::PassDiagnosticConfig;
use crate::optimizer::config::{OptimizationLevel, OptimizerConfig};
use crate::routing::greedy::BaselineRouterConfig;
use crate::routing::layout_map::LayoutMap;
use crate::routing::placement::{PlacementStrategy, DEFAULT_VF2_CALL_LIMIT};
use crate::routing::sabre::SabreRouterConfig;
use crate::routing::search::MultiCandidateRoutingConfig;
use crate::scheduler::alap::AlapMakespanPolicy;
use crate::scheduler::asap::ScheduleConfig;
use crate::scheduler::dynamical_decoupling::DynamicalDecouplingConfig;
use crate::verification::VerificationTolerances;

/// Selection of routing algorithm and its configuration.
#[derive(Clone, Debug, PartialEq)]
pub enum RouterChoice {
    /// Bidirectional SABRE router with front-layer analysis, extended lookahead, and decay.
    Sabre(SabreRouterConfig),
    /// Baseline shortest-path router using deterministic Dijkstra routing.
    Baseline(BaselineRouterConfig),
    /// Multi-candidate search router over bounded SABRE seeds and initial layouts (Phase 74).
    MultiCandidate(Box<MultiCandidateRoutingConfig>),
}

impl From<MultiCandidateRoutingConfig> for RouterChoice {
    fn from(cfg: MultiCandidateRoutingConfig) -> Self {
        Self::MultiCandidate(Box::new(cfg))
    }
}

impl Default for RouterChoice {
    fn default() -> Self {
        Self::Sabre(SabreRouterConfig::default())
    }
}

/// Selection of post-routing physical circuit scheduler.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum SchedulerChoice {
    /// Post-routing scheduling is disabled (no `Schedule` or timeline generated).
    #[default]
    Disabled,
    /// As Soon As Possible (ASAP) scheduler.
    Asap(ScheduleConfig),
    /// As Late As Possible (ALAP) scheduler with configurable makespan policy.
    Alap(ScheduleConfig, AlapMakespanPolicy),
    /// Resource-constrained scheduler with timeline calendar and placement blocker explainability.
    ResourceConstrained,
}

/// Configuration options for layout-aware semantic verification.
#[derive(Clone, Debug, PartialEq)]
pub struct VerificationConfig {
    /// Whether layout-aware unitary verification is enabled for unitary circuits.
    pub enabled: bool,
    /// Maximum physical qubit count for full statevector verification (default: 16).
    pub max_qubits: usize,
    /// Numerical tolerances for statevector amplitude and global phase comparison.
    pub tolerances: VerificationTolerances,
    /// Whether verification mismatch immediately fails compilation with an error.
    pub fail_on_mismatch: bool,
}

impl Default for VerificationConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            max_qubits: 16,
            tolerances: VerificationTolerances::default(),
            fail_on_mismatch: true,
        }
    }
}

/// Configuration options for pre- and post-routing basis translation.
#[derive(Clone, Debug, PartialEq)]
pub struct TranslationConfig {
    /// Maximum recursive decomposition depth.
    pub max_depth: usize,
    /// Whether local unitary equivalence is verified after each rule decomposition.
    pub verify_local_equivalence: bool,
    /// Whether post-routing two-qubit direction correction is enabled.
    pub enable_direction_correction: bool,
    /// Whether post-routing final basis lowering is enabled for any non-native gates.
    pub enable_final_lowering: bool,
}

impl Default for TranslationConfig {
    fn default() -> Self {
        Self {
            max_depth: 10,
            verify_local_equivalence: true,
            enable_direction_correction: true,
            enable_final_lowering: true,
        }
    }
}

/// Comprehensive, reproducible configuration for the end-to-end compilation pipeline.
#[derive(Clone, Debug, PartialEq)]
pub struct CompilerConfig {
    /// Logical optimization configuration.
    pub optimization: OptimizerConfig,
    /// Basis translation configuration.
    pub translation: TranslationConfig,
    /// Initial placement strategy (if explicit initial layout is not provided).
    pub placement_strategy: PlacementStrategy,
    /// Optional user-specified explicit initial layout.
    pub explicit_initial_layout: Option<LayoutMap>,
    /// Router selection and parameters.
    pub router: RouterChoice,
    /// Optional post-routing scheduling selection.
    pub scheduler: SchedulerChoice,
    /// Layout-aware semantic verification options.
    pub verification: VerificationConfig,
    /// Whether to enforce strict target legality validation fail-closed (default: true).
    pub validate_target_legality: bool,
    /// Whether to run debug graph validation after each individual stage.
    pub verify_each_stage: bool,
    /// Whether logical SWAP operations are elided into output wire permutations (ADR-0006).
    /// Defaults to `true` following WP3 benchmark evidence (-48 CX at B=1, 0 regressions, 100% oracle pass).
    pub elide_swaps: bool,
    /// Whether post-routing KAK two-qubit block consolidation and resynthesis is enabled (ADR-0007, default: true in v0.4.0).
    pub kak_resynthesis: bool,
    /// Whether to try bounded deterministic `VF2Layout` before falling back to `WeightedPlacer` (default: false).
    pub use_vf2_layout: bool,
    /// Whether to run post-routing `VF2PostLayout` physical subgraph remapping before legality validation (default: false).
    pub vf2_post_layout: bool,
    /// Whether non-uniform target calibration errors automatically activate error-weighted SABRE
    /// and post-routing `VF2PostLayout` (default: `true`; zero-overhead no-op on noiseless or
    /// uniform-error targets).
    pub auto_calibration_aware: bool,
    /// Recursive DFS call limit for bounded VF2 subgraph isomorphism queries (default: `50_000`).
    pub vf2_call_limit: usize,
    /// Whether multi-candidate routing scores the top-K candidates *after* Stage 4/4.5 KAK consolidation (default: false).
    pub score_after_kak: bool,
    /// Number of pre-KAK eligible candidates evaluated when `score_after_kak` is enabled (default: `4`, must be `>= 1`).
    pub post_kak_top_k: usize,
    /// Optional worker thread count for threshold-gated parallel placement and routing.
    ///
    /// - `None` (default): automatic (uses Rayon's default global pool when compiled with `parallel`).
    /// - `Some(1)`: strictly sequential execution with zero thread-pool overhead.
    /// - `Some(n)` (`n >= 2`): executes parallel stages inside a scoped pool of `n` threads.
    /// - `Some(0)`: invalid (rejected during pipeline validation).
    pub threads: Option<usize>,
    /// Optional scheduled idle-window dynamical decoupling configuration (default: `None`, disabled).
    pub dd_config: Option<DynamicalDecouplingConfig>,
    /// Whether opt-in causal-cone MCMR active qubit reuse (`McmrQubitReusePass`) runs (`ADR-0012`, default: `false`).
    pub mcmr_reuse: bool,
    /// Configuration for per-pass diagnostic instrumentation.
    pub diagnostics: PassDiagnosticConfig,
}

impl Default for CompilerConfig {
    fn default() -> Self {
        Self {
            optimization: OptimizerConfig::new(OptimizationLevel::O2),
            translation: TranslationConfig::default(),
            placement_strategy: PlacementStrategy::Weighted,
            explicit_initial_layout: None,
            router: RouterChoice::default(),
            scheduler: SchedulerChoice::Disabled,
            verification: VerificationConfig::default(),
            validate_target_legality: true,
            verify_each_stage: false,
            elide_swaps: true,
            kak_resynthesis: true,
            use_vf2_layout: true,
            vf2_post_layout: false,
            auto_calibration_aware: true,
            vf2_call_limit: DEFAULT_VF2_CALL_LIMIT,
            score_after_kak: false,
            post_kak_top_k: 4,
            threads: None,
            dd_config: None,
            mcmr_reuse: false,
            diagnostics: PassDiagnosticConfig::default(),
        }
    }
}

impl CompilerConfig {
    /// Creates a compiler configuration targeting a specific optimization level.
    pub fn for_level(level: OptimizationLevel) -> Self {
        let mut router = RouterChoice::default();
        if matches!(level, OptimizationLevel::O2 | OptimizationLevel::O3) {
            if let RouterChoice::Sabre(ref mut sabre) = router {
                sabre.depth_aware_tiebreak = true;
                sabre.internal_trials = if level == OptimizationLevel::O3 {
                    16
                } else {
                    8
                };
            }
        }
        Self {
            optimization: OptimizerConfig::new(level),
            router,
            kak_resynthesis: level != OptimizationLevel::O0,
            use_vf2_layout: matches!(level, OptimizationLevel::O2 | OptimizationLevel::O3),
            ..Default::default()
        }
    }

    /// Creates a zero-optimization pipeline configuration (O0: pure structural translation).
    pub fn o0() -> Self {
        Self::for_level(OptimizationLevel::O0)
    }

    /// Creates a basic peephole optimization configuration (O1).
    pub fn o1() -> Self {
        Self::for_level(OptimizationLevel::O1)
    }

    /// Creates a standard logical optimization configuration (O2, default).
    pub fn o2() -> Self {
        Self::for_level(OptimizationLevel::O2)
    }

    /// Creates an aggressive logical optimization configuration (O3: includes commutation reordering).
    pub fn o3() -> Self {
        Self::for_level(OptimizationLevel::O3)
    }

    /// Sets the logical optimizer configuration.
    pub fn with_optimizer_config(mut self, config: OptimizerConfig) -> Self {
        self.optimization = config;
        self
    }

    /// Sets the optimization level.
    pub fn with_optimization_level(mut self, level: OptimizationLevel) -> Self {
        self.optimization = OptimizerConfig::new(level);
        self
    }

    /// Sets the initial placement strategy.
    pub fn with_placement_strategy(mut self, strategy: PlacementStrategy) -> Self {
        self.placement_strategy = strategy;
        self
    }

    /// Sets an explicit initial layout mapping logical qubits to physical device qubits.
    pub fn with_initial_layout(mut self, layout: LayoutMap) -> Self {
        self.explicit_initial_layout = Some(layout);
        self
    }

    /// Sets the circuit router choice.
    pub fn with_router(mut self, router: RouterChoice) -> Self {
        self.router = router;
        self
    }

    /// Sets the post-routing scheduler choice.
    pub fn with_scheduler(mut self, scheduler: SchedulerChoice) -> Self {
        self.scheduler = scheduler;
        self
    }

    /// Configures the pipeline to run ASAP post-routing scheduling with default parameters.
    pub fn with_asap_scheduling(mut self) -> Self {
        self.scheduler = SchedulerChoice::Asap(ScheduleConfig::default());
        self
    }

    /// Configures the pipeline to run ALAP post-routing scheduling with ASAP-derived makespan.
    pub fn with_alap_scheduling(mut self) -> Self {
        self.scheduler = SchedulerChoice::Alap(
            ScheduleConfig::default(),
            AlapMakespanPolicy::DerivedFromAsap,
        );
        self
    }

    /// Configures the pipeline to run resource-constrained scheduling.
    pub fn with_resource_constrained_scheduling(mut self) -> Self {
        self.scheduler = SchedulerChoice::ResourceConstrained;
        self
    }

    /// Configures whether layout-aware semantic verification is enabled.
    pub fn with_verification(mut self, enabled: bool) -> Self {
        self.verification.enabled = enabled;
        self
    }

    /// Sets custom verification numerical tolerances.
    pub fn with_verification_tolerances(mut self, tolerances: VerificationTolerances) -> Self {
        self.verification.tolerances = tolerances;
        self
    }

    /// Configures whether debug graph validation runs after each stage.
    pub fn with_verify_each_stage(mut self, verify: bool) -> Self {
        self.verify_each_stage = verify;
        self
    }

    /// Configures whether logical SWAP operations are elided into output wire permutations (ADR-0006).
    pub fn with_elide_swaps(mut self, elide: bool) -> Self {
        self.elide_swaps = elide;
        self.optimization.elide_swaps = elide;
        self
    }

    /// Configures whether post-routing KAK two-qubit block consolidation is enabled (ADR-0007).
    pub fn with_kak_resynthesis(mut self, enabled: bool) -> Self {
        self.kak_resynthesis = enabled;
        self
    }

    /// Configures opt-in causal-cone MCMR active qubit reuse (`ADR-0012`, default: `false`).
    pub fn with_mcmr_reuse(mut self, enabled: bool) -> Self {
        self.mcmr_reuse = enabled;
        self
    }

    /// Configures whether bounded `VF2Layout` subgraph isomorphism placement runs before `WeightedPlacer`.
    pub fn with_vf2_layout(mut self, enabled: bool) -> Self {
        self.use_vf2_layout = enabled;
        self
    }

    /// Configures whether post-routing `VF2PostLayout` physical subgraph remapping runs before Stage 5 legality validation.
    pub fn with_vf2_post_layout(mut self, enabled: bool) -> Self {
        self.vf2_post_layout = enabled;
        self
    }

    /// Configures whether non-uniform target calibration errors automatically enable
    /// error-weighted SABRE and post-routing `VF2PostLayout`.
    pub fn with_auto_calibration_aware(mut self, enabled: bool) -> Self {
        self.auto_calibration_aware = enabled;
        self
    }

    /// Configures the recursive DFS call limit for bounded VF2 queries.
    pub fn with_vf2_call_limit(mut self, call_limit: usize) -> Self {
        self.vf2_call_limit = call_limit;
        self
    }

    /// Configures whether multi-candidate routing re-ranks the top-K candidates after KAK resynthesis.
    pub fn with_score_after_kak(mut self, enabled: bool) -> Self {
        self.score_after_kak = enabled;
        self
    }

    /// Configures how many pre-KAK eligible candidates are evaluated when `score_after_kak` is enabled.
    pub fn with_post_kak_top_k(mut self, top_k: usize) -> Self {
        self.post_kak_top_k = top_k;
        self
    }

    /// Configures the optional worker thread count for parallel placement and routing.
    ///
    /// Passing `Some(1)` forces sequential execution; `None` selects automatic sizing.
    pub fn with_threads(mut self, threads: Option<usize>) -> Self {
        self.threads = threads;
        self
    }

    /// Configures optional scheduled idle-window dynamical decoupling (default: `None`, disabled).
    pub fn with_dynamical_decoupling(mut self, dd_config: DynamicalDecouplingConfig) -> Self {
        self.dd_config = Some(dd_config);
        self
    }

    /// Configures per-pass diagnostic instrumentation.
    pub fn with_diagnostics(mut self, diagnostics: PassDiagnosticConfig) -> Self {
        self.diagnostics = diagnostics;
        self
    }
}
