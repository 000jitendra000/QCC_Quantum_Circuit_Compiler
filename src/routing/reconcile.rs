//! Deterministic physical layout reconciliation and native SWAP emission (`ADR-0012`, `V4-S05.P112`).
//!
//! Computes a legal sequence of adjacent physical coupling-graph SWAPs transforming one injective
//! [`LayoutMap`] (`from`) into another (`to`) over any connected hardware topology (linear, ring,
//! grid, Heavy-Hex, or arbitrary tree), and lowers each SWAP legally onto the target's native basis
//! while preserving exact global phase.

use std::collections::VecDeque;

use crate::ir::circuit::Circuit;
use crate::ir::operation::Operation;
use crate::routing::layout::CircuitLayout;
use crate::routing::layout_map::LayoutMap;
use crate::routing::pathfinding::RoutingError;
use crate::routing::swap_insertion::emit_physical_swap_with_provenance;
use crate::target::model::Target;
use crate::target::operation::PhysicalQubitId;
use crate::translation::rules::is_operation_legal_on_target;

/// Builds sorted symmetric undirected adjacency lists from `target.combined_coupling_graph()`.
fn build_undirected_adj(target: &Target) -> Vec<Vec<usize>> {
    let n = target.num_qubits();
    let mut adj = vec![Vec::<usize>::new(); n];
    for desc in target.operations().values() {
        if desc.is_two_qubit() {
            for edge in desc.connectivity.allowed_tuples(n, 2) {
                if edge.len() == 2 {
                    let a = edge[0].index();
                    let b = edge[1].index();
                    if a != b && a < n && b < n {
                        adj[a].push(b);
                        adj[b].push(a);
                    }
                }
            }
        }
    }
    for neighbors in &mut adj {
        neighbors.sort_unstable();
        neighbors.dedup();
    }
    adj
}

/// Computes all-pairs shortest-path hop distances over `adj` (using `usize::MAX` for unreachable).
fn all_pairs_distances(adj: &[Vec<usize>]) -> Vec<usize> {
    let n = adj.len();
    let mut dist = vec![usize::MAX; n * n];
    let mut queue = VecDeque::new();
    for src in 0..n {
        dist[src * n + src] = 0;
        queue.push_back(src);
        while let Some(u) = queue.pop_front() {
            let next_d = dist[src * n + u] + 1;
            for &v in &adj[u] {
                if dist[src * n + v] == usize::MAX {
                    dist[src * n + v] = next_d;
                    queue.push_back(v);
                }
            }
        }
    }
    dist
}

/// Shortest path in `adj` from `src` to `dst`, skipping any vertex marked `locked`.
fn bfs_path_unlocked(
    adj: &[Vec<usize>],
    locked: &[bool],
    src: usize,
    dst: usize,
) -> Option<Vec<usize>> {
    if src == dst {
        return Some(vec![src]);
    }
    let n = adj.len();
    let mut prev = vec![usize::MAX; n];
    let mut visited = vec![false; n];
    let mut queue = VecDeque::new();
    visited[src] = true;
    queue.push_back(src);

    while let Some(u) = queue.pop_front() {
        for &v in &adj[u] {
            if !visited[v] && !locked[v] {
                visited[v] = true;
                prev[v] = u;
                if v == dst {
                    let mut path = Vec::new();
                    let mut cur = dst;
                    while cur != usize::MAX {
                        path.push(cur);
                        cur = prev[cur];
                    }
                    path.reverse();
                    return Some(path);
                }
                queue.push_back(v);
            }
        }
    }
    None
}

