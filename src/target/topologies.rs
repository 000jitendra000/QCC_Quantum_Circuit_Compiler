//! Standard large-scale hardware topology presets and constructors.
//!
//! Provides deterministic, graph-verified coupling graphs and uncalibrated hardware
//! [`Target`] presets for 2D nearest-neighbor grids and IBM Quantum-style Heavy-Hex
//! lattices (27, 65, 127, 133, and 156 physical qubits).
//!
//! # Invariants
//! - **Native Basis**: All preset [`Target`] builders expose `{rz, sx, cx}` (plus `measure`
//!   and `reset`) with undirected `cx` along every coupling edge.
//! - **Explicit Unknown Principle**: Calibration metrics, error estimates, and timing
//!   models remain explicitly `None` (`Unknown`) — never defaulted to zero.

use std::collections::{BTreeMap, VecDeque};

use crate::gate_signature::ParameterDomain;
use crate::target::connectivity::{CouplingGraph, Directionality, OperationConnectivity};
use crate::target::error::TargetError;
use crate::target::model::{Target, TargetBuilder};
use crate::target::operation::{PhysicalQubitId, TargetOperationBuilder};

/// Constructs an undirected 2D nearest-neighbor lattice [`CouplingGraph`] with
/// `rows * cols` physical qubits indexed in row-major order `r * cols + c`.
///
/// # Errors
/// Returns [`TargetError::ZeroQubits`] if `rows == 0` or `cols == 0`.
pub fn grid_coupling(rows: usize, cols: usize) -> Result<CouplingGraph, TargetError> {
    if rows == 0 || cols == 0 {
        return Err(TargetError::ZeroQubits);
    }
    Ok(CouplingGraph::grid_2d(
        rows,
        cols,
        Directionality::Undirected,
    ))
}

/// Constructs an uncalibrated [`Target`] on a `rows × cols` undirected 2D grid
/// with native basis `{rz, sx, cx}` (plus `measure` and `reset`) and `None` for
/// all missing timing and calibration metadata.
///
/// # Errors
/// Returns [`TargetError::ZeroQubits`] if `rows == 0` or `cols == 0`.
pub fn grid_target(rows: usize, cols: usize) -> Result<Target, TargetError> {
    let coupling = grid_coupling(rows, cols)?;
    Ok(build_uncalibrated_basis_target(
        format!("grid_{rows}x{cols}"),
        &coupling,
    ))
}

/// Constructs the 27-qubit Falcon-class Heavy-Hex [`CouplingGraph`].
///
/// Topological properties:
/// - **Qubits**: 27 (`0..=26`)
/// - **Undirected edges**: 28
/// - **Connected**: single component
/// - **Maximum degree**: 3
/// - **Bipartite**: 2-colorable (all cycles have length 12)
pub fn heavy_hex_27_coupling() -> CouplingGraph {
    const FALCON_27_EDGES: [(u32, u32); 28] = [
        (0, 1),
        (1, 2),
        (1, 4),
        (2, 3),
        (3, 5),
        (4, 7),
        (5, 8),
        (6, 7),
        (7, 10),
        (8, 9),
        (8, 11),
        (10, 12),
        (11, 14),
        (12, 13),
        (12, 15),
        (13, 14),
        (14, 16),
        (15, 18),
        (16, 19),
        (17, 18),
        (18, 21),
        (19, 20),
        (19, 22),
        (21, 23),
        (22, 25),
        (23, 24),
        (24, 25),
        (25, 26),
    ];

    let mut graph = CouplingGraph::new(27, Directionality::Undirected);
    for (u, v) in FALCON_27_EDGES {
        graph
            .add_edge(PhysicalQubitId::new(u), PhysicalQubitId::new(v))
            .expect("heavy_hex_27 edge within bounds");
    }
    graph
}

/// Constructs the 65-qubit Hummingbird-class Heavy-Hex [`CouplingGraph`].
///
/// Topological properties:
/// - **Qubits**: 65 (`0..=64`)
/// - **Undirected edges**: 72 (5 staggered horizontal rails + 4 bridge layers of 3)
/// - **Connected**: single component
/// - **Maximum degree**: 3
/// - **Bipartite**: 2-colorable (all cycles have length 12)
pub fn heavy_hex_65_coupling() -> CouplingGraph {
    build_brickwall_heavy_hex(5, 2)
}

