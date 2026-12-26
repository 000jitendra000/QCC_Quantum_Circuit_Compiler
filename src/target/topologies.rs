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
use crate::target::modular::{
    CoreDescriptor, CoreId, InterCoreLink, InterCoreLinkKind, LinkId, ModularTopology,
};
use crate::target::operation::{PhysicalQubitId, TargetOperationBuilder};
use crate::target::zoned::{
    AodConstraints, SiteCoordinate, ZoneDescriptor, ZoneId, ZoneKind, ZoneRect, ZonedArchitecture,
};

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

/// Constructs a deterministic, uncalibrated multi-core modular [`Target`] (`ADR-0013`).
///
/// Each core forms a connected undirected linear chain over its `compute_per_core + comm_per_core`
/// physical qubits (compute qubits first, communication qubits at the tail) with **zero** direct
/// cross-core native coupling edges. Adjacent cores `(c, c + 1)` are connected in a line by
/// `InterCoreLinkKind::EprPair` links of capacity `link_capacity`. When `num_cores >= 3`, an
/// additional ring link closes `(num_cores - 1, 0)`.
///
/// Native basis: `{rz, sx, cx}` (plus `measure` and `reset`). All durations, latencies, and
/// error estimates remain explicitly `None` (Explicit Unknown Principle).
///
/// # Errors
/// Returns [`TargetError::InvalidModularTopology`] if `num_cores == 0`, `compute_per_core == 0`,
/// `num_cores > 1 && comm_per_core == 0`, or `link_capacity == 0`.
pub fn modular_multi_core_target(
    num_cores: usize,
    compute_per_core: usize,
    comm_per_core: usize,
    link_capacity: usize,
) -> Result<Target, TargetError> {
    if num_cores == 0 {
        return Err(TargetError::InvalidModularTopology {
            reason: "modular_multi_core_target requires num_cores >= 1".to_string(),
        });
    }
    if compute_per_core == 0 {
        return Err(TargetError::InvalidModularTopology {
            reason: "modular_multi_core_target requires compute_per_core >= 1".to_string(),
        });
    }
    if num_cores > 1 && comm_per_core == 0 {
        return Err(TargetError::InvalidModularTopology {
            reason: "modular_multi_core_target requires comm_per_core >= 1 when num_cores > 1"
                .to_string(),
        });
    }
    if num_cores > 1 && link_capacity == 0 {
        return Err(TargetError::InvalidModularTopology {
            reason: "modular_multi_core_target requires link_capacity >= 1 when num_cores > 1"
                .to_string(),
        });
    }

    let per_core = compute_per_core + comm_per_core;
    let total_qubits = num_cores * per_core;
    let mut coupling = CouplingGraph::new(total_qubits, Directionality::Undirected);
    let mut modular = ModularTopology::new();
    let mut comm_ranges: Vec<Vec<PhysicalQubitId>> = Vec::with_capacity(num_cores);

    for c in 0..num_cores {
        let base = c * per_core;
        let compute: Vec<PhysicalQubitId> = (0..compute_per_core)
            .map(|i| PhysicalQubitId::new((base + i) as u32))
            .collect();
        let comm: Vec<PhysicalQubitId> = (0..comm_per_core)
            .map(|i| PhysicalQubitId::new((base + compute_per_core + i) as u32))
            .collect();

        // Linear intra-core coupling chain (strictly isolated from all other cores).
        for offset in 0..per_core.saturating_sub(1) {
            let u = PhysicalQubitId::new((base + offset) as u32);
            let v = PhysicalQubitId::new((base + offset + 1) as u32);
            coupling.add_edge(u, v)?;
        }

        modular.add_core(CoreDescriptor::new(
            CoreId::new(c as u32),
            format!("core_{c}"),
            compute,
            comm.clone(),
        ));
        comm_ranges.push(comm);
    }

    // Line links (0-1, 1-2, ...) plus closing ring link when num_cores >= 3.
    let mut pairs: Vec<(usize, usize)> = (0..num_cores.saturating_sub(1))
        .map(|c| (c, c + 1))
        .collect();
    if num_cores >= 3 {
        pairs.push((num_cores - 1, 0));
    }

    for (link_idx, (a, b)) in pairs.into_iter().enumerate() {
        modular.add_link(InterCoreLink::new(
            LinkId::new(link_idx as u32),
            CoreId::new(a as u32),
            CoreId::new(b as u32),
            comm_ranges[a].iter().copied(),
            comm_ranges[b].iter().copied(),
            InterCoreLinkKind::EprPair,
            link_capacity,
        ));
    }

    modular.validate_coupling_isolation(&coupling)?;

    let mut target =
        build_uncalibrated_basis_target(format!("modular_{num_cores}c_{per_core}q"), &coupling);
    target = target.with_modular_topology(modular);
    target.validate()?;
    Ok(target)
}

