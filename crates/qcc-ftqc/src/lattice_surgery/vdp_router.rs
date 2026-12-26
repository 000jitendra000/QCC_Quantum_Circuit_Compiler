//! Deterministic cycle-by-cycle Vertex-Disjoint Path (`VDP`) Dijkstra router for 2D
//! lattice surgery with optional movable logical patch relocation (`ADR-0015`, `V4-S08.P131.T03`).

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

use serde::{Deserialize, Serialize};

use crate::error::FtqcError;
use crate::lattice_surgery::floorplan::{DataPatchSpec, GridCoord, LatticeFloorplan, PatchKind};
use crate::lattice_surgery::pbc::{PauliAxis, PbcOp, PbcProgram};

/// Configuration for lattice-surgery routing and resource accounting.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LatticeSurgeryConfig {
    /// Allow relocating logical data patches by 1 tile across free routing ancillas to
    /// relieve congestion or improve boundary access.
    pub allow_patch_moves: bool,
    /// Optional physical duration of one logical code cycle in nanoseconds (`None` = unknown).
    pub cycle_time_ns: Option<f64>,
    /// Hard safety limit on total scheduled logical cycles.
    pub max_cycles: usize,
    /// Run commuting Pauli-rotation compression ([`crate::compress_pbc`]) before VDP routing
    /// (default `false` to preserve exact baseline schedules).
    #[serde(default)]
    pub enable_pbc_compression: bool,
}

impl Default for LatticeSurgeryConfig {
    fn default() -> Self {
        Self {
            allow_patch_moves: false,
            cycle_time_ns: None,
            max_cycles: 100_000,
            enable_pbc_compression: false,
        }
    }
}

/// Recorded 1-tile logical data patch relocation executed during a syndrome cycle.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatchMove {
    /// Logical qubit relocated.
    pub logical_qubit: usize,
    /// Starting coordinate.
    pub from: GridCoord,
    /// Destination coordinate (4-neighbor of `from`).
    pub to: GridCoord,
    /// Logical cycle index in which the move occurred.
    pub cycle: usize,
}

/// A single routed lattice-surgery operation inside a logical cycle.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduledSurgeryOp {
    /// Original index inside `PbcProgram::ops`.
    pub pbc_index: usize,
    /// Logical cycle index (0-based).
    pub cycle: usize,
    /// Logical qubits and Pauli axes merged by this operation.
    pub support: Vec<(usize, PauliAxis)>,
    /// Routing ancilla tiles forming the connected 4-neighbor Steiner tree.
    pub routing_tiles: Vec<GridCoord>,
    /// Magic-state factory endpoint touched by `routing_tiles`, if `MagicRotation`.
    pub factory_coord: Option<GridCoord>,
}

/// One logical syndrome-cycle layer containing strictly vertex-disjoint surgery ops and moves.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SurgeryCycle {
    /// Logical cycle index.
    pub cycle: usize,
    /// Concurrent non-overlapping lattice-surgery operations in this cycle.
    pub ops: Vec<ScheduledSurgeryOp>,
    /// Optional patch moves performed in this cycle (disjoint from `ops`).
    pub moves: Vec<PatchMove>,
}

/// Complete compiled 2D lattice-surgery schedule.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LatticeSurgerySchedule {
    /// Source circuit / PBC name.
    pub name: String,
    /// Number of logical qubits.
    pub num_qubits: usize,
    /// Whether movable logical patches were permitted.
    pub allow_patch_moves: bool,
    /// Initial logical-qubit -> patch layout.
    pub initial_layout: BTreeMap<usize, GridCoord>,
    /// Final logical-qubit -> patch layout.
    pub final_layout: BTreeMap<usize, GridCoord>,
    /// Ordered logical syndrome-cycle layers.
    pub cycles: Vec<SurgeryCycle>,
    /// All patch moves executed across the schedule.
    pub patch_moves: Vec<PatchMove>,
    /// Source PBC operation count.
    pub total_pbc_ops: usize,
    /// Number of `MagicRotation` operations requiring distilled `|T⟩` states.
    pub t_rotations: usize,
    /// Number of `PauliMeasure` operations.
    pub pauli_measurements: usize,
    /// Total logical cycles (`cycles.len()`).
    pub logical_cycles: usize,
    /// Peak number of concurrent VDP surgery ops executed in any single cycle.
    pub max_concurrent_vdp: usize,
    /// Total spacetime tile volume (`floorplan.total_tiles() * logical_cycles`).
    pub spacetime_tile_volume: usize,
    /// Estimated physical runtime in ns (`None` when `cycle_time_ns` is omitted).
    pub estimated_physical_time_ns: Option<f64>,
    /// Source PBC program retained for independent causality validation.
    pub pbc: PbcProgram,
}