/// Constructs the 127-qubit Eagle-class Heavy-Hex [`CouplingGraph`].
///
/// Topological properties:
/// - **Qubits**: 127 (`0..=126`)
/// - **Undirected edges**: 144 (7 staggered horizontal rails + 6 bridge layers of 4)
/// - **Connected**: single component
/// - **Maximum degree**: 3
/// - **Bipartite**: 2-colorable (all cycles have length 12)
pub fn heavy_hex_127_coupling() -> CouplingGraph {
    build_brickwall_heavy_hex(7, 3)
}

/// Constructs the 27-qubit Falcon-class Heavy-Hex [`Target`] (`"heavy_hex_27"`).
///
/// Native basis is `{rz, sx, cx}` (plus `measure` and `reset`) with undirected `cx`
/// and explicit `None` for unknown calibration and timing fields.
pub fn heavy_hex_27() -> Target {
    build_uncalibrated_basis_target("heavy_hex_27", &heavy_hex_27_coupling())
}

/// Constructs the 65-qubit Hummingbird-class Heavy-Hex [`Target`] (`"heavy_hex_65"`).
///
/// Native basis is `{rz, sx, cx}` (plus `measure` and `reset`) with undirected `cx`
/// and explicit `None` for unknown calibration and timing fields.
pub fn heavy_hex_65() -> Target {
    build_uncalibrated_basis_target("heavy_hex_65", &heavy_hex_65_coupling())
}

/// Constructs the 127-qubit Eagle-class Heavy-Hex [`Target`] (`"heavy_hex_127"`).
///
/// Native basis is `{rz, sx, cx}` (plus `measure` and `reset`) with undirected `cx`
/// and explicit `None` for unknown calibration and timing fields.
pub fn heavy_hex_127() -> Target {
    build_uncalibrated_basis_target("heavy_hex_127", &heavy_hex_127_coupling())
}

/// Constructs the 133-qubit Heron r1-class Heavy-Hex [`CouplingGraph`].
///
/// Topological properties:
/// - **Qubits**: 133 (`0..=132`)
/// - **Undirected edges**: 150 (7 rails of 15 + 6 bridge layers of 4 + 4 bottom stub qubits)
/// - **Connected**: single component
/// - **Maximum degree**: 3
/// - **Bipartite**: 2-colorable (all cycles have length 12)
pub fn heavy_hex_133_coupling() -> CouplingGraph {
    build_heron_heavy_hex(7, 15, &[0, 4, 8, 12], &[2, 6, 10, 14], Some(&[0, 4, 8, 12]))
}

/// Constructs the 156-qubit Heron r2-class Heavy-Hex [`CouplingGraph`].
///
/// Topological properties:
/// - **Qubits**: 156 (`0..=155`)
/// - **Undirected edges**: 176 (8 rails of 16 + 7 bridge layers of 4)
/// - **Connected**: single component
/// - **Maximum degree**: 3
/// - **Bipartite**: 2-colorable (all cycles have length 12)
pub fn heavy_hex_156_coupling() -> CouplingGraph {
    build_heron_heavy_hex(8, 16, &[3, 7, 11, 15], &[1, 5, 9, 13], None)
}

/// Constructs the 133-qubit Heron r1-class Heavy-Hex [`Target`] (`"heavy_hex_133"`).
///
/// Native basis is `{rz, sx, cz}` (plus `measure` and `reset`) with undirected `cz`
/// and explicit `None` for unknown calibration and timing fields.
pub fn heavy_hex_133() -> Target {
    build_uncalibrated_cz_target("heavy_hex_133", &heavy_hex_133_coupling())
}

/// Constructs the 133-qubit Heron r1-class fractional Heavy-Hex [`Target`]
/// (`"heavy_hex_133_fractional"`).
///
/// Native basis is `{rz, sx, x, rx, cz, rzz}` (plus `measure` and `reset`) with undirected
/// symmetric `cz`/`rzz`, bounded `rzz` domain $(0, \pi/2]$ (ADR-0009), and explicit `None`
/// for unknown calibration and timing fields.
pub fn heavy_hex_133_fractional() -> Target {
    build_uncalibrated_heron_fractional_target(
        "heavy_hex_133_fractional",
        &heavy_hex_133_coupling(),
    )
}

