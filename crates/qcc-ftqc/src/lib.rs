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

pub mod error;
pub mod error_budget;
#[cfg(feature = "experimental-qldpc")]
pub mod experimental_qldpc;
pub mod lattice_surgery;
pub mod magic_state;
pub mod mcx;
pub mod resources;
pub mod solovay_kitaev;

pub use error::FtqcError;
pub use error_budget::{
    estimate_logical_error_budget, LogicalErrorBudget, SurfaceCodeModel,
    MAX_RECOMMENDED_CODE_DISTANCE,
};
#[cfg(feature = "experimental-qldpc")]
pub use experimental_qldpc::{
    bb_144_12_12_gross, bb_72_12_6, bivariate_bicycle_code, estimate_qldpc_pcs_surgery,
    hypergraph_product, planar_surface_9_1_3, repetition_parity_check, steane_7_1_3, BinaryMatrix,
    CssCode, CssCodeSummary, QldpcSurgeryConfig, QldpcSurgeryReport,
};
pub use lattice_surgery::{
    compile_lattice_surgery, extract_pbc, pbc_to_verification_circuit, route_pbc_vdp,
    schedule_error_budget, validate_lattice_surgery_schedule, CodeFamily, DataPatchSpec, EdgeDir,
    GridCoord, LatticeFloorplan, LatticeSurgeryConfig, LatticeSurgerySchedule, PatchKind,
    PatchMove, PauliAxis, PauliTerm, PbcOp, PbcProgram, ScheduledSurgeryOp, SurgeryCycle,
};
pub use magic_state::{estimate_magic_state_demand, DistillationFactorySpec, MagicStateDemand};
pub use mcx::{
    synthesize_mcx, validate_mcx_spec, McxAncillaMode, McxConfig, McxSpec, McxSynthesisResult,
};
pub use resources::{
    classify_rotation_angle, estimate_ftqc_resources, AngleClass, CircuitFtqcResources,
    NonCliffordTAngle, CLIFFORD_T_ANGLE_TOL, TOFFOLI_T_COUNT, TOFFOLI_T_DEPTH,
};
pub use solovay_kitaev::{
    evaluate_sequence_matrix, group_commutator_decompose, peephole_simplify,
    phase_invariant_distance, spectral_norm_2x2, BasicApproximationNet, CliffordTGate,
    SolovayKitaevConfig, SolovayKitaevDecomposition, SolovayKitaevReport, SolovayKitaevResult,
};
