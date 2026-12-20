//! Modular multi-core co-router combining `HQA` / `FGP-rOEE` partitioning, communication-qubit
//! lowering, and intra-core `FastTargetCache` / SABRE routing (`ADR-0013`, `V4-S06.P118`).
//!
//! # Key Guarantees
//! - **Zero Cross-Core Leakage**: Each core gets its own isolated sub-[`Target`] and
//!   `FastTargetCache` containing strictly intra-core coupling edges.
//! - **Exact Physical Bijection & Clean Ancillas**: Communication qubits start as clean `|0>`
//!   ancillas. Every inter-core transfer swaps across a declared [`crate::target::InterCoreLink`]'s valid
//!   `communication_qubits` endpoints while updating the global physical [`Layout`] bijectively.
//! - **Zero Monolithic Changes**: Reuses QCC's existing `FastTargetCache`,
//!   `FastIndexedCircuit`, `fast_route_single_pass`, `materialize_routed_circuit`, and
//!   `emit_native_swap_ops` verbatim.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};

use crate::ir::circuit::Circuit;
use crate::ir::node::OperationId;
use crate::ir::operation::Operation;
use crate::ir::parameter::ParameterExpr;
use crate::ir::wire::QubitId;
use crate::routing::layout::CircuitLayout;
use crate::routing::layout_map::{Layout, LayoutMap, LogicalQubitId};
use crate::routing::modular::fgp_roee::{FgpRoeeConfig, FgpRoeePartitioner};
use crate::routing::modular::hqa::{HqaConfig, HqaCostModel, HqaPartitioner};
use crate::routing::modular::slicer::ModularPartitionPlan;
use crate::routing::modular::ModularRoutingError;
use crate::routing::reconcile::emit_native_swap_ops;
use crate::routing::sabre::fast::{
    fast_route_single_pass, materialize_routed_circuit, FastIndexedCircuit, FastTargetCache,
};
use crate::routing::sabre::SabreRouterConfig;
use crate::target::connectivity::OperationConnectivity;
use crate::target::model::{Target, TargetBuilder};
use crate::target::modular::{CoreId, InterCoreLinkKind, LinkId, ModularTopology};
use crate::target::operation::{PhysicalQubitId, TargetOperationDescriptor};
use crate::translation::rules::is_operation_legal_on_target;
use crate::verification::layout_equivalence::{LayoutEquivalenceChecker, LayoutEquivalenceReport};
use crate::verification::tolerance::VerificationTolerances;
use crate::verification::VerificationError;

/// Partitioner algorithm selection for [`ModularRouter`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ModularPartitionerChoice {
    /// Hungarian Qubit Assignment (`HQA`, Phase 117).
    Hqa(HqaConfig),
    /// Fine-Grained Partitioning — relaxed Overall Extreme Exchange (`FGP-rOEE`, Phase 118).
    FgpRoee(FgpRoeeConfig),
}

impl Default for ModularPartitionerChoice {
    fn default() -> Self {
        Self::FgpRoee(FgpRoeeConfig::default())
    }
}

impl ModularPartitionerChoice {
    /// Returns a human-readable partitioner label.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Hqa(_) => "hqa",
            Self::FgpRoee(_) => "fgp_roee",
        }
    }

    /// Returns the configured inter-core cost model.
    pub fn cost_model(&self) -> HqaCostModel {
        match self {
            Self::Hqa(cfg) => cfg.cost_model,
            Self::FgpRoee(cfg) => cfg.cost_model,
        }
    }
}

/// Configuration for [`ModularRouter::route`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct ModularRoutingConfig {
    /// Multi-core slice partitioner (`HQA` or `FGP-rOEE`).
    pub partitioner: ModularPartitionerChoice,
    /// Intra-core SABRE configuration reused across core sub-targets.
    #[serde(skip)]
    pub sabre: SabreRouterConfig,
}

impl ModularRoutingConfig {
    /// Creates a config using `HQA` partitioning and default intra-core SABRE settings.
    pub fn hqa(config: HqaConfig) -> Self {
        Self {
            partitioner: ModularPartitionerChoice::Hqa(config),
            sabre: SabreRouterConfig::default(),
        }
    }

    /// Creates a config using `FGP-rOEE` partitioning and default intra-core SABRE settings.
    pub fn fgp_roee(config: FgpRoeeConfig) -> Self {
        Self {
            partitioner: ModularPartitionerChoice::FgpRoee(config),
            sabre: SabreRouterConfig::default(),
        }
    }
}

/// Concrete provenance record for a single physical inter-core link hop.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InterCoreLinkTransfer {
    /// Slice index immediately preceded by this transfer.
    pub slice_index: usize,
    /// Zero-based hop index within this slice transition.
    pub hop_index: usize,
    /// Inter-core link traversed.
    pub link_id: LinkId,
    /// Source core owning `comm_src`.
    pub from_core: CoreId,
    /// Destination core owning `comm_dst`.
    pub to_core: CoreId,
    /// Communication qubit endpoint on `from_core`.
    pub comm_src: PhysicalQubitId,
    /// Communication qubit endpoint on `to_core`.
    pub comm_dst: PhysicalQubitId,
    /// Primary logical qubit transferred from `from_core` to `to_core`.
    pub logical_qubit: LogicalQubitId,
    /// Optional logical qubit swapped back from `to_core` to `from_core` (`None` = clean ancilla).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swapped_with: Option<LogicalQubitId>,
    /// Link primitive kind declared on `link_id`.
    pub kind: InterCoreLinkKind,
    /// Link latency in nanoseconds (`None` when uncalibrated).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latency_ns: Option<f64>,
    /// Operation ID of the virtual link `swap` node emitted inside `physical_circuit`.
    pub op_id: OperationId,
}

/// Structured summary metrics emitted by [`ModularRouter::route`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModularRoutingReport {
    /// Partitioner used (`"hqa"` or `"fgp_roee"`).
    pub partitioner: String,
    /// Total number of slices routed.
    pub num_slices: usize,
    /// Total intra-core routing SWAPs inserted by `FastTargetCache` / SABRE.
    pub intra_core_swaps: usize,
    /// Total intra-core SWAPs inserted to position qubits at `communication_qubits`.
    pub comm_positioning_swaps: usize,
    /// Total single-hop inter-core link transfers emitted.
    pub inter_core_transfers: usize,
    /// Total EPR pairs consumed across all inter-core link transfers.
    pub epr_pairs_consumed: usize,
    /// Per-link transfer count keyed deterministically by [`LinkId`].
    pub per_link_counts: BTreeMap<LinkId, usize>,
    /// Aggregate inter-core link latency in nanoseconds (`None` if any used link is uncalibrated).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_latency_ns: Option<f64>,
}

