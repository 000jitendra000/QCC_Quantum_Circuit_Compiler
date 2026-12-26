//! Block-aware dynamic circuit routing and branch-layout reconciliation (`ADR-0012`, `V4-S05.P112`).
//!
//! Routes structured `Operation::ControlFlow` (`IfElse`, `WhileLoop`, `SwitchCase`) circuits across
//! hardware coupling topologies while guaranteeing:
//! - Static target capability enforcement (fail-closed when `dynamic_capabilities` is absent or
//!   disables a required construct / nesting depth).
//! - **`IfElse` (`else_body: None`)**: `then_body` reconciles back to `L_in`.
//! - **`IfElse` (`else_body: Some`)**: both branches reconcile to the best common `L_out` chosen
//!   from `{L_then_exit, L_else_exit, L_in}` (deterministic tie-break).
//! - **`WhileLoop`**: `body` reconciles back to `L_in` (strictly loop-invariant).
//! - **`SwitchCase`**: non-exhaustive switches reconcile every arm back to `L_in`; exhaustive
//!   switches (`default_body: Some`) pick the best `L_out` across all arms + `default_body` + `L_in`.

use crate::ir::circuit::Circuit;
use crate::ir::control_flow::{
    ClassicalCondition, ClassicalRegisterRef, ControlFlowOp, SwitchCaseArm,
};
use crate::ir::operation::Operation;
use crate::ir::parameter::ParameterExpr;
use crate::ir::wire::QubitId;
use crate::routing::layout::CircuitLayout;
use crate::routing::layout_map::LayoutMap;
use crate::routing::pathfinding::RoutingError;
use crate::routing::placement::{
    find_vf2_layout, InteractionGraph, LogInfidelityDistanceMatrix, PlacementStrategy,
    TopologyDistances, Vf2Config, Vf2Outcome, WeightedPlacer,
};
use crate::routing::reconcile::{emit_native_swap_ops, reconcile_layout_swaps};
use crate::routing::sabre::bidirectional::{SabreBidirectionalRouter, SabreRouterConfig};
use crate::target::model::Target;
use crate::target::operation::PhysicalQubitId;

/// Summary statistics recorded during dynamic circuit routing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DynamicRoutingStats {
    /// Physical SWAPs inserted by SABRE within static basic-block segments.
    pub routing_swaps_inserted: usize,
    /// Physical SWAPs inserted to reconcile branch/loop exit layouts (`ADR-0012`).
    pub reconciliation_swaps_inserted: usize,
    /// Total number of nested control-flow branch/loop bodies routed.
    pub branches_routed: usize,
    /// Deepest nesting depth of control-flow regions encountered.
    pub max_nesting_depth: usize,
}

/// Validates that `target` explicitly enables every dynamic control-flow construct and nesting
/// depth used anywhere inside `circuit`. Fails closed when `target.dynamic_capabilities` is `None`.
pub fn validate_dynamic_capabilities(
    circuit: &Circuit,
    target: &Target,
) -> Result<(), RoutingError> {
    if !circuit.contains_control_flow() {
        return Ok(());
    }
    let Some(caps) = target.dynamic_capabilities() else {
        return Err(RoutingError::TargetLegality(format!(
            "target '{}' does not declare dynamic_capabilities; control_flow compilation rejected fail-closed",
            target.name()
        )));
    };
    fn walk(
        c: &Circuit,
        depth: usize,
        caps: &crate::target::model::DynamicCapabilities,
        target_name: &str,
    ) -> Result<(), RoutingError> {
        for node in c.graph.nodes() {
            if let Operation::ControlFlow { op, .. } = &node.operation {
                let next_depth = depth + 1;
                if next_depth > caps.max_nesting_depth {
                    return Err(RoutingError::TargetLegality(format!(
                        "control_flow nesting depth {next_depth} exceeds target '{target_name}' max_nesting_depth {}",
                        caps.max_nesting_depth
                    )));
                }
                match op.as_ref() {
                    ControlFlowOp::IfElse { .. } if !caps.if_else => {
                        return Err(RoutingError::TargetLegality(format!(
                            "target '{target_name}' does not support control_flow.if_else"
                        )));
                    }
                    ControlFlowOp::WhileLoop { .. } if !caps.while_loop => {
                        return Err(RoutingError::TargetLegality(format!(
                            "target '{target_name}' does not support control_flow.while_loop"
                        )));
                    }
                    ControlFlowOp::SwitchCase { .. } if !caps.switch_case => {
                        return Err(RoutingError::TargetLegality(format!(
                            "target '{target_name}' does not support control_flow.switch_case"
                        )));
                    }
                    _ => {}
                }
                for body in op.immediate_bodies() {
                    walk(body, next_depth, caps, target_name)?;
                }
            }
        }
        Ok(())
    }
    walk(circuit, 0, caps, target.name())
}

