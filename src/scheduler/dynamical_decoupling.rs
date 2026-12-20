//! Scheduled idle-window dynamical decoupling pass (`XX` & `DD-4` / `XY4`, `V4-S03.P102`).
//!
//! Operates strictly on a validated post-routing [`Schedule`] and timed [`Target`] to insert
//! phase-neutral refocusing pulse sequences inside interior idle windows of active physical
//! qubits, preserving exact global phase, zero virtual-Z frame drift, zero makespan blowup,
//! and strict `ADR-0001` clean ancillas.
//!
//! # Explicit Unknown Timing Invariant
//! If `target.timing` is absent (`None`) or a required single-qubit pulse duration is unknown,
//! this pass **never** fabricates durations (`0.0`); it skips cleanly with an explicit
//! `skipped_reason` diagnostic in [`DynamicalDecouplingReport`].

use std::collections::{BTreeMap, HashMap};
use std::f64::consts::{FRAC_PI_2, PI};
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::ir::circuit::Circuit;
use crate::ir::node::OperationId;
use crate::ir::operation::Operation;
use crate::ir::parameter::ParameterExpr;
use crate::ir::wire::QubitId;
use crate::scheduler::schedule::{Schedule, ScheduledOperation};
use crate::scheduler::validator::ScheduleValidator;
use crate::scheduler::ScheduleError;
use crate::target::model::Target;
use crate::target::operation::{PhysicalQubitId, TargetOpId};
use crate::target::resources::ResourceRequirement;

/// Supported dynamical decoupling pulse sequence families.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DdSequence {
    /// Dynamical decoupling disabled (no-op; default).
    #[default]
    None,
    /// Two-pulse Carr-Purcell `XX` sequence: $X \cdot X = I$ (global phase `0`).
    Xx,
    /// Four-pulse `XY4` (`DD-4`) sequence: $X \cdot Y \cdot X \cdot Y = -I = e^{i\pi} I$
    /// with explicit $+\pi$ global-phase compensation and zero net virtual-Z frame drift.
    Xy4,
}

impl DdSequence {
    /// Parses a CLI/FFI sequence mnemonic (`"none"`, `"xx"`, `"xy4"`, `"dd4"`, `"dd-4"`).
    pub fn parse_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "none" | "off" | "disabled" => Some(Self::None),
            "xx" | "cp2" => Some(Self::Xx),
            "xy4" | "dd4" | "dd-4" => Some(Self::Xy4),
            _ => None,
        }
    }

    /// Returns the canonical lowercase identifier for this sequence.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Xx => "xx",
            Self::Xy4 => "xy4",
        }
    }
}