/// Result of routing a logical circuit across a modular multi-core [`Target`].
#[derive(Clone, Debug)]
pub struct ModularRoutedCircuit {
    /// Assembled physical circuit over `target.num_qubits()` qubits.
    ///
    /// Every gate NOT in [`Self::inter_core_op_ids`] lies strictly on a legal intra-core edge.
    /// Every gate IN [`Self::inter_core_op_ids`] is a tracked inter-core `swap(comm_src, comm_dst)`.
    pub physical_circuit: Circuit,
    /// Initial injective logical-to-physical layout before slice `0`.
    pub initial_layout: Layout,
    /// Final injective logical-to-physical layout after the last slice.
    pub final_layout: Layout,
    /// Underlying core partition plan produced by `HQA` or `FGP-rOEE`.
    pub partition_plan: ModularPartitionPlan,
    /// Chronological provenance ledger of all physical inter-core link hops.
    pub transfers: Vec<InterCoreLinkTransfer>,
    /// Set of [`OperationId`]s inside `physical_circuit` representing inter-core link transfers.
    pub inter_core_op_ids: BTreeSet<OperationId>,
    /// Summary metrics matching emitted operations and transfers verbatim.
    pub report: ModularRoutingReport,
}

/// Isolated per-core sub-target view and precomputed `FastTargetCache`.
struct CoreView {
    id: CoreId,
    global_phys: Vec<PhysicalQubitId>,
    global_to_local: BTreeMap<PhysicalQubitId, usize>,
    sub_target: Target,
    cache: FastTargetCache,
    undirected_adj: Vec<Vec<usize>>,
}

impl CoreView {
    fn build(
        id: CoreId,
        target: &Target,
        modular: &ModularTopology,
    ) -> Result<Self, ModularRoutingError> {
        let core = &modular.cores[&id];
        let mut phys_set: BTreeSet<PhysicalQubitId> = core.compute_qubits.clone();
        phys_set.extend(core.communication_qubits.iter().copied());
        let global_phys: Vec<PhysicalQubitId> = phys_set.into_iter().collect();
        let local_n = global_phys.len();

        let mut global_to_local = BTreeMap::new();
        for (idx, &gp) in global_phys.iter().enumerate() {
            global_to_local.insert(gp, idx);
        }

        let mut builder = TargetBuilder::new(format!("{}_core_{}", target.name(), id.0), local_n);
        for desc in target.operations().values() {
            let local_conn = match &desc.connectivity {
                OperationConnectivity::SingleQubit { qubits } => {
                    let mapped: Vec<PhysicalQubitId> = qubits
                        .iter()
                        .filter_map(|gp| {
                            global_to_local
                                .get(gp)
                                .map(|&i| PhysicalQubitId::new(i as u32))
                        })
                        .collect();
                    if mapped.is_empty() {
                        continue;
                    }
                    OperationConnectivity::SingleQubit {
                        qubits: mapped.into_iter().collect(),
                    }
                }
                OperationConnectivity::DirectedTwoQubit { edges } => {
                    let mapped: Vec<(PhysicalQubitId, PhysicalQubitId)> = edges
                        .iter()
                        .filter_map(|(u, v)| {
                            Some((
                                PhysicalQubitId::new(*global_to_local.get(u)? as u32),
                                PhysicalQubitId::new(*global_to_local.get(v)? as u32),
                            ))
                        })
                        .collect();
                    if mapped.is_empty() {
                        continue;
                    }
                    OperationConnectivity::directed_two_qubit(mapped)
                }
                OperationConnectivity::UndirectedTwoQubit { edges } => {
                    let mapped: Vec<(PhysicalQubitId, PhysicalQubitId)> = edges
                        .iter()
                        .filter_map(|(u, v)| {
                            Some((
                                PhysicalQubitId::new(*global_to_local.get(u)? as u32),
                                PhysicalQubitId::new(*global_to_local.get(v)? as u32),
                            ))
                        })
                        .collect();
                    if mapped.is_empty() {
                        continue;
                    }
                    OperationConnectivity::undirected_two_qubit(mapped)
                }
                other => {
                    let allowed = other.allowed_tuples(target.num_qubits(), desc.quantum_arity);
                    if desc.quantum_arity == 1 {
                        let mapped: Vec<PhysicalQubitId> = allowed
                            .into_iter()
                            .filter_map(|t| {
                                global_to_local
                                    .get(&t[0])
                                    .map(|&i| PhysicalQubitId::new(i as u32))
                            })
                            .collect();
                        if mapped.is_empty() {
                            continue;
                        }
                        OperationConnectivity::SingleQubit {
                            qubits: mapped.into_iter().collect(),
                        }
                    } else if desc.quantum_arity == 2 {
                        let mapped: Vec<(PhysicalQubitId, PhysicalQubitId)> = allowed
                            .into_iter()
                            .filter_map(|t| {
                                Some((
                                    PhysicalQubitId::new(*global_to_local.get(&t[0])? as u32),
                                    PhysicalQubitId::new(*global_to_local.get(&t[1])? as u32),
                                ))
                            })
                            .collect();
                        if mapped.is_empty() {
                            continue;
                        }
                        OperationConnectivity::directed_two_qubit(mapped)
                    } else {
                        continue;
                    }
                }
            };

            let sub_desc = TargetOperationDescriptor {
                name: desc.name.clone(),
                quantum_arity: desc.quantum_arity,
                parameter_domains: desc.parameter_domains.clone(),
                connectivity: local_conn,
                duration: desc.duration,
                error_estimate: desc.error_estimate,
                description: desc.description.clone(),
            };
            builder = builder.add_operation(sub_desc);
        }

        let sub_target = builder.build()?;
        let cache = FastTargetCache::new(&sub_target);

        let mut undirected_adj = vec![Vec::<usize>::new(); local_n];
        for (u, nbrs) in cache.neighbors.iter().enumerate() {
            for &(v, _) in nbrs {
                if u != v {
                    undirected_adj[u].push(v);
                }
            }
            undirected_adj[u].sort_unstable();
            undirected_adj[u].dedup();
        }

        Ok(Self {
            id,
            global_phys,
            global_to_local,
            sub_target,
            cache,
            undirected_adj,
        })
    }

