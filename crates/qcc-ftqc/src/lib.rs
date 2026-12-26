//! Isolated fault-tolerant quantum computing (`FTQC`) crate for QCC (`ADR-0015`).
//!
//! Strictly one-way dependency: `qcc-ftqc` depends on `qcc`; root `qcc` NEVER depends on
//! `qcc-ftqc`. Contains zero `unsafe` code and deterministic `BTreeMap`/`Vec` structures only.
//!
//! - Phase 128 (`V4-S08.P128`): exact `T`-count, DAG `T`-depth, magic-state demand, and
//!   analytical surface-code logical error-budget estimation.
//! - Phase 129 (`V4-S08.P129`): pure-Rust `SolovayKitaevDecomposition` with exact Clifford
//!   and dihedral/`k * pi/4` fast paths.
//! - Phase 130 (`V4-S08.P130`): `kg24`-style linear-depth/T-count `MCX` synthesis (`0`, `1`-clean,
//!   `1`-dirty, `2`-clean, `2`-dirty, `V`-chain) with `ADR-0001` ancilla restoration.
//! - Phase 131 (`V4-S08.P131`): 2D lattice surgery compiler (surface/color patch tiling, `PBC`,
//!   `VDP` Dijkstra routing, movable patches, and independent schedule validator).
//! - Phase 132 (`V4-S08.P132`): quarantined `experimental_qldpc` module behind opt-in feature
//!   `experimental-qldpc` (OFF by default, excluded from `v1.0.0` stability guarantees).
//!
//! ## Quick Start
//!
//! Estimate exact Clifford+`T` resources on a QCC circuit:
//!
//! ```
//! use qcc::lower_qasm_str;
//! use qcc_ftqc::estimate_ftqc_resources;
//!
//! let qasm = "OPENQASM 3.0;\ninclude \"stdgates.inc\";\nqubit[2] q;\nt q[0];\ncx q[0], q[1];\n";
//! let circuit = lower_qasm_str(qasm, Some("t_demo"), None).output.unwrap();
//! let res = estimate_ftqc_resources(&circuit).unwrap();
//! assert_eq!(res.t_count, 1);
//! assert_eq!(res.t_depth, 1);
//! ```
//!
//! Synthesize a `V`-chain clean-ancilla `MCX` gate and compile a small 2D lattice surgery plan:
//!
//! ```
//! use qcc::ir::wire::QubitId;
//! use qcc_ftqc::{
//!     compile_lattice_surgery, synthesize_mcx, CodeFamily, LatticeFloorplan,
//!     LatticeSurgeryConfig, McxAncillaMode, McxConfig, McxSpec,
//! };
//!
//! let spec = McxSpec {
//!     num_qubits: 5,
//!     controls: vec![QubitId(0), QubitId(1), QubitId(2)],
//!     target: QubitId(3),
//!     ancillas: vec![QubitId(4)],
//!     mode: McxAncillaMode::VChainClean,
//! };
//! let mcx = synthesize_mcx(&spec, &McxConfig::default()).unwrap();
//! assert!(mcx.resources.t_count > 0);
//! let fp = LatticeFloorplan::standard(mcx.circuit.num_qubits(), CodeFamily::Surface).unwrap();
//! let schedule = compile_lattice_surgery(&mcx.circuit, &fp, &LatticeSurgeryConfig::default()).unwrap();
//! assert!(schedule.logical_cycles > 0);
//! ```

pub mod error;
pub mod error_budget;
pub mod estimator;
#[cfg(feature = "experimental-qldpc")]
pub mod experimental_qldpc;
pub mod gridsynth;
pub mod lattice_surgery;
pub mod magic_state;
pub mod mcx;
pub mod resources;
pub mod solovay_kitaev;
pub mod t_opt;

pub use error::FtqcError;
pub use error_budget::{
    estimate_logical_error_budget, LogicalErrorBudget, SurfaceCodeModel,
    MAX_RECOMMENDED_CODE_DISTANCE,
};
pub use estimator::{
    estimate_surface_code_resources, FtqcErrorBudgetSplit, FtqcOptimizationObjective,
    SurfaceCodeEstimate, SurfaceCodeHardwareParams,
};
#[cfg(feature = "experimental-qldpc")]
pub use experimental_qldpc::{
    bb_144_12_12_gross, bb_72_12_6, bivariate_bicycle_code, estimate_qldpc_pcs_surgery,
    hypergraph_product, planar_surface_9_1_3, repetition_parity_check, steane_7_1_3, BinaryMatrix,
    CssCode, CssCodeSummary, QldpcSurgeryConfig, QldpcSurgeryReport,
};
pub use gridsynth::{
    decompose_circuit_gridsynth, synthesize_rz_gridsynth, GridsynthCircuitResult, GridsynthConfig,
    GridsynthResult,
};
pub use lattice_surgery::{
    analyze_schedule_factory_contention, compile_lattice_surgery, compress_pbc, extract_pbc,
    pbc_to_verification_circuit, route_pbc_vdp, schedule_error_budget,
    validate_lattice_surgery_schedule, CodeFamily, DataPatchSpec, EdgeDir, FactoryContentionReport,
    GridCoord, LatticeFloorplan, LatticeSurgeryConfig, LatticeSurgerySchedule, PatchKind,
    PatchMove, PauliAxis, PauliTerm, PbcOp, PbcProgram, ScheduledSurgeryOp, SurgeryCycle,
};
pub use magic_state::{
    estimate_magic_state_demand, DistillationFactoryModel, DistillationFactorySpec,
    MagicStateDemand, MagicStateFactoryPreset,
};
pub use mcx::{
    emit_logical_and_compute, emit_logical_and_uncompute_measurement,
    emit_logical_and_uncompute_unitary, synthesize_ccz_4t_measurement, synthesize_mcx,
    synthesize_toffoli_4t_measurement, validate_mcx_spec, McxAncillaMode, McxConfig, McxSpec,
    McxSynthesisResult, ToffoliDecompositionMode, TOFFOLI_4T_COUNT, TOFFOLI_4T_DEPTH,
};
pub use resources::{
    classify_rotation_angle, estimate_ftqc_resources, estimate_ftqc_resources_with_mode,
    AngleClass, CircuitFtqcResources, NonCliffordTAngle, CLIFFORD_T_ANGLE_TOL, TOFFOLI_T_COUNT,
    TOFFOLI_T_DEPTH,
};
pub use solovay_kitaev::{
    evaluate_sequence_matrix, group_commutator_decompose, peephole_simplify,
    phase_invariant_distance, spectral_norm_2x2, BasicApproximationNet, CliffordTGate,
    SolovayKitaevConfig, SolovayKitaevDecomposition, SolovayKitaevReport, SolovayKitaevResult,
};
pub use t_opt::{
    apply_h_gadgetization, optimize_clifford_t, pauli_t_merge, t_par_optimize,
    verify_h_gadget_branches, HGadgetResult, PauliTMergeResult, TOptConfig, TOptReport, TOptResult,
    TParResult,
};
