//! Surface-code logical error budget estimation (`ADR-0015`, `V4-S08.P128`).
//!
//! Enforces the Explicit Unknown Principle: returns `Ok(None)` when either the
//! [`SurfaceCodeModel`] or `total_cycles` is `None`, never fabricating default hardware errors.

use serde::{Deserialize, Serialize};

use crate::error::FtqcError;
use crate::resources::CircuitFtqcResources;

/// Maximum odd code distance considered when recommending `recommended_min_distance`.
pub const MAX_RECOMMENDED_CODE_DISTANCE: usize = 99;

/// Exponential suppression surface-code error model:
/// `eps_L(d) = prefactor_a * (physical_error_rate / threshold_error_rate)^((d + 1) / 2)`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SurfaceCodeModel {
    /// Physical gate/measurement error rate `p` in `(0, threshold_error_rate)`.
    pub physical_error_rate: f64,
    /// Code threshold error rate `p_th` in `(0, 1)`.
    pub threshold_error_rate: f64,
    /// Dimensionless suppression prefactor `A > 0` (commonly ~0.03–0.1).
    pub prefactor_a: f64,
    /// Odd surface-code distance `d >= 3`.
    pub code_distance: usize,
    /// Optional syndrome-extraction cycle duration in nanoseconds (`None` = unknown).
    pub syndrome_cycle_ns: Option<f64>,
}

impl SurfaceCodeModel {
    /// Validates all physical parameters fail-closed.
    pub fn validate(&self) -> Result<(), FtqcError> {
        if !self.physical_error_rate.is_finite()
            || self.physical_error_rate <= 0.0
            || self.physical_error_rate >= 1.0
        {
            return Err(FtqcError::InvalidErrorModel(format!(
                "physical_error_rate must be finite in (0, 1) (got {})",
                self.physical_error_rate
            )));
        }
        if !self.threshold_error_rate.is_finite()
            || self.threshold_error_rate <= 0.0
            || self.threshold_error_rate >= 1.0
        {
            return Err(FtqcError::InvalidErrorModel(format!(
                "threshold_error_rate must be finite in (0, 1) (got {})",
                self.threshold_error_rate
            )));
        }
        if self.physical_error_rate >= self.threshold_error_rate {
            return Err(FtqcError::InvalidErrorModel(format!(
                "physical_error_rate ({}) must be strictly below threshold_error_rate ({})",
                self.physical_error_rate, self.threshold_error_rate
            )));
        }
        if !self.prefactor_a.is_finite() || self.prefactor_a <= 0.0 {
            return Err(FtqcError::InvalidErrorModel(format!(
                "prefactor_a must be finite and > 0 (got {})",
                self.prefactor_a
            )));
        }
        if self.code_distance < 3 || self.code_distance & 1 == 0 {
            return Err(FtqcError::InvalidErrorModel(format!(
                "code_distance must be odd and >= 3 (got {})",
                self.code_distance
            )));
        }
        if let Some(cyc) = self.syndrome_cycle_ns {
            if !cyc.is_finite() || cyc <= 0.0 {
                return Err(FtqcError::InvalidErrorModel(format!(
                    "syndrome_cycle_ns must be finite and > 0 (got {cyc})"
                )));
            }
        }
        Ok(())
    }

    /// Computes per-syndrome-cycle logical error rate `eps_L(d)` for any odd `d >= 3`.
    pub fn logical_error_per_cycle(&self, distance: usize) -> f64 {
        let ratio = self.physical_error_rate / self.threshold_error_rate;
        let exponent = distance.div_ceil(2) as i32;
        (self.prefactor_a * ratio.powi(exponent)).clamp(0.0, 1.0)
    }
}

/// Logical error budget estimate for an FTQC circuit execution.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LogicalErrorBudget {
    /// Code distance evaluated.
    pub code_distance: usize,
    /// Per-qubit, per-syndrome-cycle logical error rate `eps_L(d)`.
    pub logical_error_per_cycle: f64,
    /// Total spacetime volume `logical_qubits * total_cycles`.
    pub total_spacetime_volume_cycles: u128,
    /// Overall circuit logical failure probability `1 - (1 - eps_L)^V`.
    pub estimated_circuit_failure_prob: f64,
    /// Smallest odd distance `d >= 3` achieving `estimated_circuit_failure_prob <= target`, if requested.
    pub recommended_min_distance: Option<usize>,
    /// Total estimated runtime in nanoseconds (`None` when `syndrome_cycle_ns` is `None`).
    pub total_runtime_ns: Option<f64>,
    /// Explicit modeling disclaimer.
    pub provenance_note: String,
}

fn failure_prob_for_volume(eps_l: f64, volume: u128) -> f64 {
    if volume == 0 || eps_l <= 0.0 {
        return 0.0;
    }
    if eps_l >= 1.0 {
        return 1.0;
    }
    (-((volume as f64) * (-eps_l).ln_1p()).exp_m1()).clamp(0.0, 1.0)
}

/// Estimates logical error budget from `resources` and optional hardware/schedule inputs.
///
/// Returns `Ok(None)` when `model` or `total_cycles` is `None` (Explicit Unknown Principle).
pub fn estimate_logical_error_budget(
    resources: &CircuitFtqcResources,
    model: Option<&SurfaceCodeModel>,
    total_cycles: Option<usize>,
    target_failure_prob: Option<f64>,
) -> Result<Option<LogicalErrorBudget>, FtqcError> {
    let (Some(m), Some(cycles)) = (model, total_cycles) else {
        return Ok(None);
    };
    m.validate()?;
    if let Some(target) = target_failure_prob {
        if !target.is_finite() || target <= 0.0 || target >= 1.0 {
            return Err(FtqcError::InvalidErrorModel(format!(
                "target_failure_prob must be finite in (0, 1) (got {target})"
            )));
        }
    }

    let volume = (resources.logical_qubits as u128).saturating_mul(cycles as u128);
    let eps_l = m.logical_error_per_cycle(m.code_distance);
    let p_fail = failure_prob_for_volume(eps_l, volume);

    let recommended_min_distance = target_failure_prob.and_then(|target| {
        let mut d = 3usize;
        while d <= MAX_RECOMMENDED_CODE_DISTANCE {
            let e = m.logical_error_per_cycle(d);
            if failure_prob_for_volume(e, volume) <= target {
                return Some(d);
            }
            d += 2;
        }
        None
    });

    let total_runtime_ns = m.syndrome_cycle_ns.map(|c_ns| c_ns * cycles as f64);

    Ok(Some(LogicalErrorBudget {
        code_distance: m.code_distance,
        logical_error_per_cycle: eps_l,
        total_spacetime_volume_cycles: volume,
        estimated_circuit_failure_prob: p_fail,
        recommended_min_distance,
        total_runtime_ns,
        provenance_note: "Analytical exponential-suppression surface-code proxy (not a stabilizer/Monte-Carlo decoder simulation).".to_string(),
    }))
}
