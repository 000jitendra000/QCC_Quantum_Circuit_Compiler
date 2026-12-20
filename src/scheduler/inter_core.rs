//! Resource-constrained inter-core EPR link-contention scheduler (`ADR-0013`, `V4-S06.P119`).
//!
//! Reuses [`ResourceCalendar`] to schedule inter-core communication transfers alongside
//! intra-core physical operations while enforcing:
//! - Finite `InterCoreLink::capacity` limits (`capacity = 1` serializes, `capacity = k` multiplexes).
//! - Exclusive communication-qubit occupancy on both `comm_src` and `comm_dst`.
//! - DAG / causal predecessor ordering across slices and operations.
//! - **Explicit Unknown Principle**: refuses to schedule if any *used* inter-core link has
//!   `latency_ns: None` or any intra-core gate lacks a known duration — returning
//!   [`ScheduleError::UnknownDuration`] instead of fabricating `0.0`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ir::node::OperationId;
use crate::ir::operation::Operation;
use crate::routing::layout_map::LogicalQubitId;
use crate::routing::modular::co_router::ModularRoutedCircuit;
use crate::scheduler::resource_calendar::ResourceCalendar;
use crate::scheduler::schedule::ScheduledOperation;
use crate::scheduler::ScheduleError;
use crate::target::model::Target;
use crate::target::modular::{CoreId, LinkId};
use crate::target::operation::{PhysicalQubitId, TargetOpId};
use crate::target::resources::{ResourceId, ResourceModel, ResourceRequirement};

/// Normalizes `-0.0` to `+0.0`.
#[inline]
fn normalize_time(t: f64) -> f64 {
    if t == 0.0 {
        0.0
    } else {
        t
    }
}

/// Abstract transfer request accepted by [`schedule_modular_transfers`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransferRequest {
    /// Unique operation identifier for this transfer.
    pub op_id: OperationId,
    /// Slice index associated with this transfer.
    pub slice_index: usize,
    /// Inter-core link traversed.
    pub link_id: LinkId,
    /// Source communication qubit endpoint.
    pub comm_src: PhysicalQubitId,
    /// Destination communication qubit endpoint.
    pub comm_dst: PhysicalQubitId,
    /// Logical qubit moved across this link.
    pub logical_qubit: LogicalQubitId,
    /// Causal predecessor operation IDs that must complete before this transfer starts.
    pub predecessors: Vec<OperationId>,
}

/// Scheduled execution record for a single inter-core link transfer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScheduledTransfer {
    /// Operation identifier matching the virtual transfer node in `physical_circuit`.
    pub op_id: OperationId,
    /// Slice index preceded by this transfer.
    pub slice_index: usize,
    /// Inter-core link reserved during `[start_time_ns, end_time_ns)`.
    pub link_id: LinkId,
    /// Source core owning `comm_src`.
    pub from_core: CoreId,
    /// Destination core owning `comm_dst`.
    pub to_core: CoreId,
    /// Source communication qubit reserved exclusively.
    pub comm_src: PhysicalQubitId,
    /// Destination communication qubit reserved exclusively.
    pub comm_dst: PhysicalQubitId,
    /// Primary logical qubit transferred.
    pub logical_qubit: LogicalQubitId,
    /// Scheduled start timestamp in nanoseconds.
    pub start_time_ns: f64,
    /// Scheduled end timestamp in nanoseconds (`start_time_ns + duration_ns`).
    pub end_time_ns: f64,
    /// Link transfer duration in nanoseconds (matches `InterCoreLink::latency_ns`).
    pub duration_ns: f64,
    /// Earliest causal start ignoring resource/link contention.
    pub earliest_uncontended_start_ns: f64,
    /// Added delay caused by link capacity or communication-qubit contention (`>= 0.0`).
    pub contention_delay_ns: f64,
    /// Causal predecessor operation IDs enforced by the scheduler.
    pub predecessors: Vec<OperationId>,
}

