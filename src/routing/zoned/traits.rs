//! Provider-neutral traits and deterministic IR types for zoned neutral-atom shuttling
//! (`ADR-0013`, `V4-S06.P120.T01`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::ir::circuit::Circuit;
use crate::routing::layout_map::LogicalQubitId;
use crate::target::error::TargetError;
use crate::target::operation::PhysicalQubitId;
use crate::target::zoned::{SiteCoordinate, ZoneId};
use crate::target::Target;

/// Deterministic injective mapping from logical atoms to physical zoned sites.
pub type AtomPlacement = BTreeMap<LogicalQubitId, PhysicalQubitId>;

/// A single atom translation inside a parallel AOD move batch.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AtomMove {
    /// Logical atom being moved.
    pub atom: LogicalQubitId,
    /// Starting physical site ID.
    pub from_site: PhysicalQubitId,
    /// Destination physical site ID.
    pub to_site: PhysicalQubitId,
    /// Starting 2D micrometer coordinate.
    pub start: SiteCoordinate,
    /// Destination 2D micrometer coordinate.
    pub end: SiteCoordinate,
    /// Home zone containing `from_site`.
    pub from_zone: ZoneId,
    /// Destination zone containing `to_site`.
    pub to_zone: ZoneId,
}

impl AtomMove {
    /// Returns the Euclidean displacement of this move in micrometers (`um`).
    #[inline]
    pub fn distance_um(&self) -> f64 {
        (self.end.x_um - self.start.x_um).hypot(self.end.y_um - self.start.y_um)
    }
}

/// One parallel acousto-optic deflector (`AOD`) movement step.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AodMoveBatch {
    /// Zero-based sequential batch/step index within the full plan.
    pub step_index: usize,
    /// Concurrent atom moves executed together under one AOD product grid.
    pub moves: Vec<AtomMove>,
    /// Optional duration of this move step in nanoseconds (`None` = unknown, never fabricated).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ns: Option<f64>,
}

/// Type alias matching terminology used in `ADR-0013` shuttle-step descriptions.
pub type ShuttleStep = AodMoveBatch;

impl AodMoveBatch {
    /// Returns the maximum single-atom Euclidean displacement inside this batch (`um`).
    pub fn max_distance_um(&self) -> f64 {
        self.moves
            .iter()
            .map(AtomMove::distance_um)
            .fold(0.0_f64, f64::max)
    }

    /// Returns the sum of Euclidean displacements across all moves inside this batch (`um`).
    pub fn total_distance_um(&self) -> f64 {
        self.moves.iter().map(AtomMove::distance_um).sum()
    }
}

/// Functional stage category in a zoned neutral-atom execution plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ShuttlingStageKind {
    /// Moving active qubits from `Storage` into `Entangling`.
    StorageToEntangling,
    /// Executing parallel Rydberg entangling gates inside `Entangling`.
    Entangling,
    /// Returning idle/completed qubits from `Entangling` back to `Storage`.
    EntanglingToStorage,
    /// Moving measured qubits from `Storage` into `Readout`.
    StorageToReadout,
    /// General zone-to-zone reconfiguration stage.
    Reconfigure,
}

/// One logical stage inside a [`ShuttlingPlan`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShuttlingStage {
    /// Zero-based stage index.
    pub stage_index: usize,
    /// Functional stage kind.
    pub kind: ShuttlingStageKind,
    /// Optional circuit slice index associated with this stage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slice_index: Option<usize>,
    /// Conflict-free non-crossing AOD move batches executed in order during this stage.
    pub batches: Vec<AodMoveBatch>,
    /// Two-qubit entangling gates executed during this stage:
    /// `(logical_q0, logical_q1, phys_site_0, phys_site_1)`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub entangling_pairs: Vec<(
        LogicalQubitId,
        LogicalQubitId,
        PhysicalQubitId,
        PhysicalQubitId,
    )>,
    /// Complete logical-to-physical atom placement after this stage finishes.
    pub placement_after: AtomPlacement,
}

