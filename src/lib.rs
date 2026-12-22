//! # QCC — Quantum Circuit Compiler
//!
//! QCC is a Rust-first quantum circuit compiler and simulator designed for
//! semantics-preserving optimization, target-aware basis translation,
//! circuit routing, and scheduling.
//!
//! ## Subsystems
//!
//! - [`builder`]: Public Rust circuit construction API with typed handles and safety validation.
//! - [`backend`]: Code generation and serialization backends, including OpenQASM 3.
//! - [`frontend`]: Parser-independent OpenQASM frontend adapter boundary and AST.
//! - [`ir`]: Canonical intermediate representation (QccIR) with dependency DAG and hazard tracking.
//! - [`quantum`]: Formal quantum semantics, endianness conventions, gate definitions, and unitary matrices.
//! - [`simulator`]: High-performance statevector simulator with in-place kernels.
//! - [`opt`]: Deterministic compiler pass framework, analysis invalidation, and execution pipelines.
//! - [`optimizer`]: Circuit optimization, gate algebra, identity registry, and rewrite rules.
//! - [`verification`]: Global-phase-aware unitary equivalence checker and correctness oracle.
//! - [`testkit`]: Random circuit and normalized statevector generators for property testing.
//! - [`errors`]: Top-level typed error categories and standard [`Result`] type.
//! - [`diagnostics`]: Source span representations, diagnostic levels, and deterministic formatting.
//!
//! ## Quick Start
//!
//! Parse OpenQASM 3, compile to a built-in target preset, and emit OpenQASM 3:
//!
//! ```
//! use qcc::{
//!     emit_openqasm, lower_qasm_str,
//!     target::grid_target,
//!     CompilerConfig, CompilerPipeline, OptimizationLevel,
//! };
//!
//! let qasm = r#"OPENQASM 3.0;
//! include "stdgates.inc";
//! qubit[2] q;
//! h q[0];
//! cx q[0], q[1];
//! "#;
//! let parsed = lower_qasm_str(qasm, Some("bell"), None);
//! let circuit = parsed.output.expect("valid OpenQASM 3");
//! let target = grid_target(2, 2).expect("valid 2x2 grid target");
//! let result = CompilerPipeline::new(CompilerConfig::for_level(OptimizationLevel::O2))
//!     .compile(&circuit, &target)
//!     .expect("compilation succeeds");
//! assert!(result.report.legality.is_legal);
//! let emitted = emit_openqasm(&result.physical_circuit).expect("emit OpenQASM 3");
//! assert!(emitted.contains("OPENQASM 3.0"));
//! ```
//!
//! Emit deterministic textual MLIR (`!qcc.qubit`) and QIR 2.0 opaque-`ptr` LLVM IR:
//!
//! ```
//! use qcc::{emit_mlir, emit_qir, lower_qasm_str, MlirDialect, MlirEmitOptions, QirEmitOptions, QirProfile};
//!
//! let qasm = "OPENQASM 3.0;\ninclude \"stdgates.inc\";\nqubit[2] q;\nh q[0];\ncx q[0], q[1];\n";
//! let circuit = lower_qasm_str(qasm, Some("ir_demo"), None).output.unwrap();
//! let mlir = emit_mlir(&circuit, &MlirEmitOptions::for_dialect(MlirDialect::ImperativeRef)).unwrap();
//! let qir = emit_qir(&circuit, &QirEmitOptions::for_profile(QirProfile::Base)).unwrap();
//! assert!(mlir.contains("!qcc.qubit"));
//! assert!(qir.contains("ptr"));
//! ```
//!
//! Construct a 27-qubit Heavy-Hex topology preset (`heavy_hex_27`):
//!
//! ```
//! use qcc::target::heavy_hex_27;
//!
//! let target = heavy_hex_27();
//! assert_eq!(target.num_qubits(), 27);
//! ```