    fn bfs_path(&self, src_local: usize, dst_local: usize) -> Option<Vec<usize>> {
        if src_local == dst_local {
            return Some(vec![src_local]);
        }
        let n = self.undirected_adj.len();
        let mut prev = vec![usize::MAX; n];
        let mut visited = vec![false; n];
        let mut q = VecDeque::new();
        visited[src_local] = true;
        q.push_back(src_local);
        while let Some(u) = q.pop_front() {
            for &v in &self.undirected_adj[u] {
                if !visited[v] {
                    visited[v] = true;
                    prev[v] = u;
                    if v == dst_local {
                        let mut path = Vec::new();
                        let mut cur = dst_local;
                        while cur != usize::MAX {
                            path.push(cur);
                            cur = prev[cur];
                        }
                        path.reverse();
                        return Some(path);
                    }
                    q.push_back(v);
                }
            }
        }
        None
    }
}

/// Deterministic multi-core modular router orchestrating partitioning, communication-qubit
/// positioning, inter-core link transfers, and intra-core `FastTargetCache`/SABRE routing.
#[derive(Debug, Default)]
pub struct ModularRouter;

impl ModularRouter {
    /// Routes `circuit` onto modular multi-core `target` using `config`.
    pub fn route(
        circuit: &Circuit,
        target: &Target,
        config: &ModularRoutingConfig,
    ) -> Result<ModularRoutedCircuit, ModularRoutingError> {
        let Some(modular) = target.modular_topology() else {
            return Err(ModularRoutingError::NotModularTarget {
                target: target.name().to_string(),
            });
        };
        modular.validate(target.num_qubits())?;
        modular.validate_coupling_isolation(&target.combined_coupling_graph())?;

        if circuit.contains_control_flow() {
            return Err(ModularRoutingError::UnsupportedControlFlow);
        }

        let plan = match &config.partitioner {
            ModularPartitionerChoice::Hqa(cfg) => HqaPartitioner::partition(circuit, target, cfg)?,
            ModularPartitionerChoice::FgpRoee(cfg) => {
                FgpRoeePartitioner::partition(circuit, target, cfg)?
            }
        };

        let num_phys = target.num_qubits();
        let num_logical = circuit.num_qubits();

        // Build isolated per-core sub-targets & FastTargetCaches.
        let mut core_views: BTreeMap<CoreId, CoreView> = BTreeMap::new();
        for &cid in modular.cores.keys() {
            core_views.insert(cid, CoreView::build(cid, target, modular)?);
        }

        // Build initial injective layout placing logical qubits onto compute_qubits per core.
        let mut core_next_compute_slot: BTreeMap<CoreId, usize> = BTreeMap::new();
        let mut init_pairs: Vec<(LogicalQubitId, PhysicalQubitId)> =
            Vec::with_capacity(num_logical);
        for q_idx in 0..num_logical {
            let lq = QubitId(q_idx);
            let cid = plan.initial_assignment[&lq];
            let slot = core_next_compute_slot.entry(cid).or_insert(0);
            let pq = *modular.cores[&cid]
                .compute_qubits
                .iter()
                .nth(*slot)
                .ok_or_else(|| ModularRoutingError::InsufficientCoreCapacity {
                    logical_qubits: num_logical,
                    total_compute_capacity: modular.total_compute_qubits(),
                    detail: format!("core {cid} compute qubits exhausted during initial layout"),
                })?;
            *slot += 1;
            init_pairs.push((lq, pq));
        }

        let mut init_map = LayoutMap::new(num_logical, num_phys);
        for (lq, pq) in init_pairs {
            init_map
                .assign(lq, pq)
                .map_err(|e| ModularRoutingError::InvalidConfig {
                    reason: e.to_string(),
                })?;
        }
        let initial_layout = init_map.clone();
        let mut layout = CircuitLayout::new(init_map);

        let mut physical_circuit = Circuit::new(format!("{}_modular", circuit.name));
        physical_circuit
            .add_quantum_register("q", num_phys)
            .map_err(|e| ModularRoutingError::DagError(e.to_string()))?;
        for creg in &circuit.classical_registers {
            physical_circuit
                .add_classical_register(&creg.name, creg.size)
                .map_err(|e| ModularRoutingError::DagError(e.to_string()))?;
        }
        physical_circuit.set_global_phase(circuit.global_phase().clone());

        let mut intra_core_swaps = 0usize;
        let mut comm_positioning_swaps = 0usize;
        let mut transfers: Vec<InterCoreLinkTransfer> = Vec::new();
        let mut inter_core_op_ids: BTreeSet<OperationId> = BTreeSet::new();
        let mut per_link_counts: BTreeMap<LinkId, usize> = BTreeMap::new();
        let mut total_latency_opt: Option<f64> = Some(0.0);

        let cost_model = config.partitioner.cost_model();

        for (t, slice_ir) in plan.slices_ir.iter().enumerate() {
            // Execute inter-core migrations required before slice t.
            if t > 0 {
                let target_assign = &plan.slices[t].assignment;
                execute_inter_core_migrations(
                    t,
                    target_assign,
                    modular,
                    &core_views,
                    &mut layout,
                    &mut physical_circuit,
                    cost_model,
                    &mut comm_positioning_swaps,
                    &mut transfers,
                    &mut inter_core_op_ids,
                    &mut per_link_counts,
                    &mut total_latency_opt,
                )?;
            }

            // Group slice operations by owning core.
            let mut core_2q: BTreeMap<CoreId, Vec<OperationId>> = BTreeMap::new();
            let mut core_1q: BTreeMap<CoreId, Vec<OperationId>> = BTreeMap::new();
            for &op_id in &slice_ir.operations {
                let Some(op) = circuit.graph.get_operation(op_id) else {
                    continue;
                };
                match op {
                    Operation::Gate { qubits, .. } if qubits.len() == 2 => {
                        let c0 = core_of_logical(qubits[0], &layout, modular)?;
                        let c1 = core_of_logical(qubits[1], &layout, modular)?;
                        if c0 != c1 {
                            return Err(ModularRoutingError::InvalidConfig {
                                reason: format!(
                                    "2Q gate op#{} ({}, {}) ended up split across {c0} and {c1} in slice {t}",
                                    op_id.0, qubits[0], qubits[1]
                                ),
                            });
                        }
                        core_2q.entry(c0).or_default().push(op_id);
                    }
                    Operation::Gate { qubits, .. } if qubits.len() == 1 => {
                        let c = core_of_logical(qubits[0], &layout, modular)?;
                        core_1q.entry(c).or_default().push(op_id);
                    }
                    Operation::Measure { qubit, .. } | Operation::Reset { qubit } => {
                        let c = core_of_logical(*qubit, &layout, modular)?;
                        core_1q.entry(c).or_default().push(op_id);
                    }
                    Operation::Barrier { qubits } => {
                        let mapped: Vec<QubitId> = qubits
                            .iter()
                            .filter_map(|q| {
                                layout
                                    .current()
                                    .get_physical(*q)
                                    .map(|p| QubitId(p.index()))
                            })
                            .collect();
                        physical_circuit
                            .add_operation(Operation::Barrier { qubits: mapped })
                            .map_err(|e| ModularRoutingError::DagError(e.to_string()))?;
                    }
                    Operation::BoxBoundary { qubits, annotation } => {
                        let mapped: Vec<QubitId> = qubits
                            .iter()
                            .filter_map(|q| {
                                layout
                                    .current()
                                    .get_physical(*q)
                                    .map(|p| QubitId(p.index()))
                            })
                            .collect();
                        physical_circuit
                            .add_operation(Operation::BoxBoundary {
                                qubits: mapped,
                                annotation: annotation.clone(),
                            })
                            .map_err(|e| ModularRoutingError::DagError(e.to_string()))?;
                    }
                    Operation::Classical { .. } => {
                        physical_circuit
                            .add_operation(op.clone())
                            .map_err(|e| ModularRoutingError::DagError(e.to_string()))?;
                    }
                    Operation::ControlFlow { .. } => {
                        return Err(ModularRoutingError::UnsupportedControlFlow);
                    }
                    Operation::Gate { qubits, .. } => {
                        return Err(ModularRoutingError::InvalidConfig {
                            reason: format!(
                                "modular co-router only supports 1Q and 2Q gates, got {}-qubit gate",
                                qubits.len()
                            ),
                        });
                    }
                }
            }

            // Emit single-qubit operations directly at their physical locations.
            for op_ids in core_1q.values() {
                for &op_id in op_ids {
                    let op = circuit.graph.get_operation(op_id).expect("exists");
                    let mapped_op = remap_single_qubit_op(op, &layout)?;
                    physical_circuit
                        .add_operation(mapped_op)
                        .map_err(|e| ModularRoutingError::DagError(e.to_string()))?;
                }
            }

            // Route each core's 2Q gates using its isolated FastTargetCache & SABRE.
            for (cid, op_ids) in core_2q {
                let view = core_views.get_mut(&cid).expect("core view exists");
                let routed_swaps = route_core_2q_slice(
                    circuit,
                    &op_ids,
                    view,
                    &config.sabre,
                    &mut layout,
                    &mut physical_circuit,
                )?;
                intra_core_swaps += routed_swaps;
            }
        }

        let final_layout = layout.current().clone();
        let epr_pairs_consumed = transfers.len();
        let report = ModularRoutingReport {
            partitioner: config.partitioner.name().to_string(),
            num_slices: plan.num_slices(),
            intra_core_swaps,
            comm_positioning_swaps,
            inter_core_transfers: transfers.len(),
            epr_pairs_consumed,
            per_link_counts,
            total_latency_ns: total_latency_opt,
        };

        Ok(ModularRoutedCircuit {
            physical_circuit,
            initial_layout,
            final_layout,
            partition_plan: plan,
            transfers,
            inter_core_op_ids,
            report,
        })
    }
}

