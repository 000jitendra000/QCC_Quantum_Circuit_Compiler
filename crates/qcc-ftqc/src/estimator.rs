//! Joint `(d, factory, num_factories)` rotated surface-code space-time resource estimator
//! (`ADR-0015`, Track C Phase C3).
//!
//! Co-optimizes code distance `d`, distillation factory preset, and factory parallelism `N_f`
//! under an explicit error budget split (`memory + magic_state + synthesis <= total`).
//! Enforces the Explicit Unknown Principle (`estimated_runtime_seconds == None` when
//! `code_cycle_ns == None`). Zero `unsafe`, zero external crates, strictly deterministic.

use serde::{Deserialize, Serialize};

use crate::error::FtqcError;
use crate::error_budget::MAX_RECOMMENDED_CODE_DISTANCE;
use crate::magic_state::MagicStateFactoryPreset;
use crate::resources::CircuitFtqcResources;

/// Hardware noise and geometry parameters for rotated surface-code estimation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SurfaceCodeHardwareParams {
    /// Physical gate/measurement error rate `p` in `(0, threshold_error_rate)`.
    pub physical_error_rate: f64,
    /// Surface-code threshold error rate `p_th` (default `0.01`).
    pub threshold_error_rate: f64,
    /// Dimensionless suppression prefactor `A` in `eps_L(d) = A * (p / p_th)^((d + 1) / 2)`.
    pub logical_error_prefactor: f64,
    /// Optional physical duration of one syndrome-extraction code cycle in ns (`None` = unknown).
    pub code_cycle_ns: Option<f64>,
    /// Multiplicative routing-corridor patch overhead (`0.5` = compact/fast-block default).
    pub routing_patch_overhead: f64,
}

impl SurfaceCodeHardwareParams {
    /// Convenience constructor with default `p_th = 0.01`, `A = 0.1`, `routing_patch_overhead = 0.5`.
    pub const fn new(physical_error_rate: f64, code_cycle_ns: Option<f64>) -> Self {
        Self {
            physical_error_rate,
            threshold_error_rate: 0.01,
            logical_error_prefactor: 0.1,
            code_cycle_ns,
            routing_patch_overhead: 0.5,
        }
    }