impl fmt::Display for DdSequence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Configuration for [`DynamicalDecouplingPass`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DynamicalDecouplingConfig {
    /// DD pulse sequence to insert (`None` disables insertion).
    pub sequence: DdSequence,
    /// Minimum leftover free-evolution slack (ns) required beyond `d_seq` to pad a gap.
    pub min_idle_slack_ns: f64,
    /// Optional pulse start-time alignment granularity in nanoseconds (e.g. hardware `dt`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alignment_granularity_ns: Option<f64>,
}

impl Default for DynamicalDecouplingConfig {
    fn default() -> Self {
        Self {
            sequence: DdSequence::None,
            min_idle_slack_ns: 0.0,
            alignment_granularity_ns: None,
        }
    }
}

impl DynamicalDecouplingConfig {
    /// Creates a new configuration targeting `sequence` with default zero extra slack.
    pub fn new(sequence: DdSequence) -> Self {
        Self {
            sequence,
            min_idle_slack_ns: 0.0,
            alignment_granularity_ns: None,
        }
    }

    /// Sets the minimum required slack beyond sequence pulse duration in nanoseconds.
    pub fn with_min_idle_slack_ns(mut self, slack_ns: f64) -> Self {
        self.min_idle_slack_ns = slack_ns;
        self
    }

    /// Sets optional hardware pulse alignment granularity in nanoseconds.
    pub fn with_alignment_granularity_ns(mut self, granularity_ns: f64) -> Self {
        self.alignment_granularity_ns = Some(granularity_ns);
        self
    }

    /// Validates configuration parameters fail-closed.
    pub fn validate(&self) -> Result<(), ScheduleError> {
        if !self.min_idle_slack_ns.is_finite() || self.min_idle_slack_ns < 0.0 {
            return Err(ScheduleError::Validation(format!(
                "min_idle_slack_ns must be finite and >= 0.0, got {}",
                self.min_idle_slack_ns
            )));
        }
        if let Some(g) = self.alignment_granularity_ns {
            if !g.is_finite() || g <= 0.0 {
                return Err(ScheduleError::Validation(format!(
                    "alignment_granularity_ns must be finite and > 0.0, got {g}"
                )));
            }
        }
        Ok(())
    }
}

/// Structured telemetry emitted by [`DynamicalDecouplingPass`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DynamicalDecouplingReport {
    /// `true` only when DD analysis ran on a timed schedule and inserted at least one sequence
    /// (or ran cleanly with valid timing). Specifically indicates the pass executed without skipping.
    pub applied: bool,
    /// Explicit reason why DD was skipped when `applied == false`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skipped_reason: Option<String>,
    /// Requested DD sequence.
    pub sequence: DdSequence,
    /// Total eligible interior idle windows inspected across active physical qubits.
    pub idle_windows_inspected: usize,
    /// Number of idle windows padded with DD sequences.
    pub idle_windows_padded: usize,
    /// Number of idle windows skipped because `gap < d_seq + min_idle_slack_ns`.
    pub idle_windows_skipped_too_short: usize,
    /// Number of physical microwave DD pulse gates (`x` or `sx`) inserted.
    pub dd_pulses_inserted: usize,
    /// Total duration (ns) of all inspected eligible interior idle windows.
    pub total_active_idle_ns: f64,
    /// Total duration (ns) of idle windows covered by inserted DD sequences.
    pub suppressed_idle_ns: f64,
}

impl DynamicalDecouplingReport {
    /// Constructs a skipped report carrying an explicit diagnostic reason.
    pub fn skipped(sequence: DdSequence, reason: impl Into<String>) -> Self {
        Self {
            applied: false,
            skipped_reason: Some(reason.into()),
            sequence,
            idle_windows_inspected: 0,
            idle_windows_padded: 0,
            idle_windows_skipped_too_short: 0,
            dd_pulses_inserted: 0,
            total_active_idle_ns: 0.0,
            suppressed_idle_ns: 0.0,
        }
    }
}

/// Output bundle returned by [`DynamicalDecouplingPass::run`].
#[derive(Clone, Debug)]
pub struct DynamicalDecouplingResult {
    /// Physical circuit with DD pulses spliced in deterministic topological order
    /// and circuit `global_phase` updated accurately.
    pub circuit: Circuit,
    /// Validated conflict-free physical schedule preserving original makespan.
    pub schedule: Schedule,
    /// Structured DD diagnostics and idle-suppression metrics.
    pub report: DynamicalDecouplingReport,
}

/// Single lowered gate inside a scheduled DD pulse block.
#[derive(Clone, Debug)]
struct PlannedDdGate {
    op_name: &'static str,
    params: Vec<f64>,
    duration_ns: f64,
    start_time: f64,
    is_microwave_pulse: bool,
    resources: Vec<ResourceRequirement>,
}

/// Complete lowered DD sequence insertion scheduled into one interior idle window.
#[derive(Clone, Debug)]
struct PlannedDdWindow {
    qubit: PhysicalQubitId,
    gates: Vec<PlannedDdGate>,
    phase_delta: f64,
}

/// Resolved native single-qubit pulse primitives on a specific physical qubit.
struct ResolvedPulseBasis {
    /// Native `X` decomposition: either `["x"]` or `["sx", "sx"]`.
    x_op_name: &'static str,
    x_op_count: usize,
    x_op_duration_ns: f64,
    x_resources: Vec<ResourceRequirement>,
    /// Optional native virtual-Z (`rz`) duration & resources (required for `XY4`).
    rz_duration_ns: Option<f64>,
    rz_resources: Vec<ResourceRequirement>,
}