pub mod backend;
pub mod builder;
pub mod cli;
pub mod commutation;
pub mod compiler;
pub mod decomposition;
pub mod diagnostics;
pub mod errors;
pub mod frontend;
pub mod gate_catalog;
pub mod gate_signature;
pub mod ir;
pub mod opt;
pub mod optimizer;
pub(crate) mod portable_time;
pub mod quantum;
pub mod routing;
pub mod scheduler;
pub mod simulator;
pub mod synthesis;
pub mod target;
pub mod testkit;
pub mod translation;
pub mod verification;

pub use backend::{
    emit_imperative_mlir, emit_mlir, emit_openqasm, emit_qir, emit_ssa_value_mlir,
    validate_qir_module, verify_mlir_module, verify_qir_module, EmitterOptions, GlobalPhasePolicy,
    MeasurementSyntax, MlirDialect, MlirEmitOptions, MlirError, MlirVerificationReport,
    MlirVerifyError, OpenQasmEmitter, OpenQasmError, QirEmitOptions, QirError, QirProfile,
    QirVerificationReport, QirVerifyError,
};

pub use builder::{
    BuilderError, CircuitBuilder, CircuitView, ClassicalBitHandle, ClassicalRegisterHandle,
    QuantumRegisterHandle, QubitHandle,
};
pub use commutation::{
    CommutationPrecondition, CommutationRegistry, CommutationResult, CommutationRule,
    NonCommutationReason,
};
pub use compiler::{
    pass_diagnostics_from_json, pass_diagnostics_to_json_pretty, sha256_hex, CircuitFingerprints,
    CircuitMetricsManifest, CircuitSnapshotMetrics, ClassicalRegisterManifest,
    CompilationConfigMetadataManifest, CompilationManifest, CompilationReport, CompilationResult,
    CompilerConfig, CompilerConfigSummary, CompilerError, CompilerIdentityManifest,
    CompilerPipeline, EmittedCircuitManifest, EmittedGlobalPhaseManifest, GlobalPhaseAdjustment,
    GlobalPhaseValueManifest, InputSourceManifest, InternalVerificationMetadataManifest,
    LayoutManifest, LegalityMetadataManifest, ManifestBuildContext, ManifestCompilationMode,
    ManifestInputKind, ManifestOutputDestination, ManifestOutputFormat, MeasurementAvailability,
    PassDiagnosticConfig, PassDiagnosticReport, PassDiagnosticValidationError, PassMeasurements,
    PassStatus, PassVerification, PassVerificationStatus, PipelineMetricsSummary,
    PostRoutingTranslationReport, QuantumRegisterManifest, RouterChoice, RoutingMetadataManifest,
    RoutingStageReport, SchedulerChoice, SchedulingMetadataManifest, SchedulingStageReport,
    TargetConnectivityManifest, TargetManifest, TargetOperationManifest, TransformationAccounting,
    TranslationConfig, VerificationConfig, VerificationStageReport, VerificationStatus,
    VerifierProvenance, MANIFEST_SCHEMA_ID, MANIFEST_SCHEMA_VERSION, PASS_DIAGNOSTIC_SCHEMA_ID,
    PASS_DIAGNOSTIC_SCHEMA_VERSION,
};
pub use decomposition::{
    decompose_euler, decompose_euler_zxz, decompose_euler_zyz, DecompositionError, EulerBasis,
    EulerDecomposition, DEFAULT_EULER_TOLERANCE, DEFAULT_GIMBAL_TOLERANCE,
};
pub use diagnostics::{
    create_target_diagnostic, duplicate_declaration, duplicate_qubit_operand, gate_param_arity,
    gate_qubit_arity, index_out_of_bounds, indexed_scalar, invalid_parameter_domain,
    invalid_register_size, lowering_error, measurement_size_mismatch, non_finite_parameter, qasm,
    register_type_mismatch, reserved_keyword, undeclared_register, unindexed_array, unknown_gate,
    unresolved_symbol, unsupported_3q_gate, unsupported_feature, unsupported_gate, Diagnostic,
    DiagnosticLevel, SourceSpan, SpanError, TargetDiagnosticCode, QASM_LOWERING_ERROR,
};
pub use errors::{QccError, Result};
pub use frontend::{
    classify_unsupported_token, evaluate_expression, find_similar_gate, is_literal_zero,
    lookup_gate_signature, lower_barrier_statement, lower_classical_register_decl,
    lower_gate_statement, lower_global_phase_statement, lower_measure_statement,
    lower_parameter_expr, lower_qasm_str, lower_quantum_register_decl, lower_reset_statement,
    AstBarrier, AstBitRef, AstExprKind, AstExpression, AstGateCall, AstGlobalPhase, AstInclude,
    AstMeasure, AstProgram, AstQubitRef, AstRegisterDecl, AstRegisterKind, AstReset, AstStatement,
    AstUnsupported, AstVersion, BarrierParser, CircuitLowerer, ClassicalRegisterId,
    DeclarationParser, ExpressionEvaluationError, ExpressionParser, Frontend, FrontendError,
    FrontendResult, GateParser, LexResult, Lexer, LexerLimits, MeasurementParser, OpenQasmFrontend,
    OperandParser, QuantumRegisterId, RegisterEntry, RegisterError, RegisterKind, RegisterTable,
    ResetParser, ResolvedBit, ResolvedQubit, SemanticAnalyzer, SemanticChecker, SourceBuffer,
    SymbolTable, Token, TokenKind, UnsupportedConstruct, SUPPORTED_GATES,
};
pub use gate_catalog::{GateCatalog, CANONICAL_GATES, KNOWN_TARGET_NATIVE_CANDIDATES};
pub use gate_signature::{GateClassification, GateId, GateSignature, InverseKind, ParameterDomain};
pub use ir::{
    check_convexity, circuit_from_json, circuit_to_json, circuit_to_json_pretty, expand_operation,
    fuse_operations, insert_after, insert_at_end, insert_at_start, insert_before, remove_operation,
    replace_operation, BoxAnnotation, Circuit, CircuitGraph, CircuitTransaction, ClassicalBitId,
    ClassicalCondition, ClassicalRegister, ClassicalRegisterRef, ControlFlowOp, DependencyKind,
    DurationSpec, IrDurationUnit, IrError, IrValidationError, NodeData, Operation, OperationId,
    ParameterExpr, QuantumRegister, QubitId, RewriteError, RewriteResult, SwitchCaseArm,
    WireAccessState, WireDependency, WireId, DEFAULT_WHILE_MAX_ITERATIONS,
    MAX_CLASSICAL_REGISTER_WIDTH, MAX_CONTROL_FLOW_DEPTH,
};
pub use opt::{
    AnalysisId, CompilerPass, PassContext, PassError, PassExecutionStatus, PassExecutionTrace,
    PassId, PassManager, PassManagerError, PassManagerReport, PassMutation, PassResult,
    PassStatistics, PassTraceStep, PreservedAnalyses, SemanticDomain,
};
pub use optimizer::{
    are_inverses, are_inverses_with_config, classify_rotation_angle, compose_rotation_angles,
    compute_circuit_depth, elide_logical_swaps, invert_gate, invert_gate_name, invert_operation,
    is_self_inverse, normalize_rotation_angle_2pi, normalize_rotation_angle_exact,
    simplify_parameter_expr, AlgebraError, CircuitMetrics, CommutationReorderConfig,
    CommutationReorderPass, CommutationReorderStats, CommutativeCancellationConfig,
    CommutativeCancellationStats, CommutativeRejectionReason, CommutativeTwoQubitCancellationPass,
    ElidedSwapPermutation, GateCategory, GateIdentity, GateMatrix, IdentityCategory,
    IdentityEliminationConfig, IdentityEliminationPass, IdentityEliminationStats, IdentityKind,
    IdentityRegistry, InverseCancellationConfig, InverseCancellationPass, InverseCancellationStats,
    KakResynthesisConfig, KakResynthesisPass, KakResynthesisStats, McmrQubitReusePass,
    McmrReuseConfig, McmrReuseReport, McmrReuseStats, OneQubitFusionConfig, OneQubitFusionPass,
    OneQubitFusionStats, OptimizationLevel, OptimizerConfig, OptimizerError, OptimizerPipeline,
    OptimizerReport, PassExecutionReport, PauliNetworkConfig, PauliNetworkPass, PauliNetworkStats,
    PhasePolynomialConfig, PhasePolynomialPass, PhasePolynomialStats, PipelineTermination,
    QubitLifetime, ReorderStrategy, RotationAxis, RotationIdentityKind, RotationMergeConfig,
    RotationMergePass, RotationMergeStats, SymbolicMergePolicy, ZxSimplifyConfig, ZxSimplifyPass,
    ZxSimplifyStats, DEFAULT_ANGLE_TOLERANCE, DEFAULT_CANCELLATION_TOLERANCE,
    DEFAULT_FUSION_TOLERANCE, DEFAULT_MAX_ITERATIONS, DEFAULT_MAX_OPTIMIZATION_ITERATIONS,
    DEFAULT_MAX_REWRITES, DEFAULT_OPTIMIZATION_TOLERANCE, DEFAULT_PIPELINE_REORDER_MAX_REWRITES,
    DEFAULT_PIPELINE_REORDER_WINDOW, DEFAULT_REORDER_TOLERANCE, DEFAULT_REORDER_WINDOW,
    DEFAULT_ROTATION_TOLERANCE,
};
pub use quantum::{
    Angle, ClassicalBitOrder, Gate, GlobalPhase, Matrix2x2, Matrix4x4, OperandRole,
    OperationCategory, SemanticClass,
};
pub use routing::{
    are_physical_neighbors, combined_interaction_graph, emit_native_swap_ops, emit_physical_swap,
    emit_physical_swap_with_provenance, ensure_legal_orientation,
    ensure_legal_orientation_with_provenance, find_shortest_path, path_length, place_best_of,
    place_circuit, place_circuit_with_coupling, reconcile_layout_swaps, reverse_circuit,
    route_operands_along_path, route_operands_along_path_with_provenance, slice_circuit,
    slice_circuit_with_pair_capacity, solve_hungarian, solve_hungarian_f64,
    split_into_non_crossing_batches, validate_aod_batch, validate_dynamic_capabilities,
    validate_shuttling_plan, verify_modular_equivalence, verify_modular_routing_invariants,
    AnalyticalFidelityEstimator, AodMoveBatch, AodViolation, AtomMove, AtomPlacement,
    AtomShuttlingPlanner, BaselineRouter, BaselineRouterConfig, BaselineRouterReport,
    BudgetExhaustionReason, CandidateDescriptor, CandidateExecutionRecord,
    CandidateExecutionStatus, CandidateGenerator, CandidateIdentity, CandidateSwap,
    CandidateValidationRecord, CheckStatus, CircuitLayout, CircuitSlice, DecayTable, DegreePlacer,
    DynamicCircuitRouter, DynamicRoutingStats, FallbackPolicy, FgpRoeeConfig, FgpRoeePartitioner,
    FidelityDistanceError, FidelityEstimate, FrontLayer, FrontLayerOp, GreedyZonedMapper,
    HardConstraint, HqaConfig, HqaCostModel, HqaPartitioner, IdentityPlacer, InterCoreLinkTransfer,
    InterCoreTransfer, InteractionGraph, LayeredShuttlingPlanner, Layout, LayoutError, LayoutMap,
    LayoutStrategy, LogInfidelityDistanceMatrix, LogicalQubitId, LookaheadConfig, LookaheadOp,
    LookaheadSet, ModularPartitionPlan, ModularPartitionerChoice, ModularRoutedCircuit,
    ModularRouter, ModularRoutingConfig, ModularRoutingError, ModularRoutingReport,
    MultiCandidateExecutionReport, MultiCandidateRoutingConfig, MultiCandidateRoutingConfigBuilder,
    MultiCandidateSearchRunner, ObjectiveFunction, ObjectiveMetric, PathSwapStrategy,
    PlacementError, PlacementResult, PlacementScore, PlacementStrategy,
    ProvisionalCandidateSelection, RandomPlacer, ReconfigurableMapper, RefinementRoundRecord,
    RefinementSummary, RouteOperationKind, RouteProvenanceRecord, RouteProvenanceTracker,
    RouteState, RoutingCostError, RoutingCostModel, RoutingCostWeights, RoutingError,
    RoutingMetrics, RoutingObjective, RoutingSearchConfigError, RoutingSearchExecutionError,
    SabreBidirectionalRouter, SabreFrontier, SabreFrontierState, SabreHeuristic,
    SabreHeuristicConfig, SabreRouterConfig, SabreRouterReport, ScoreComponents, SearchBudget,
    SeedStrategy, ShuttleStep, ShuttlingPlan, ShuttlingStage, ShuttlingStageKind, SliceAssignment,
    SwapInsertionResult, TopologyDistances, WeightedPlacer, ZoneStageAssignment,
    ZonedNeutralAtomMapper, ZonedRoutingError, DEFAULT_MAX_CANDIDATES, HARD_MAX_CANDIDATE_LIMIT,
};
pub use scheduler::{
    schedule_modular_routed_circuit, schedule_modular_transfers, AlapMakespanPolicy, AlapScheduler,
    AsapScheduler, BlockingOpSummary, ConcurrencyAnalysis, DdSequence, DependencyLinkKind,
    DynamicalDecouplingConfig, DynamicalDecouplingPass, DynamicalDecouplingReport,
    DynamicalDecouplingResult, InhibitingConstraint, ModularSchedule, OperationTiming,
    PlacementBlocker, ReadoutGroup, ReadoutSynchronizationPolicy, ResourceCalendar,
    ResourceConflictReason, ResourceConflictReport, ResourceConstrainedScheduler,
    ResourceConstraintManager, ResourceReservation, ResourceScheduleResult, Schedule,
    ScheduleConfig, ScheduleError, ScheduleOutput, ScheduleSummary, ScheduleValidationError,
    ScheduleValidationReport, ScheduleValidator, ScheduledOperation, ScheduledOperationOutput,
    ScheduledTransfer, SchedulingTraceEntry, SharedControlGroup, TimelineBlock, TimelineData,
    TimelineDependencyLink, TimelineLane, TimelineLaneKind, TimingKind, TransferRequest,
};
pub use simulator::{
    classical_fidelity_1_minus_tvd, counts_to_probabilities, enumerate_dynamic_branches,
    execute_circuit, execute_circuit_with_initial_state, format_clbits_le, sample_circuit,
    simulate_dynamic_shots, total_variation_distance, CircuitExecutor, DynamicSimulationConfig,
    DynamicSimulationResult, ExactBranchDistribution, ExactBranchState, ExecutionError,
    ExecutionResult, ExecutionStep, ExecutionTrace, MeasurementRecord, MeasurementSelection,
    ProbabilityDistribution, SeededRng, ShotResult, SimulatorError, SplitMix64, StateVector,
    TerminalSampler, DEFAULT_MAX_BRANCHES, DEFAULT_MAX_BRANCH_QUBITS,
};
pub use synthesis::{
    canonical_interaction_matrix, expand_rzz_to_legal_ops, extract_common_global_phase,
    fold_rzz_angle, normalize_angle_with_spinor_shift, reconstruct_operations_matrix,
    CxToCzTemplate, CzToCxTemplate, DecompositionTemplate, FoldedRzz, FoldedRzzEntangler,
    KakCxDirection, KakDecomposition, KakError, KakSynthesisResult, KakSynthesizer, Matrix8x8,
    Precondition, SingleQubitSynthesis, SingleQubitSynthesizer, SwapToCxTemplate, SynthesisError,
    SynthesizedOneQubitSequence, TemplateError, TemplateId, TemplateRegistry, ToffoliToCxTemplate,
    TwoQubitNativeBasis, WeylCoordinates, DEFAULT_KAK_UNITARY_TOLERANCE,
    DEFAULT_KAK_VERIFICATION_TOLERANCE, DEFAULT_KAK_WEYL_TOLERANCE, DEFAULT_RZZ_ZERO_TOLERANCE,
};
pub use target::{
    analyze_topology_invariants, grid_coupling, grid_target, heavy_hex_127, heavy_hex_127_coupling,
    heavy_hex_133, heavy_hex_133_coupling, heavy_hex_133_fractional, heavy_hex_156,
    heavy_hex_156_coupling, heavy_hex_156_fractional, heavy_hex_27, heavy_hex_27_coupling,
    heavy_hex_65, heavy_hex_65_coupling, heron_line_5_fractional, modular_multi_core_target,
    parse_timestamp_to_epoch_seconds, zoned_neutral_atom_target, AodConstraints, CircuitCost,
    CoreDescriptor, CoreId, CoreQubitRole, CostModel, CostWeights, CouplingEdge, CouplingGraph,
    DirectionError, DirectionStatus, Directionality, DurationCost, DurationUnit,
    DynamicCapabilities, ErrorCost, ExclusionCondition, HardwareDuration, InterCoreLink,
    InterCoreLinkKind, LegalityError, LinkId, MetricKind, MetricValue, ModularTopology,
    MutualExclusionRule, OperationConnectivity, OperationCost, OperationDuration, PhysicalQubitId,
    Provenance, QubitCalibration, QubitCalibrationEntry, QubitReadoutLineEntry, ReadoutTiming,
    ReadoutTimingEntry, ResetTiming, ResetTimingEntry, ResourceCapacityEntry, ResourceConflict,
    ResourceId, ResourceModel, ResourceRequirement, ResourceUsageMode, SingleQubitBasis,
    SiteCoordinate, Target, TargetBuilder, TargetCalibration, TargetError, TargetLegalityError,
    TargetLegalityPass, TargetLegalityReport, TargetLegalityValidator, TargetOpId,
    TargetOperationBuilder, TargetOperationDescriptor, TargetQuery, TargetResult, TargetViolation,
    TimingModel, TopologyGraphSummary, TupleCalibration, TupleCalibrationEntry, TupleDurationEntry,
    TupleResourceRequirementEntry, ZoneDescriptor, ZoneId, ZoneKind, ZoneRect, ZonedArchitecture,
};
pub use translation::{
    verify_cx_reversal_matrix_c0_t1, verify_cx_reversal_matrix_c1_t0, BasisTranslationEngine,
    BasisTranslationEngineBuilder, BasisTranslationPass, CxDirectionCorrectionRule, CxToCzRule,
    CzDirectionCommutationRule, CzToCxRule, DecompositionCandidate, DirectionCorrectionRegistry,
    DirectionCorrectionReport, SingleQubitSynthesisRule, SwapToCxReversedRule, SwapToCxRule,
    SymbolicPhaseRule, SymbolicRxRule, SymbolicRyRule, TargetDirectionRule, ToffoliToCxRule,
    TranslationError, TranslationReport, TranslationRule, TranslationRuleRegistry,
    TwoQubitDirectionCorrector, TwoQubitDirectionPass,
};
pub use verification::{
    angular_distance, check_equivalence, check_layout_equivalence, embed_logical_state,
    shortest_angle_difference, EquivalenceChecker, EquivalenceVerdict, GlobalPhaseEstimator,
    LayoutEquivalenceChecker, LayoutEquivalenceReport, MismatchDiagnostic, PhaseEstimationResult,
    VerificationError, VerificationMethod, VerificationTolerances,
};

/// Package name extracted from Cargo package metadata.
pub const PKG_NAME: &str = env!("CARGO_PKG_NAME");

/// Package version extracted from Cargo package metadata.
pub const PKG_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Returns the formatted version string (e.g. `"qcc 0.1.0"`).
pub fn version_string() -> String {
    format!("{PKG_NAME} {PKG_VERSION}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_version_string() {
        assert_eq!(
            version_string(),
            format!("qcc {}", env!("CARGO_PKG_VERSION"))
        );
    }
}