/// Constructs a deterministic, uncalibrated 3-zone neutral-atom [`Target`] (`ADR-0013`).
///
/// Partitions `storage_qubits + entangling_qubits + readout_qubits` into three
/// non-overlapping horizontal spatial zones (`Storage`, `Entangling`, `Readout`) with
/// 2D site coordinates spaced `10.0 um` apart and strict non-crossing [`AodConstraints`].
///
/// Native basis: `{rz, sx, cz}` (plus `measure` and `reset`) with all-to-all intra-zone
/// `cz` edges inside `Entangling` only. All durations and errors remain explicitly `None`.
///
/// # Errors
/// Returns [`TargetError::InvalidZonedArchitecture`] if any zone qubit count is zero or
/// `entangling_qubits < 2`.
pub fn zoned_neutral_atom_target(
    storage_qubits: usize,
    entangling_qubits: usize,
    readout_qubits: usize,
) -> Result<Target, TargetError> {
    if storage_qubits == 0 || entangling_qubits < 2 || readout_qubits == 0 {
        return Err(TargetError::InvalidZonedArchitecture {
            reason: format!(
                "zoned_neutral_atom_target requires storage>=1, entangling>=2, readout>=1; got ({storage_qubits}, {entangling_qubits}, {readout_qubits})"
            ),
        });
    }

    let total_qubits = storage_qubits + entangling_qubits + readout_qubits;
    let max_width = storage_qubits.max(entangling_qubits).max(readout_qubits);
    let pitch_um = 10.0_f64;
    let x_max = (max_width as f64) * pitch_um;

    let mut zoned =
        ZonedArchitecture::new().with_aod(AodConstraints::strict_non_crossing(3, max_width));

    let mut next_q = 0u32;
    let storage_sites: Vec<PhysicalQubitId> = (0..storage_qubits)
        .map(|i| {
            let q = PhysicalQubitId::new(next_q);
            next_q += 1;
            zoned.set_site_coordinate(q, SiteCoordinate::new((i as f64 + 0.5) * pitch_um, 5.0));
            q
        })
        .collect();
    let entangling_sites: Vec<PhysicalQubitId> = (0..entangling_qubits)
        .map(|i| {
            let q = PhysicalQubitId::new(next_q);
            next_q += 1;
            zoned.set_site_coordinate(q, SiteCoordinate::new((i as f64 + 0.5) * pitch_um, 25.0));
            q
        })
        .collect();
    let readout_sites: Vec<PhysicalQubitId> = (0..readout_qubits)
        .map(|i| {
            let q = PhysicalQubitId::new(next_q);
            next_q += 1;
            zoned.set_site_coordinate(q, SiteCoordinate::new((i as f64 + 0.5) * pitch_um, 45.0));
            q
        })
        .collect();

    zoned.add_zone(
        ZoneDescriptor::new(
            ZoneId::new(0),
            "storage_0",
            ZoneKind::Storage,
            storage_sites,
        )
        .with_bounds(ZoneRect::new(0.0, 0.0, x_max, 15.0))
        .with_capacity(storage_qubits),
    );
    zoned.add_zone(
        ZoneDescriptor::new(
            ZoneId::new(1),
            "entangling_0",
            ZoneKind::Entangling,
            entangling_sites.clone(),
        )
        .with_bounds(ZoneRect::new(0.0, 15.0, x_max, 35.0))
        .with_capacity(entangling_qubits),
    );
    zoned.add_zone(
        ZoneDescriptor::new(
            ZoneId::new(2),
            "readout_0",
            ZoneKind::Readout,
            readout_sites,
        )
        .with_bounds(ZoneRect::new(0.0, 35.0, x_max, 55.0))
        .with_capacity(readout_qubits),
    );

    // Pairwise CZ connectivity inside the entangling zone (pairs (2k, 2k+1)).
    let mut coupling = CouplingGraph::new(total_qubits, Directionality::Undirected);
    for pair in entangling_sites.chunks_exact(2) {
        coupling.add_edge(pair[0], pair[1])?;
    }

    let mut target = build_uncalibrated_cz_target(format!("zoned_atom_{total_qubits}q"), &coupling);
    target = target.with_zoned_architecture(zoned);
    target.validate()?;
    Ok(target)
}