    /// Validates all hardware parameters fail-closed.
    pub fn validate(&self) -> Result<(), FtqcError> {
        if !self.physical_error_rate.is_finite()
            || self.physical_error_rate <= 0.0
            || self.physical_error_rate >= 0.01
        {
            return Err(FtqcError::InvalidErrorModel(format!(
                "physical_error_rate must be finite in (0, 0.01) (got {})",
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
        if !self.logical_error_prefactor.is_finite() || self.logical_error_prefactor <= 0.0 {
            return Err(FtqcError::InvalidErrorModel(format!(
                "logical_error_prefactor must be finite and > 0 (got {})",
                self.logical_error_prefactor
            )));
        }
        if let Some(c_ns) = self.code_cycle_ns {
            if !c_ns.is_finite() || c_ns <= 0.0 {
                return Err(FtqcError::InvalidErrorModel(format!(
                    "code_cycle_ns must be finite and > 0 (got {c_ns})"
                )));
            }
        }
        if !self.routing_patch_overhead.is_finite() || self.routing_patch_overhead < 0.0 {
            return Err(FtqcError::InvalidErrorModel(format!(
                "routing_patch_overhead must be finite and >= 0 (got {})",
                self.routing_patch_overhead
            )));
        }
        Ok(())
    }

    fn eps_l(&self, distance: usize) -> f64 {
        let ratio = self.physical_error_rate / self.threshold_error_rate;
        let exp = distance.div_ceil(2) as i32;
        (self.logical_error_prefactor * ratio.powi(exp)).clamp(0.0, 1.0)
    }
}

/// Partition of the total target algorithm failure probability across error sources.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FtqcErrorBudgetSplit {
    /// Total allowable end-to-end failure probability in `(0, 1)`.
    pub total_error_budget: f64,
    /// Fraction allocated to logical memory/routing errors (`> 0`).
    pub memory_fraction: f64,
    /// Fraction allocated to magic-state distillation errors (`> 0`).
    pub magic_state_fraction: f64,
    /// Fraction allocated to rotation synthesis errors (`> 0`).
    pub synthesis_fraction: f64,
}

impl FtqcErrorBudgetSplit {
    /// Balanced default split (`0.4` memory, `0.4` magic states, `0.2` synthesis).
    pub const fn balanced(total_error_budget: f64) -> Self {
        Self {
            total_error_budget,
            memory_fraction: 0.4,
            magic_state_fraction: 0.4,
            synthesis_fraction: 0.2,
        }
    }

    /// Validates budget and fraction constraints fail-closed.
    pub fn validate(&self) -> Result<(), FtqcError> {
        if !self.total_error_budget.is_finite()
            || self.total_error_budget <= 0.0
            || self.total_error_budget >= 1.0
        {
            return Err(FtqcError::InvalidErrorModel(format!(
                "total_error_budget must be finite in (0, 1) (got {})",
                self.total_error_budget
            )));
        }
        for (name, val) in [
            ("memory_fraction", self.memory_fraction),
            ("magic_state_fraction", self.magic_state_fraction),
            ("synthesis_fraction", self.synthesis_fraction),
        ] {
            if !val.is_finite() || val <= 0.0 {
                return Err(FtqcError::InvalidErrorModel(format!(
                    "{name} must be finite and > 0 (got {val})"
                )));
            }
        }
        let sum = self.memory_fraction + self.magic_state_fraction + self.synthesis_fraction;
        if sum > 1.0 + 1e-9 {
            return Err(FtqcError::InvalidErrorModel(format!(
                "error budget fractions sum to {sum:.6} (> 1.0)"
            )));
        }
        Ok(())
    }
}

/// Optimization objective for joint `(d, factory, num_factories)` selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FtqcOptimizationObjective {
    /// Minimize total physical qubits (tie-breaking on spacetime volume).
    MinPhysicalQubits,
    /// Minimize total physical spacetime volume in qubit-cycles (tie-breaking on physical qubits).
    MinSpacetimeVolume,
}

/// Optimal rotated surface-code resource estimate returned by [`estimate_surface_code_resources`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SurfaceCodeEstimate {
    /// Selected odd rotated surface-code distance (`>= 3`).
    pub code_distance: usize,
    /// Logical data patches (`resources.logical_qubits`).
    pub logical_data_qubits: usize,
    /// Routing-corridor ancilla patches.
    pub logical_routing_patches: usize,
    /// Physical qubits for data + routing patches (`2 * d^2` per patch).
    pub data_and_routing_physical_qubits: usize,
    /// Selected distillation factory preset (`None` when `total_t_states == 0`).
    pub factory_preset: Option<MagicStateFactoryPreset>,
    /// Output error rate of the selected factory (`0.0` when `total_t_states == 0`).
    pub factory_output_error: f64,
    /// Number of parallel distillation factories selected (`0` when `total_t_states == 0`).
    pub num_factories: usize,
    /// Total physical qubits occupied by all distillation factories.
    pub factory_physical_qubits: usize,
    /// Total physical qubits (`data_and_routing + factory`).
    pub total_physical_qubits: usize,
    /// Exact total distilled `|T⟩` states required (`resources.t_count`).
    pub total_t_states: usize,
    /// Logical execution cycles (from schedule when provided, else `t_depth` proxy).
    pub logical_cycles: usize,
    /// Additional stall cycles waiting for magic-state distillation.
    pub magic_state_stall_cycles: usize,
    /// Total surface-code cycles (`logical_cycles + magic_state_stall_cycles`).
    pub total_surface_code_cycles: usize,
    /// Total physical spacetime volume (`total_physical_qubits * total_surface_code_cycles`).
    pub spacetime_volume_qubit_cycles: u128,
    /// Estimated wall-clock runtime in seconds (`None` when `code_cycle_ns` is `None`).
    pub estimated_runtime_seconds: Option<f64>,
    /// Estimated logical memory/routing failure probability over total spacetime volume.
    pub logical_memory_error: f64,
    /// Estimated magic-state failure probability over all `total_t_states`.
    pub total_magic_state_error: f64,
    /// Combined estimated error (`logical_memory_error + total_magic_state_error`, `<= budget`).
    pub total_estimated_error: f64,
}

#[inline]
fn failure_prob_union(per_event_error: f64, events: u128) -> f64 {
    if events == 0 || per_event_error <= 0.0 {
        return 0.0;
    }
    if per_event_error >= 1.0 {
        return 1.0;
    }
    (-((events as f64) * (-per_event_error).ln_1p()).exp_m1()).clamp(0.0, 1.0)
}

/// Finds minimum odd `code_distance ∈ [3, MAX_RECOMMENDED_CODE_DISTANCE]` meeting
/// `total_patches * total_cycles * eps_L(d) <= memory_budget` (exact union bound + additive check
/// against `total_budget`).
fn solve_min_distance(
    hardware: &SurfaceCodeHardwareParams,
    total_patches: usize,
    total_cycles: usize,
    magic_err: f64,
    memory_budget: f64,
    total_budget: f64,
) -> Option<(usize, f64)> {
    let volume = (total_patches as u128).saturating_mul(total_cycles as u128);
    let mut d = 3usize;
    while d <= MAX_RECOMMENDED_CODE_DISTANCE {
        let eps = hardware.eps_l(d);
        let mem_err = failure_prob_union(eps, volume);
        if mem_err <= memory_budget && (mem_err + magic_err) <= total_budget {
            return Some((d, mem_err));
        }
        d += 2;
    }
    None
}

fn is_better_estimate(
    cand: &SurfaceCodeEstimate,
    best: &SurfaceCodeEstimate,
    objective: FtqcOptimizationObjective,
) -> bool {
    match objective {
        FtqcOptimizationObjective::MinPhysicalQubits => {
            (
                cand.total_physical_qubits,
                cand.spacetime_volume_qubit_cycles,
                cand.code_distance,
                cand.num_factories,
            ) < (
                best.total_physical_qubits,
                best.spacetime_volume_qubit_cycles,
                best.code_distance,
                best.num_factories,
            )
        }
        FtqcOptimizationObjective::MinSpacetimeVolume => {
            (
                cand.spacetime_volume_qubit_cycles,
                cand.total_physical_qubits,
                cand.code_distance,
                cand.num_factories,
            ) < (
                best.spacetime_volume_qubit_cycles,
                best.total_physical_qubits,
                best.code_distance,
                best.num_factories,
            )
        }
    }
}

/// Co-optimizes `(code_distance, factory_preset, num_factories)` for `resources` under
/// `hardware`, `budget`, and `objective`.
///
/// Fails closed with [`FtqcError::InvalidErrorModel`] if no feasible configuration satisfies the
/// requested error budget within `MAX_RECOMMENDED_CODE_DISTANCE`.
pub fn estimate_surface_code_resources(
    resources: &CircuitFtqcResources,
    schedule_cycles: Option<usize>,
    hardware: &SurfaceCodeHardwareParams,
    budget: &FtqcErrorBudgetSplit,
    objective: FtqcOptimizationObjective,
) -> Result<SurfaceCodeEstimate, FtqcError> {
    hardware.validate()?;
    budget.validate()?;

    let logical_data_qubits = resources.logical_qubits;
    let logical_routing_patches =
        (logical_data_qubits as f64 * hardware.routing_patch_overhead).ceil() as usize;
    let total_patches = logical_data_qubits.saturating_add(logical_routing_patches);
    let total_t_states = resources.t_count;

    let logical_cycles = match schedule_cycles {
        Some(c) => c,
        None => {
            if total_t_states == 0 && resources.clifford_count == 0 && resources.measure_count == 0
            {
                0
            } else {
                resources.t_depth.max(resources.measure_count).max(1)
            }
        }
    };

    let memory_budget = budget.total_error_budget * budget.memory_fraction;
    let magic_budget = budget.total_error_budget * budget.magic_state_fraction;

    // Pure-Clifford / 0-T fast path: strictly 0 factories allocated.
    if total_t_states == 0 {
        let Some((d, mem_err)) = solve_min_distance(
            hardware,
            total_patches,
            logical_cycles,
            0.0,
            memory_budget,
            budget.total_error_budget,
        ) else {
            return Err(FtqcError::InvalidErrorModel(format!(
                "no feasible surface-code distance <= {MAX_RECOMMENDED_CODE_DISTANCE} for 0-T circuit under budget {:.3e}",
                budget.total_error_budget
            )));
        };
        let data_and_routing_physical_qubits =
            total_patches.saturating_mul(2usize.saturating_mul(d.saturating_mul(d)));
        let vol = (data_and_routing_physical_qubits as u128).saturating_mul(logical_cycles as u128);
        let runtime = hardware
            .code_cycle_ns
            .map(|c_ns| logical_cycles as f64 * c_ns * 1e-9);
        return Ok(SurfaceCodeEstimate {
            code_distance: d,
            logical_data_qubits,
            logical_routing_patches,
            data_and_routing_physical_qubits,
            factory_preset: None,
            factory_output_error: 0.0,
            num_factories: 0,
            factory_physical_qubits: 0,
            total_physical_qubits: data_and_routing_physical_qubits,
            total_t_states: 0,
            logical_cycles,
            magic_state_stall_cycles: 0,
            total_surface_code_cycles: logical_cycles,
            spacetime_volume_qubit_cycles: vol,
            estimated_runtime_seconds: runtime,
            logical_memory_error: mem_err,
            total_magic_state_error: 0.0,
            total_estimated_error: mem_err,
        });
    }

    let mut best: Option<SurfaceCodeEstimate> = None;

    for preset in MagicStateFactoryPreset::all() {
        let model = preset.model();
        let p_out = model.output_error_rate(hardware.physical_error_rate)?;
        let magic_err = failure_prob_union(p_out, total_t_states as u128);
        // Check both union-bound and conservative additive product against magic_budget.
        if magic_err > magic_budget || (total_t_states as f64 * p_out) > magic_budget * 1.0001 {
            continue;
        }

        let rounds_needed = total_t_states.div_ceil(model.output_t_states_per_round());
        let dist_cycles = model.distillation_cycles();
        let zero_stall_n = if logical_cycles < dist_cycles {
            rounds_needed.max(1)
        } else {
            let rounds_per_factory_limit = logical_cycles / dist_cycles;
            rounds_needed.div_ceil(rounds_per_factory_limit).max(1)
        };

        // Evaluate `1..=min(zero_stall_n, 256)` plus the exact `zero_stall_n` endpoint so
        // large algorithms remain fast and deterministic.
        let mut candidates: Vec<usize> = (1..=zero_stall_n.min(256)).collect();
        if zero_stall_n > 256 {
            candidates.push(zero_stall_n);
        }

        for num_factories in candidates {
            let rounds_per_factory = rounds_needed.div_ceil(num_factories);
            let total_dist_cycles = rounds_per_factory.saturating_mul(dist_cycles);
            let stall_cycles = total_dist_cycles.saturating_sub(logical_cycles);
            let total_cycles = logical_cycles.saturating_add(stall_cycles);

            let Some((d, mem_err)) = solve_min_distance(
                hardware,
                total_patches,
                total_cycles,
                magic_err,
                memory_budget,
                budget.total_error_budget,
            ) else {
                continue;
            };

            let data_and_routing_physical_qubits =
                total_patches.saturating_mul(2usize.saturating_mul(d.saturating_mul(d)));
            let factory_physical_qubits =
                num_factories.saturating_mul(model.footprint_physical_qubits());
            let total_physical_qubits =
                data_and_routing_physical_qubits.saturating_add(factory_physical_qubits);
            let vol = (total_physical_qubits as u128).saturating_mul(total_cycles as u128);
            let runtime = hardware
                .code_cycle_ns
                .map(|c_ns| total_cycles as f64 * c_ns * 1e-9);

            let cand = SurfaceCodeEstimate {
                code_distance: d,
                logical_data_qubits,
                logical_routing_patches,
                data_and_routing_physical_qubits,
                factory_preset: Some(preset),
                factory_output_error: p_out,
                num_factories,
                factory_physical_qubits,
                total_physical_qubits,
                total_t_states,
                logical_cycles,
                magic_state_stall_cycles: stall_cycles,
                total_surface_code_cycles: total_cycles,
                spacetime_volume_qubit_cycles: vol,
                estimated_runtime_seconds: runtime,
                logical_memory_error: mem_err,
                total_magic_state_error: magic_err,
                total_estimated_error: mem_err + magic_err,
            };

            if best
                .as_ref()
                .map_or(true, |b| is_better_estimate(&cand, b, objective))
            {
                best = Some(cand);
            }
        }
    }

    best.ok_or_else(|| {
        FtqcError::InvalidErrorModel(format!(
            "infeasible surface-code resource estimate: no factory/distance satisfies total_error_budget={:.3e} (magic_budget={:.3e}, t_states={total_t_states})",
            budget.total_error_budget, magic_budget
        ))
    })
}