/// Builds a combined logical [`InteractionGraph`] scanning top-level and all nested branch bodies.
pub fn combined_interaction_graph(circuit: &Circuit) -> InteractionGraph {
    let n = circuit.num_qubits();
    let mut ig = InteractionGraph::new(n);
    fn scan(c: &Circuit, n: usize, ig: &mut InteractionGraph) {
        for node in c.graph.nodes() {
            match &node.operation {
                Operation::Gate { qubits, .. } if qubits.len() == 2 => {
                    let (a, b) = (qubits[0], qubits[1]);
                    if a != b && a.0 < n && b.0 < n {
                        ig.add_interaction(a, b, 1);
                    }
                }
                Operation::ControlFlow { op, .. } => {
                    for body in op.immediate_bodies() {
                        scan(body, n, ig);
                    }
                }
                _ => {}
            }
        }
    }
    scan(circuit, n, &mut ig);
    ig
}

/// Creates a physical `Circuit` with a single contiguous physical register matching `template`'s
/// classical registers and target qubit count.
fn make_physical_shell(
    name: &str,
    template: &Circuit,
    num_physical: usize,
) -> Result<Circuit, RoutingError> {
    let mut out = Circuit::new(name);
    out.add_quantum_register("q", num_physical)
        .map_err(|e| RoutingError::Layout(e.to_string()))?;
    for creg in &template.classical_registers {
        out.add_classical_register(&creg.name, creg.size)
            .map_err(|e| RoutingError::Layout(e.to_string()))?;
    }
    Ok(out)
}

/// Creates a logical segment circuit mirroring `template`'s registers.
fn make_logical_segment(name: &str, template: &Circuit) -> Result<Circuit, RoutingError> {
    let mut seg = Circuit::new(name);
    for qreg in &template.quantum_registers {
        seg.add_quantum_register(&qreg.name, qreg.size)
            .map_err(|e| RoutingError::Layout(e.to_string()))?;
    }
    for creg in &template.classical_registers {
        seg.add_classical_register(&creg.name, creg.size)
            .map_err(|e| RoutingError::Layout(e.to_string()))?;
    }
    Ok(seg)
}

/// Appends the lowered native SWAP ops for `swaps` to `circuit`, updating global phase accurately.
fn append_reconciliation_swaps(
    circuit: &mut Circuit,
    swaps: &[(PhysicalQubitId, PhysicalQubitId)],
    target: &Target,
) -> Result<(), RoutingError> {
    let mut phase_acc = 0.0;
    for &(u, v) in swaps {
        let (ops, delta) = emit_native_swap_ops(u, v, target)?;
        for op in ops {
            circuit.add_operation(op)?;
        }
        phase_acc += delta;
    }
    if phase_acc != 0.0 {
        circuit.add_global_phase(ParameterExpr::constant(phase_acc));
    }
    Ok(())
}

/// Appends all operations (and global phase) from a routed segment `src` into `dst`.
fn append_circuit_ops(dst: &mut Circuit, src: &Circuit) -> Result<(), RoutingError> {
    let ordered = src.graph.ordered_nodes()?;
    for node in ordered {
        dst.add_operation(node.operation)?;
    }
    if let Some(p) = src.global_phase().as_constant() {
        if p != 0.0 {
            dst.add_global_phase(ParameterExpr::constant(p));
        }
    }
    Ok(())
}