/// High-level zone assignment emitted by a [`ReconfigurableMapper`] before AOD batch splitting.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ZoneStageAssignment {
    /// Circuit slice index.
    pub slice_index: usize,
    /// Paired active 2Q logical operands mapped to distinct `Entangling` zone sites.
    pub entangling_pairs: Vec<(
        LogicalQubitId,
        LogicalQubitId,
        PhysicalQubitId,
        PhysicalQubitId,
    )>,
    /// Logical qubits measured after this slice.
    pub measured_qubits: Vec<LogicalQubitId>,
}

/// Complete deterministic shuttling plan for a zoned neutral-atom processor (`ADR-0013`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShuttlingPlan {
    /// Target device identifier.
    pub target_name: String,
    /// Initial atom placement at start of execution.
    pub initial_placement: AtomPlacement,
    /// Final atom placement after all stages complete.
    pub final_placement: AtomPlacement,
    /// Ordered execution stages (`Storage -> Entangling -> Storage -> Readout`).
    pub stages: Vec<ShuttlingStage>,
    /// Total number of individual atom moves across all batches.
    pub total_moves: usize,
    /// Total number of sequential AOD move batches across all stages.
    pub total_batches: usize,
    /// Total cumulative Euclidean shuttling distance in micrometers (`um`).
    pub total_distance_um: f64,
    /// Total shuttling duration in nanoseconds (`Some` iff every batch has known duration).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_duration_ns: Option<f64>,
    /// Maximum number of atoms moved concurrently inside any single batch.
    pub max_parallel_moves: usize,
}

/// Structured error returned by zoned neutral-atom mappers, planners, and validators.
#[derive(Clone, Debug, PartialEq, Error)]
pub enum ZonedRoutingError {
    /// Target does not declare a [`crate::target::ZonedArchitecture`].
    #[error("target '{target}' does not declare a zoned_architecture (ADR-0013)")]
    NotZonedTarget {
        /// Target name.
        target: String,
    },

    /// Circuit contains dynamic `ControlFlow` not supported in zoned planning.
    #[error("zoned neutral-atom planning does not support dynamic control_flow operations")]
    UnsupportedControlFlow,

    /// Target zoned architecture lacks required AOD constraints.
    #[error("target '{target}' zoned_architecture lacks explicit aod constraints")]
    MissingAodConstraints {
        /// Target name.
        target: String,
    },

    /// Required 2D coordinate missing from `ZonedArchitecture::site_coordinates`.
    #[error("missing 2D site coordinate for physical site {site}")]
    MissingSiteCoordinate {
        /// Physical site missing coordinates.
        site: PhysicalQubitId,
    },

    /// Circuit requirements exceed zone capacity.
    #[error("insufficient {zone_kind} zone capacity: need {required}, available {available}")]
    InsufficientZoneCapacity {
        /// Zone role label.
        zone_kind: String,
        /// Required sites/atoms.
        required: usize,
        /// Available sites/atoms.
        available: usize,
    },

    /// Invalid planner configuration or inconsistent move input.
    #[error("invalid zoned routing configuration: {reason}")]
    InvalidConfig {
        /// Failure detail.
        reason: String,
    },

    /// Emitted shuttling plan failed independent AOD validation.
    #[error("shuttling plan failed AOD validation: {details}")]
    ValidationFailed {
        /// Formatted violation details.
        details: String,
    },

    /// Underlying DAG error during slicing.
    #[error("circuit DAG error during zoned planning: {0}")]
    DagError(String),

    /// Target model validation error.
    #[error("target error: {0}")]
    Target(#[from] TargetError),
}

/// Provider-neutral trait mapping circuit operations into functional neutral-atom zones.
pub trait ReconfigurableMapper {
    /// Maps `circuit` slices onto the functional zones of `target`.
    fn map_to_zones(
        &self,
        circuit: &Circuit,
        target: &Target,
    ) -> Result<Vec<ZoneStageAssignment>, ZonedRoutingError>;
}

/// Provider-neutral trait planning conflict-free AOD shuttling schedules over zoned targets.
pub trait AtomShuttlingPlanner {
    /// Generates a validated [`ShuttlingPlan`] for `circuit` on zoned `target`.
    fn plan_shuttling(
        &self,
        circuit: &Circuit,
        target: &Target,
    ) -> Result<ShuttlingPlan, ZonedRoutingError>;
}