/// Constructs the 156-qubit Heron r2-class Heavy-Hex [`Target`] (`"heavy_hex_156"`).
///
/// Native basis is `{rz, sx, cz}` (plus `measure` and `reset`) with undirected `cz`
/// and explicit `None` for unknown calibration and timing fields.
pub fn heavy_hex_156() -> Target {
    build_uncalibrated_cz_target("heavy_hex_156", &heavy_hex_156_coupling())
}

/// Constructs the 156-qubit Heron r2-class fractional Heavy-Hex [`Target`]
/// (`"heavy_hex_156_fractional"`).
///
/// Native basis is `{rz, sx, x, rx, cz, rzz}` (plus `measure` and `reset`) with undirected
/// symmetric `cz`/`rzz`, bounded `rzz` domain $(0, \pi/2]$ (ADR-0009), and explicit `None`
/// for unknown calibration and timing fields.
pub fn heavy_hex_156_fractional() -> Target {
    build_uncalibrated_heron_fractional_target(
        "heavy_hex_156_fractional",
        &heavy_hex_156_coupling(),
    )
}

/// Constructs a compact 5-qubit linear Heron fractional fixture (`"heron_line_5_fractional"`)
/// for fast unit and oracle testing.
///
/// Native basis is `{rz, sx, x, rx, cz, rzz}` (plus `measure` and `reset`) with undirected
/// symmetric `cz`/`rzz`, bounded `rzz` domain $(0, \pi/2]$ (ADR-0009), and explicit `None`
/// for unknown calibration and timing fields.
pub fn heron_line_5_fractional() -> Target {
    let coupling = CouplingGraph::linear_chain(5, Directionality::Undirected);
    build_uncalibrated_heron_fractional_target("heron_line_5_fractional", &coupling)
}

/// Shared uncalibrated `{rz, sx, cx}` hardware target constructor for topological presets.
///
/// Leaves all operation durations, timing models, and calibration errors explicitly unset (`None`).
fn build_uncalibrated_basis_target(name: impl Into<String>, coupling: &CouplingGraph) -> Target {
    let num_qubits = coupling.num_qubits;
    let mut builder = TargetBuilder::new(name, num_qubits);

    let sx_desc = TargetOperationBuilder::new("sx", 1)
        .connectivity(OperationConnectivity::all_single_qubits(num_qubits))
        .build();
    let rz_desc = TargetOperationBuilder::new("rz", 1)
        .add_parameter_domain(ParameterDomain::Angle4Pi)
        .connectivity(OperationConnectivity::all_single_qubits(num_qubits))
        .build();
    let meas_desc = TargetOperationBuilder::new("measure", 1)
        .connectivity(OperationConnectivity::all_single_qubits(num_qubits))
        .build();
    let reset_desc = TargetOperationBuilder::new("reset", 1)
        .connectivity(OperationConnectivity::all_single_qubits(num_qubits))
        .build();

    builder = builder
        .add_operation(sx_desc)
        .add_operation(rz_desc)
        .add_operation(meas_desc)
        .add_operation(reset_desc);

    let undirected_edges: Vec<(PhysicalQubitId, PhysicalQubitId)> = coupling
        .edges
        .iter()
        .filter(|&&(u, v)| u < v)
        .copied()
        .collect();

    if !undirected_edges.is_empty() {
        let cx_desc = TargetOperationBuilder::new("cx", 2)
            .connectivity(OperationConnectivity::undirected_two_qubit(
                undirected_edges,
            ))
            .build();
        builder = builder.add_operation(cx_desc);
    }

    builder.build().expect("preset topology target must build")
}