impl ResolvedPulseBasis {
    fn x_block_duration_ns(&self) -> f64 {
        self.x_op_duration_ns * (self.x_op_count as f64)
    }
}

fn is_protected_boundary(op: &Operation) -> bool {
    matches!(
        op,
        Operation::Measure { .. }
            | Operation::Reset { .. }
            | Operation::Barrier { .. }
            | Operation::BoxBoundary { .. }
            | Operation::ControlFlow { .. }
    )
}

fn resolve_known_duration_ns(
    target: &Target,
    op_name: &str,
    qubit: PhysicalQubitId,
) -> Option<f64> {
    let clock_period = target.timing.as_ref().and_then(|t| t.clock_period_ns);
    let dur = target.operation_duration(op_name, &[qubit]);
    if dur.is_unknown() {
        return None;
    }
    let ns = dur.to_nanoseconds(clock_period).ok().flatten()?;
    if !ns.is_finite() || ns < 0.0 {
        return None;
    }
    Some(if ns == 0.0 { 0.0 } else { ns })
}

fn resolve_resources(
    target: &Target,
    op_name: &str,
    qubit: PhysicalQubitId,
) -> Option<Vec<ResourceRequirement>> {
    let Some(rm) = target.resources.as_ref() else {
        return Some(Vec::new());
    };
    let op_id = TargetOpId::new(op_name);
    if !rm.has_metadata_for(&op_id, &[qubit]) {
        return None;
    }
    Some(rm.requirements_for(&op_id, &[qubit]))
}

fn resolve_pulse_basis(target: &Target, qubit: PhysicalQubitId) -> Option<ResolvedPulseBasis> {
    let (x_op_name, x_op_count, x_op_duration_ns, x_resources) =
        if target.is_valid_operand_tuple("x", &[qubit]) {
            if let (Some(dur), Some(res)) = (
                resolve_known_duration_ns(target, "x", qubit),
                resolve_resources(target, "x", qubit),
            ) {
                ("x", 1, dur, res)
            } else if target.is_valid_operand_tuple("sx", &[qubit]) {
                let dur = resolve_known_duration_ns(target, "sx", qubit)?;
                let res = resolve_resources(target, "sx", qubit)?;
                ("sx", 2, dur, res)
            } else {
                return None;
            }
        } else if target.is_valid_operand_tuple("sx", &[qubit]) {
            let dur = resolve_known_duration_ns(target, "sx", qubit)?;
            let res = resolve_resources(target, "sx", qubit)?;
            ("sx", 2, dur, res)
        } else {
            return None;
        };

    let (rz_duration_ns, rz_resources) = if target.is_valid_operand_tuple("rz", &[qubit]) {
        match (
            resolve_known_duration_ns(target, "rz", qubit),
            resolve_resources(target, "rz", qubit),
        ) {
            (Some(d), Some(r)) => (Some(d), r),
            _ => (None, Vec::new()),
        }
    } else {
        (None, Vec::new())
    };

    Some(ResolvedPulseBasis {
        x_op_name,
        x_op_count,
        x_op_duration_ns,
        x_resources,
        rz_duration_ns,
        rz_resources,
    })
}

