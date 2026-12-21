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
//! - Quarantined `experimental-qldpc` feature is OFF by default (Phase 132).

pub mod error;
pub mod error_budget;
pub mod magic_state;
pub mod mcx;
pub mod resources;
pub mod solovay_kitaev;

pub use error::FtqcError;
pub use error_budget::{
    estimate_logical_error_budget, LogicalErrorBudget, SurfaceCodeModel,
    MAX_RECOMMENDED_CODE_DISTANCE,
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
