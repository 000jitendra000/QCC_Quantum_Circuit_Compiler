//! Experimental Pauli-Check Sandwiching (`PCS`) & lifted-surgery resource accounting
//! (`ADR-0015`, `V4-S08.P132.T04`).
//!
//! Enforces the Explicit Unknown Principle: `estimated_distance`, `surface_code_equivalent_qubits`,
//! `qubit_overhead_ratio_vs_surface`, and `estimated_physical_time_ns` stay strictly `None`
//! whenever the required code distance or physical cycle duration is unknown.

use serde::{Deserialize, Serialize};

use crate::error::FtqcError;
use crate::experimental_qldpc::css::{CssCode, CssCodeSummary};
use crate::experimental_qldpc::QUARANTINE_NOTICE;
use crate::lattice_surgery::pbc::PbcProgram;

/// Configuration for PCS / lifted-surgery analytical resource accounting.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct QldpcSurgeryConfig {
    /// Bridge ancilla qubits allocated per check weight during lifted surgery (`>= 1`).
    pub bridge_ancillas_per_check: usize,
    /// Syndrome-cycle overhead factor per logical surgery round (`>= 1`).
    pub pcs_overhead_factor: usize,
    /// Optional physical duration of one syndrome-extraction cycle in ns (`None` = unknown).
    pub cycle_time_ns: Option<f64>,
}

impl Default for QldpcSurgeryConfig {
    fn default() -> Self {
        Self {
            bridge_ancillas_per_check: 2,
            pcs_overhead_factor: 1,
            cycle_time_ns: None,
        }
    }
}

/// Experimental PCS / lifted-surgery resource accounting report.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QldpcSurgeryReport {
    /// Validated CSS code summary (`n`, `k`, `rank(H_X)`, `rank(H_Z)`, weights).
    pub code_summary: CssCodeSummary,
    /// Logical qubits in the target PBC program.
    pub logical_qubits_required: usize,
    /// Number of qLDPC code blocks required (`ceil(logical_qubits_required / k)`).
    pub code_blocks_needed: usize,
    /// Total physical data qubits across all qLDPC blocks.
    pub physical_data_qubits: usize,
    /// Total check-ancilla qubits across all qLDPC blocks.
    pub check_ancilla_qubits: usize,
    /// Extra bridge ancillas provisioned for lifted surgery / PCS checks.
    pub pcs_bridge_ancillas: usize,
    /// Total physical qubits (`data + check_ancillas + pcs_bridge`).
    pub total_qldpc_physical_qubits: usize,
    /// Rotated surface-code physical qubits at matched distance `d` (`None` if `d` unknown).
    pub surface_code_equivalent_qubits: Option<usize>,
    /// Physical qubit ratio `total_qldpc / surface_equivalent` (`< 1.0` = qLDPC saving).
    pub qubit_overhead_ratio_vs_surface: Option<f64>,
    /// Number of `MagicRotation` (`T`-like) operations in the PBC workload.
    pub t_rotations: usize,
    /// Number of `PauliMeasure` operations in the PBC workload.
    pub pauli_measurements: usize,
    /// Analytical syndrome-cycle count estimate.
    pub estimated_logical_cycles: usize,
    /// Proven/supplied code distance (`None` = unknown).
    pub estimated_distance: Option<usize>,
    /// Physical wall time in ns (`None` when `cycle_time_ns` is omitted).
    pub estimated_physical_time_ns: Option<f64>,
    /// Explicit experimental stability quarantine notice.
    pub quarantine_notice: String,
}

/// Estimates experimental qLDPC PCS / lifted-surgery resources for executing `pbc` on `code`.
pub fn estimate_qldpc_pcs_surgery(
    code: &CssCode,
    pbc: &PbcProgram,
    config: &QldpcSurgeryConfig,
) -> Result<QldpcSurgeryReport, FtqcError> {
    if config.bridge_ancillas_per_check == 0 || config.pcs_overhead_factor == 0 {
        return Err(FtqcError::LatticeSurgeryError(
            "bridge_ancillas_per_check and pcs_overhead_factor must be >= 1".to_string(),
        ));
    }
    if let Some(t_ns) = config.cycle_time_ns {
        if !t_ns.is_finite() || t_ns <= 0.0 {
            return Err(FtqcError::LatticeSurgeryError(format!(
                "cycle_time_ns must be finite and > 0 (got {t_ns})"
            )));
        }
    }

    let summary = code.summary()?;
    if summary.num_logical_qubits == 0 {
        return Err(FtqcError::LatticeSurgeryError(format!(
            "CSS code '{}' encodes k=0 logical qubits",
            summary.name
        )));
    }
    if pbc.num_qubits == 0 {
        return Err(FtqcError::LatticeSurgeryError(
            "PBC program must have at least 1 logical qubit".to_string(),
        ));
    }

    let blocks = pbc.num_qubits.div_ceil(summary.num_logical_qubits);
    let physical_data_qubits = blocks.saturating_mul(summary.num_physical_qubits);
    let check_ancilla_qubits = blocks.saturating_mul(summary.num_x_checks + summary.num_z_checks);
    let pcs_bridge_ancillas = summary
        .max_check_weight
        .saturating_mul(config.bridge_ancillas_per_check);
    let total_qldpc_physical_qubits = physical_data_qubits
        .saturating_add(check_ancilla_qubits)
        .saturating_add(pcs_bridge_ancillas);

    let (surface_code_equivalent_qubits, qubit_overhead_ratio_vs_surface) = match summary.distance {
        Some(d) => {
            // Rotated surface code uses `2 d^2 - 1` physical qubits per logical qubit.
            let per_logical = 2usize.saturating_mul(d).saturating_mul(d).saturating_sub(1);
            let surf_total = pbc.num_qubits.saturating_mul(per_logical);
            let ratio = total_qldpc_physical_qubits as f64 / surf_total.max(1) as f64;
            (Some(surf_total), Some(ratio))
        }
        None => (None, None),
    };

    let t_rotations = pbc.ops.iter().filter(|o| o.requires_factory()).count();
    let pauli_measurements = pbc.ops.len() - t_rotations;
    let base_cycles = pbc.ops.len().max(1);
    let estimated_logical_cycles = base_cycles.saturating_mul(config.pcs_overhead_factor);
    let estimated_physical_time_ns = config
        .cycle_time_ns
        .map(|c_ns| c_ns * estimated_logical_cycles as f64);

    Ok(QldpcSurgeryReport {
        estimated_distance: summary.distance,
        code_summary: summary,
        logical_qubits_required: pbc.num_qubits,
        code_blocks_needed: blocks,
        physical_data_qubits,
        check_ancilla_qubits,
        pcs_bridge_ancillas,
        total_qldpc_physical_qubits,
        surface_code_equivalent_qubits,
        qubit_overhead_ratio_vs_surface,
        t_rotations,
        pauli_measurements,
        estimated_logical_cycles,
        estimated_physical_time_ns,
        quarantine_notice: QUARANTINE_NOTICE.to_string(),
    })
}
