//! Magic-state factory demand estimation and literature-parameterized distillation
//! factory catalog (`ADR-0015`, `V4-S08.P128`, Track C Phase C3).
//!
//! Enforces the Explicit Unknown Principle: optional runtime and footprint fields stay
//! strictly `None` when not supplied by the factory specification.
//!
//! Factory catalog parameters are analytical proxies modeled after:
//! - D. Litinski, *Magic State Distillation: Not as Costly as You Think*, Quantum 3, 205 (2019).
//! - D. Litinski, *A Game of Surface Codes*, Quantum 3, 128 (2019).
//!
//! They are deterministic closed-form models (not Monte-Carlo stabilizer simulations).

use serde::{Deserialize, Serialize};

use crate::error::FtqcError;
use crate::resources::CircuitFtqcResources;

/// Litinski-style magic-state distillation factory presets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum MagicStateFactoryPreset {
    /// Compact single-level `(15-to-1)_{7,3,3}` factory (`1` `T` state / round).
    Litinski15To1Compact,
    /// Mid-tier single-level `(15-to-1)_{11,5,5}` factory (`1` `T` state / round).
    Litinski15To1Standard,
    /// Throughput-oriented `20-to-4` batch factory (`4` `T` states / round).
    Litinski20To4Batch,
    /// High-fidelity single-level `(15-to-1)_{17,7,7}` factory (`1` `T` state / round).
    Litinski15To1High,
    /// Concatenated two-level `(15-to-1)^2` factory reaching `<= 1e-15` at `p = 1e-3`.
    Litinski15To1TwoLevel,
}

impl MagicStateFactoryPreset {
    /// Ordered list of all built-in factory presets (from compact to ultra-high fidelity).
    pub const fn all() -> [Self; 5] {
        [
            Self::Litinski15To1Compact,
            Self::Litinski15To1Standard,
            Self::Litinski20To4Batch,
            Self::Litinski15To1High,
            Self::Litinski15To1TwoLevel,
        ]
    }

    /// Returns the concrete [`DistillationFactoryModel`] for this preset.
    pub const fn model(self) -> DistillationFactoryModel {
        match self {
            Self::Litinski15To1Compact => DistillationFactoryModel {
                preset: self,
                name: "15-to-1_7_3_3_compact",
                code_distance: 7,
                footprint_qubits: 810,
                distillation_cycles: 18,
                output_t_states_per_round: 1,
            },
            Self::Litinski15To1Standard => DistillationFactoryModel {
                preset: self,
                name: "15-to-1_11_5_5_standard",
                code_distance: 11,
                footprint_qubits: 2_300,
                distillation_cycles: 30,
                output_t_states_per_round: 1,
            },
            Self::Litinski20To4Batch => DistillationFactoryModel {
                preset: self,
                name: "20-to-4_batch",
                code_distance: 11,
                footprint_qubits: 4_200,
                distillation_cycles: 42,
                output_t_states_per_round: 4,
            },
            Self::Litinski15To1High => DistillationFactoryModel {
                preset: self,
                name: "15-to-1_17_7_7_high",
                code_distance: 17,
                footprint_qubits: 5_700,
                distillation_cycles: 42,
                output_t_states_per_round: 1,
            },
            Self::Litinski15To1TwoLevel => DistillationFactoryModel {
                preset: self,
                name: "15-to-1_two_level",
                code_distance: 17,
                footprint_qubits: 16_400,
                distillation_cycles: 72,
                output_t_states_per_round: 1,
            },
        }
    }
}

/// Validates a physical gate error rate for the Litinski factory catalog (`0 < p < 0.01`).
fn validate_physical_error_rate(p: f64) -> Result<(), FtqcError> {
    if !p.is_finite() || p <= 0.0 || p >= 0.01 {
        return Err(FtqcError::InvalidFactorySpec(format!(
            "physical error rate p must be finite in (0, 0.01) (got {p})"
        )));
    }
    Ok(())
}