/// Complete deterministic schedule for a modular multi-core execution.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModularSchedule {
    /// All scheduled operations (intra-core gates + inter-core transfers) sorted by
    /// `(start_time, op_id)`.
    pub operations: Vec<ScheduledOperation>,
    /// Scheduled inter-core link transfers sorted by `(start_time_ns, op_id)`.
    pub transfers: Vec<ScheduledTransfer>,
    /// Overall makespan in nanoseconds (`max end_time`, or `0.0` for empty schedule).
    pub makespan_ns: f64,
    /// Sum of `contention_delay_ns` across all scheduled transfers.
    pub total_link_contention_delay_ns: f64,
    /// Peak concurrent usage observed on each [`LinkId`] present in the modular topology.
    pub peak_link_utilization: BTreeMap<LinkId, usize>,
    /// Link capacity limits copied from `Target::modular_topology`.
    pub link_capacities: BTreeMap<LinkId, usize>,
    /// Resource model populated with `ResourceId::InterCoreLink` capacities used for scheduling.
    pub resource_model: ResourceModel,
}

impl ModularSchedule {
    /// Returns the maximum contention delay incurred by any single inter-core transfer.
    pub fn max_transfer_contention_delay_ns(&self) -> f64 {
        self.transfers
            .iter()
            .map(|t| t.contention_delay_ns)
            .fold(0.0_f64, f64::max)
    }
}