fn check_gate_resource_feasible(
    target: &Target,
    qubit: PhysicalQubitId,
    gate: &PlannedDdGate,
    existing_ops: &[ScheduledOperation],
    extra_ops: &[PlannedDdWindow],
) -> bool {
    let Some(rm) = target.resources.as_ref() else {
        return true;
    };
    if gate.resources.is_empty() && rm.mutual_exclusions.is_empty() {
        // Window [op_a.end_time, op_b.start_time] already guarantees qubit single-occupancy.
        return true;
    }
    let dummy = ScheduledOperation::new(
        OperationId(0),
        0,
        gate.op_name,
        vec![qubit],
        gate.start_time,
        gate.duration_ns,
        gate.resources.clone(),
        Vec::new(),
    );
    let op_id = TargetOpId::new(gate.op_name);

    let overlaps_and_conflicts = |other: &ScheduledOperation| -> bool {
        if other.name.eq_ignore_ascii_case("barrier") || !dummy.overlaps(other) {
            return false;
        }
        if other.touches_qubit(qubit) {
            return true;
        }
        let other_id = TargetOpId::new(&other.name);
        if rm
            .check_concurrency((&op_id, &[qubit]), (&other_id, &other.operands))
            .is_err()
        {
            return true;
        }
        for req in &gate.resources {
            for oreq in &other.resources {
                if req.resource == oreq.resource
                    && (req.mode == crate::target::resources::ResourceUsageMode::Exclusive
                        || oreq.mode == crate::target::resources::ResourceUsageMode::Exclusive)
                {
                    return true;
                }
            }
        }
        false
    };

    if existing_ops.iter().any(overlaps_and_conflicts) {
        return false;
    }

    for win in extra_ops {
        for g in &win.gates {
            let other = ScheduledOperation::new(
                OperationId(0),
                0,
                g.op_name,
                vec![win.qubit],
                g.start_time,
                g.duration_ns,
                g.resources.clone(),
                Vec::new(),
            );
            if overlaps_and_conflicts(&other) {
                return false;
            }
        }
    }
    true
}

/// Builds a symmetric Carr-Purcell timed DD pulse plan strictly inside `[t_start, t_end]`.
#[allow(clippy::too_many_arguments)]
fn plan_dd_window(
    sequence: DdSequence,
    basis: &ResolvedPulseBasis,
    qubit: PhysicalQubitId,
    t_start: f64,
    t_end: f64,
    alignment_granularity_ns: Option<f64>,
) -> Option<(PlannedDdWindow, f64)> {
    let gap = t_end - t_start;
    let d_x_blk = basis.x_block_duration_ns();

    let (num_blocks, total_pulse_ns, phase_delta, y_rz_dur): (usize, f64, f64, f64) = match sequence
    {
        DdSequence::None => return None,
        DdSequence::Xx => (2, 2.0 * d_x_blk, 0.0, 0.0),
        DdSequence::Xy4 => {
            let d_rz = basis.rz_duration_ns?;
            // [X, RZ(-π/2) X RZ(+π/2), X, RZ(-π/2) X RZ(+π/2)] = Y X Y X = -I.
            // Adding +π to global_phase restores exact +I with zero net virtual-Z drift.
            (4, 4.0 * d_x_blk + 4.0 * d_rz, PI, d_rz)
        }
    };

    let slack = gap - total_pulse_ns;
    if !slack.is_finite() || slack < -1e-12 {
        return None;
    }
    let slack = slack.max(0.0);

    let mut lead = slack / (2.0 * num_blocks as f64);
    let mut mid = slack / (num_blocks as f64);
    if let Some(g) = alignment_granularity_ns {
        lead = (lead / g).floor() * g;
        mid = (mid / g).floor() * g;
        if lead < 0.0 || mid < 0.0 {
            return None;
        }
    }

    let mut gates = Vec::with_capacity(if sequence == DdSequence::Xy4 {
        4 * basis.x_op_count + 4
    } else {
        2 * basis.x_op_count
    });
    let mut cursor = t_start + lead;

    for blk_idx in 0..num_blocks {
        let is_y = sequence == DdSequence::Xy4 && (blk_idx % 2 == 1);
        if is_y {
            gates.push(PlannedDdGate {
                op_name: "rz",
                params: vec![-FRAC_PI_2],
                duration_ns: y_rz_dur,
                start_time: cursor,
                is_microwave_pulse: false,
                resources: basis.rz_resources.clone(),
            });
            cursor += y_rz_dur;
        }
        for _ in 0..basis.x_op_count {
            gates.push(PlannedDdGate {
                op_name: basis.x_op_name,
                params: Vec::new(),
                duration_ns: basis.x_op_duration_ns,
                start_time: cursor,
                is_microwave_pulse: true,
                resources: basis.x_resources.clone(),
            });
            cursor += basis.x_op_duration_ns;
        }
        if is_y {
            gates.push(PlannedDdGate {
                op_name: "rz",
                params: vec![FRAC_PI_2],
                duration_ns: y_rz_dur,
                start_time: cursor,
                is_microwave_pulse: false,
                resources: basis.rz_resources.clone(),
            });
            cursor += y_rz_dur;
        }
        if blk_idx + 1 < num_blocks {
            cursor += mid;
        }
    }

    if cursor > t_end + 1e-9 {
        return None;
    }
    // Guard against tiny floating-point rounding drift at the closing edge.
    if let Some(last) = gates.last_mut() {
        if last.start_time + last.duration_ns > t_end {
            let shift = (last.start_time + last.duration_ns) - t_end;
            if shift > 1e-9 {
                return None;
            }
            for g in &mut gates {
                g.start_time = (g.start_time - shift).max(t_start);
            }
        }
    }

    Some((
        PlannedDdWindow {
            qubit,
            gates,
            phase_delta,
        },
        total_pulse_ns,
    ))
}