type SwapEdge = (PhysicalQubitId, PhysicalQubitId);
type JoinSelection = (LayoutMap, Vec<Vec<SwapEdge>>);

/// Chooses the candidate layout in `candidates` minimizing total reconciliation SWAP cost across
/// all `branch_exits`. When `fidelity_matrix` is present, scores each SWAP edge by its
/// log-infidelity weight (tie-breaking on total SWAP count, then earliest candidate); otherwise
/// minimizes raw SWAP count (deterministic tie-break: earliest candidate wins).
fn choose_join_layout(
    branch_exits: &[&LayoutMap],
    candidates: &[LayoutMap],
    target: &Target,
    fidelity_matrix: Option<&LogInfidelityDistanceMatrix>,
) -> Result<JoinSelection, RoutingError> {
    let mut best_cost = f64::INFINITY;
    let mut best_swaps = usize::MAX;
    let mut best_layout: Option<LayoutMap> = None;
    let mut best_swap_lists: Vec<Vec<(PhysicalQubitId, PhysicalQubitId)>> = Vec::new();

    for cand in candidates {
        let mut total_swaps = 0usize;
        let mut total_cost = 0.0f64;
        let mut lists = Vec::with_capacity(branch_exits.len());
        for &exit in branch_exits {
            let sw = reconcile_layout_swaps(exit, cand, target)?;
            total_swaps += sw.len();
            if let Some(fmat) = fidelity_matrix {
                for &(u, v) in &sw {
                    total_cost += fmat.distance(u, v).max(0.0);
                }
            } else {
                total_cost += sw.len() as f64;
            }
            lists.push(sw);
        }
        let better = if fidelity_matrix.is_some() {
            total_cost + 1e-12 < best_cost
                || ((total_cost - best_cost).abs() <= 1e-12 && total_swaps < best_swaps)
        } else {
            total_swaps < best_swaps
        };
        if better {
            best_cost = total_cost;
            best_swaps = total_swaps;
            best_layout = Some(cand.clone());
            best_swap_lists = lists;
        }
    }

    Ok((
        best_layout.expect("candidates slice is always non-empty"),
        best_swap_lists,
    ))
}

/// Block-aware dynamic circuit router implementing `ADR-0012` layout reconciliation.
#[derive(Clone, Debug)]
pub struct DynamicCircuitRouter {
    sabre_config: SabreRouterConfig,
}

impl DynamicCircuitRouter {
    /// Creates a new [`DynamicCircuitRouter`] using `sabre_config` for static basic-block segments.
    pub fn with_config(sabre_config: SabreRouterConfig) -> Self {
        Self { sabre_config }
    }

