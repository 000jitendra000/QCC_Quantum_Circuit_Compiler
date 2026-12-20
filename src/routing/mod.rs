//! QCC Routing, Layout, and Placement subsystem.
//!
//! Separates logical program qubit identities from physical device locations,
//! maintains injective bidirectional mappings, tracks layout mutations during SWAP insertion,
//! and enforces ADR-0001 strict ancilla zero-state policies.

pub mod cost;
pub mod dynamic;
pub mod fidelity;
pub mod greedy;
pub mod layout;
pub mod layout_map;
pub mod metrics;
pub mod modular;
pub mod parallel;
pub mod pathfinding;
pub mod placement;
pub mod provenance;
pub mod reconcile;
pub mod route_state;
pub mod sabre;
pub mod search;
pub mod swap_insertion;
pub mod zoned;

pub use cost::{RoutingCostError, RoutingCostModel, RoutingCostWeights};
pub use dynamic::{
    combined_interaction_graph, validate_dynamic_capabilities, DynamicCircuitRouter,
    DynamicRoutingStats,
};
pub use fidelity::{AnalyticalFidelityEstimator, FidelityEstimate};
pub use greedy::{BaselineRouter, BaselineRouterConfig, BaselineRouterReport};
pub use layout::CircuitLayout;
pub use layout_map::{Layout, LayoutError, LayoutMap, LogicalQubitId};
pub use metrics::RoutingMetrics;
pub use modular::{
    slice_circuit, slice_circuit_with_pair_capacity, solve_hungarian, solve_hungarian_f64,
    verify_modular_equivalence, verify_modular_routing_invariants, CircuitSlice, FgpRoeeConfig,
    FgpRoeePartitioner, HqaConfig, HqaCostModel, HqaPartitioner, InterCoreLinkTransfer,
    InterCoreTransfer, ModularPartitionPlan, ModularPartitionerChoice, ModularRoutedCircuit,
    ModularRouter, ModularRoutingConfig, ModularRoutingError, ModularRoutingReport,
    SliceAssignment,
};
pub use parallel::run_in_thread_pool;
pub use pathfinding::{are_physical_neighbors, find_shortest_path, path_length, RoutingError};
pub use placement::{
    apply_vf2_post_layout, find_vf2_layout, find_vf2_layout_for_circuit, is_zero_swap_layout,
    place_best_of, place_circuit, place_circuit_with_coupling, DegreePlacer, FidelityDistanceError,
    IdentityPlacer, InteractionGraph, LogInfidelityDistanceMatrix, PlacementError, PlacementResult,
    PlacementScore, PlacementStrategy, RandomPlacer, SubgraphScore, TopologyDistances, Vf2Config,
    Vf2MatchResult, Vf2MultiMatchResult, Vf2Outcome, Vf2PostLayoutConfig, Vf2PostLayoutReport,
    WeightedPlacer, DEFAULT_VF2_CALL_LIMIT, DEFAULT_VF2_MAX_TRIALS,
};
pub use provenance::{RouteOperationKind, RouteProvenanceRecord, RouteProvenanceTracker};
pub use reconcile::{emit_native_swap_ops, reconcile_layout_swaps};
pub use route_state::RouteState;
pub use sabre::{
    reverse_circuit, CandidateGenerator, CandidateSwap, DecayTable, FrontLayer, FrontLayerOp,
    LookaheadConfig, LookaheadOp, LookaheadSet, RefinementRoundRecord, RefinementSummary,
    SabreBidirectionalRouter, SabreFrontier, SabreFrontierState, SabreHeuristic,
    SabreHeuristicConfig, SabreRouterConfig, SabreRouterReport, ScoreComponents, BASE_DECAY,
    DEFAULT_DECAY_DELTA, DEFAULT_LOOKAHEAD_WEIGHT, SCORE_EPSILON,
};
pub use search::{
    compute_sabre_config_hash, compute_target_hash, derive_canonical_candidate_id,
    BudgetExhaustionReason, CandidateDescriptor, CandidateExecutionRecord,
    CandidateExecutionStatus, CandidateIdentity, CandidateValidationRecord, CheckStatus,
    FallbackPolicy, HardConstraint, LayoutStrategy, MultiCandidateExecutionReport,
    MultiCandidateRoutingConfig, MultiCandidateRoutingConfigBuilder, MultiCandidateSearchRunner,
    ObjectiveFunction, ObjectiveMetric, ProvisionalCandidateSelection, RoutingObjective,
    RoutingSearchConfigError, RoutingSearchExecutionError, SearchBudget, SeedStrategy,
    DEFAULT_MAX_CANDIDATES, HARD_MAX_CANDIDATE_LIMIT,
};
pub use swap_insertion::{
    emit_physical_swap, emit_physical_swap_with_provenance, ensure_legal_orientation,
    ensure_legal_orientation_with_provenance, route_operands_along_path,
    route_operands_along_path_with_provenance, PathSwapStrategy, SwapInsertionResult,
};
pub use zoned::{
    split_into_non_crossing_batches, validate_aod_batch, validate_shuttling_plan, AodMoveBatch,
    AodViolation, AtomMove, AtomPlacement, AtomShuttlingPlanner, GreedyZonedMapper,
    LayeredShuttlingPlanner, ReconfigurableMapper, ShuttleStep, ShuttlingPlan, ShuttlingStage,
    ShuttlingStageKind, ZoneStageAssignment, ZonedNeutralAtomMapper, ZonedRoutingError,
};