fn core_of_logical(
    q: LogicalQubitId,
    layout: &CircuitLayout,
    modular: &ModularTopology,
) -> Result<CoreId, ModularRoutingError> {
    let pq =
        layout
            .current()
            .get_physical(q)
            .ok_or_else(|| ModularRoutingError::InvalidConfig {
                reason: format!("logical qubit {q} missing from physical layout"),
            })?;
    modular
        .core_of(pq)
        .ok_or_else(|| ModularRoutingError::InvalidConfig {
            reason: format!("physical qubit {pq} not owned by any core"),
        })
}

fn remap_single_qubit_op(
    op: &Operation,
    layout: &CircuitLayout,
) -> Result<Operation, ModularRoutingError> {
    match op {
        Operation::Gate {
            gate_name,
            qubits,
            parameters,
        } => {
            let pq = layout.current().get_physical(qubits[0]).ok_or_else(|| {
                ModularRoutingError::InvalidConfig {
                    reason: format!("missing layout entry for {}", qubits[0]),
                }
            })?;
            Ok(Operation::Gate {
                gate_name: gate_name.clone(),
                qubits: vec![QubitId(pq.index())],
                parameters: parameters.clone(),
            })
        }
        Operation::Measure { qubit, destination } => {
            let pq = layout.current().get_physical(*qubit).ok_or_else(|| {
                ModularRoutingError::InvalidConfig {
                    reason: format!("missing layout entry for {qubit}"),
                }
            })?;
            Ok(Operation::Measure {
                qubit: QubitId(pq.index()),
                destination: *destination,
            })
        }
        Operation::Reset { qubit } => {
            let pq = layout.current().get_physical(*qubit).ok_or_else(|| {
                ModularRoutingError::InvalidConfig {
                    reason: format!("missing layout entry for {qubit}"),
                }
            })?;
            Ok(Operation::Reset {
                qubit: QubitId(pq.index()),
            })
        }
        _ => Err(ModularRoutingError::InvalidConfig {
            reason: "expected single-qubit operation".to_string(),
        }),
    }
}