/// Schedules a sequence of inter-core [`TransferRequest`]s against `target`'s modular link
/// capacities and communication-qubit exclusivity using [`ResourceCalendar`].
///
/// Unused uncalibrated links do **not** cause failures; only links actually referenced by
/// `transfers` must declare `latency_ns: Some(...)`.
///
/// # Errors
/// - Returns [`ScheduleError::Validation`] if `target` lacks a `modular_topology` or a
///   transfer references an unknown link or invalid communication endpoint.
/// - Returns [`ScheduleError::UnknownDuration`] if any *used* link has `latency_ns: None`.
pub fn schedule_modular_transfers(
    transfers: &[TransferRequest],
    target: &Target,
) -> Result<ModularSchedule, ScheduleError> {
    let modular = target.modular_topology().ok_or_else(|| {
        ScheduleError::Validation(format!(
            "target '{}' does not declare a modular_topology (ADR-0013)",
            target.name()
        ))
    })?;

    let mut resource_model = ResourceModel::from_modular_topology(modular);
    for &link_id in modular.links.keys() {
        resource_model.set_default_requirements(
            TargetOpId::new(format!("inter_core_link:{}", link_id.0)),
            vec![ResourceRequirement::shared(
                ResourceId::InterCoreLink(link_id.0),
                1,
            )],
        );
    }
    let mut calendar = ResourceCalendar::new(resource_model.clone());
    let link_capacities: BTreeMap<LinkId, usize> = modular
        .links
        .iter()
        .map(|(&id, l)| (id, l.capacity))
        .collect();

    let mut end_times: BTreeMap<OperationId, f64> = BTreeMap::new();
    let mut scheduled_ops: Vec<ScheduledOperation> = Vec::with_capacity(transfers.len());
    let mut scheduled_transfers: Vec<ScheduledTransfer> = Vec::with_capacity(transfers.len());
    let mut total_contention = 0.0_f64;

    for (seq, req) in transfers.iter().enumerate() {
        let link = modular.links.get(&req.link_id).ok_or_else(|| {
            ScheduleError::Validation(format!(
                "transfer op#{} references unknown {}",
                req.op_id.0, req.link_id
            ))
        })?;

        let (from_core, to_core) = if link.endpoints_a.contains(&req.comm_src)
            && link.endpoints_b.contains(&req.comm_dst)
        {
            (link.core_a, link.core_b)
        } else if link.endpoints_b.contains(&req.comm_src)
            && link.endpoints_a.contains(&req.comm_dst)
        {
            (link.core_b, link.core_a)
        } else {
            return Err(ScheduleError::Validation(format!(
                "transfer op#{} uses invalid communication endpoints ({}, {}) for {}",
                req.op_id.0, req.comm_src, req.comm_dst, req.link_id
            )));
        };

        // Explicit Unknown Principle: fail closed if this USED link lacks latency_ns.
        let Some(duration) = link.latency_ns else {
            return Err(ScheduleError::UnknownDuration {
                node_id: req.op_id,
                op_name: format!("inter_core_link:{}", req.link_id.0),
                operands: vec![req.comm_src, req.comm_dst],
            });
        };
        if !duration.is_finite() || duration < 0.0 {
            return Err(ScheduleError::Validation(format!(
                "link {} has invalid non-finite/negative latency_ns {duration}",
                req.link_id
            )));
        }
        let duration = normalize_time(duration);

        let mut earliest_uncontended = 0.0_f64;
        for &pred in &req.predecessors {
            if let Some(&pred_end) = end_times.get(&pred) {
                if pred_end > earliest_uncontended {
                    earliest_uncontended = pred_end;
                }
            }
        }
        earliest_uncontended = normalize_time(earliest_uncontended);

        let requirements = vec![
            ResourceRequirement::exclusive(ResourceId::Qubit(req.comm_src)),
            ResourceRequirement::exclusive(ResourceId::Qubit(req.comm_dst)),
            ResourceRequirement::shared(ResourceId::InterCoreLink(req.link_id.0), 1),
        ];

        let link_op_name = format!("inter_core_link:{}", req.link_id.0);
        let start = normalize_time(calendar.find_earliest_feasible_time(
            earliest_uncontended,
            duration,
            &link_op_name,
            &[req.comm_src, req.comm_dst],
            &requirements,
        ));
        let end = normalize_time(start + duration);
        let contention = normalize_time((start - earliest_uncontended).max(0.0));
        total_contention = normalize_time(total_contention + contention);

        let sched_op = ScheduledOperation::new(
            req.op_id,
            seq as u64,
            format!("inter_core_link:{}", req.link_id.0),
            vec![req.comm_src, req.comm_dst],
            start,
            duration,
            requirements,
            req.predecessors.clone(),
        );

        calendar
            .reserve(&sched_op)
            .map_err(|rep| ScheduleError::Validation(rep.to_string()))?;

        end_times.insert(req.op_id, end);
        scheduled_ops.push(sched_op);
        scheduled_transfers.push(ScheduledTransfer {
            op_id: req.op_id,
            slice_index: req.slice_index,
            link_id: req.link_id,
            from_core,
            to_core,
            comm_src: req.comm_src,
            comm_dst: req.comm_dst,
            logical_qubit: req.logical_qubit,
            start_time_ns: start,
            end_time_ns: end,
            duration_ns: duration,
            earliest_uncontended_start_ns: earliest_uncontended,
            contention_delay_ns: contention,
            predecessors: req.predecessors.clone(),
        });
    }

    let mut peak_link_utilization = BTreeMap::new();
    for &link_id in modular.links.keys() {
        let (peak, _) = calendar.peak_usage(&ResourceId::InterCoreLink(link_id.0));
        peak_link_utilization.insert(link_id, peak);
    }

    scheduled_ops.sort_by(|a, b| {
        normalize_time(a.start_time)
            .total_cmp(&normalize_time(b.start_time))
            .then_with(|| a.id.0.cmp(&b.id.0))
    });
    scheduled_transfers.sort_by(|a, b| {
        normalize_time(a.start_time_ns)
            .total_cmp(&normalize_time(b.start_time_ns))
            .then_with(|| a.op_id.0.cmp(&b.op_id.0))
    });

    Ok(ModularSchedule {
        operations: scheduled_ops,
        transfers: scheduled_transfers,
        makespan_ns: normalize_time(calendar.makespan()),
        total_link_contention_delay_ns: total_contention,
        peak_link_utilization,
        link_capacities,
        resource_model,
    })
}