// ============================================================================
// Multi-Vendor Hardware Target Presets (Phase B1)
// ============================================================================

/// Constructs an uncalibrated target with `{rz, sx, x, rx}` (and `measure`, `reset`) plus the
/// requested two-qubit native entangler gate(s) on `conn`.
fn build_vendor_target(
    name: impl Into<String>,
    num_qubits: usize,
    include_rx: bool,
    two_q_ops: &[(&str, Option<ParameterDomain>)],
    conn: OperationConnectivity,
) -> Result<Target, TargetError> {
    if num_qubits == 0 {
        return Err(TargetError::ZeroQubits);
    }
    let mut builder = TargetBuilder::new(name, num_qubits);
    let conn_1q = OperationConnectivity::all_single_qubits(num_qubits);
    builder = builder
        .add_operation(
            TargetOperationBuilder::new("rz", 1)
                .add_parameter_domain(ParameterDomain::Angle4Pi)
                .connectivity(conn_1q.clone())
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("sx", 1)
                .connectivity(conn_1q.clone())
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("x", 1)
                .connectivity(conn_1q.clone())
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("measure", 1)
                .connectivity(conn_1q.clone())
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("reset", 1)
                .connectivity(conn_1q.clone())
                .build(),
        );
    if include_rx {
        builder = builder.add_operation(
            TargetOperationBuilder::new("rx", 1)
                .add_parameter_domain(ParameterDomain::Angle4Pi)
                .connectivity(conn_1q)
                .build(),
        );
    }
    for (op_name, domain) in two_q_ops {
        let mut op_b = TargetOperationBuilder::new(*op_name, 2).connectivity(conn.clone());
        if let Some(d) = *domain {
            op_b = op_b.add_parameter_domain(d);
        }
        builder = builder.add_operation(op_b.build());
    }
    builder.build()
}

fn undirected_edges_from_coupling(
    coupling: &CouplingGraph,
) -> Vec<(PhysicalQubitId, PhysicalQubitId)> {
    coupling
        .edges
        .iter()
        .filter(|&&(u, v)| u < v)
        .copied()
        .collect()
}

/// Constructs an uncalibrated Google-style 2D Grid [`Target`] with native `{rz, sx, x, rx, cz}`.
pub fn google_grid_cz(rows: usize, cols: usize) -> Result<Target, TargetError> {
    let coupling = grid_coupling(rows, cols)?;
    let n = coupling.num_qubits;
    let edges = undirected_edges_from_coupling(&coupling);
    build_vendor_target(
        format!("google_grid_cz_{rows}x{cols}"),
        n,
        true,
        &[("cz", None)],
        OperationConnectivity::undirected_two_qubit(edges),
    )
}