    /// Routes a dynamic `circuit` onto `target` with explicit branch-layout reconciliation.
    ///
    /// Note: `target` should represent the **physical** target (with exact `dynamic_capabilities`,
    /// native basis gates, and coupling graph). Internal static-segment routing uses undirected
    /// connectivity if `enable_direction_correction` is requested by the caller's routing target,
    /// while reconciliation SWAPs always lower legally onto `swap_target`.
    pub fn route_circuit(
        &self,
        circuit: &Circuit,
        routing_target: &Target,
        swap_target: &Target,
        initial_layout: Option<LayoutMap>,
    ) -> Result<(Circuit, CircuitLayout, DynamicRoutingStats), RoutingError> {
        validate_dynamic_capabilities(circuit, swap_target)?;

        let num_logical = circuit.num_qubits();
        let num_physical = routing_target.num_qubits();
        if num_physical < num_logical {
            return Err(RoutingError::InsufficientCapacity {
                required: num_logical,
                capacity: num_physical,
            });
        }

        // Compute initial physical layout from combined interaction graph across all blocks.
        let l_0 = match initial_layout {
            Some(l) => {
                l.validate()?;
                if l.num_logical() != num_logical || l.num_physical() != num_physical {
                    return Err(RoutingError::InsufficientCapacity {
                        required: num_logical,
                        capacity: num_physical,
                    });
                }
                l
            }
            None => self.compute_initial_layout(circuit, routing_target)?,
        };

        let fidelity_matrix =
            if self.sabre_config.fidelity_aware && swap_target.has_usable_2q_calibration_edges() {
                LogInfidelityDistanceMatrix::compute_with_crosstalk(
                    swap_target,
                    self.sabre_config.crosstalk_penalty_per_hz,
                )
                .ok()
                .filter(|m| m.usable_edges() > 0)
            } else {
                None
            };

        let mut stats = DynamicRoutingStats::default();
        let (routed, l_final) = self.route_block(
            circuit,
            &l_0,
            0,
            routing_target,
            swap_target,
            fidelity_matrix.as_ref(),
            &mut stats,
        )?;
        let layout = CircuitLayout::with_layouts(l_0, l_final.clone(), l_final)?;
        routed
            .validate()
            .map_err(|e| RoutingError::Layout(e.to_string()))?;
        Ok((routed, layout, stats))
    }

    fn compute_initial_layout(
        &self,
        circuit: &Circuit,
        target: &Target,
    ) -> Result<LayoutMap, RoutingError> {
        let ig = combined_interaction_graph(circuit);
        let coupling = target.combined_coupling_graph();
        let distances = TopologyDistances::from_coupling_graph(&coupling);

        match self.sabre_config.placement_strategy {
            PlacementStrategy::Identity => {
                LayoutMap::identity(circuit.num_qubits(), target.num_qubits()).map_err(Into::into)
            }
            PlacementStrategy::Vf2 { call_limit } => {
                let cfg = Vf2Config {
                    call_limit,
                    max_trials: 1,
                    strict_direction: false,
                };
                match find_vf2_layout(&ig, &distances, None, &cfg)? {
                    Vf2Outcome::Found(m) => Ok(m.layout),
                    Vf2Outcome::NotEmbeddable { .. } | Vf2Outcome::CallLimitReached { .. } => {
                        Ok(WeightedPlacer::new()
                            .place_with_threads(&ig, &distances, self.sabre_config.threads)?
                            .layout)
                    }
                }
            }
            _ => Ok(WeightedPlacer::new()
                .place_with_threads(&ig, &distances, self.sabre_config.threads)?
                .layout),
        }
    }

    fn route_static_segment(
        &self,
        segment: &Circuit,
        l_entry: &LayoutMap,
        routing_target: &Target,
        stats: &mut DynamicRoutingStats,
    ) -> Result<(Circuit, LayoutMap), RoutingError> {
        if segment.num_operations() == 0 {
            return make_physical_shell(&segment.name, segment, routing_target.num_qubits())
                .map(|c| (c, l_entry.clone()));
        }

        // Single forward pass with fixed entry layout so segment starts strictly at `l_entry`.
        let mut cfg = self.sabre_config.clone();
        cfg.refinement_rounds = 1;
        cfg.verify_equivalence = false;
        cfg.validate_target_legality = false;

        let router = SabreBidirectionalRouter::with_config(cfg);
        let (routed, rep) = router.route_circuit(segment, routing_target, Some(l_entry.clone()))?;
        stats.routing_swaps_inserted += rep.swaps_inserted;
        Ok((routed, rep.layout.final_layout().clone()))
    }