/// Shared uncalibrated `{rz, sx, cz}` hardware target constructor for Heron fixed-entangler presets.
fn build_uncalibrated_cz_target(name: impl Into<String>, coupling: &CouplingGraph) -> Target {
    let num_qubits = coupling.num_qubits;
    let mut builder = TargetBuilder::new(name, num_qubits);

    let sx_desc = TargetOperationBuilder::new("sx", 1)
        .connectivity(OperationConnectivity::all_single_qubits(num_qubits))
        .build();
    let rz_desc = TargetOperationBuilder::new("rz", 1)
        .add_parameter_domain(ParameterDomain::Angle4Pi)
        .connectivity(OperationConnectivity::all_single_qubits(num_qubits))
        .build();
    let meas_desc = TargetOperationBuilder::new("measure", 1)
        .connectivity(OperationConnectivity::all_single_qubits(num_qubits))
        .build();
    let reset_desc = TargetOperationBuilder::new("reset", 1)
        .connectivity(OperationConnectivity::all_single_qubits(num_qubits))
        .build();

    builder = builder
        .add_operation(sx_desc)
        .add_operation(rz_desc)
        .add_operation(meas_desc)
        .add_operation(reset_desc);

    let undirected_edges: Vec<(PhysicalQubitId, PhysicalQubitId)> = coupling
        .edges
        .iter()
        .filter(|&&(u, v)| u < v)
        .copied()
        .collect();

    if !undirected_edges.is_empty() {
        let cz_desc = TargetOperationBuilder::new("cz", 2)
            .connectivity(OperationConnectivity::undirected_two_qubit(
                undirected_edges,
            ))
            .build();
        builder = builder.add_operation(cz_desc);
    }

    builder
        .build()
        .expect("preset CZ topology target must build")
}

/// Shared uncalibrated `{rz, sx, x, rx, cz, rzz}` hardware target constructor for Heron
/// fractional-gate presets (ADR-0009).
///
/// Leaves all operation durations, timing models, and calibration errors explicitly unset (`None`).
fn build_uncalibrated_heron_fractional_target(
    name: impl Into<String>,
    coupling: &CouplingGraph,
) -> Target {
    let num_qubits = coupling.num_qubits;
    let mut builder = TargetBuilder::new(name, num_qubits);

    let sx_desc = TargetOperationBuilder::new("sx", 1)
        .connectivity(OperationConnectivity::all_single_qubits(num_qubits))
        .build();
    let x_desc = TargetOperationBuilder::new("x", 1)
        .connectivity(OperationConnectivity::all_single_qubits(num_qubits))
        .build();
    let rz_desc = TargetOperationBuilder::new("rz", 1)
        .add_parameter_domain(ParameterDomain::Angle4Pi)
        .connectivity(OperationConnectivity::all_single_qubits(num_qubits))
        .build();
    let rx_desc = TargetOperationBuilder::new("rx", 1)
        .add_parameter_domain(ParameterDomain::Angle4Pi)
        .connectivity(OperationConnectivity::all_single_qubits(num_qubits))
        .build();
    let meas_desc = TargetOperationBuilder::new("measure", 1)
        .connectivity(OperationConnectivity::all_single_qubits(num_qubits))
        .build();
    let reset_desc = TargetOperationBuilder::new("reset", 1)
        .connectivity(OperationConnectivity::all_single_qubits(num_qubits))
        .build();

    builder = builder
        .add_operation(sx_desc)
        .add_operation(x_desc)
        .add_operation(rz_desc)
        .add_operation(rx_desc)
        .add_operation(meas_desc)
        .add_operation(reset_desc);

    let undirected_edges: Vec<(PhysicalQubitId, PhysicalQubitId)> = coupling
        .edges
        .iter()
        .filter(|&&(u, v)| u < v)
        .copied()
        .collect();

    if !undirected_edges.is_empty() {
        let cz_desc = TargetOperationBuilder::new("cz", 2)
            .connectivity(OperationConnectivity::undirected_two_qubit(
                undirected_edges.clone(),
            ))
            .build();
        let rzz_desc = TargetOperationBuilder::new("rzz", 2)
            .add_parameter_domain(ParameterDomain::heron_rzz())
            .connectivity(OperationConnectivity::undirected_two_qubit(
                undirected_edges,
            ))
            .build();
        builder = builder.add_operation(cz_desc).add_operation(rzz_desc);
    }

    builder
        .build()
        .expect("preset fractional Heron topology target must build")
}

