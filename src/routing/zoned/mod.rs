//! Zoned neutral-atom `ReconfigurableMapper`, `AtomShuttlingPlanner`, and AOD non-crossing
//! validator (`ADR-0013`, `V4-S06.P120`).
//!
//! All data models and planners are 100% pure safe Rust, deterministic (`BTreeMap` / `BTreeSet`
//! / `Vec`), and honor the Explicit Unknown Principle (`Option<f64>` shuttling durations stay
//! `None` when speed/transfer duration metadata is absent).

pub mod aod_validator;
pub mod planner;
pub mod traits;

pub use aod_validator::{validate_aod_batch, validate_shuttling_plan, AodViolation};
pub use planner::{
    split_into_non_crossing_batches, GreedyZonedMapper, LayeredShuttlingPlanner,
    ZonedNeutralAtomMapper,
};
pub use traits::{
    AodMoveBatch, AtomMove, AtomPlacement, AtomShuttlingPlanner, ReconfigurableMapper, ShuttleStep,
    ShuttlingPlan, ShuttlingStage, ShuttlingStageKind, ZoneStageAssignment, ZonedRoutingError,
};