/// Computes a deterministic, legal sequence of adjacent physical SWAPs transforming `from` into `to`.
///
/// # Algorithm
/// 1. Validates matching capacities and assigned logical qubit sets between `from` and `to`.
/// 2. Greedily applies strictly distance-decreasing adjacent SWAPs (and beneficial 2-swaps on
///    shared edges) to keep practical reconciliation overhead low on linear/ring/grid/Heavy-Hex
///    graphs.
/// 3. Finishes any remaining misplaced qubits via deterministic BFS spanning-tree leaf peeling
///    (locking deepest leaves first so the unlocked subgraph of each connected component remains
///    strictly connected — guaranteeing termination in `O(n_phys^2)` SWAPs on every connected graph).
/// 4. Forward-simulates the emitted SWAPs on `from` and verifies exact equality for every logical
///    qubit before returning.
pub fn reconcile_layout_swaps(
    from: &LayoutMap,
    to: &LayoutMap,
    target: &Target,
) -> Result<Vec<(PhysicalQubitId, PhysicalQubitId)>, RoutingError> {
    from.validate()?;
    to.validate()?;

    let n_phys = target.num_qubits();
    if from.num_physical() != n_phys || to.num_physical() != n_phys {
        return Err(RoutingError::Layout(format!(
            "layout physical capacity mismatch for reconciliation on target '{}' (target={n_phys}, from={}, to={})",
            target.name(),
            from.num_physical(),
            to.num_physical()
        )));
    }
    if from.num_logical() != to.num_logical() {
        return Err(RoutingError::Layout(format!(
            "layout logical capacity mismatch (from={}, to={})",
            from.num_logical(),
            to.num_logical()
        )));
    }

    let from_logical = from.assigned_logical_qubits();
    let to_logical = to.assigned_logical_qubits();
    if from_logical != to_logical {
        return Err(RoutingError::Layout(
            "assigned logical qubit sets differ between source and destination layouts".to_string(),
        ));
    }

    // Fast identity check
    let mut all_equal = true;
    for &lq in &from_logical {
        if from.get_physical(lq) != to.get_physical(lq) {
            all_equal = false;
            break;
        }
    }
    if all_equal {
        return Ok(Vec::new());
    }

    let adj = build_undirected_adj(target);
    let dist = all_pairs_distances(&adj);

    let mut phys_to_log: Vec<Option<usize>> = vec![None; n_phys];
    let mut desired_phys_to_log: Vec<Option<usize>> = vec![None; n_phys];
    let mut target_of_log: Vec<Option<usize>> = vec![None; from.num_logical()];

    for &lq in &from_logical {
        let p_from = from
            .get_physical(lq)
            .ok_or_else(|| RoutingError::Layout(format!("unmapped logical qubit {lq}")))?
            .index();
        let p_to = to
            .get_physical(lq)
            .ok_or_else(|| RoutingError::Layout(format!("unmapped target logical qubit {lq}")))?
            .index();
        if dist[p_from * n_phys + p_to] == usize::MAX {
            return Err(RoutingError::DisconnectedTopology {
                src: PhysicalQubitId(p_from as u32),
                dst: PhysicalQubitId(p_to as u32),
            });
        }
        phys_to_log[p_from] = Some(lq.0);
        desired_phys_to_log[p_to] = Some(lq.0);
        target_of_log[lq.0] = Some(p_to);
    }

    let mut swaps: Vec<(PhysicalQubitId, PhysicalQubitId)> = Vec::new();
    let apply_swap = |u: usize,
                      v: usize,
                      p2l: &mut [Option<usize>],
                      out: &mut Vec<(PhysicalQubitId, PhysicalQubitId)>| {
        p2l.swap(u, v);
        let (a, b) = if u < v { (u, v) } else { (v, u) };
        out.push((PhysicalQubitId(a as u32), PhysicalQubitId(b as u32)));
    };

    let token_dist = |p: usize, tok: Option<usize>| -> usize {
        match tok {
            Some(l) => match target_of_log[l] {
                Some(dst) => dist[p * n_phys + dst],
                None => 0,
            },
            None => 0,
        }
    };

    // Phase 1: Greedy strictly distance-reducing adjacent SWAPs (fast & deterministic).
    loop {
        let mut best_edge: Option<(usize, usize)> = None;
        let mut best_gain: isize = 0;

        for (u, neighbors) in adj.iter().enumerate() {
            for &v in neighbors {
                if v <= u {
                    continue;
                }
                let tu = phys_to_log[u];
                let tv = phys_to_log[v];
                if tu == tv {
                    continue;
                }
                let du = token_dist(u, tu);
                let dv = token_dist(v, tv);
                let du_after = token_dist(v, tu);
                let dv_after = token_dist(u, tv);
                if du == usize::MAX
                    || dv == usize::MAX
                    || du_after == usize::MAX
                    || dv_after == usize::MAX
                {
                    continue;
                }
                let gain = (du + dv) as isize - (du_after + dv_after) as isize;
                if gain > best_gain {
                    best_gain = gain;
                    best_edge = Some((u, v));
                }
            }
        }

        if let Some((u, v)) = best_edge {
            apply_swap(u, v, &mut phys_to_log, &mut swaps);
        } else {
            break;
        }
    }

    // Phase 2: Exact BFS spanning-tree leaf peeling (guaranteed termination on connected components).
    let mut comp_visited = vec![false; n_phys];
    let mut locked = vec![false; n_phys];

    for root in 0..n_phys {
        if comp_visited[root] {
            continue;
        }
        // Build BFS order for this connected component (root -> leaves)
        let mut bfs_order = Vec::new();
        let mut queue = VecDeque::new();
        comp_visited[root] = true;
        queue.push_back(root);
        while let Some(u) = queue.pop_front() {
            bfs_order.push(u);
            for &v in &adj[u] {
                if !comp_visited[v] {
                    comp_visited[v] = true;
                    queue.push_back(v);
                }
            }
        }

        // Process vertices strictly from deepest leaves back up toward root.
        for &v in bfs_order.iter().rev() {
            let want = desired_phys_to_log[v];
            if phys_to_log[v] == want {
                locked[v] = true;
                continue;
            }

            // Locate an unlocked vertex holding `want` (exact logical qubit, or any empty slot).
            let src_opt = if want.is_some() {
                bfs_order
                    .iter()
                    .copied()
                    .find(|&u| !locked[u] && phys_to_log[u] == want)
            } else {
                bfs_order
                    .iter()
                    .copied()
                    .find(|&u| !locked[u] && phys_to_log[u].is_none())
            };

            let Some(src) = src_opt else {
                return Err(RoutingError::DisconnectedTopology {
                    src: PhysicalQubitId(root as u32),
                    dst: PhysicalQubitId(v as u32),
                });
            };

            let path = bfs_path_unlocked(&adj, &locked, src, v).ok_or(
                RoutingError::DisconnectedTopology {
                    src: PhysicalQubitId(src as u32),
                    dst: PhysicalQubitId(v as u32),
                },
            )?;

            for pair in path.windows(2) {
                apply_swap(pair[0], pair[1], &mut phys_to_log, &mut swaps);
            }
            locked[v] = true;
        }
    }

    // Forward-simulation verification against `from` -> `to`.
    let mut sim_layout = from.clone();
    for &(u, v) in &swaps {
        sim_layout.swap_physical(u, v)?;
    }
    for &lq in &from_logical {
        if sim_layout.get_physical(lq) != to.get_physical(lq) {
            return Err(RoutingError::Layout(format!(
                "internal reconciliation verification failed for logical qubit {lq}"
            )));
        }
    }

    Ok(swaps)
}