/// Constructs an IBM Heron-style uniform-rail heavy-hex lattice with `num_rails` rails of
/// `rail_len` qubits each, alternating bridge attachment columns, and optional bottom stub qubits.
fn build_heron_heavy_hex(
    num_rails: usize,
    rail_len: usize,
    even_bridges: &[usize],
    odd_bridges: &[usize],
    trailing_stubs: Option<&[usize]>,
) -> CouplingGraph {
    let mut rails: Vec<Vec<PhysicalQubitId>> = Vec::with_capacity(num_rails);
    let mut raw_edges: Vec<(PhysicalQubitId, PhysicalQubitId)> = Vec::new();
    let mut next_id = 0u32;

    for r in 0..num_rails {
        let mut row = Vec::with_capacity(rail_len);
        for c in 0..rail_len {
            let q = PhysicalQubitId::new(next_id);
            next_id += 1;
            if c > 0 {
                raw_edges.push((row[c - 1], q));
            }
            row.push(q);
        }
        rails.push(row);

        // Allocate internal bridge qubits right after rail r (connecting rail r to rail r + 1)
        if r + 1 < num_rails {
            let cols = if r % 2 == 0 {
                even_bridges
            } else {
                odd_bridges
            };
            let next_rail_base = next_id + cols.len() as u32;
            for &col in cols {
                debug_assert!(col < rail_len);
                let bridge = PhysicalQubitId::new(next_id);
                next_id += 1;
                let top = rails[r][col];
                let bottom = PhysicalQubitId::new(next_rail_base + col as u32);
                raw_edges.push((top, bridge));
                raw_edges.push((bridge, bottom));
            }
        }
    }

    if let Some(stub_cols) = trailing_stubs {
        let last_rail = &rails[num_rails - 1];
        for &col in stub_cols {
            debug_assert!(col < rail_len);
            let stub = PhysicalQubitId::new(next_id);
            next_id += 1;
            raw_edges.push((last_rail[col], stub));
        }
    }

    let mut graph = CouplingGraph::new(next_id as usize, Directionality::Undirected);
    for (u, v) in raw_edges {
        graph
            .add_edge(u, v)
            .expect("heron heavy-hex edge within bounds");
    }
    graph
}

/// Constructs an IBM rectangular staggered heavy-hex brickwall lattice with `num_rails`
/// horizontal rails and `hex_cols` hexagons per strip (`num_rails >= 3`, odd).
///
/// - `num_rails = 5, hex_cols = 2` -> 65 qubits, 72 undirected edges (Hummingbird-class)
/// - `num_rails = 7, hex_cols = 3` -> 127 qubits, 144 undirected edges (Eagle-class)
fn build_brickwall_heavy_hex(num_rails: usize, hex_cols: usize) -> CouplingGraph {
    let inner_len = 4 * hex_cols + 3;
    let outer_len = inner_len - 1;
    let bridges_per_layer = hex_cols + 1;

    let mut rail_maps: Vec<BTreeMap<usize, PhysicalQubitId>> = Vec::with_capacity(num_rails);
    let mut raw_edges: Vec<(PhysicalQubitId, PhysicalQubitId)> = Vec::new();
    let mut next_id = 0u32;

    for r in 0..num_rails {
        let (c_start, len) = if r == 0 {
            (0, outer_len)
        } else if r + 1 == num_rails {
            // Last rail shifts right by 1 column so all lower staggered bridges connect
            (1, outer_len)
        } else {
            (0, inner_len)
        };

        let mut col_to_qubit = BTreeMap::new();
        let mut prev_qubit: Option<PhysicalQubitId> = None;
        for offset in 0..len {
            let col = c_start + offset;
            let q = PhysicalQubitId::new(next_id);
            next_id += 1;
            col_to_qubit.insert(col, q);
            if let Some(prev) = prev_qubit {
                raw_edges.push((prev, q));
            }
            prev_qubit = Some(q);
        }
        rail_maps.push(col_to_qubit);

        // Allocate vertical bridge qubits between rail r and rail r + 1 (we connect r -> bridge -> r+1
        // once rail r + 1 exists; store bridge qubits in order via next_id interleaving).
        if r + 1 < num_rails {
            let phase = if r % 2 == 0 { 0 } else { 2 };
            let next_start = if r + 2 == num_rails { 1 } else { 0 };
            let next_len = if r + 2 == num_rails {
                outer_len
            } else {
                inner_len
            };

            for k in 0..bridges_per_layer {
                let col = 4 * k + phase;
                let bridge = PhysicalQubitId::new(next_id);
                next_id += 1;

                let top = *rail_maps[r]
                    .get(&col)
                    .expect("heavy-hex top rail attachment column must exist");
                let bottom_offset = col
                    .checked_sub(next_start)
                    .expect("heavy-hex bottom rail attachment column within range");
                debug_assert!(bottom_offset < next_len);
                // Bottom rail qubit ID is assigned deterministically right after this bridge layer
                let bottom = PhysicalQubitId::new(
                    next_id + (bridges_per_layer - 1 - k) as u32 + bottom_offset as u32,
                );
                raw_edges.push((top, bridge));
                raw_edges.push((bridge, bottom));
            }
        }
    }

    let mut graph = CouplingGraph::new(next_id as usize, Directionality::Undirected);
    for (u, v) in raw_edges {
        graph
            .add_edge(u, v)
            .expect("brickwall heavy-hex edge within bounds");
    }
    graph
}