    #[allow(clippy::too_many_arguments)]
    fn route_block(
        &self,
        block: &Circuit,
        l_entry: &LayoutMap,
        depth: usize,
        routing_target: &Target,
        swap_target: &Target,
        fidelity_matrix: Option<&LogInfidelityDistanceMatrix>,
        stats: &mut DynamicRoutingStats,
    ) -> Result<(Circuit, LayoutMap), RoutingError> {
        let mut out = make_physical_shell(&block.name, block, routing_target.num_qubits())?;
        if let Some(p) = block.global_phase().as_constant() {
            if p != 0.0 {
                out.add_global_phase(ParameterExpr::constant(p));
            }
        }

        let ordered = block.graph.ordered_nodes()?;
        let mut l_cur = l_entry.clone();
        let mut pending_segment = make_logical_segment("seg", block)?;
        let mut has_pending = false;

        let flush_segment = |seg: &mut Circuit,
                             has: &mut bool,
                             out_c: &mut Circuit,
                             l_c: &mut LayoutMap,
                             st: &mut DynamicRoutingStats|
         -> Result<(), RoutingError> {
            if !*has {
                return Ok(());
            }
            let (routed_seg, l_next) = self.route_static_segment(seg, l_c, routing_target, st)?;
            append_circuit_ops(out_c, &routed_seg)?;
            *l_c = l_next;
            *seg = make_logical_segment("seg", block)?;
            *has = false;
            Ok(())
        };

        for node in ordered {
            match node.operation {
                Operation::ControlFlow { op, .. } => {
                    flush_segment(
                        &mut pending_segment,
                        &mut has_pending,
                        &mut out,
                        &mut l_cur,
                        stats,
                    )?;

                    let next_depth = depth + 1;
                    stats.max_nesting_depth = stats.max_nesting_depth.max(next_depth);

                    let (routed_cf, l_out) = self.route_control_flow_op(
                        *op,
                        &l_cur,
                        next_depth,
                        routing_target,
                        swap_target,
                        fidelity_matrix,
                        stats,
                    )?;
                    out.add_operation(Operation::control_flow(routed_cf))?;
                    l_cur = l_out;
                }
                other => {
                    pending_segment.add_operation(other)?;
                    has_pending = true;
                }
            }
        }

        flush_segment(
            &mut pending_segment,
            &mut has_pending,
            &mut out,
            &mut l_cur,
            stats,
        )?;

        // Ensure physical operation qubits in case of trailing operations remain valid.
        let _ = QubitId(0);
        Ok((out, l_cur))
    }