/// Moves a logical qubit (or free hole) inside `view` along the shortest intra-core coupling
/// path from `src_global` to `dst_global`, emitting native legal SWAP decompositions.
fn swap_along_core_path(
    view: &CoreView,
    src_global: PhysicalQubitId,
    dst_global: PhysicalQubitId,
    layout: &mut CircuitLayout,
    physical_circuit: &mut Circuit,
) -> Result<usize, ModularRoutingError> {
    if src_global == dst_global {
        return Ok(0);
    }
    let src_l = view.global_to_local[&src_global];
    let dst_l = view.global_to_local[&dst_global];
    let path = view
        .bfs_path(src_l, dst_l)
        .ok_or_else(|| ModularRoutingError::InvalidConfig {
            reason: format!(
                "disconnected intra-core coupling inside {}: cannot swap {src_global} -> {dst_global}",
                view.id
            ),
        })?;

    let mut swaps = 0usize;
    for win in path.windows(2) {
        let u_l = PhysicalQubitId::new(win[0] as u32);
        let v_l = PhysicalQubitId::new(win[1] as u32);
        let (ops, phase_delta) = emit_native_swap_ops(u_l, v_l, &view.sub_target)
            .map_err(|e| ModularRoutingError::DagError(e.to_string()))?;
        for op in ops {
            let mapped = remap_local_op_to_global(&op, view);
            physical_circuit
                .add_operation(mapped)
                .map_err(|e| ModularRoutingError::DagError(e.to_string()))?;
        }
        if phase_delta != 0.0 {
            physical_circuit.add_global_phase(ParameterExpr::constant(phase_delta));
        }
        let u_g = view.global_phys[win[0]];
        let v_g = view.global_phys[win[1]];
        layout
            .apply_physical_swap(u_g, v_g)
            .map_err(|e| ModularRoutingError::InvalidConfig {
                reason: e.to_string(),
            })?;
        swaps += 1;
    }
    Ok(swaps)
}

fn remap_local_op_to_global(op: &Operation, view: &CoreView) -> Operation {
    match op {
        Operation::Gate {
            gate_name,
            qubits,
            parameters,
        } => Operation::Gate {
            gate_name: gate_name.clone(),
            qubits: qubits
                .iter()
                .map(|q| QubitId(view.global_phys[q.0].index()))
                .collect(),
            parameters: parameters.clone(),
        },
        Operation::Measure { qubit, destination } => Operation::Measure {
            qubit: QubitId(view.global_phys[qubit.0].index()),
            destination: *destination,
        },
        Operation::Reset { qubit } => Operation::Reset {
            qubit: QubitId(view.global_phys[qubit.0].index()),
        },
        Operation::Barrier { qubits } => Operation::Barrier {
            qubits: qubits
                .iter()
                .map(|q| QubitId(view.global_phys[q.0].index()))
                .collect(),
        },
        Operation::BoxBoundary { qubits, annotation } => Operation::BoxBoundary {
            qubits: qubits
                .iter()
                .map(|q| QubitId(view.global_phys[q.0].index()))
                .collect(),
            annotation: annotation.clone(),
        },
        Operation::Classical { .. } | Operation::ControlFlow { .. } => op.clone(),
    }
}

/// Finds a deterministic next-hop `(link_id, comm_src, comm_dst, next_core)` on the shortest
/// path from `src_core` to `dst_core`.
fn choose_next_hop(
    modular: &ModularTopology,
    src_core: CoreId,
    dst_core: CoreId,
    cost_model: HqaCostModel,
) -> Result<(LinkId, PhysicalQubitId, PhysicalQubitId, CoreId), ModularRoutingError> {
    if src_core == dst_core {
        return Err(ModularRoutingError::InvalidConfig {
            reason: format!("cannot choose inter-core hop from {src_core} to itself"),
        });
    }

    // BFS (HopCount) or Dijkstra (LatencyAware) storing first hop from src_core.
    let mut dist: BTreeMap<CoreId, (i64, usize)> = BTreeMap::new();
    let mut first_hop: BTreeMap<CoreId, (LinkId, PhysicalQubitId, PhysicalQubitId, CoreId)> =
        BTreeMap::new();
    dist.insert(src_core, (0, 0));

    let mut frontier: VecDeque<CoreId> = VecDeque::new();
    frontier.push_back(src_core);

    while let Some(u) = frontier.pop_front() {
        let (du, hu) = dist[&u];
        for link in modular.links.values() {
            let (next_opt, cu_opt, cv_opt) = if link.core_a == u {
                (
                    Some(link.core_b),
                    link.endpoints_a.iter().next().copied(),
                    link.endpoints_b.iter().next().copied(),
                )
            } else if link.core_b == u {
                (
                    Some(link.core_a),
                    link.endpoints_b.iter().next().copied(),
                    link.endpoints_a.iter().next().copied(),
                )
            } else {
                (None, None, None)
            };
            let (Some(v), Some(cu), Some(cv)) = (next_opt, cu_opt, cv_opt) else {
                continue;
            };
            let w = match cost_model {
                HqaCostModel::HopCount => 1_000_i64,
                HqaCostModel::LatencyAware => {
                    let lat = link
                        .latency_ns
                        .ok_or(ModularRoutingError::MissingLinkLatency { link_id: link.id })?;
                    (lat * 1_000.0).round() as i64
                }
            };
            let cand = (du + w, hu + 1);
            let better = match dist.get(&v) {
                None => true,
                Some(&prev) => cand < prev,
            };
            if better {
                dist.insert(v, cand);
                let fh = if u == src_core {
                    (link.id, cu, cv, v)
                } else {
                    first_hop[&u]
                };
                first_hop.insert(v, fh);
                frontier.push_back(v);
            }
        }
    }

    first_hop
        .get(&dst_core)
        .copied()
        .ok_or(ModularRoutingError::NoConnectingLink {
            core_a: src_core,
            core_b: dst_core,
        })
}

/// Computes exact hop distance between two cores.
fn core_hop_distance(modular: &ModularTopology, src: CoreId, dst: CoreId) -> Option<usize> {
    if src == dst {
        return Some(0);
    }
    let mut visited = BTreeSet::new();
    let mut q = VecDeque::new();
    visited.insert(src);
    q.push_back((src, 0usize));
    while let Some((u, d)) = q.pop_front() {
        for link in modular.links.values() {
            let v = if link.core_a == u {
                Some(link.core_b)
            } else if link.core_b == u {
                Some(link.core_a)
            } else {
                None
            };
            if let Some(next) = v {
                if next == dst {
                    return Some(d + 1);
                }
                if visited.insert(next) {
                    q.push_back((next, d + 1));
                }
            }
        }
    }
    None
}

/// Finds an unoccupied physical qubit in `core_view` (clean `|0>` ancilla).
fn find_free_phys_in_core(view: &CoreView, layout: &CircuitLayout) -> Option<PhysicalQubitId> {
    view.global_phys
        .iter()
        .copied()
        .find(|&pq| layout.current().get_logical(pq).is_none())
}

