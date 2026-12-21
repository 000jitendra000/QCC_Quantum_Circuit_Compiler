//! Isolated fault-tolerant quantum computing (`FTQC`) crate for QCC (`ADR-0015`).
//!
//! Strictly one-way dependency: `qcc-ftqc` depends on `qcc`; root `qcc` NEVER depends on
//! `qcc-ftqc`. Contains zero `unsafe` code and deterministic `BTreeMap`/`Vec` structures only.
//!
//! - Phase 128 (`V4-S08.P128`): exact `T`-count, DAG `T`-depth, magic-state demand, and
//!   analytical surface-code logical error-budget estimation.
//! - Quarantined `experimental-qldpc` feature is OFF by default (Phase 132).

pub mod error;
pub mod error_budget;
pub mod magic_state;
pub mod resources;

pub use error::FtqcError;
pub use error_budget::{
    estimate_logical_error_budget, LogicalErrorBudget, SurfaceCodeModel,
    MAX_RECOMMENDED_CODE_DISTANCE,
};
pub use magic_state::{estimate_magic_state_demand, DistillationFactorySpec, MagicStateDemand};
pub use resources::{
    classify_rotation_angle, estimate_ftqc_resources, AngleClass, CircuitFtqcResources,
    NonCliffordTAngle, CLIFFORD_T_ANGLE_TOL, TOFFOLI_T_COUNT, TOFFOLI_T_DEPTH,
};