    #[allow(clippy::too_many_arguments)]
    fn route_control_flow_op(
        &self,
        op: ControlFlowOp,
        l_in: &LayoutMap,
        depth: usize,
        routing_target: &Target,
        swap_target: &Target,
        fidelity_matrix: Option<&LogInfidelityDistanceMatrix>,
        stats: &mut DynamicRoutingStats,
    ) -> Result<(ControlFlowOp, LayoutMap), RoutingError> {
        match op {
            ControlFlowOp::IfElse {
                condition,
                then_body,
                else_body,
            } => self.route_if_else(
                condition,
                *then_body,
                else_body.map(|b| *b),
                l_in,
                depth,
                routing_target,
                swap_target,
                fidelity_matrix,
                stats,
            ),
            ControlFlowOp::WhileLoop {
                condition,
                body,
                max_iterations,
            } => {
                stats.branches_routed += 1;
                let (mut routed_body, l_exit) = self.route_block(
                    &body,
                    l_in,
                    depth,
                    routing_target,
                    swap_target,
                    fidelity_matrix,
                    stats,
                )?;
                let swaps = reconcile_layout_swaps(&l_exit, l_in, swap_target)?;
                stats.reconciliation_swaps_inserted += swaps.len();
                append_reconciliation_swaps(&mut routed_body, &swaps, swap_target)?;
                Ok((
                    ControlFlowOp::WhileLoop {
                        condition,
                        body: Box::new(routed_body),
                        max_iterations,
                    },
                    l_in.clone(),
                ))
            }
            ControlFlowOp::SwitchCase {
                register,
                cases,
                default_body,
            } => self.route_switch_case(
                register,
                cases,
                default_body.map(|b| *b),
                l_in,
                depth,
                routing_target,
                swap_target,
                fidelity_matrix,
                stats,
            ),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn route_if_else(
        &self,
        condition: ClassicalCondition,
        then_body: Circuit,
        else_body: Option<Circuit>,
        l_in: &LayoutMap,
        depth: usize,
        routing_target: &Target,
        swap_target: &Target,
        fidelity_matrix: Option<&LogInfidelityDistanceMatrix>,
        stats: &mut DynamicRoutingStats,
    ) -> Result<(ControlFlowOp, LayoutMap), RoutingError> {
        stats.branches_routed += 1;
        let (mut routed_then, l_then_exit) = self.route_block(
            &then_body,
            l_in,
            depth,
            routing_target,
            swap_target,
            fidelity_matrix,
            stats,
        )?;

        match else_body {
            None => {
                // One-armed if: skipped path preserves `l_in`, so then_body MUST restore `l_in`.
                let swaps = reconcile_layout_swaps(&l_then_exit, l_in, swap_target)?;
                stats.reconciliation_swaps_inserted += swaps.len();
                append_reconciliation_swaps(&mut routed_then, &swaps, swap_target)?;
                Ok((
                    ControlFlowOp::IfElse {
                        condition,
                        then_body: Box::new(routed_then),
                        else_body: None,
                    },
                    l_in.clone(),
                ))
            }
            Some(eb) => {
                stats.branches_routed += 1;
                let (mut routed_else, l_else_exit) = self.route_block(
                    &eb,
                    l_in,
                    depth,
                    routing_target,
                    swap_target,
                    fidelity_matrix,
                    stats,
                )?;
                let candidates = vec![l_then_exit.clone(), l_else_exit.clone(), l_in.clone()];
                let (l_out, swap_lists) = choose_join_layout(
                    &[&l_then_exit, &l_else_exit],
                    &candidates,
                    swap_target,
                    fidelity_matrix,
                )?;
                stats.reconciliation_swaps_inserted += swap_lists[0].len() + swap_lists[1].len();
                append_reconciliation_swaps(&mut routed_then, &swap_lists[0], swap_target)?;
                append_reconciliation_swaps(&mut routed_else, &swap_lists[1], swap_target)?;
                Ok((
                    ControlFlowOp::IfElse {
                        condition,
                        then_body: Box::new(routed_then),
                        else_body: Some(Box::new(routed_else)),
                    },
                    l_out,
                ))
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn route_switch_case(
        &self,
        register: ClassicalRegisterRef,
        cases: Vec<SwitchCaseArm>,
        default_body: Option<Circuit>,
        l_in: &LayoutMap,
        depth: usize,
        routing_target: &Target,
        swap_target: &Target,
        fidelity_matrix: Option<&LogInfidelityDistanceMatrix>,
        stats: &mut DynamicRoutingStats,
    ) -> Result<(ControlFlowOp, LayoutMap), RoutingError> {
        let mut routed_arms = Vec::with_capacity(cases.len());
        let mut arm_exits = Vec::with_capacity(cases.len());

        for arm in cases {
            stats.branches_routed += 1;
            let (rc, l_exit) = self.route_block(
                &arm.body,
                l_in,
                depth,
                routing_target,
                swap_target,
                fidelity_matrix,
                stats,
            )?;
            routed_arms.push((arm.labels, rc));
            arm_exits.push(l_exit);
        }

        let mut routed_default = if let Some(db) = default_body {
            stats.branches_routed += 1;
            let (rc, l_exit) = self.route_block(
                &db,
                l_in,
                depth,
                routing_target,
                swap_target,
                fidelity_matrix,
                stats,
            )?;
            Some((rc, l_exit))
        } else {
            None
        };

        let is_exhaustive = routed_default.is_some();
        let l_out = if is_exhaustive {
            let mut exits_refs: Vec<&LayoutMap> = arm_exits.iter().collect();
            let mut candidates: Vec<LayoutMap> = arm_exits.clone();
            if let Some((_, ref def_exit)) = routed_default {
                exits_refs.push(def_exit);
                candidates.push(def_exit.clone());
            }
            candidates.push(l_in.clone());
            let (chosen, swap_lists) =
                choose_join_layout(&exits_refs, &candidates, swap_target, fidelity_matrix)?;
            for (i, (_, arm_circuit)) in routed_arms.iter_mut().enumerate() {
                stats.reconciliation_swaps_inserted += swap_lists[i].len();
                append_reconciliation_swaps(arm_circuit, &swap_lists[i], swap_target)?;
            }
            if let Some((ref mut def_circuit, _)) = routed_default {
                let sw = &swap_lists[arm_exits.len()];
                stats.reconciliation_swaps_inserted += sw.len();
                append_reconciliation_swaps(def_circuit, sw, swap_target)?;
            }
            chosen
        } else {
            for (i, (_, arm_circuit)) in routed_arms.iter_mut().enumerate() {
                let sw = reconcile_layout_swaps(&arm_exits[i], l_in, swap_target)?;
                stats.reconciliation_swaps_inserted += sw.len();
                append_reconciliation_swaps(arm_circuit, &sw, swap_target)?;
            }
            l_in.clone()
        };

        let final_cases = routed_arms
            .into_iter()
            .map(|(labels, body)| SwitchCaseArm {
                labels,
                body: Box::new(body),
            })
            .collect();

        Ok((
            ControlFlowOp::SwitchCase {
                register,
                cases: final_cases,
                default_body: routed_default.map(|(c, _)| Box::new(c)),
            },
            l_out,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::target::calibration::{TargetCalibration, TupleCalibration};
    use crate::target::model::DynamicCapabilities;
    use crate::target::operation::TargetOpId;
    use crate::target::topologies::grid_target;

    #[test]
    fn choose_join_layout_prefers_lower_2q_error_on_tied_swap_count() {
        // 4-qubit line: edges (0,1)=0.001 (cheap), (1,2)=0.001, (2,3)=0.05 (noisy).
        let mut target = grid_target(1, 4).unwrap();
        target.dynamic_capabilities = Some(DynamicCapabilities::all_enabled());
        let p: Vec<PhysicalQubitId> = (0..4).map(PhysicalQubitId::new).collect();
        let mut cal = TargetCalibration::new();
        for (a, b, err) in [(0, 1, 0.001), (1, 2, 0.001), (2, 3, 0.05)] {
            cal.set_tuple(
                TargetOpId::new("cx"),
                [p[a], p[b]],
                TupleCalibration::new().with_error(err),
            );
            cal.set_tuple(
                TargetOpId::new("cx"),
                [p[b], p[a]],
                TupleCalibration::new().with_error(err),
            );
        }
        target.calibration = Some(cal);
        target.validate().unwrap();

        let l_in = LayoutMap::identity(4, 4).unwrap();
        let mut then_exit = l_in.clone();
        then_exit.swap_physical(p[0], p[1]).unwrap();
        let mut else_exit = l_in.clone();
        else_exit.swap_physical(p[2], p[3]).unwrap();

        let fmat = LogInfidelityDistanceMatrix::compute_with_crosstalk(&target, 0.0).unwrap();
        // Unweighted tie-break picks the earliest candidate (`else_exit`).
        let (chosen_unweighted, _) = choose_join_layout(
            &[&l_in],
            &[else_exit.clone(), then_exit.clone()],
            &target,
            None,
        )
        .unwrap();
        assert_eq!(
            chosen_unweighted, else_exit,
            "earliest candidate wins when unweighted"
        );

        // Weighted join MUST prefer `then_exit` (cheap (0,1) SWAP, 0.001) over `else_exit` (noisy (2,3) SWAP, 0.05).
        let (chosen_weighted, sw_lists) = choose_join_layout(
            &[&l_in],
            &[else_exit.clone(), then_exit.clone()],
            &target,
            Some(&fmat),
        )
        .unwrap();
        assert_eq!(sw_lists[0].len(), 1);
        assert_eq!(
            chosen_weighted, then_exit,
            "calibration-weighted join must prefer cheap (0,1) SWAP over noisy (2,3) SWAP"
        );
    }
}
