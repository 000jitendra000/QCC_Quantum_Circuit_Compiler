//! Magic-state factory demand estimation (`ADR-0015`, `V4-S08.P128`).
//!
//! Enforces the Explicit Unknown Principle: optional runtime and footprint fields stay
//! strictly `None` when not supplied by the factory specification.

use serde::{Deserialize, Serialize};

use crate::error::FtqcError;
use crate::resources::CircuitFtqcResources;

/// Hardware magic-state distillation factory specification.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DistillationFactorySpec {
    /// Human-readable factory identifier (e.g. `"15-to-1_d11"`).
    pub name: String,
    /// Odd surface-code distance used by the factory (`>= 3`).
    pub code_distance: usize,
    /// Output distilled `|T>` state logical error rate in `(0.0, 1.0)`.
    pub output_error_rate: f64,
    /// Number of distilled `|T>` states emitted per distillation round (`>= 1`).
    pub t_states_per_round: usize,
    /// Optional wall-clock duration of one distillation round in nanoseconds (`None` = unknown).
    pub cycle_time_ns: Option<f64>,
    /// Optional physical qubit footprint per factory instance (`None` = unknown).
    pub footprint_qubits: Option<usize>,
}

impl DistillationFactorySpec {
    /// Validates all factory invariants fail-closed.
    pub fn validate(&self) -> Result<(), FtqcError> {
        if self.name.trim().is_empty() {
            return Err(FtqcError::InvalidFactorySpec(
                "factory name cannot be empty".to_string(),
            ));
        }
        if self.code_distance < 3 || self.code_distance & 1 == 0 {
            return Err(FtqcError::InvalidFactorySpec(format!(
                "code_distance must be odd and >= 3 (got {})",
                self.code_distance
            )));
        }
        if !self.output_error_rate.is_finite()
            || self.output_error_rate <= 0.0
            || self.output_error_rate >= 1.0
        {
            return Err(FtqcError::InvalidFactorySpec(format!(
                "output_error_rate must be finite in (0, 1) (got {})",
                self.output_error_rate
            )));
        }
        if self.t_states_per_round == 0 {
            return Err(FtqcError::InvalidFactorySpec(
                "t_states_per_round must be >= 1".to_string(),
            ));
        }
        if let Some(t_ns) = self.cycle_time_ns {
            if !t_ns.is_finite() || t_ns <= 0.0 {
                return Err(FtqcError::InvalidFactorySpec(format!(
                    "cycle_time_ns must be finite and > 0 (got {t_ns})"
                )));
            }
        }
        if let Some(fp) = self.footprint_qubits {
            if fp == 0 {
                return Err(FtqcError::InvalidFactorySpec(
                    "footprint_qubits must be >= 1 when specified".to_string(),
                ));
            }
        }
        Ok(())
    }
}

/// Estimated magic-state consumption for a compiled FTQC circuit.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MagicStateDemand {
    /// Factory name used for the estimate.
    pub factory_name: String,
    /// Total distilled `|T>` states demanded by the circuit's exact `T`-count.
    pub t_states_required: usize,
    /// Distillation rounds required on a single factory (`ceil(t_states / t_states_per_round)`).
    pub distillation_rounds: usize,
    /// Estimated total distillation time in nanoseconds (`None` when `cycle_time_ns` is `None`).
    pub estimated_time_ns: Option<f64>,
    /// Physical qubit footprint of one factory (`None` when `footprint_qubits` is `None`).
    pub estimated_footprint_qubits: Option<usize>,
    /// Union-bound magic-state infidelity contribution `1 - (1 - eps_T)^N_T`.
    pub magic_state_failure_prob: f64,
    /// `true` iff `resources.is_exact_clifford_t` and `!resources.has_unbounded_loop`.
    pub is_exact_bound: bool,
}

/// Computes magic-state demand for `resources` using `factory`.
pub fn estimate_magic_state_demand(
    resources: &CircuitFtqcResources,
    factory: &DistillationFactorySpec,
) -> Result<MagicStateDemand, FtqcError> {
    factory.validate()?;
    let t_req = resources.t_count;
    let rounds = if t_req == 0 {
        0
    } else {
        t_req.div_ceil(factory.t_states_per_round)
    };
    let estimated_time_ns = factory.cycle_time_ns.map(|c| c * rounds as f64);
    let fail_prob = if t_req == 0 {
        0.0
    } else {
        -((t_req as f64) * (-factory.output_error_rate).ln_1p()).exp_m1()
    };

    Ok(MagicStateDemand {
        factory_name: factory.name.clone(),
        t_states_required: t_req,
        distillation_rounds: rounds,
        estimated_time_ns,
        estimated_footprint_qubits: factory.footprint_qubits,
        magic_state_failure_prob: fail_prob.clamp(0.0, 1.0),
        is_exact_bound: resources.is_exact_clifford_t && !resources.has_unbounded_loop,
    })
}