/// Collects legal free `RoutingAncilla` anchor tiles adjacent to `spec` for `pauli`.
///
/// - `X`: requires `spec.exposes_x(dir)`.
/// - `Z`: requires `spec.exposes_z(dir)`.
/// - `Y`: on `Color` code, any edge works; on `Surface` code, returns separate `(x_anchors, z_anchors)`.
pub(crate) fn legal_anchor_groups(
    spec: &DataPatchSpec,
    pauli: PauliAxis,
    rows: usize,
    cols: usize,
    free_check: impl Fn(GridCoord) -> bool,
) -> Vec<Vec<GridCoord>> {
    let mut x_list = Vec::new();
    let mut z_list = Vec::new();
    let mut any_list = Vec::new();
    for (dir, nb) in spec.coord.neighbors(rows, cols) {
        if !free_check(nb) {
            continue;
        }
        any_list.push(nb);
        if spec.exposes_x(dir) {
            x_list.push(nb);
        }
        if spec.exposes_z(dir) {
            z_list.push(nb);
        }
    }
    match pauli {
        PauliAxis::X => vec![x_list],
        PauliAxis::Z => vec![z_list],
        PauliAxis::Y => {
            if spec.code_family == crate::lattice_surgery::floorplan::CodeFamily::Color {
                vec![any_list]
            } else {
                vec![x_list, z_list]
            }
        }
        PauliAxis::I => Vec::new(),
    }
}

/// Deterministic Dijkstra shortest path over unoccupied `RoutingAncilla` tiles from any node in
/// `sources` to any node in `targets`.
fn dijkstra_path(
    sources: &BTreeSet<GridCoord>,
    targets: &BTreeSet<GridCoord>,
    rows: usize,
    cols: usize,
    is_free_routing: impl Fn(GridCoord) -> bool,
) -> Option<Vec<GridCoord>> {
    if sources.is_empty() || targets.is_empty() {
        return None;
    }
    let mut dist: BTreeMap<GridCoord, usize> = BTreeMap::new();
    let mut prev: BTreeMap<GridCoord, GridCoord> = BTreeMap::new();
    let mut heap: BinaryHeap<Reverse<(usize, GridCoord)>> = BinaryHeap::new();

    for &s in sources {
        if is_free_routing(s) || targets.contains(&s) {
            dist.insert(s, 0);
            heap.push(Reverse((0, s)));
        }
    }

    let mut hit: Option<GridCoord> = None;
    while let Some(Reverse((d, u))) = heap.pop() {
        if dist.get(&u).copied().unwrap_or(usize::MAX) < d {
            continue;
        }
        if targets.contains(&u) {
            hit = Some(u);
            break;
        }
        for (_, v) in u.neighbors(rows, cols) {
            if !is_free_routing(v) && !targets.contains(&v) {
                continue;
            }
            let nd = d + 1;
            if nd < dist.get(&v).copied().unwrap_or(usize::MAX) {
                dist.insert(v, nd);
                prev.insert(v, u);
                heap.push(Reverse((nd, v)));
            }
        }
    }

    let mut cur = hit?;
    let mut path = vec![cur];
    while let Some(&p) = prev.get(&cur) {
        path.push(p);
        cur = p;
    }
    path.reverse();
    Some(path)
}