/// Parameterized analytical model of a magic-state distillation factory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DistillationFactoryModel {
    /// Catalog preset identifier.
    pub preset: MagicStateFactoryPreset,
    /// Stable human-readable identifier.
    pub name: &'static str,
    /// Representative odd outer surface-code distance (`>= 3`).
    pub code_distance: usize,
    /// Physical qubit footprint per factory instance.
    pub footprint_qubits: usize,
    /// Duration of one distillation round in surface-code cycles.
    pub distillation_cycles: usize,
    /// Number of distilled `|T⟩` states output per round.
    pub output_t_states_per_round: usize,
}

impl DistillationFactoryModel {
    /// Computes the distilled `|T⟩` output logical error rate at physical error rate `p`.
    ///
    /// Fails closed unless `0.0 < p < 0.01`. Combines cubic distillation suppression
    /// (`35 * p^3` for `15-to-1`-class blocks) with the finite-distance surface-code error floor
    /// (`r = p / 0.01`).
    pub fn output_error_rate(&self, p: f64) -> Result<f64, FtqcError> {
        validate_physical_error_rate(p)?;
        let r = p / 0.01;
        let p_out = match self.preset {
            MagicStateFactoryPreset::Litinski15To1Compact => {
                35.0 * p.powi(3) + 5.0e-4 * r.powi(2) + 1.0e-4 * r.powi(4)
            }
            MagicStateFactoryPreset::Litinski15To1Standard => {
                35.0 * p.powi(3) + 5.0e-4 * r.powi(3) + 1.0e-4 * r.powi(6)
            }
            MagicStateFactoryPreset::Litinski20To4Batch => {
                35.0 * p.powi(3) + 2.5e-4 * r.powi(3) + 5.0e-5 * r.powi(6)
            }
            MagicStateFactoryPreset::Litinski15To1High => {
                35.0 * p.powi(3) + 5.0e-4 * r.powi(4) + 1.0e-4 * r.powi(9)
            }
            MagicStateFactoryPreset::Litinski15To1TwoLevel => {
                let p_l1 = MagicStateFactoryPreset::Litinski15To1Standard
                    .model()
                    .output_error_rate(p)?;
                35.0 * p_l1.powi(3) + 1.0e-7 * r.powi(9)
            }
        };
        Ok(p_out.clamp(f64::MIN_POSITIVE, 1.0 - f64::EPSILON))
    }

    /// Physical qubit footprint per factory instance.
    #[inline]
    pub const fn footprint_physical_qubits(&self) -> usize {
        self.footprint_qubits
    }

    /// Distillation round duration in surface-code cycles.
    #[inline]
    pub const fn distillation_cycles(&self) -> usize {
        self.distillation_cycles
    }

    /// Distilled `|T⟩` states produced per distillation round.
    #[inline]
    pub const fn output_t_states_per_round(&self) -> usize {
        self.output_t_states_per_round
    }

    /// Materializes a [`DistillationFactorySpec`] at physical error rate `p`.
    ///
    /// Preserves explicit `None` when `code_cycle_ns` is `None` (never fabricates wall-clock
    /// cycle times).
    pub fn to_distillation_factory_spec(
        &self,
        p: f64,
        code_cycle_ns: Option<f64>,
    ) -> Result<DistillationFactorySpec, FtqcError> {
        let output_error_rate = self.output_error_rate(p)?;
        let cycle_time_ns = match code_cycle_ns {
            None => None,
            Some(c_ns) => {
                if !c_ns.is_finite() || c_ns <= 0.0 {
                    return Err(FtqcError::InvalidFactorySpec(format!(
                        "code_cycle_ns must be finite and > 0 (got {c_ns})"
                    )));
                }
                Some(c_ns * self.distillation_cycles as f64)
            }
        };
        let spec = DistillationFactorySpec {
            name: self.name.to_string(),
            code_distance: self.code_distance,
            output_error_rate,
            t_states_per_round: self.output_t_states_per_round,
            cycle_time_ns,
            footprint_qubits: Some(self.footprint_qubits),
        };
        spec.validate()?;
        Ok(spec)
    }
}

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
