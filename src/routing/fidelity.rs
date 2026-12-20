//! Analytical circuit fidelity estimator (ADR-0010).
//!
//! Computes the closed-form independent-error fidelity proxy:
//!
//! $$F_{\text{est}} = \prod_g (1 - \epsilon_g) \cdot \prod_m (1 - \epsilon_{\text{ro}}(m)) \cdot \prod_q \exp\!\left(-\frac{t_{\text{idle}}(q)}{T_2(q)}\right)$$
//!
//! # Important Disclaimer
//! $F_{\text{est}}$ is an **analytical proxy** for ranking candidate placements and routed
//! circuits on calibrated targets. It is **NOT** density-matrix or open-system noise simulation.
//!
//! # Explicit Unknown Principle
//! Missing gate errors, readout errors, $T_2$ values, or schedule idle times are **never**
//! coerced to `0.0` error or `1.0` fidelity: any missing required input causes the affected
//! component (and `total`) to return `None` with an entry in `missing_reasons`.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::ir::circuit::Circuit;
use crate::ir::operation::Operation;
use crate::scheduler::schedule::Schedule;
use crate::target::metrics::MetricValue;
use crate::target::model::Target;
use crate::target::operation::PhysicalQubitId;

/// Maximum number of individual missing-calibration diagnostic messages retained.
const MAX_MISSING_REASONS: usize = 32;

/// Breakdown of analytical circuit fidelity estimation ($F_{\text{est}}$).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FidelityEstimate {
    /// Combined analytical fidelity $F_{\text{gate}} \cdot F_{\text{readout}} \cdot F_{\text{decoherence}}$,
    /// or `None` if any required term is unavailable.
    pub total: Option<f64>,
    /// Product $\prod_g (1 - \epsilon_g)$ across all quantum gates, or `None` if any gate lacks valid error data.
    pub gate_fidelity: Option<f64>,
    /// Product $\prod_m (1 - \epsilon_{\text{ro}}(m))$ across all measurements (`Some(1.0)` if zero measurements).
    pub readout_fidelity: Option<f64>,
    /// Product $\prod_q \exp(-t_{\text{idle}}(q)/T_2(q))$ across active qubits when a validated schedule and `T2` are supplied.
    pub decoherence_fidelity: Option<f64>,
    /// Human-readable reasons why any component returned `None`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing_reasons: Vec<String>,
    /// `true` only when every consumed calibration value was tagged `MetricValue::Measured`.
    pub is_measured_only: bool,
}

impl FidelityEstimate {
    /// Returns the gate × readout fidelity product when both are known (used during
    /// pre-scheduling routing selection under `--routing-objective max-fidelity`),
    /// without fabricating a decoherence term.
    #[inline]
    pub fn gate_and_readout(&self) -> Option<f64> {
        match (self.gate_fidelity, self.readout_fidelity) {
            (Some(g), Some(r)) => Some((g * r).clamp(0.0, 1.0)),
            _ => None,
        }
    }
}

/// Analytical independent-error fidelity estimator implementing ADR-0010.
#[derive(Clone, Copy, Debug, Default)]
pub struct AnalyticalFidelityEstimator;