/// Summary of structural graph invariants for a [`CouplingGraph`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TopologyGraphSummary {
    /// Total physical vertices in the coupling graph.
    pub num_qubits: usize,
    /// Number of unique undirected edges `(u, v)` with `u < v`.
    pub undirected_edges: usize,
    /// Whether all qubits belong to a single connected component.
    pub is_connected: bool,
    /// Maximum undirected vertex degree.
    pub max_degree: usize,
    /// Graph diameter (longest shortest path across all pairs), or `None` if disconnected.
    pub diameter: Option<usize>,
    /// Whether the undirected graph is bipartite (2-colorable).
    pub is_bipartite: bool,
}

/// Analyzes structural graph invariants (connectedness, degree, diameter, bipartiteness)
/// on the undirected projection of a [`CouplingGraph`].
pub fn analyze_topology_invariants(coupling: &CouplingGraph) -> TopologyGraphSummary {
    let n = coupling.num_qubits;
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut undirected_edges = 0usize;

    let mut seen_pairs = std::collections::BTreeSet::new();
    for &(u, v) in &coupling.edges {
        let a = u.index();
        let b = v.index();
        if a < n && b < n && a != b {
            let pair = if a < b { (a, b) } else { (b, a) };
            if seen_pairs.insert(pair) {
                undirected_edges += 1;
                adj[pair.0].push(pair.1);
                adj[pair.1].push(pair.0);
            }
        }
    }

    let max_degree = adj.iter().map(Vec::len).max().unwrap_or(0);

    // Check bipartiteness via BFS 2-coloring across all components
    let mut colors: Vec<Option<u8>> = vec![None; n];
    let mut is_bipartite = true;
    for start in 0..n {
        if colors[start].is_some() {
            continue;
        }
        colors[start] = Some(0);
        let mut q = VecDeque::new();
        q.push_back(start);
        while let Some(u) = q.pop_front() {
            let c = colors[u].unwrap();
            for &v in &adj[u] {
                match colors[v] {
                    None => {
                        colors[v] = Some(1 - c);
                        q.push_back(v);
                    }
                    Some(vc) if vc == c => {
                        is_bipartite = false;
                    }
                    Some(_) => {}
                }
            }
        }
    }

    // All-pairs BFS for connectedness and exact diameter
    let mut is_connected = true;
    let mut max_dist = 0usize;
    for src in 0..n {
        let mut dist = vec![None; n];
        dist[src] = Some(0usize);
        let mut q = VecDeque::new();
        q.push_back(src);
        let mut reached = 1usize;
        while let Some(u) = q.pop_front() {
            let d = dist[u].unwrap();
            for &v in &adj[u] {
                if dist[v].is_none() {
                    dist[v] = Some(d + 1);
                    reached += 1;
                    if d + 1 > max_dist {
                        max_dist = d + 1;
                    }
                    q.push_back(v);
                }
            }
        }
        if reached != n {
            is_connected = false;
        }
    }

    TopologyGraphSummary {
        num_qubits: n,
        undirected_edges,
        is_connected,
        max_degree,
        diameter: if is_connected { Some(max_dist) } else { None },
        is_bipartite,
    }
}