/// Attempts to build a single connected 4-neighbor Steiner tree over unoccupied `RoutingAncilla`
/// tiles docking all required Pauli boundary groups of `op` and (if needed) one free factory.
fn try_route_op(
    op: &PbcOp,
    data_specs: &BTreeMap<usize, DataPatchSpec>,
    floorplan: &LatticeFloorplan,
    blocked_tiles: &BTreeSet<GridCoord>,
    used_factories: &BTreeSet<GridCoord>,
) -> Option<(Vec<GridCoord>, Option<GridCoord>)> {
    let support = op.pauli().support();
    if support.is_empty() && !op.requires_factory() {
        return Some((Vec::new(), None));
    }

    let occupied_data: BTreeSet<GridCoord> = data_specs.values().map(|s| s.coord).collect();
    let is_free = |c: GridCoord| -> bool {
        floorplan.tiles.get(&c) == Some(&PatchKind::RoutingAncilla)
            && !occupied_data.contains(&c)
            && !blocked_tiles.contains(&c)
    };

    // Build list of anchor groups that must each intersect the Steiner tree.
    let mut groups: Vec<BTreeSet<GridCoord>> = Vec::new();
    for &(q, axis) in &support {
        let spec = data_specs.get(&q)?;
        let g_vecs = legal_anchor_groups(spec, axis, floorplan.rows, floorplan.cols, is_free);
        for gv in g_vecs {
            if gv.is_empty() {
                return None;
            }
            groups.push(gv.into_iter().collect());
        }
    }

    let mut chosen_factory: Option<GridCoord> = None;
    let mut factory_anchors = BTreeSet::new();
    if op.requires_factory() {
        for &fc in &floorplan.factory_coords {
            if used_factories.contains(&fc) {
                continue;
            }
            for (_, nb) in fc.neighbors(floorplan.rows, floorplan.cols) {
                if is_free(nb) {
                    factory_anchors.insert(nb);
                }
            }
        }
        if factory_anchors.is_empty() {
            return None;
        }
        groups.push(factory_anchors.clone());
    }

    // Seed tree with the first deterministic coordinate of group 0.
    let mut tree: BTreeSet<GridCoord> = BTreeSet::new();
    let seed = *groups[0].iter().next()?;
    tree.insert(seed);

    for grp in &groups[1..] {
        if grp.iter().any(|c| tree.contains(c)) {
            continue;
        }
        let path = dijkstra_path(&tree, grp, floorplan.rows, floorplan.cols, is_free)?;
        for node in path {
            tree.insert(node);
        }
    }

    if op.requires_factory() {
        for &fc in &floorplan.factory_coords {
            if used_factories.contains(&fc) {
                continue;
            }
            if fc
                .neighbors(floorplan.rows, floorplan.cols)
                .iter()
                .any(|&(_, nb)| tree.contains(&nb))
            {
                chosen_factory = Some(fc);
                break;
            }
        }
        chosen_factory?;
    }

    Some((tree.into_iter().collect(), chosen_factory))
}

/// Attempts a single deterministic 1-tile logical patch move on one involved qubit to relieve
/// congestion when `allow_patch_moves` is enabled.
fn try_relocate_patch(
    q: usize,
    cycle: usize,
    data_specs: &mut BTreeMap<usize, DataPatchSpec>,
    floorplan: &LatticeFloorplan,
    blocked_tiles: &BTreeSet<GridCoord>,
    moved_qubits: &BTreeSet<usize>,
    last_pos: Option<GridCoord>,
) -> Option<PatchMove> {
    if moved_qubits.contains(&q) {
        return None;
    }
    let spec = *data_specs.get(&q)?;
    let occupied_data: BTreeSet<GridCoord> = data_specs.values().map(|s| s.coord).collect();

    let mut best: Option<(usize, GridCoord)> = None;
    for (_, nb) in spec.coord.neighbors(floorplan.rows, floorplan.cols) {
        if floorplan.tiles.get(&nb) != Some(&PatchKind::RoutingAncilla)
            || occupied_data.contains(&nb)
            || blocked_tiles.contains(&nb)
            || last_pos == Some(nb)
        {
            continue;
        }
        // Score candidate by count of free adjacent routing tiles (avoid trapping in corners).
        let free_nbs = nb
            .neighbors(floorplan.rows, floorplan.cols)
            .into_iter()
            .filter(|&(_, adj)| {
                adj != spec.coord
                    && floorplan.tiles.get(&adj) == Some(&PatchKind::RoutingAncilla)
                    && !occupied_data.contains(&adj)
            })
            .count();
        match best {
            None => best = Some((free_nbs, nb)),
            Some((bf, _)) if free_nbs > bf => best = Some((free_nbs, nb)),
            _ => {}
        }
    }
    let (_, dest) = best?;
    data_specs.insert(q, spec.moved_to(dest));
    Some(PatchMove {
        logical_qubit: q,
        from: spec.coord,
        to: dest,
        cycle,
    })
}

