//! Generic quantum hardware target data model.
//!
//! Provides target modeling, physical qubit identification, operation descriptors,
//! directed/undirected physical connectivity graphs, timing/calibration databases with provenance,
//! capability queries, and cost models.
//!
//! # Core Invariants
//! - **No Hardcoded Vendor Bases**: Hardware capabilities, operations, and couplings are
//!   dynamically defined per `Target`.
//! - **Decoupled Identity**: Hardware-native operations (`TargetOpId`) are strictly separate
//!   from the universal logical gate catalog (`GateId`).
//! - **Typed Physical Qubits**: Physical qubits are represented by [`PhysicalQubitId`], distinct
//!   from logical [`crate::ir::wire::QubitId`].
//! - **Operation-Specific Directionality**: Directed asymmetric couplings (such as $CX$) and
//!   symmetric undirected couplings (such as $CZ$) are strictly non-interchangeable.
//! - **The Explicit Unknown Principle**: Missing calibration and timing metrics are represented
//!   as `MetricValue::Absent` or `DurationCost::Incomplete`/`Unknown`, **never defaulted to zero**.

pub mod calibration;
pub mod connectivity;
pub mod cost;
pub mod direction;
pub mod error;
pub mod legality;
pub mod metrics;
pub mod model;
pub mod modular;
pub mod operation;
pub mod query;
pub mod resources;
pub mod synthesis_basis;
pub mod timing;
pub mod topologies;
pub mod zoned;

pub use calibration::{
    canonical_qubit_pair, parse_timestamp_to_epoch_seconds, Provenance, QubitCalibration,
    QubitCalibrationEntry, TargetCalibration, TupleCalibration, TupleCalibrationEntry,
};
pub use connectivity::{CouplingEdge, CouplingGraph, Directionality, OperationConnectivity};
pub use cost::{CircuitCost, CostModel, CostWeights, OperationCost};
pub use direction::{DirectionError, DirectionStatus};
pub use error::{TargetError, TargetResult};
pub use legality::{
    TargetLegalityError, TargetLegalityPass, TargetLegalityReport, TargetLegalityValidator,
    TargetViolation,
};
pub use metrics::{DurationCost, ErrorCost, MetricKind, MetricValue};
pub use model::{DynamicCapabilities, Target, TargetBuilder};
pub use modular::{
    CoreDescriptor, CoreId, CoreQubitRole, InterCoreLink, InterCoreLinkKind, LinkId,
    ModularTopology,
};
pub use operation::{
    PhysicalQubitId, TargetOpId, TargetOperationBuilder, TargetOperationDescriptor,
};
pub use query::{LegalityError, TargetQuery};
pub use resources::{
    ExclusionCondition, MutualExclusionRule, QubitReadoutLineEntry, ResourceCapacityEntry,
    ResourceConflict, ResourceId, ResourceModel, ResourceRequirement, ResourceUsageMode,
    TupleResourceRequirementEntry,
};
pub use synthesis_basis::SingleQubitBasis;
pub use timing::{
    DurationUnit, HardwareDuration, OperationDuration, ReadoutTiming, ReadoutTimingEntry,
    ResetTiming, ResetTimingEntry, TimingModel, TupleDurationEntry,
};
pub use topologies::{
    analyze_topology_invariants, google_grid_cz, google_grid_iswap, grid_coupling, grid_target,
    heavy_hex_127, heavy_hex_127_coupling, heavy_hex_127_ecr, heavy_hex_133,
    heavy_hex_133_coupling, heavy_hex_133_fractional, heavy_hex_156, heavy_hex_156_coupling,
    heavy_hex_156_fractional, heavy_hex_27, heavy_hex_27_coupling, heavy_hex_27_ecr, heavy_hex_65,
    heavy_hex_65_coupling, heron_line_5_fractional, modular_multi_core_target,
    neutral_atom_kings_grid, trapped_ion_rxx, trapped_ion_rzz, zoned_neutral_atom_target,
    TopologyGraphSummary,
};
pub use zoned::{
    AodConstraints, SiteCoordinate, ZoneDescriptor, ZoneId, ZoneKind, ZoneRect, ZonedArchitecture,
};