#[allow(clippy::too_many_arguments)]
fn execute_inter_core_migrations(
    slice_index: usize,
    target_assign: &BTreeMap<LogicalQubitId, CoreId>,
    modular: &ModularTopology,
    core_views: &BTreeMap<CoreId, CoreView>,
    layout: &mut CircuitLayout,
    physical_circuit: &mut Circuit,
    cost_model: HqaCostModel,
    comm_positioning_swaps: &mut usize,
    transfers: &mut Vec<InterCoreLinkTransfer>,
    inter_core_op_ids: &mut BTreeSet<OperationId>,
    per_link_counts: &mut BTreeMap<LinkId, usize>,
    total_latency_opt: &mut Option<f64>,
) -> Result<(), ModularRoutingError> {
    let mut hop_index = 0usize;
    let max_hops = (target_assign.len() + 1) * (modular.core_count() + 1) * 4;

    loop {
        let mut misplaced: Vec<(LogicalQubitId, CoreId, CoreId)> = Vec::new();
        for (&lq, &dst_core) in target_assign {
            let cur_core = core_of_logical(lq, layout, modular)?;
            if cur_core != dst_core {
                misplaced.push((lq, cur_core, dst_core));
            }
        }
        if misplaced.is_empty() {
            break;
        }
        if hop_index >= max_hops {
            return Err(ModularRoutingError::InvalidConfig {
                reason: format!(
                    "inter-core migration loop exceeded safety bound ({max_hops} hops) before slice {slice_index}"
                ),
            });
        }

        // Priority 1: a misplaced qubit whose next-hop core currently has a free ancilla.
        // Priority 2: a direct beneficial swap across a single link with a qubit heading back.
        // Priority 3: first misplaced qubit swapping with an outgoing qubit in next-hop core.
        type MigrationChoice = (
            LogicalQubitId,
            CoreId,
            LinkId,
            PhysicalQubitId,
            PhysicalQubitId,
            CoreId,
            Option<PhysicalQubitId>,
        );
        let mut chosen: Option<MigrationChoice> = None;

        for &(lq, cur_c, dst_c) in &misplaced {
            let (link_id, comm_src, comm_dst, next_c) =
                choose_next_hop(modular, cur_c, dst_c, cost_model)?;
            if let Some(free_pq) = find_free_phys_in_core(&core_views[&next_c], layout) {
                chosen = Some((
                    lq,
                    cur_c,
                    link_id,
                    comm_src,
                    comm_dst,
                    next_c,
                    Some(free_pq),
                ));
                break;
            }
        }

        if chosen.is_none() {
            for &(lq, cur_c, dst_c) in &misplaced {
                let (link_id, comm_src, comm_dst, next_c) =
                    choose_next_hop(modular, cur_c, dst_c, cost_model)?;
                // Find an outgoing qubit inside next_c whose target is strictly closer via cur_c.
                let mut partner_pq = None;
                for &gp in &core_views[&next_c].global_phys {
                    if let Some(lq_b) = layout.current().get_logical(gp) {
                        let dst_b = target_assign[&lq_b];
                        if dst_b != next_c {
                            let d_now = core_hop_distance(modular, next_c, dst_b).unwrap_or(999);
                            let d_new = core_hop_distance(modular, cur_c, dst_b).unwrap_or(999);
                            if d_new <= d_now {
                                partner_pq = Some(gp);
                                if d_new < d_now {
                                    break;
                                }
                            }
                        }
                    }
                }
                if partner_pq.is_some() {
                    chosen = Some((lq, cur_c, link_id, comm_src, comm_dst, next_c, partner_pq));
                    break;
                }
            }
        }

        let Some((lq, cur_c, link_id, comm_src, comm_dst, next_c, target_slot_in_next)) = chosen
        else {
            // Absolute fallback: move first misplaced qubit through next hop.
            let (lq, cur_c, dst_c) = misplaced[0];
            let (link_id, comm_src, comm_dst, next_c) =
                choose_next_hop(modular, cur_c, dst_c, cost_model)?;
            let occ_pq = core_views[&next_c]
                .global_phys
                .iter()
                .copied()
                .find(|&gp| {
                    layout
                        .current()
                        .get_logical(gp)
                        .is_some_and(|lb| target_assign[&lb] != next_c)
                })
                .or(Some(comm_dst));
            let src_pq = layout.current().get_physical(lq).expect("present");
            *comm_positioning_swaps += swap_along_core_path(
                &core_views[&cur_c],
                src_pq,
                comm_src,
                layout,
                physical_circuit,
            )?;
            if let Some(slot_pq) = occ_pq {
                *comm_positioning_swaps += swap_along_core_path(
                    &core_views[&next_c],
                    slot_pq,
                    comm_dst,
                    layout,
                    physical_circuit,
                )?;
            }
            emit_single_link_transfer(
                slice_index,
                &mut hop_index,
                link_id,
                cur_c,
                next_c,
                comm_src,
                comm_dst,
                lq,
                modular,
                layout,
                physical_circuit,
                transfers,
                inter_core_op_ids,
                per_link_counts,
                total_latency_opt,
            )?;
            continue;
        };

        // Move lq inside cur_c to comm_src.
        let src_pq = layout.current().get_physical(lq).expect("present");
        *comm_positioning_swaps += swap_along_core_path(
            &core_views[&cur_c],
            src_pq,
            comm_src,
            layout,
            physical_circuit,
        )?;

        // Move the chosen free ancilla (or outgoing partner qubit) inside next_c to comm_dst.
        if let Some(slot_pq) = target_slot_in_next {
            *comm_positioning_swaps += swap_along_core_path(
                &core_views[&next_c],
                slot_pq,
                comm_dst,
                layout,
                physical_circuit,
            )?;
        }

        emit_single_link_transfer(
            slice_index,
            &mut hop_index,
            link_id,
            cur_c,
            next_c,
            comm_src,
            comm_dst,
            lq,
            modular,
            layout,
            physical_circuit,
            transfers,
            inter_core_op_ids,
            per_link_counts,
            total_latency_opt,
        )?;
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn emit_single_link_transfer(
    slice_index: usize,
    hop_index: &mut usize,
    link_id: LinkId,
    from_core: CoreId,
    to_core: CoreId,
    comm_src: PhysicalQubitId,
    comm_dst: PhysicalQubitId,
    logical_qubit: LogicalQubitId,
    modular: &ModularTopology,
    layout: &mut CircuitLayout,
    physical_circuit: &mut Circuit,
    transfers: &mut Vec<InterCoreLinkTransfer>,
    inter_core_op_ids: &mut BTreeSet<OperationId>,
    per_link_counts: &mut BTreeMap<LinkId, usize>,
    total_latency_opt: &mut Option<f64>,
) -> Result<(), ModularRoutingError> {
    let swapped_with = layout.current().get_logical(comm_dst);
    let link = &modular.links[&link_id];

    let op_id = physical_circuit
        .add_operation(Operation::custom_gate(
            "swap",
            vec![QubitId(comm_src.index()), QubitId(comm_dst.index())],
            vec![],
        ))
        .map_err(|e| ModularRoutingError::DagError(e.to_string()))?;

    layout
        .apply_physical_swap(comm_src, comm_dst)
        .map_err(|e| ModularRoutingError::InvalidConfig {
            reason: e.to_string(),
        })?;

    inter_core_op_ids.insert(op_id);
    *per_link_counts.entry(link_id).or_insert(0) += 1;
    *total_latency_opt = match (*total_latency_opt, link.latency_ns) {
        (Some(acc), Some(lat)) => Some(acc + lat),
        _ => None,
    };

    transfers.push(InterCoreLinkTransfer {
        slice_index,
        hop_index: *hop_index,
        link_id,
        from_core,
        to_core,
        comm_src,
        comm_dst,
        logical_qubit,
        swapped_with,
        kind: link.kind,
        latency_ns: link.latency_ns,
        op_id,
    });
    *hop_index += 1;
    Ok(())
}

/// Routes a core's 2Q gates within one slice using its isolated [`FastTargetCache`] and
/// QCC's existing [`fast_route_single_pass`] / [`materialize_routed_circuit`].
fn route_core_2q_slice(
    orig_circuit: &Circuit,
    op_ids: &[OperationId],
    view: &mut CoreView,
    sabre_cfg: &SabreRouterConfig,
    global_layout: &mut CircuitLayout,
    physical_circuit: &mut Circuit,
) -> Result<usize, ModularRoutingError> {
    // Collect active logical qubits touching this core's 2Q gates in deterministic order.
    let mut logical_set: BTreeSet<LogicalQubitId> = BTreeSet::new();
    for &op_id in op_ids {
        if let Some(Operation::Gate { qubits, .. }) = orig_circuit.graph.get_operation(op_id) {
            for &q in qubits {
                logical_set.insert(q);
            }
        }
    }
    let logical_list: Vec<LogicalQubitId> = logical_set.into_iter().collect();
    let mut log_to_sub: BTreeMap<LogicalQubitId, QubitId> = BTreeMap::new();
    for (idx, &lq) in logical_list.iter().enumerate() {
        log_to_sub.insert(lq, QubitId(idx));
    }

    let mut sub_circ = Circuit::new(format!("{}_core_{}_slice", orig_circuit.name, view.id.0));
    sub_circ
        .add_quantum_register("q", logical_list.len())
        .map_err(|e| ModularRoutingError::DagError(e.to_string()))?;

    for &op_id in op_ids {
        if let Some(Operation::Gate {
            gate_name,
            qubits,
            parameters,
        }) = orig_circuit.graph.get_operation(op_id)
        {
            let sub_qubits: Vec<QubitId> = qubits.iter().map(|q| log_to_sub[q]).collect();
            sub_circ
                .add_operation(Operation::Gate {
                    gate_name: gate_name.clone(),
                    qubits: sub_qubits,
                    parameters: parameters.clone(),
                })
                .map_err(|e| ModularRoutingError::DagError(e.to_string()))?;
        }
    }

    // Build local initial layout matching current global physical locations inside core.
    let local_phys_n = view.global_phys.len();
    let mut local_init = LayoutMap::new(logical_list.len(), local_phys_n);
    for (sub_idx, &lq) in logical_list.iter().enumerate() {
        let gp = global_layout.current().get_physical(lq).ok_or_else(|| {
            ModularRoutingError::InvalidConfig {
                reason: format!("logical qubit {lq} missing from global layout"),
            }
        })?;
        let lp = view.global_to_local.get(&gp).copied().ok_or_else(|| {
            ModularRoutingError::InvalidConfig {
                reason: format!("physical qubit {gp} not inside {}", view.id),
            }
        })?;
        local_init
            .assign(QubitId(sub_idx), PhysicalQubitId::new(lp as u32))
            .map_err(|e| ModularRoutingError::InvalidConfig {
                reason: e.to_string(),
            })?;
    }

    // Track any OTHER logical qubits currently parked inside this core (idle during slice).
    let mut other_core_occupants: Vec<(LogicalQubitId, PhysicalQubitId)> = Vec::new();
    for &gp in &view.global_phys {
        if let Some(occ_lq) = global_layout.current().get_logical(gp) {
            if !log_to_sub.contains_key(&occ_lq) {
                other_core_occupants.push((occ_lq, gp));
            }
        }
    }
    let total_local_log = logical_list.len() + other_core_occupants.len();
    let mut full_sub_circ = Circuit::new(sub_circ.name.clone());
    full_sub_circ
        .add_quantum_register("q", total_local_log)
        .map_err(|e| ModularRoutingError::DagError(e.to_string()))?;
    for node in sub_circ
        .graph
        .ordered_nodes()
        .map_err(|e| ModularRoutingError::DagError(e.to_string()))?
    {
        full_sub_circ
            .add_operation(node.operation)
            .map_err(|e| ModularRoutingError::DagError(e.to_string()))?;
    }
    let mut full_local_init = LayoutMap::new(total_local_log, local_phys_n);
    let mut ordered_full_log = Vec::with_capacity(total_local_log);
    for (sub_idx, &lq) in logical_list.iter().enumerate() {
        let lp = local_init.get_physical(QubitId(sub_idx)).expect("present");
        full_local_init.assign(QubitId(sub_idx), lp).map_err(|e| {
            ModularRoutingError::InvalidConfig {
                reason: e.to_string(),
            }
        })?;
        ordered_full_log.push(lq);
    }
    for (occ_lq, occ_gp) in other_core_occupants {
        let sub_q = QubitId(ordered_full_log.len());
        let lp = PhysicalQubitId::new(view.global_to_local[&occ_gp] as u32);
        full_local_init
            .assign(sub_q, lp)
            .map_err(|e| ModularRoutingError::InvalidConfig {
                reason: e.to_string(),
            })?;
        ordered_full_log.push(occ_lq);
    }

    let indexed =
        FastIndexedCircuit::from_circuit(&full_sub_circ, &mut view.cache, &view.sub_target)
            .map_err(|e| ModularRoutingError::DagError(e.to_string()))?;
    let pass_out = fast_route_single_pass(
        &full_sub_circ,
        &indexed,
        &view.cache,
        &view.sub_target,
        &full_local_init,
        sabre_cfg,
    )
    .map_err(|e| ModularRoutingError::DagError(e.to_string()))?;

    let (sub_routed, _prov) = materialize_routed_circuit(
        &full_sub_circ,
        &indexed,
        &pass_out.events,
        &view.cache,
        &full_local_init,
    )
    .map_err(|e| ModularRoutingError::DagError(e.to_string()))?;

    for node in sub_routed
        .graph
        .ordered_nodes()
        .map_err(|e| ModularRoutingError::DagError(e.to_string()))?
    {
        let global_op = remap_local_op_to_global(&node.operation, view);
        physical_circuit
            .add_operation(global_op)
            .map_err(|e| ModularRoutingError::DagError(e.to_string()))?;
    }
    if let Some(delta) = sub_routed.global_phase().as_constant() {
        if delta != 0.0 {
            physical_circuit.add_global_phase(ParameterExpr::constant(delta));
        }
    }

    // Update global_layout inside this core to match SABRE's final_layout bijectively.
    let mut new_global_map = global_layout.current().clone();
    for &orig_lq in &ordered_full_log {
        new_global_map.unassign(orig_lq);
    }
    for (sub_idx, &orig_lq) in ordered_full_log.iter().enumerate() {
        let new_lp = pass_out
            .metrics
            .final_layout
            .get_physical(QubitId(sub_idx))
            .expect("present");
        let new_gp = view.global_phys[new_lp.index()];
        new_global_map
            .assign(orig_lq, new_gp)
            .map_err(|e| ModularRoutingError::InvalidConfig {
                reason: e.to_string(),
            })?;
    }
    *global_layout = CircuitLayout::new(new_global_map);

    Ok(pass_out.metrics.routing_swaps_count)
}

/// Validates that every intra-core operation in `routed` is legal on `target` (zero cross-core
/// direct 2Q gate violations) and every tracked inter-core transfer touches valid
/// `communication_qubits` of its declared [`crate::target::InterCoreLink`].
pub fn verify_modular_routing_invariants(
    routed: &ModularRoutedCircuit,
    target: &Target,
) -> Result<(), ModularRoutingError> {
    let Some(modular) = target.modular_topology() else {
        return Err(ModularRoutingError::NotModularTarget {
            target: target.name().to_string(),
        });
    };

    for node in routed
        .physical_circuit
        .graph
        .ordered_nodes()
        .map_err(|e| ModularRoutingError::DagError(e.to_string()))?
    {
        if routed.inter_core_op_ids.contains(&node.id) {
            continue;
        }
        is_operation_legal_on_target(target, &node.operation).map_err(|e| {
            ModularRoutingError::InvalidConfig {
                reason: format!(
                    "intra-core operation op#{} ({}) illegal on target '{}': {e}",
                    node.id.0,
                    node.operation.name(),
                    target.name()
                ),
            }
        })?;
        if let Operation::Gate { qubits, .. } = &node.operation {
            if qubits.len() == 2 {
                let p0 = PhysicalQubitId::new(qubits[0].0 as u32);
                let p1 = PhysicalQubitId::new(qubits[1].0 as u32);
                if !modular.is_intra_core_pair(p0, p1) {
                    return Err(ModularRoutingError::InvalidConfig {
                        reason: format!(
                            "non-transfer 2Q gate op#{} ({p0}, {p1}) crosses core boundary",
                            node.id.0
                        ),
                    });
                }
            }
        }
    }

    for tr in &routed.transfers {
        let link =
            modular
                .links
                .get(&tr.link_id)
                .ok_or_else(|| ModularRoutingError::InvalidConfig {
                    reason: format!("transfer references unknown {}", tr.link_id),
                })?;
        if !link.connects(tr.from_core, tr.to_core) {
            return Err(ModularRoutingError::InvalidConfig {
                reason: format!(
                    "transfer on {} does not match endpoints ({}, {})",
                    tr.link_id, tr.from_core, tr.to_core
                ),
            });
        }
        let valid_dir = (link.core_a == tr.from_core
            && link.endpoints_a.contains(&tr.comm_src)
            && link.endpoints_b.contains(&tr.comm_dst))
            || (link.core_b == tr.from_core
                && link.endpoints_b.contains(&tr.comm_src)
                && link.endpoints_a.contains(&tr.comm_dst));
        if !valid_dir {
            return Err(ModularRoutingError::InvalidConfig {
                reason: format!(
                    "transfer on {} uses invalid communication endpoints ({}, {})",
                    tr.link_id, tr.comm_src, tr.comm_dst
                ),
            });
        }
        if !routed.inter_core_op_ids.contains(&tr.op_id) {
            return Err(ModularRoutingError::InvalidConfig {
                reason: format!("transfer op#{} missing from inter_core_op_ids", tr.op_id.0),
            });
        }
    }

    Ok(())
}

/// Verifies full $2^{n_{\text{phys}}}$ layout-aware unitary equivalence (including common global
/// phase and `ADR-0001` clean unused ancillas) between `logical` and `routed`.
pub fn verify_modular_equivalence(
    logical: &Circuit,
    routed: &ModularRoutedCircuit,
    tolerance: f64,
) -> Result<LayoutEquivalenceReport, VerificationError> {
    let checker = LayoutEquivalenceChecker::new().with_tolerances(VerificationTolerances::new(
        tolerance,
        tolerance,
        tolerance * 10.0,
        VerificationTolerances::DEFAULT_AMPLITUDE_THRESHOLD,
        VerificationTolerances::DEFAULT_NORM_TOLERANCE,
    ));
    checker.check_layout_equivalence_detailed_with_layouts(
        logical,
        &routed.physical_circuit,
        &routed.initial_layout,
        &routed.final_layout,
    )
}