/// Schedules a complete [`ModularRoutedCircuit`] (intra-core physical operations + inter-core
/// link transfers) respecting DAG precedence, physical qubit exclusivity, coupler exclusivity,
/// and finite `InterCoreLink::capacity` contention.
///
/// # Errors
/// - Returns [`ScheduleError::Validation`] if `target` lacks a `modular_topology`.
/// - Returns [`ScheduleError::UnknownDuration`] if any *used* inter-core link lacks
///   `latency_ns` or any intra-core non-barrier gate lacks a known duration on `target`.
pub fn schedule_modular_routed_circuit(
    routed: &ModularRoutedCircuit,
    target: &Target,
) -> Result<ModularSchedule, ScheduleError> {
    let modular = target.modular_topology().ok_or_else(|| {
        ScheduleError::Validation(format!(
            "target '{}' does not declare a modular_topology (ADR-0013)",
            target.name()
        ))
    })?;

    let mut resource_model = ResourceModel::from_modular_topology(modular);
    for &link_id in modular.links.keys() {
        resource_model.set_default_requirements(
            TargetOpId::new(format!("inter_core_link:{}", link_id.0)),
            vec![ResourceRequirement::shared(
                ResourceId::InterCoreLink(link_id.0),
                1,
            )],
        );
    }
    for op_id in target.operations().keys() {
        resource_model.set_default_requirements(op_id.clone(), Vec::new());
    }
    let mut calendar = ResourceCalendar::new(resource_model.clone());
    let link_capacities: BTreeMap<LinkId, usize> = modular
        .links
        .iter()
        .map(|(&id, l)| (id, l.capacity))
        .collect();

    let transfer_by_op: BTreeMap<OperationId, _> =
        routed.transfers.iter().map(|tr| (tr.op_id, tr)).collect();

    let topo = routed
        .physical_circuit
        .graph
        .deterministic_topological_order()
        .map_err(|e| ScheduleError::DagError(e.to_string()))?;

    let mut end_times: BTreeMap<OperationId, f64> = BTreeMap::new();
    let mut scheduled_ops: Vec<ScheduledOperation> = Vec::with_capacity(topo.len());
    let mut scheduled_transfers: Vec<ScheduledTransfer> =
        Vec::with_capacity(routed.transfers.len());
    let mut total_contention = 0.0_f64;

    for (seq, op_id) in topo.into_iter().enumerate() {
        let Some(node) = routed.physical_circuit.graph.get_node(op_id) else {
            continue;
        };
        let preds: Vec<OperationId> = routed
            .physical_circuit
            .graph
            .predecessors(op_id)
            .into_iter()
            .map(|(p, _)| p)
            .collect();

        let mut earliest_uncontended = 0.0_f64;
        for &p in &preds {
            if let Some(&pe) = end_times.get(&p) {
                if pe > earliest_uncontended {
                    earliest_uncontended = pe;
                }
            }
        }
        earliest_uncontended = normalize_time(earliest_uncontended);

        if let Some(&tr) = transfer_by_op.get(&op_id) {
            let link = modular.links.get(&tr.link_id).ok_or_else(|| {
                ScheduleError::Validation(format!(
                    "transfer op#{} references unknown {}",
                    op_id.0, tr.link_id
                ))
            })?;
            let Some(duration) = link.latency_ns else {
                return Err(ScheduleError::UnknownDuration {
                    node_id: op_id,
                    op_name: format!("inter_core_link:{}", tr.link_id.0),
                    operands: vec![tr.comm_src, tr.comm_dst],
                });
            };
            if !duration.is_finite() || duration < 0.0 {
                return Err(ScheduleError::Validation(format!(
                    "link {} has invalid latency_ns {duration}",
                    tr.link_id
                )));
            }
            let duration = normalize_time(duration);

            let requirements = vec![
                ResourceRequirement::exclusive(ResourceId::Qubit(tr.comm_src)),
                ResourceRequirement::exclusive(ResourceId::Qubit(tr.comm_dst)),
                ResourceRequirement::shared(ResourceId::InterCoreLink(tr.link_id.0), 1),
            ];

            let link_op_name = format!("inter_core_link:{}", tr.link_id.0);
            let start = normalize_time(calendar.find_earliest_feasible_time(
                earliest_uncontended,
                duration,
                &link_op_name,
                &[tr.comm_src, tr.comm_dst],
                &requirements,
            ));
            let end = normalize_time(start + duration);
            let contention = normalize_time((start - earliest_uncontended).max(0.0));
            total_contention = normalize_time(total_contention + contention);

            let sched_op = ScheduledOperation::new(
                op_id,
                seq as u64,
                format!("inter_core_link:{}", tr.link_id.0),
                vec![tr.comm_src, tr.comm_dst],
                start,
                duration,
                requirements,
                preds.clone(),
            );
            calendar
                .reserve(&sched_op)
                .map_err(|rep| ScheduleError::Validation(rep.to_string()))?;

            end_times.insert(op_id, end);
            scheduled_ops.push(sched_op);
            scheduled_transfers.push(ScheduledTransfer {
                op_id,
                slice_index: tr.slice_index,
                link_id: tr.link_id,
                from_core: tr.from_core,
                to_core: tr.to_core,
                comm_src: tr.comm_src,
                comm_dst: tr.comm_dst,
                logical_qubit: tr.logical_qubit,
                start_time_ns: start,
                end_time_ns: end,
                duration_ns: duration,
                earliest_uncontended_start_ns: earliest_uncontended,
                contention_delay_ns: contention,
                predecessors: preds,
            });
            continue;
        }

        // Intra-core operation.
        let op_name = node.operation.name().to_string();
        let phys_operands: Vec<PhysicalQubitId> = match &node.operation {
            Operation::Gate { qubits, .. }
            | Operation::Barrier { qubits }
            | Operation::BoxBoundary { qubits, .. } => qubits
                .iter()
                .map(|q| PhysicalQubitId::new(q.0 as u32))
                .collect(),
            Operation::Measure { qubit, .. } | Operation::Reset { qubit } => {
                vec![PhysicalQubitId::new(qubit.0 as u32)]
            }
            Operation::Classical { .. } | Operation::ControlFlow { .. } => Vec::new(),
        };

        let duration = match &node.operation {
            Operation::Barrier { .. } | Operation::Classical { .. } => 0.0,
            _ => {
                let Some(d) = target.tuple_duration(&op_name, &phys_operands) else {
                    return Err(ScheduleError::UnknownDuration {
                        node_id: op_id,
                        op_name,
                        operands: phys_operands,
                    });
                };
                if !d.is_finite() || d < 0.0 {
                    return Err(ScheduleError::Validation(format!(
                        "operation '{op_name}' op#{} has invalid duration {d}",
                        op_id.0
                    )));
                }
                normalize_time(d)
            }
        };

        let mut requirements = Vec::with_capacity(phys_operands.len() + 1);
        for &pq in &phys_operands {
            requirements.push(ResourceRequirement::exclusive(ResourceId::Qubit(pq)));
        }
        if phys_operands.len() == 2 && !matches!(node.operation, Operation::Barrier { .. }) {
            requirements.push(ResourceRequirement::exclusive(ResourceId::coupler(
                phys_operands[0],
                phys_operands[1],
            )));
        }

        let start = normalize_time(calendar.find_earliest_feasible_time(
            earliest_uncontended,
            duration,
            &op_name,
            &phys_operands,
            &requirements,
        ));
        let end = normalize_time(start + duration);

        let sched_op = ScheduledOperation::new(
            op_id,
            seq as u64,
            op_name,
            phys_operands,
            start,
            duration,
            requirements,
            preds,
        );
        calendar
            .reserve(&sched_op)
            .map_err(|rep| ScheduleError::Validation(rep.to_string()))?;

        end_times.insert(op_id, end);
        scheduled_ops.push(sched_op);
    }

    let mut peak_link_utilization = BTreeMap::new();
    for &link_id in modular.links.keys() {
        let (peak, _) = calendar.peak_usage(&ResourceId::InterCoreLink(link_id.0));
        peak_link_utilization.insert(link_id, peak);
    }

    scheduled_ops.sort_by(|a, b| {
        normalize_time(a.start_time)
            .total_cmp(&normalize_time(b.start_time))
            .then_with(|| a.id.0.cmp(&b.id.0))
    });
    scheduled_transfers.sort_by(|a, b| {
        normalize_time(a.start_time_ns)
            .total_cmp(&normalize_time(b.start_time_ns))
            .then_with(|| a.op_id.0.cmp(&b.op_id.0))
    });

    Ok(ModularSchedule {
        operations: scheduled_ops,
        transfers: scheduled_transfers,
        makespan_ns: normalize_time(calendar.makespan()),
        total_link_contention_delay_ns: total_contention,
        peak_link_utilization,
        link_capacities,
        resource_model,
    })
}