/// Constructs an uncalibrated Google-style 2D Grid [`Target`] with native `{rz, sx, x, rx, iswap}`.
pub fn google_grid_iswap(rows: usize, cols: usize) -> Result<Target, TargetError> {
    let coupling = grid_coupling(rows, cols)?;
    let n = coupling.num_qubits;
    let edges = undirected_edges_from_coupling(&coupling);
    build_vendor_target(
        format!("google_grid_iswap_{rows}x{cols}"),
        n,
        true,
        &[("iswap", None)],
        OperationConnectivity::undirected_two_qubit(edges),
    )
}

/// Constructs an uncalibrated Trapped-Ion All-to-All [`Target`] with native `{rz, sx, x, rx, rxx}`.
pub fn trapped_ion_rxx(num_qubits: usize) -> Result<Target, TargetError> {
    build_vendor_target(
        format!("trapped_ion_rxx_{num_qubits}q"),
        num_qubits,
        true,
        &[("rxx", Some(ParameterDomain::Angle4Pi))],
        OperationConnectivity::AllToAll,
    )
}

/// Constructs an uncalibrated Trapped-Ion All-to-All [`Target`] with native `{rz, sx, x, rx, rzz}`.
pub fn trapped_ion_rzz(num_qubits: usize) -> Result<Target, TargetError> {
    build_vendor_target(
        format!("trapped_ion_rzz_{num_qubits}q"),
        num_qubits,
        true,
        &[("rzz", Some(ParameterDomain::Angle4Pi))],
        OperationConnectivity::AllToAll,
    )
}

/// Constructs an uncalibrated Neutral-Atom 8-neighbor King's-graph [`Target`] with native
/// `{rz, sx, x, rx, cz}` (horizontal, vertical, and both diagonal edges).
pub fn neutral_atom_kings_grid(rows: usize, cols: usize) -> Result<Target, TargetError> {
    if rows == 0 || cols == 0 {
        return Err(TargetError::ZeroQubits);
    }
    let n = rows.checked_mul(cols).ok_or(TargetError::ZeroQubits)?;
    let mut edges = Vec::new();
    for r in 0..rows {
        for c in 0..cols {
            let u = PhysicalQubitId::new((r * cols + c) as u32);
            if c + 1 < cols {
                edges.push((u, PhysicalQubitId::new((r * cols + c + 1) as u32)));
            }
            if r + 1 < rows {
                edges.push((u, PhysicalQubitId::new(((r + 1) * cols + c) as u32)));
                if c + 1 < cols {
                    edges.push((u, PhysicalQubitId::new(((r + 1) * cols + c + 1) as u32)));
                }
                if c > 0 {
                    edges.push((u, PhysicalQubitId::new(((r + 1) * cols + c - 1) as u32)));
                }
            }
        }
    }
    build_vendor_target(
        format!("neutral_atom_kings_{rows}x{cols}"),
        n,
        true,
        &[("cz", None)],
        OperationConnectivity::undirected_two_qubit(edges),
    )
}

/// Constructs the 27-qubit Falcon-class Heavy-Hex [`Target`] with native `{rz, sx, x, ecr}`.
pub fn heavy_hex_27_ecr() -> Target {
    let coupling = heavy_hex_27_coupling();
    let n = coupling.num_qubits;
    let edges = undirected_edges_from_coupling(&coupling);
    build_vendor_target(
        "heavy_hex_27_ecr",
        n,
        false,
        &[("ecr", None)],
        OperationConnectivity::undirected_two_qubit(edges),
    )
    .expect("heavy_hex_27_ecr preset target must build")
}

/// Constructs the 127-qubit Eagle-class Heavy-Hex [`Target`] with native `{rz, sx, x, ecr}`.
pub fn heavy_hex_127_ecr() -> Target {
    let coupling = heavy_hex_127_coupling();
    let n = coupling.num_qubits;
    let edges = undirected_edges_from_coupling(&coupling);
    build_vendor_target(
        "heavy_hex_127_ecr",
        n,
        false,
        &[("ecr", None)],
        OperationConnectivity::undirected_two_qubit(edges),
    )
    .expect("heavy_hex_127_ecr preset target must build")
}