/// Compiles a [`PbcProgram`] onto a [`LatticeFloorplan`] using deterministic `VDP` Dijkstra
/// routing per syndrome cycle, respecting strict vertex-disjointness and Pauli commutation.
pub fn route_pbc_vdp(
    pbc: &PbcProgram,
    floorplan: &LatticeFloorplan,
    config: &LatticeSurgeryConfig,
) -> Result<LatticeSurgerySchedule, FtqcError> {
    floorplan.validate()?;
    if let Some(cyc_ns) = config.cycle_time_ns {
        if !cyc_ns.is_finite() || cyc_ns <= 0.0 {
            return Err(FtqcError::LatticeSurgeryError(format!(
                "cycle_time_ns must be finite and > 0 (got {cyc_ns})"
            )));
        }
    }
    for q in 0..pbc.num_qubits {
        if !floorplan.data_patches.contains_key(&q) {
            return Err(FtqcError::LatticeSurgeryError(format!(
                "floorplan '{}' is missing data patch for logical qubit q{q}",
                floorplan.name
            )));
        }
    }
    let t_rotations = pbc.ops.iter().filter(|o| o.requires_factory()).count();
    if t_rotations > 0 && floorplan.factory_coords.is_empty() {
        return Err(FtqcError::LatticeSurgeryError(
            "floorplan has no MagicStateFactory tiles for non-Clifford T rotations".to_string(),
        ));
    }
    let pauli_measurements = pbc.ops.len() - t_rotations;

    let initial_layout: BTreeMap<usize, GridCoord> = floorplan
        .data_patches
        .iter()
        .map(|(&q, s)| (q, s.coord))
        .collect();
    let mut data_specs = floorplan.data_patches.clone();
    let mut last_positions: BTreeMap<usize, GridCoord> = BTreeMap::new();
    let mut scheduled = vec![false; pbc.ops.len()];
    let mut remaining = pbc.ops.len();
    let mut cycles = Vec::new();
    let mut all_moves = Vec::new();
    let mut max_concurrent_vdp = 0usize;

    let mut cycle_idx = 0usize;
    while remaining > 0 {
        if cycle_idx >= config.max_cycles {
            return Err(FtqcError::LatticeSurgeryError(format!(
                "VDP routing exceeded max_cycles ({})",
                config.max_cycles
            )));
        }

        let mut blocked_tiles: BTreeSet<GridCoord> = BTreeSet::new();
        let mut used_factories: BTreeSet<GridCoord> = BTreeSet::new();
        let mut cycle_ops = Vec::new();
        let mut cycle_moves = Vec::new();
        let mut moved_qubits: BTreeSet<usize> = BTreeSet::new();

        // Collect the frontier of unscheduled ops that commute with ALL earlier unscheduled ops.
        let mut frontier = Vec::new();
        for i in 0..pbc.ops.len() {
            if scheduled[i] {
                continue;
            }
            let commutes_with_earlier = (0..i)
                .filter(|&j| !scheduled[j])
                .all(|j| pbc.ops[i].commutes_with(&pbc.ops[j]));
            if commutes_with_earlier {
                frontier.push(i);
            }
        }

        // Route frontier ops greedily in deterministic PBC index order.
        let mut stalled_ops = Vec::new();
        for idx in frontier {
            // Also ensure op commutes with everything already picked in this cycle (redundant by
            // construction of frontier, kept explicit for clarity).
            if let Some((tiles, fac)) = try_route_op(
                &pbc.ops[idx],
                &data_specs,
                floorplan,
                &blocked_tiles,
                &used_factories,
            ) {
                for &t in &tiles {
                    blocked_tiles.insert(t);
                }
                if let Some(fc) = fac {
                    used_factories.insert(fc);
                }
                cycle_ops.push(ScheduledSurgeryOp {
                    pbc_index: idx,
                    cycle: cycle_idx,
                    support: pbc.ops[idx].pauli().support(),
                    routing_tiles: tiles,
                    factory_coord: fac,
                });
            } else {
                stalled_ops.push(idx);
            }
        }

        // Trigger patch relocation ONLY when an op is genuinely stalled (either no op made
        // progress in this cycle, or the op cannot route even on an empty floorplan).
        if config.allow_patch_moves && !stalled_ops.is_empty() {
            let empty_set = BTreeSet::new();
            let active_qubits: BTreeSet<usize> = cycle_ops
                .iter()
                .flat_map(|o| o.support.iter().map(|&(q, _)| q))
                .collect();
            for &idx in &stalled_ops {
                let truly_blocked = cycle_ops.is_empty()
                    || try_route_op(
                        &pbc.ops[idx],
                        &data_specs,
                        floorplan,
                        &empty_set,
                        &empty_set,
                    )
                    .is_none();
                if !truly_blocked {
                    continue;
                }
                let mut moved = false;
                for (q, _) in pbc.ops[idx].pauli().support() {
                    if active_qubits.contains(&q) {
                        continue;
                    }
                    let prev_pos = last_positions.get(&q).copied();
                    if let Some(mv) = try_relocate_patch(
                        q,
                        cycle_idx,
                        &mut data_specs,
                        floorplan,
                        &blocked_tiles,
                        &moved_qubits,
                        prev_pos,
                    ) {
                        last_positions.insert(q, mv.from);
                        blocked_tiles.insert(mv.from);
                        blocked_tiles.insert(mv.to);
                        moved_qubits.insert(q);
                        cycle_moves.push(mv.clone());
                        all_moves.push(mv);
                        moved = true;
                        break;
                    }
                }
                if moved {
                    break;
                }
            }
        }

        if cycle_ops.is_empty() && cycle_moves.is_empty() {
            return Err(FtqcError::LatticeSurgeryError(format!(
                "VDP routing deadlocked at cycle {cycle_idx} with {remaining} unscheduled PBC op(s)"
            )));
        }

        for sop in &cycle_ops {
            scheduled[sop.pbc_index] = true;
            remaining -= 1;
        }
        max_concurrent_vdp = max_concurrent_vdp.max(cycle_ops.len());
        cycles.push(SurgeryCycle {
            cycle: cycle_idx,
            ops: cycle_ops,
            moves: cycle_moves,
        });
        cycle_idx += 1;
    }

    let final_layout: BTreeMap<usize, GridCoord> =
        data_specs.iter().map(|(&q, s)| (q, s.coord)).collect();
    let logical_cycles = cycles.len();
    let spacetime_tile_volume = floorplan.total_tiles().saturating_mul(logical_cycles);
    let estimated_physical_time_ns = config.cycle_time_ns.map(|c| c * logical_cycles as f64);

    Ok(LatticeSurgerySchedule {
        name: pbc.name.clone(),
        num_qubits: pbc.num_qubits,
        allow_patch_moves: config.allow_patch_moves,
        initial_layout,
        final_layout,
        cycles,
        patch_moves: all_moves,
        total_pbc_ops: pbc.ops.len(),
        t_rotations,
        pauli_measurements,
        logical_cycles,
        max_concurrent_vdp,
        spacetime_tile_volume,
        estimated_physical_time_ns,
        pbc: pbc.clone(),
    })
}
