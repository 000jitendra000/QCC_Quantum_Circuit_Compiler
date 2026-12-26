//! 2D lattice-surgery compiler: patch floorplans, Pauli-Based Computation (`PBC`),
//! vertex-disjoint Dijkstra routing (`VDP`), movable logical patches, and independent
//! schedule validation (`ADR-0015`, `V4-S08.P131`).

pub mod floorplan;
pub mod pbc;
pub mod validator;
pub mod vdp_router;

use qcc::ir::circuit::Circuit;

use crate::error::FtqcError;
use crate::error_budget::{estimate_logical_error_budget, LogicalErrorBudget, SurfaceCodeModel};
use crate::resources::estimate_ftqc_resources;

pub use floorplan::{CodeFamily, DataPatchSpec, EdgeDir, GridCoord, LatticeFloorplan, PatchKind};
pub use pbc::{
    compress_pbc, extract_pbc, pbc_to_verification_circuit, FrameCliffordGate, PauliAxis,
    PauliTerm, PbcOp, PbcProgram,
};
pub use validator::{
    analyze_schedule_factory_contention, validate_lattice_surgery_schedule, FactoryContentionReport,
};
pub use vdp_router::{
    route_pbc_vdp, LatticeSurgeryConfig, LatticeSurgerySchedule, PatchMove, ScheduledSurgeryOp,
    SurgeryCycle,
};

/// End-to-end helper compiling a `Clifford+T` [`Circuit`] through `PBC` extraction,
/// optional `PBC` rotation compression, cycle-by-cycle `VDP` routing, and independent
/// schedule validation.
pub fn compile_lattice_surgery(
    circuit: &Circuit,
    floorplan: &LatticeFloorplan,
    config: &LatticeSurgeryConfig,
) -> Result<LatticeSurgerySchedule, FtqcError> {
    let raw_pbc = extract_pbc(circuit)?;
    let pbc = if config.enable_pbc_compression {
        compress_pbc(&raw_pbc)
    } else {
        raw_pbc
    };
    let schedule = route_pbc_vdp(&pbc, floorplan, config)?;
    validate_lattice_surgery_schedule(&schedule, floorplan)?;
    Ok(schedule)
}

/// Computes an optional surface-code [`LogicalErrorBudget`] from a compiled schedule and
/// optional [`SurfaceCodeModel`] (Explicit Unknown: returns `Ok(None)` when `model` is `None`).
pub fn schedule_error_budget(
    circuit: &Circuit,
    schedule: &LatticeSurgerySchedule,
    model: Option<&SurfaceCodeModel>,
    target_failure_prob: Option<f64>,
) -> Result<Option<LogicalErrorBudget>, FtqcError> {
    let resources = estimate_ftqc_resources(circuit)?;
    estimate_logical_error_budget(
        &resources,
        model,
        Some(schedule.logical_cycles),
        target_failure_prob,
    )
}