/// Lowers a single physical SWAP on adjacent edge `(u, v)` into strictly target-legal native
/// operations and returns `(ops, global_phase_delta_radians)`.
///
/// Reuses [`emit_physical_swap_with_provenance`] so `{swap}`, undirected `{cx}`, directed `{cx+h}`,
/// and Heron `{cz+rz+sx}` (with exact `+3π/2` global phase) match QCC's canonical SWAP lowering.
/// Fails closed if `(u, v)` is not coupled or if any emitted gate is illegal on `target`.
pub fn emit_native_swap_ops(
    u: PhysicalQubitId,
    v: PhysicalQubitId,
    target: &Target,
) -> Result<(Vec<Operation>, f64), RoutingError> {
    let mut scratch = Circuit::new("swap_scratch");
    scratch
        .add_quantum_register("q", target.num_qubits())
        .map_err(|e| RoutingError::Layout(e.to_string()))?;

    let initial = LayoutMap::identity(target.num_qubits(), target.num_qubits())?;
    let mut layout = CircuitLayout::new(initial);

    emit_physical_swap_with_provenance(target, &mut scratch, &mut layout, u, v, None, 0, None)?;

    let needs_lowering = scratch
        .graph
        .ordered_nodes()?
        .iter()
        .any(|n| is_operation_legal_on_target(target, &n.operation).is_err());
    if needs_lowering {
        let (lowered, _) = crate::translation::BasisTranslationEngine::new(target.clone())
            .translate_circuit(&scratch)
            .map_err(|e| {
                RoutingError::TargetLegality(format!(
                    "native SWAP lowering on edge ({u}, {v}) failed on target '{}': {e}",
                    target.name()
                ))
            })?;
        scratch = lowered;
    }

    let ordered = scratch.graph.ordered_nodes()?;
    let ops: Vec<Operation> = ordered.into_iter().map(|n| n.operation).collect();
    for op in &ops {
        if is_operation_legal_on_target(target, op).is_err() {
            return Err(RoutingError::TargetLegality(format!(
                "native SWAP lowering on edge ({u}, {v}) produced illegal operation '{}' on target '{}'",
                op.name(),
                target.name()
            )));
        }
    }
    let phase_delta = scratch.global_phase().as_constant().unwrap_or(0.0);
    Ok((ops, phase_delta))
}