/// Post-routing scheduled idle-window dynamical decoupling pass.
#[derive(Clone, Debug)]
pub struct DynamicalDecouplingPass {
    config: DynamicalDecouplingConfig,
}

impl DynamicalDecouplingPass {
    /// Creates a new dynamical decoupling pass with `config`.
    pub fn new(config: DynamicalDecouplingConfig) -> Self {
        Self { config }
    }

    /// Returns a reference to the pass configuration.
    #[inline]
    pub fn config(&self) -> &DynamicalDecouplingConfig {
        &self.config
    }

    /// Executes DD analysis and atomic circuit+schedule splicing on `circuit` and `schedule`.
    ///
    /// Fails closed on invalid config values and skips cleanly (without fabricating durations)
    /// when `target.timing` is absent or no required native pulse durations are known.
    pub fn run(
        &self,
        circuit: &Circuit,
        schedule: &Schedule,
        target: &Target,
    ) -> Result<DynamicalDecouplingResult, ScheduleError> {
        self.config.validate()?;

        if self.config.sequence == DdSequence::None {
            return Ok(DynamicalDecouplingResult {
                circuit: circuit.clone(),
                schedule: schedule.clone(),
                report: DynamicalDecouplingReport::skipped(
                    DdSequence::None,
                    "dynamical decoupling disabled (sequence=none)",
                ),
            });
        }

        if target.timing.is_none() {
            return Ok(DynamicalDecouplingResult {
                circuit: circuit.clone(),
                schedule: schedule.clone(),
                report: DynamicalDecouplingReport::skipped(
                    self.config.sequence,
                    "target has no TimingModel; refusing to fabricate DD pulse durations",
                ),
            });
        }

        // Group scheduled operations per active physical qubit in deterministic order.
        let mut per_qubit: BTreeMap<PhysicalQubitId, Vec<&ScheduledOperation>> = BTreeMap::new();
        for sop in schedule.operations() {
            for &pq in &sop.operands {
                per_qubit.entry(pq).or_default().push(sop);
            }
        }
        for ops in per_qubit.values_mut() {
            ops.sort_by(|a, b| {
                a.start_time
                    .total_cmp(&b.start_time)
                    .then_with(|| a.end_time.total_cmp(&b.end_time))
                    .then_with(|| a.sequence_number.cmp(&b.sequence_number))
                    .then_with(|| a.id.cmp(&b.id))
            });
        }

        let mut insertions: BTreeMap<OperationId, Vec<PlannedDdWindow>> = BTreeMap::new();
        let mut all_planned_windows: Vec<PlannedDdWindow> = Vec::new();
        let mut idle_windows_inspected = 0usize;
        let mut idle_windows_padded = 0usize;
        let mut idle_windows_skipped_too_short = 0usize;
        let mut dd_pulses_inserted = 0usize;
        let mut total_active_idle_ns = 0.0_f64;
        let mut suppressed_idle_ns = 0.0_f64;
        let mut total_phase_delta = 0.0_f64;
        let mut missing_basis_reason: Option<String> = None;

        for (pq, ops) in &per_qubit {
            if ops.len() < 2 {
                // Skip unused/ancilla and single-operation qubits strictly (ADR-0001).
                continue;
            }

            let pulse_basis = resolve_pulse_basis(target, *pq);

            for pair in ops.windows(2) {
                let op_a = pair[0];
                let op_b = pair[1];
                let gap = op_b.start_time - op_a.end_time;
                if !gap.is_finite() || gap <= 0.0 {
                    continue;
                }

                let Some(node_a) = circuit.graph.get_node(op_a.id) else {
                    continue;
                };
                let Some(node_b) = circuit.graph.get_node(op_b.id) else {
                    continue;
                };
                if is_protected_boundary(&node_a.operation)
                    || is_protected_boundary(&node_b.operation)
                {
                    continue;
                }

                idle_windows_inspected += 1;
                total_active_idle_ns += gap;

                let Some(basis) = pulse_basis.as_ref() else {
                    missing_basis_reason.get_or_insert_with(|| {
                        format!(
                            "missing known native DD pulse duration on physical qubit {pq} for sequence '{}'",
                            self.config.sequence
                        )
                    });
                    continue;
                };

                if self.config.sequence == DdSequence::Xy4 && basis.rz_duration_ns.is_none() {
                    missing_basis_reason.get_or_insert_with(|| {
                        format!(
                            "missing known 'rz' duration on physical qubit {pq} for XY4 virtual-Z lowering"
                        )
                    });
                    continue;
                }

                let Some((window, d_seq)) = plan_dd_window(
                    self.config.sequence,
                    basis,
                    *pq,
                    op_a.end_time,
                    op_b.start_time,
                    self.config.alignment_granularity_ns,
                ) else {
                    idle_windows_skipped_too_short += 1;
                    continue;
                };

                if gap < d_seq + self.config.min_idle_slack_ns {
                    idle_windows_skipped_too_short += 1;
                    continue;
                }

                let feasible = window.gates.iter().all(|g| {
                    check_gate_resource_feasible(
                        target,
                        *pq,
                        g,
                        schedule.operations(),
                        &all_planned_windows,
                    )
                });
                if !feasible {
                    continue;
                }

                let mw_pulses = window.gates.iter().filter(|g| g.is_microwave_pulse).count();
                dd_pulses_inserted += mw_pulses;
                idle_windows_padded += 1;
                suppressed_idle_ns += gap;
                total_phase_delta += window.phase_delta;
                all_planned_windows.push(window.clone());
                insertions.entry(op_a.id).or_default().push(window);
            }
        }

        if idle_windows_padded == 0 {
            let applied = missing_basis_reason.is_none();
            return Ok(DynamicalDecouplingResult {
                circuit: circuit.clone(),
                schedule: schedule.clone(),
                report: DynamicalDecouplingReport {
                    applied,
                    skipped_reason: missing_basis_reason,
                    sequence: self.config.sequence,
                    idle_windows_inspected,
                    idle_windows_padded: 0,
                    idle_windows_skipped_too_short,
                    dd_pulses_inserted: 0,
                    total_active_idle_ns,
                    suppressed_idle_ns: 0.0,
                },
            });
        }

        // Rebuild physical Circuit and Schedule atomically in topological order.
        let ordered = circuit
            .graph
            .ordered_nodes()
            .map_err(|e| ScheduleError::DagError(e.to_string()))?;

        let mut new_circuit = Circuit::new(circuit.name.clone());
        for qreg in &circuit.quantum_registers {
            new_circuit
                .add_quantum_register(&qreg.name, qreg.size)
                .map_err(|e| ScheduleError::DagError(e.to_string()))?;
        }
        for creg in &circuit.classical_registers {
            new_circuit
                .add_classical_register(&creg.name, creg.size)
                .map_err(|e| ScheduleError::DagError(e.to_string()))?;
        }

        let updated_phase = if total_phase_delta == 0.0 {
            circuit.global_phase.clone()
        } else {
            circuit.global_phase.clone() + ParameterExpr::constant(total_phase_delta)
        };
        new_circuit.set_global_phase(updated_phase);

        let mut old_to_new_id: HashMap<OperationId, OperationId> =
            HashMap::with_capacity(ordered.len());
        let mut new_sched_ops: Vec<(OperationId, ScheduledOperation)> =
            Vec::with_capacity(schedule.len() + insertions.len() * 8);
        let mut seq_counter = 0u64;

        for node in ordered {
            let old_id = node.id;
            let prov: Vec<OperationId> = node.provenance.clone();
            let new_id = new_circuit
                .add_operation_with_provenance(node.operation.clone(), prov)
                .map_err(|e| ScheduleError::DagError(e.to_string()))?;
            old_to_new_id.insert(old_id, new_id);

            if let Some(orig_sop) = schedule.get(old_id) {
                let mut cloned = orig_sop.clone();
                cloned.id = new_id;
                cloned.sequence_number = seq_counter;
                seq_counter += 1;
                new_sched_ops.push((new_id, cloned));
            }

            if let Some(wins) = insertions.get(&old_id) {
                for win in wins {
                    let wire_q = QubitId(win.qubit.index());
                    for g in &win.gates {
                        let params: Vec<ParameterExpr> = g
                            .params
                            .iter()
                            .copied()
                            .map(ParameterExpr::constant)
                            .collect();
                        let dd_op = Operation::Gate {
                            gate_name: g.op_name.to_string(),
                            qubits: vec![wire_q],
                            parameters: params,
                        };
                        let dd_id = new_circuit
                            .add_operation_with_provenance(dd_op, vec![old_id])
                            .map_err(|e| ScheduleError::DagError(e.to_string()))?;
                        let dd_sop = ScheduledOperation::new(
                            dd_id,
                            seq_counter,
                            g.op_name,
                            vec![win.qubit],
                            g.start_time,
                            g.duration_ns,
                            g.resources.clone(),
                            Vec::new(),
                        );
                        seq_counter += 1;
                        new_sched_ops.push((dd_id, dd_sop));
                    }
                }
            }
        }

        // Rebuild predecessor links accurately from the new DAG and populate Schedule.
        let mut new_schedule = Schedule::new(&new_circuit.name, &target.name);
        if let Some(req_ms) = schedule.requested_makespan() {
            new_schedule = new_schedule.with_requested_makespan(req_ms);
        }
        let mut bulk_ops = Vec::with_capacity(new_sched_ops.len());
        for (new_id, mut sop) in new_sched_ops {
            let mut preds: Vec<OperationId> = new_circuit
                .graph
                .predecessors(new_id)
                .into_iter()
                .map(|(pid, _)| pid)
                .collect();
            preds.sort();
            preds.dedup();
            sop.predecessors = preds;
            bulk_ops.push(sop);
        }
        new_schedule.extend_operations(bulk_ops);

        // Fail closed if makespan increased beyond floating-point rounding tolerance.
        if new_schedule.makespan() > schedule.makespan() + 1e-9 {
            return Err(ScheduleError::Validation(format!(
                "DD insertion increased makespan from {:.3} ns to {:.3} ns",
                schedule.makespan(),
                new_schedule.makespan()
            )));
        }

        // Re-validate schedule invariants whenever the target defines a resource model.
        if target.resources.is_some() {
            let val_rep = ScheduleValidator::new().validate(&new_schedule, &new_circuit, target);
            if !val_rep.is_valid() {
                return Err(ScheduleError::Validation(val_rep.summary()));
            }
        }

        let _ = old_to_new_id; // retained for clarity; predecessors derived directly from new DAG.

        Ok(DynamicalDecouplingResult {
            circuit: new_circuit,
            schedule: new_schedule,
            report: DynamicalDecouplingReport {
                applied: true,
                skipped_reason: None,
                sequence: self.config.sequence,
                idle_windows_inspected,
                idle_windows_padded,
                idle_windows_skipped_too_short,
                dd_pulses_inserted,
                total_active_idle_ns,
                suppressed_idle_ns,
            },
        })
    }
}