impl AnalyticalFidelityEstimator {
    /// Estimates analytical fidelity for a routed **physical** circuit on `target`,
    /// optionally incorporating $T_2$ idle decay from a validated post-routing `schedule`.
    ///
    /// Returns `total = None` whenever required gate errors, readout errors, schedule idle
    /// durations, or active-qubit $T_2$ times are missing or invalid.
    pub fn estimate(
        circuit: &Circuit,
        target: &Target,
        schedule: Option<&Schedule>,
    ) -> FidelityEstimate {
        let mut missing_reasons = Vec::new();
        let push_reason = |reasons: &mut Vec<String>, msg: String| {
            if reasons.len() < MAX_MISSING_REASONS {
                reasons.push(msg);
            }
        };

        let Some(cal) = target.calibration.as_ref() else {
            push_reason(
                &mut missing_reasons,
                format!("target '{}' has no calibration data", target.name),
            );
            return FidelityEstimate {
                total: None,
                gate_fidelity: None,
                readout_fidelity: None,
                decoherence_fidelity: None,
                missing_reasons,
                is_measured_only: false,
            };
        };

        let mut gate_prod = 1.0_f64;
        let mut gate_ok = true;
        let mut readout_prod = 1.0_f64;
        let mut readout_ok = true;
        let mut active_qubits: BTreeSet<PhysicalQubitId> = BTreeSet::new();
        let mut all_measured = true;
        let mut used_any_metric = false;

        let order = match circuit.graph.deterministic_topological_order() {
            Ok(ord) => ord,
            Err(e) => {
                push_reason(
                    &mut missing_reasons,
                    format!("failed to traverse circuit DAG: {e}"),
                );
                return FidelityEstimate {
                    total: None,
                    gate_fidelity: None,
                    readout_fidelity: None,
                    decoherence_fidelity: None,
                    missing_reasons,
                    is_measured_only: false,
                };
            }
        };

        for op_id in order {
            let Some(node) = circuit.graph.get_node(op_id) else {
                continue;
            };
            match &node.operation {
                Operation::Gate {
                    gate_name, qubits, ..
                } => {
                    let mut phys_ops = Vec::with_capacity(qubits.len());
                    for q in qubits {
                        let p = PhysicalQubitId::new(q.0 as u32);
                        active_qubits.insert(p);
                        phys_ops.push(p);
                    }

                    let lower = gate_name.to_ascii_lowercase();
                    let err_metric = target.query_error(&lower, &phys_ops);
                    match err_metric {
                        MetricValue::Measured { value, .. } => {
                            used_any_metric = true;
                            if !value.is_finite() || !(0.0..=1.0).contains(&value) {
                                gate_ok = false;
                                push_reason(
                                    &mut missing_reasons,
                                    format!(
                                        "invalid gate error {value} for '{lower}' on {phys_ops:?}"
                                    ),
                                );
                            } else {
                                gate_prod *= (1.0 - value).clamp(0.0, 1.0);
                            }
                        }
                        MetricValue::Estimated { value, .. } => {
                            used_any_metric = true;
                            all_measured = false;
                            if !value.is_finite() || !(0.0..=1.0).contains(&value) {
                                gate_ok = false;
                                push_reason(
                                    &mut missing_reasons,
                                    format!(
                                        "invalid gate error {value} for '{lower}' on {phys_ops:?}"
                                    ),
                                );
                            } else {
                                gate_prod *= (1.0 - value).clamp(0.0, 1.0);
                            }
                        }
                        MetricValue::Absent => {
                            gate_ok = false;
                            push_reason(
                                &mut missing_reasons,
                                format!("missing gate error for '{lower}' on {phys_ops:?}"),
                            );
                        }
                    }
                }
                Operation::Measure { qubit, .. } => {
                    let p = PhysicalQubitId::new(qubit.0 as u32);
                    active_qubits.insert(p);
                    let ro_metric = target.query_readout_error(p);
                    match ro_metric {
                        MetricValue::Measured { value, .. } => {
                            used_any_metric = true;
                            if !value.is_finite() || !(0.0..=1.0).contains(&value) {
                                readout_ok = false;
                                push_reason(
                                    &mut missing_reasons,
                                    format!("invalid readout error {value} on {p}"),
                                );
                            } else {
                                readout_prod *= (1.0 - value).clamp(0.0, 1.0);
                            }
                        }
                        MetricValue::Estimated { value, .. } => {
                            used_any_metric = true;
                            all_measured = false;
                            if !value.is_finite() || !(0.0..=1.0).contains(&value) {
                                readout_ok = false;
                                push_reason(
                                    &mut missing_reasons,
                                    format!("invalid readout error {value} on {p}"),
                                );
                            } else {
                                readout_prod *= (1.0 - value).clamp(0.0, 1.0);
                            }
                        }
                        MetricValue::Absent => {
                            readout_ok = false;
                            push_reason(
                                &mut missing_reasons,
                                format!("missing readout error on {p}"),
                            );
                        }
                    }
                }
                Operation::Reset { qubit } => {
                    active_qubits.insert(PhysicalQubitId::new(qubit.0 as u32));
                }
                Operation::Barrier { qubits }
                | Operation::BoxBoundary { qubits, .. }
                | Operation::ControlFlow { qubits, .. } => {
                    for q in qubits {
                        active_qubits.insert(PhysicalQubitId::new(q.0 as u32));
                    }
                }
                Operation::Classical { .. } => {}
            }
        }

        let gate_fidelity = if gate_ok {
            Some(gate_prod.clamp(0.0, 1.0))
        } else {
            None
        };
        let readout_fidelity = if readout_ok {
            Some(readout_prod.clamp(0.0, 1.0))
        } else {
            None
        };

        // Decoherence term: prod_q exp(-t_idle(q) / T2(q)) when a validated Schedule is provided.
        let decoherence_fidelity = if let Some(sched) = schedule {
            let makespan_ns = sched.makespan();
            if !makespan_ns.is_finite() || makespan_ns < 0.0 {
                push_reason(
                    &mut missing_reasons,
                    format!("invalid schedule makespan {makespan_ns} ns"),
                );
                None
            } else {
                let mut busy_ns: BTreeMap<PhysicalQubitId, f64> = BTreeMap::new();
                for op in &sched.operations {
                    for &p in &op.operands {
                        *busy_ns.entry(p).or_insert(0.0) += op.duration.max(0.0);
                    }
                }

                let mut dec_prod = 1.0_f64;
                let mut dec_ok = true;
                for &p in &active_qubits {
                    let t2_metric = cal
                        .get_qubit(p)
                        .map(|q| q.t2_metric())
                        .unwrap_or(MetricValue::Absent);
                    let t2_us = match t2_metric {
                        MetricValue::Measured { value, .. } => {
                            used_any_metric = true;
                            value
                        }
                        MetricValue::Estimated { value, .. } => {
                            used_any_metric = true;
                            all_measured = false;
                            value
                        }
                        MetricValue::Absent => {
                            dec_ok = false;
                            push_reason(&mut missing_reasons, format!("missing T2 on {p}"));
                            continue;
                        }
                    };

                    if !t2_us.is_finite() || t2_us <= 0.0 {
                        dec_ok = false;
                        push_reason(
                            &mut missing_reasons,
                            format!("invalid T2 {t2_us} us on {p}"),
                        );
                        continue;
                    }

                    // QubitCalibration::t2 is stored in microseconds; schedule durations are in nanoseconds.
                    let t2_ns = t2_us * 1_000.0;
                    let idle_ns = (makespan_ns - busy_ns.get(&p).copied().unwrap_or(0.0)).max(0.0);
                    dec_prod *= (-idle_ns / t2_ns).exp();
                }

                if dec_ok {
                    Some(dec_prod.clamp(0.0, 1.0))
                } else {
                    None
                }
            }
        } else {
            push_reason(
                &mut missing_reasons,
                "post-routing schedule unavailable for T2 idle decoherence term".to_string(),
            );
            None
        };

        let total = match (gate_fidelity, readout_fidelity, decoherence_fidelity) {
            (Some(g), Some(r), Some(d)) => Some((g * r * d).clamp(0.0, 1.0)),
            _ => None,
        };

        FidelityEstimate {
            total,
            gate_fidelity,
            readout_fidelity,
            decoherence_fidelity,
            missing_reasons,
            is_measured_only: used_any_metric && all_measured && total.is_some(),
        }
    }
}
