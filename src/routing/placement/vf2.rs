//! Pure-safe-Rust bounded VF2 subgraph isomorphism placement (`VF2Layout`).
//!
//! Searches for an exact injective embedding of a circuit's logical two-qubit
//! interaction graph into a hardware target's physical coupling graph so that
//! every two-qubit interaction sits on a physically adjacent pair (`0` SWAPs).
//!
//! # Guarantees
//! - **Deterministic**: Uses only sorted `Vec` / flat-array structures (zero `HashMap`/`HashSet`).
//! - **Bounded**: Enforces strict `call_limit` and `max_trials` budgets plus $O(V + E)$
//!   degree-sequence pre-pruning so unembeddable dense graphs abort in microseconds.
//! - **Isolated 1Q / Idle Qubits**: Logical qubits with zero two-qubit interactions are
//!   assigned deterministically in ascending [`QubitId`] order to the lowest-index unused
//!   physical qubits.
//! - **Directionality**: Supports both undirected coupling (when Stage 4 direction correction
//!   can flip gates) and strict directed-edge compatibility (`strict_direction: true`).

use serde::{Deserialize, Serialize};

use crate::ir::circuit::Circuit;
use crate::ir::operation::Operation;
use crate::ir::wire::QubitId;
use crate::routing::layout_map::Layout;
use crate::routing::placement::distance::TopologyDistances;
use crate::routing::placement::interaction_graph::InteractionGraph;
use crate::routing::placement::strategy::PlacementError;
use crate::target::model::Target;
use crate::target::operation::{PhysicalQubitId, TargetOpId};

/// Default recursive DFS call limit for bounded VF2 subgraph isomorphism search.
pub const DEFAULT_VF2_CALL_LIMIT: usize = 50_000;

/// Default maximum number of valid embeddings collected during multi-match VF2 search.
pub const DEFAULT_VF2_MAX_TRIALS: usize = 64;

/// Configuration for bounded deterministic VF2 subgraph isomorphism search.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Vf2Config {
    /// Maximum recursive DFS search calls permitted before aborting cleanly.
    pub call_limit: usize,
    /// Maximum number of valid embeddings to enumerate (1 for `VF2Layout`, >1 for `VF2PostLayout`).
    pub max_trials: usize,
    /// If `true`, every logical two-qubit edge `(u, v)` must map to a legally directed
    /// physical edge `(p_u, p_v)`. If `false`, undirected adjacency suffices.
    pub strict_direction: bool,
}

impl Default for Vf2Config {
    fn default() -> Self {
        Self {
            call_limit: DEFAULT_VF2_CALL_LIMIT,
            max_trials: DEFAULT_VF2_MAX_TRIALS,
            strict_direction: false,
        }
    }
}

/// Successful VF2 exact subgraph embedding result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vf2MatchResult {
    /// Complete injective logical-to-physical layout covering all `0..num_logical` qubits.
    pub layout: Layout,
    /// `true` when every two-qubit interaction edge maps to a legal target edge (`0` SWAPs).
    pub is_exact: bool,
    /// Recursive DFS calls executed before returning.
    pub calls_used: usize,
    /// `true` if the search budget was exhausted before proving non-embeddability (always `false`
    /// for a single exact match found within budget).
    pub exhausted_limit: bool,
}

/// Outcome of a bounded VF2 subgraph isomorphism query.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Vf2Outcome {
    /// Exact `0`-SWAP embedding found.
    Found(Vf2MatchResult),
    /// Proven unembeddable (via pre-pruning or complete bounded search).
    NotEmbeddable {
        /// Recursive DFS calls executed before concluding non-embeddability.
        calls_used: usize,
    },
    /// Call limit hit before finding an embedding or proving non-embeddability.
    CallLimitReached {
        /// Recursive DFS calls executed when the limit triggered.
        calls_used: usize,
    },
}

/// Outcome of a bounded multi-embedding VF2 search (used by `VF2PostLayout`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vf2MultiMatchResult {
    /// Valid embeddings collected in deterministic search order (each maps active vertex index
    /// `0..num_active` to physical qubit index).
    pub matches: Vec<Vec<usize>>,
    /// Recursive DFS calls executed.
    pub calls_used: usize,
    /// `true` if the search aborted due to hitting `call_limit`.
    pub exhausted_limit: bool,
}

/// Compact pattern graph representing active vertices (those participating in at least one 2Q edge).
#[derive(Clone, Debug)]
pub(crate) struct PatternGraph {
    /// Original vertex IDs indexed by compact active index `0..num_active`.
    pub active_ids: Vec<usize>,
    /// Undirected neighbor lists in compact active index space (sorted ascending).
    pub undir_adj: Vec<Vec<usize>>,
    /// Undirected degrees in compact active index space.
    pub undir_deg: Vec<usize>,
    /// Directed outgoing adjacency (`u -> v`) in compact active index space.
    pub out_adj: Vec<Vec<usize>>,
    /// Directed incoming adjacency (`v -> u`) in compact active index space.
    pub in_adj: Vec<Vec<usize>>,
    /// Total distinct undirected edges.
    pub num_undir_edges: usize,
    /// Deterministic DFS vertex ordering over `0..num_active`.
    pub order: Vec<usize>,
}

/// Compact target graph with flat adjacency matrices for $O(1)$ edge compatibility checks.
#[derive(Clone, Debug)]
pub(crate) struct TargetGraph {
    pub num_qubits: usize,
    /// Undirected neighbor lists sorted in deterministic candidate preference order.
    pub undir_adj: Vec<Vec<usize>>,
    /// Undirected degrees.
    pub undir_deg: Vec<usize>,
    /// Outgoing directed degrees (equals `undir_deg` when undirected).
    pub out_deg: Vec<usize>,
    /// Incoming directed degrees (equals `undir_deg` when undirected).
    pub in_deg: Vec<usize>,
    /// Flat undirected adjacency matrix (`u * n + v`).
    pub undir_mat: Vec<bool>,
    /// Optional flat directed adjacency matrix (`u * n + v` true iff `u -> v` is legal).
    pub dir_mat: Option<Vec<bool>>,
    /// Total distinct undirected edges.
    pub num_undir_edges: usize,
    /// Deterministic ordering of physical root candidates when starting a disconnected component.
    pub candidate_order: Vec<usize>,
}

impl PatternGraph {
    /// Builds a compact pattern graph from total vertex count and directed 2Q edges `(u, v)`.
    pub(crate) fn from_edges(num_total: usize, raw_dir_edges: &[(usize, usize)]) -> Self {
        let mut active_flag = vec![false; num_total];
        for &(u, v) in raw_dir_edges {
            if u != v && u < num_total && v < num_total {
                active_flag[u] = true;
                active_flag[v] = true;
            }
        }

        let mut active_ids = Vec::new();
        let mut orig_to_compact = vec![usize::MAX; num_total];
        for (orig, &is_act) in active_flag.iter().enumerate() {
            if is_act {
                orig_to_compact[orig] = active_ids.len();
                active_ids.push(orig);
            }
        }

        let k = active_ids.len();
        let mut undir_adj = vec![Vec::new(); k];
        let mut out_adj = vec![Vec::new(); k];
        let mut in_adj = vec![Vec::new(); k];

        for &(u_orig, v_orig) in raw_dir_edges {
            if u_orig == v_orig || u_orig >= num_total || v_orig >= num_total {
                continue;
            }
            let u = orig_to_compact[u_orig];
            let v = orig_to_compact[v_orig];
            out_adj[u].push(v);
            in_adj[v].push(u);
            undir_adj[u].push(v);
            undir_adj[v].push(u);
        }

        let mut num_undir_edges = 0usize;
        for u in 0..k {
            out_adj[u].sort_unstable();
            out_adj[u].dedup();
            in_adj[u].sort_unstable();
            in_adj[u].dedup();
            undir_adj[u].sort_unstable();
            undir_adj[u].dedup();
            num_undir_edges += undir_adj[u].len();
        }
        num_undir_edges /= 2;

        let undir_deg: Vec<usize> = undir_adj.iter().map(|nbrs| nbrs.len()).collect();
        let order = compute_pattern_order(&undir_adj, &undir_deg, &active_ids);

        Self {
            active_ids,
            undir_adj,
            undir_deg,
            out_adj,
            in_adj,
            num_undir_edges,
            order,
        }
    }
}

/// Deterministic connected-frontier ordering:
/// picks the unplaced vertex maximizing `(placed_neighbors DESC, degree DESC, original_id ASC)`.
fn compute_pattern_order(
    undir_adj: &[Vec<usize>],
    undir_deg: &[usize],
    active_ids: &[usize],
) -> Vec<usize> {
    let k = undir_adj.len();
    let mut order = Vec::with_capacity(k);
    let mut placed = vec![false; k];
    let mut placed_nbrs = vec![0usize; k];

    for _ in 0..k {
        let mut best = 0usize;
        let mut best_key = (0usize, 0usize, 0usize);
        let mut found = false;

        for u in 0..k {
            if placed[u] {
                continue;
            }
            let key = (placed_nbrs[u], undir_deg[u], usize::MAX - active_ids[u]);
            if !found || key > best_key {
                best = u;
                best_key = key;
                found = true;
            }
        }

        placed[best] = true;
        order.push(best);
        for &nbr in &undir_adj[best] {
            if !placed[nbr] {
                placed_nbrs[nbr] += 1;
            }
        }
    }

    order
}

impl TargetGraph {
    /// Builds a `TargetGraph` from precomputed [`TopologyDistances`] and optional flat directed matrix.
    pub(crate) fn from_distances(
        distances: &TopologyDistances,
        directed_edges: Option<&[bool]>,
    ) -> Self {
        let n = distances.num_qubits();
        let mut undir_adj = vec![Vec::new(); n];
        let mut undir_mat = vec![false; n * n];
        let mut num_undir_edges = 0usize;

        for u in 0..n {
            let p_u = PhysicalQubitId::new(u as u32);
            for &p_v in distances.neighbors(p_u) {
                let v = p_v.index();
                if v < n && u != v {
                    undir_adj[u].push(v);
                    if !undir_mat[u * n + v] {
                        undir_mat[u * n + v] = true;
                        if u < v {
                            num_undir_edges += 1;
                        }
                    }
                }
            }
            undir_adj[u].sort_unstable();
            undir_adj[u].dedup();
        }

        let undir_deg: Vec<usize> = undir_adj.iter().map(|v| v.len()).collect();
        let (dir_mat, out_deg, in_deg) = if let Some(dir) = directed_edges {
            let mut out_d = vec![0usize; n];
            let mut in_d = vec![0usize; n];
            let mut mat = vec![false; n * n];
            if dir.len() == n * n {
                for u in 0..n {
                    for v in 0..n {
                        if u != v && dir[u * n + v] {
                            mat[u * n + v] = true;
                            out_d[u] += 1;
                            in_d[v] += 1;
                        }
                    }
                }
            }
            (Some(mat), out_d, in_d)
        } else {
            (None, undir_deg.clone(), undir_deg.clone())
        };

        let candidate_order: Vec<usize> = (0..n).collect();

        Self {
            num_qubits: n,
            undir_adj,
            undir_deg,
            out_deg,
            in_deg,
            undir_mat,
            dir_mat,
            num_undir_edges,
            candidate_order,
        }
    }

    /// Builds a `TargetGraph` directly from a hardware [`Target`].
    pub(crate) fn from_target(
        target: &Target,
        strict_direction: bool,
        required_2q_ops: &[String],
    ) -> Self {
        let n = target.num_qubits();
        let mut undir_adj = vec![Vec::new(); n];
        let mut undir_mat = vec![false; n * n];
        let mut dir_mat = if strict_direction {
            Some(vec![false; n * n])
        } else {
            None
        };

        let coupling = target.combined_coupling_graph();
        let mut num_undir_edges = 0usize;
        for &(pu, pv) in &coupling.edges {
            let u = pu.index();
            let v = pv.index();
            if u < n && v < n && u != v {
                if !undir_mat[u * n + v] {
                    undir_mat[u * n + v] = true;
                    undir_mat[v * n + u] = true;
                    undir_adj[u].push(v);
                    undir_adj[v].push(u);
                    num_undir_edges += 1;
                }
                if let Some(ref mut dm) = dir_mat {
                    let ok_uv = required_2q_ops
                        .iter()
                        .all(|op| target.is_valid_operand_tuple(op, &[pu, pv]));
                    if ok_uv {
                        dm[u * n + v] = true;
                    }
                    let ok_vu = required_2q_ops
                        .iter()
                        .all(|op| target.is_valid_operand_tuple(op, &[pv, pu]));
                    if ok_vu {
                        dm[v * n + u] = true;
                    }
                }
            }
        }

        for nbrs in &mut undir_adj {
            nbrs.sort_unstable();
            nbrs.dedup();
        }
        let undir_deg: Vec<usize> = undir_adj.iter().map(|v| v.len()).collect();

        let (out_deg, in_deg) = if let Some(ref dm) = dir_mat {
            let mut out_d = vec![0usize; n];
            let mut in_d = vec![0usize; n];
            for u in 0..n {
                for v in 0..n {
                    if u != v && dm[u * n + v] {
                        out_d[u] += 1;
                        in_d[v] += 1;
                    }
                }
            }
            (out_d, in_d)
        } else {
            (undir_deg.clone(), undir_deg.clone())
        };

        let candidate_order: Vec<usize> = (0..n).collect();

        Self {
            num_qubits: n,
            undir_adj,
            undir_deg,
            out_deg,
            in_deg,
            undir_mat,
            dir_mat,
            num_undir_edges,
            candidate_order,
        }
    }
}

/// Searches for a bounded exact subgraph embedding of `interactions` into `distances`
/// (with optional flat `n * n` `directed_edges` compatibility table).
pub fn find_vf2_layout(
    interactions: &InteractionGraph,
    distances: &TopologyDistances,
    directed_edges: Option<&[bool]>,
    config: &Vf2Config,
) -> Result<Vf2Outcome, PlacementError> {
    let num_logical = interactions.num_qubits();
    let num_physical = distances.num_qubits();
    if num_physical == 0 {
        return Err(PlacementError::ZeroPhysicalQubits);
    }
    if num_logical > num_physical {
        return Err(PlacementError::InsufficientCapacity {
            required: num_logical,
            available: num_physical,
        });
    }

    let raw_edges: Vec<(usize, usize)> = interactions
        .edges()
        .keys()
        .map(|&(u, v)| (u.0, v.0))
        .collect();
    let pattern = PatternGraph::from_edges(num_logical, &raw_edges);
    if pattern.active_ids.is_empty() {
        let layout = Layout::identity(num_logical, num_physical)?;
        return Ok(Vf2Outcome::Found(Vf2MatchResult {
            layout,
            is_exact: true,
            calls_used: 0,
            exhausted_limit: false,
        }));
    }

    let dir_opt = if config.strict_direction {
        directed_edges
    } else {
        None
    };
    let target_graph = TargetGraph::from_distances(distances, dir_opt);
    let multi = find_vf2_matches(&pattern, &target_graph, config.call_limit, 1);

    if let Some(active_map) = multi.matches.into_iter().next() {
        let layout = complete_layout_from_active(
            num_logical,
            num_physical,
            &pattern.active_ids,
            &active_map,
        )?;
        Ok(Vf2Outcome::Found(Vf2MatchResult {
            layout,
            is_exact: true,
            calls_used: multi.calls_used,
            exhausted_limit: false,
        }))
    } else if multi.exhausted_limit {
        Ok(Vf2Outcome::CallLimitReached {
            calls_used: multi.calls_used,
        })
    } else {
        Ok(Vf2Outcome::NotEmbeddable {
            calls_used: multi.calls_used,
        })
    }
}

/// Searches for a bounded exact `0`-SWAP embedding of `circuit` onto `target`.
///
/// Performs an $O(E)$ trivial-identity check first and $O(V + E)$ edge-count/degree-sequence
/// pre-pruning before allocating any $n \times n$ adjacency matrix or backtracking.
///
/// When `config.strict_direction` is `true`, every directed two-qubit gate `(u, v)` in
/// `circuit` must map to a physical pair `(p_u, p_v)` accepted by [`Target::is_valid_operand_tuple`].
pub fn find_vf2_layout_for_circuit(
    circuit: &Circuit,
    target: &Target,
    config: &Vf2Config,
) -> Result<Vf2Outcome, PlacementError> {
    let num_logical = circuit.num_qubits();
    let num_physical = target.num_qubits();
    if num_physical == 0 {
        return Err(PlacementError::ZeroPhysicalQubits);
    }
    if num_logical > num_physical {
        return Err(PlacementError::InsufficientCapacity {
            required: num_logical,
            available: num_physical,
        });
    }

    // 1. Fast O(E) trivial identity check: avoid all graph allocation if `q[i] -> p[i]` is already legal.
    if is_identity_zero_swap_on_target(circuit, target, config.strict_direction) {
        let layout = Layout::identity(num_logical, num_physical)?;
        return Ok(Vf2Outcome::Found(Vf2MatchResult {
            layout,
            is_exact: true,
            calls_used: 0,
            exhausted_limit: false,
        }));
    }

    let (raw_edges, gate_names) = collect_circuit_2q_edges(circuit, num_logical);
    let pattern = PatternGraph::from_edges(num_logical, &raw_edges);
    if pattern.active_ids.is_empty() {
        let layout = Layout::identity(num_logical, num_physical)?;
        return Ok(Vf2Outcome::Found(Vf2MatchResult {
            layout,
            is_exact: true,
            calls_used: 0,
            exhausted_limit: false,
        }));
    }

    // 2. Fast O(V + E) structural reject before building the n × n TargetGraph matrix.
    if !target_can_embed_pattern_undir(target, &pattern) {
        return Ok(Vf2Outcome::NotEmbeddable { calls_used: 0 });
    }

    let target_graph = TargetGraph::from_target(target, config.strict_direction, &gate_names);
    let multi = find_vf2_matches(&pattern, &target_graph, config.call_limit, 1);

    if let Some(active_map) = multi.matches.into_iter().next() {
        let layout = complete_layout_from_active(
            num_logical,
            num_physical,
            &pattern.active_ids,
            &active_map,
        )?;
        Ok(Vf2Outcome::Found(Vf2MatchResult {
            layout,
            is_exact: true,
            calls_used: multi.calls_used,
            exhausted_limit: false,
        }))
    } else if multi.exhausted_limit {
        Ok(Vf2Outcome::CallLimitReached {
            calls_used: multi.calls_used,
        })
    } else {
        Ok(Vf2Outcome::NotEmbeddable {
            calls_used: multi.calls_used,
        })
    }
}

/// Fast-path variant reusing precomputed [`TopologyDistances`] for undirected VF2 layout checks
/// (avoids `target.combined_coupling_graph()` and $n \times n$ matrix allocation on unembeddable
/// large circuits such as `127q`/`156q`).
pub(crate) fn find_vf2_layout_for_circuit_with_distances(
    circuit: &Circuit,
    distances: &TopologyDistances,
    config: &Vf2Config,
) -> Result<Vf2Outcome, PlacementError> {
    let num_logical = circuit.num_qubits();
    let num_physical = distances.num_qubits();
    if num_physical == 0 {
        return Err(PlacementError::ZeroPhysicalQubits);
    }
    if num_logical > num_physical {
        return Err(PlacementError::InsufficientCapacity {
            required: num_logical,
            available: num_physical,
        });
    }

    // 1. O(E) trivial identity check against precomputed distances.
    let mut has_multi_qubit = false;
    let mut identity_ok = true;
    for node in circuit.graph.nodes() {
        if let Operation::Gate { qubits, .. } = &node.operation {
            if qubits.len() == 2 {
                let u = qubits[0].0;
                let v = qubits[1].0;
                if u >= num_physical || v >= num_physical {
                    identity_ok = false;
                    break;
                }
                if distances.distance(
                    PhysicalQubitId::new(u as u32),
                    PhysicalQubitId::new(v as u32),
                ) != Some(1)
                {
                    identity_ok = false;
                }
            } else if qubits.len() > 2 {
                has_multi_qubit = true;
                identity_ok = false;
            }
        }
    }
    if identity_ok && !has_multi_qubit {
        let layout = Layout::identity(num_logical, num_physical)?;
        return Ok(Vf2Outcome::Found(Vf2MatchResult {
            layout,
            is_exact: true,
            calls_used: 0,
            exhausted_limit: false,
        }));
    }

    let (raw_edges, _) = collect_circuit_2q_edges(circuit, num_logical);
    let pattern = PatternGraph::from_edges(num_logical, &raw_edges);
    if pattern.active_ids.is_empty() {
        let layout = Layout::identity(num_logical, num_physical)?;
        return Ok(Vf2Outcome::Found(Vf2MatchResult {
            layout,
            is_exact: true,
            calls_used: 0,
            exhausted_limit: false,
        }));
    }

    // 2. O(V + E) fast structural reject using precomputed physical degrees (zero n × n alloc).
    let mut phys_deg = Vec::with_capacity(num_physical);
    let mut phys_deg_sum = 0usize;
    let mut max_phys_deg = 0usize;
    for u in 0..num_physical {
        let d = distances.degree(PhysicalQubitId::new(u as u32));
        phys_deg.push(d);
        phys_deg_sum += d;
        if d > max_phys_deg {
            max_phys_deg = d;
        }
    }
    let num_phys_edges = phys_deg_sum / 2;
    let max_pat_deg = pattern.undir_deg.iter().copied().max().unwrap_or(0);
    if pattern.active_ids.len() > num_physical
        || pattern.num_undir_edges > num_phys_edges
        || max_pat_deg > max_phys_deg
        || !degree_sequence_dominates(&pattern.undir_deg, &phys_deg)
    {
        return Ok(Vf2Outcome::NotEmbeddable { calls_used: 0 });
    }

    let target_graph = TargetGraph::from_distances(distances, None);
    let multi = find_vf2_matches(&pattern, &target_graph, config.call_limit, 1);

    if let Some(active_map) = multi.matches.into_iter().next() {
        let layout = complete_layout_from_active(
            num_logical,
            num_physical,
            &pattern.active_ids,
            &active_map,
        )?;
        Ok(Vf2Outcome::Found(Vf2MatchResult {
            layout,
            is_exact: true,
            calls_used: multi.calls_used,
            exhausted_limit: false,
        }))
    } else if multi.exhausted_limit {
        Ok(Vf2Outcome::CallLimitReached {
            calls_used: multi.calls_used,
        })
    } else {
        Ok(Vf2Outcome::NotEmbeddable {
            calls_used: multi.calls_used,
        })
    }
}

/// Calibration-aware bounded VF2 initial placement for targets carrying non-uniform errors.
///
/// Always checks the identity embedding (when 0-SWAP legal) and evaluates up to
/// `config.max_trials` isomorphic embeddings ordered by lowest average incident 2Q error,
/// selecting the lowest cumulative negative log-fidelity (`2Q + 1Q + readout`).
pub(crate) fn find_best_vf2_layout_for_calibrated_target(
    circuit: &Circuit,
    target: &Target,
    distances: &TopologyDistances,
    config: &Vf2Config,
) -> Result<Vf2Outcome, PlacementError> {
    let num_logical = circuit.num_qubits();
    let num_physical = distances.num_qubits();
    if num_physical == 0 {
        return Err(PlacementError::ZeroPhysicalQubits);
    }
    if num_logical > num_physical {
        return Err(PlacementError::InsufficientCapacity {
            required: num_logical,
            available: num_physical,
        });
    }
    let Some(cal) = &target.calibration else {
        return find_vf2_layout_for_circuit_with_distances(circuit, distances, config);
    };

    let (raw_edges, gate_names_2q) = collect_circuit_2q_edges(circuit, num_logical);
    let pattern = PatternGraph::from_edges(num_logical, &raw_edges);
    if pattern.active_ids.is_empty() {
        // Pure 1Q/measurement circuit: assign highest-noise-weight logical qubits to cleanest physical qubits.
        let has_any_rz_error = cal
            .tuples
            .iter()
            .any(|t| t.operation.as_str() == "rz" && t.calibration.error_estimate.is_some());
        let mut log_weights: Vec<(usize, f64)> = (0..num_logical)
            .map(|q| {
                let mut w = 0.0;
                for node in circuit.graph.nodes() {
                    match &node.operation {
                        Operation::Gate {
                            gate_name, qubits, ..
                        } if qubits.len() == 1 && qubits[0].0 == q => {
                            if !(gate_name.eq_ignore_ascii_case("rz") && !has_any_rz_error) {
                                w += 1.0;
                            }
                        }
                        Operation::Measure { qubit, .. } if qubit.0 == q => {
                            w += 10.0;
                        }
                        _ => {}
                    }
                }
                (q, w)
            })
            .collect();
        log_weights.sort_by(|a, b| {
            b.1.partial_cmp(&a.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.0.cmp(&b.0))
        });

        let mut phys_scores: Vec<(usize, f64)> = (0..num_physical)
            .map(|p| {
                let pid = PhysicalQubitId::new(p as u32);
                let mut cost = 0.0;
                if let Some(ro) = cal.get_qubit(pid).and_then(|q| q.readout_error) {
                    if ro.is_finite() && (0.0..=1.0).contains(&ro) {
                        cost += -(1.0 - ro.clamp(0.0, 1.0 - 1e-12)).ln();
                    }
                }
                for name in ["sx", "x", "rx"] {
                    let op_id = TargetOpId::new(name);
                    if let Some(e) = cal.tuple_error(&op_id, &[pid]) {
                        if e.is_finite() && (0.0..=1.0).contains(&e) {
                            cost += -(1.0 - e.clamp(0.0, 1.0 - 1e-12)).ln();
                            break;
                        }
                    }
                }
                (p, cost)
            })
            .collect();
        phys_scores.sort_by(|a, b| {
            a.1.partial_cmp(&b.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.0.cmp(&b.0))
        });

        let mut layout = Layout::new(num_logical, num_physical);
        for (idx, &(lq, _)) in log_weights.iter().enumerate() {
            layout.assign(QubitId(lq), PhysicalQubitId::new(phys_scores[idx].0 as u32))?;
        }
        layout.validate()?;
        return Ok(Vf2Outcome::Found(Vf2MatchResult {
            layout,
            is_exact: true,
            calls_used: 0,
            exhausted_limit: false,
        }));
    }

    // Fast structural degree-sequence reject before building TargetGraph.
    let mut phys_deg = Vec::with_capacity(num_physical);
    let mut phys_deg_sum = 0usize;
    let mut max_phys_deg = 0usize;
    for u in 0..num_physical {
        let d = distances.degree(PhysicalQubitId::new(u as u32));
        phys_deg.push(d);
        phys_deg_sum += d;
        if d > max_phys_deg {
            max_phys_deg = d;
        }
    }
    let num_phys_edges = phys_deg_sum / 2;
    let max_pat_deg = pattern.undir_deg.iter().copied().max().unwrap_or(0);
    if pattern.active_ids.len() > num_physical
        || pattern.num_undir_edges > num_phys_edges
        || max_pat_deg > max_phys_deg
        || !degree_sequence_dominates(&pattern.undir_deg, &phys_deg)
    {
        return Ok(Vf2Outcome::NotEmbeddable { calls_used: 0 });
    }

    let mut target_graph = TargetGraph::from_distances(distances, None);
    let mut avg_err: Vec<Option<f64>> = vec![None; num_physical];
    for (p, avg_slot) in avg_err.iter_mut().enumerate().take(num_physical) {
        let mut sum = 0.0;
        let mut cnt = 0usize;
        let p_id = PhysicalQubitId::new(p as u32);
        for &nbr in &target_graph.undir_adj[p] {
            let n_id = PhysicalQubitId::new(nbr as u32);
            for op_name in &gate_names_2q {
                let op_id = TargetOpId::new(op_name.as_str());
                if let Some(e) = cal.tuple_error(&op_id, &[p_id, n_id]) {
                    sum += e;
                    cnt += 1;
                }
                if let Some(e) = cal.tuple_error(&op_id, &[n_id, p_id]) {
                    sum += e;
                    cnt += 1;
                }
            }
            // Fallback across any declared 2Q gate if logical gate name (e.g. `cx`) differs from target (`cz`).
            if cnt == 0 {
                for entry in &cal.tuples {
                    if entry.operands.len() == 2
                        && ((entry.operands[0] == p_id && entry.operands[1] == n_id)
                            || (entry.operands[0] == n_id && entry.operands[1] == p_id))
                    {
                        if let Some(e) = entry.calibration.error_estimate {
                            if e.is_finite() && (0.0..=1.0).contains(&e) {
                                sum += e;
                                cnt += 1;
                                break;
                            }
                        }
                    }
                }
            }
        }
        if cnt > 0 {
            *avg_slot = Some(sum / (cnt as f64));
        }
    }
    target_graph
        .candidate_order
        .sort_by(|&a, &b| match (avg_err[a], avg_err[b]) {
            (Some(ea), Some(eb)) => ea
                .partial_cmp(&eb)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.cmp(&b)),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => a.cmp(&b),
        });

    let multi = find_vf2_matches(
        &pattern,
        &target_graph,
        config.call_limit,
        config.max_trials.max(1),
    );

    // Precompute best available 2Q error per undirected physical edge for fast scoring.
    let mut edge_err: std::collections::HashMap<(usize, usize), f64> =
        std::collections::HashMap::new();
    for entry in &cal.tuples {
        if entry.operands.len() == 2 {
            if let Some(e) = entry.calibration.error_estimate {
                if e.is_finite() && (0.0..=1.0).contains(&e) {
                    let a = entry.operands[0].index();
                    let b = entry.operands[1].index();
                    let key = if a < b { (a, b) } else { (b, a) };
                    let slot = edge_err.entry(key).or_insert(e);
                    if e < *slot {
                        *slot = e;
                    }
                }
            }
        }
    }
    let qubit_1q_ro_cost = |p: usize| -> f64 {
        let pid = PhysicalQubitId::new(p as u32);
        let mut cost = 0.0;
        if let Some(ro) = cal.get_qubit(pid).and_then(|q| q.readout_error) {
            if ro.is_finite() && (0.0..=1.0).contains(&ro) {
                cost += -(1.0 - ro.clamp(0.0, 1.0 - 1e-12)).ln();
            }
        }
        for name in ["sx", "x", "rx"] {
            let op_id = TargetOpId::new(name);
            if let Some(e) = cal.tuple_error(&op_id, &[pid]) {
                if e.is_finite() && (0.0..=1.0).contains(&e) {
                    cost += -(1.0 - e.clamp(0.0, 1.0 - 1e-12)).ln();
                    break;
                }
            }
        }
        cost
    };
    let score_active = |active_map: &[usize]| -> f64 {
        let mut log_infid = 0.0;
        let mut q_idx_in_active = vec![usize::MAX; num_logical];
        for (i, &orig_q) in pattern.active_ids.iter().enumerate() {
            q_idx_in_active[orig_q] = i;
            log_infid += qubit_1q_ro_cost(active_map[i]);
        }
        for &(u, v) in &raw_edges {
            let iu = q_idx_in_active[u];
            let iv = q_idx_in_active[v];
            if iu != usize::MAX && iv != usize::MAX {
                let pa = active_map[iu];
                let pb = active_map[iv];
                let key = if pa < pb { (pa, pb) } else { (pb, pa) };
                if let Some(&e) = edge_err.get(&key) {
                    log_infid += -(1.0 - e.clamp(0.0, 1.0 - 1e-12)).ln();
                } else {
                    log_infid += 1.0; // penalize missing edge calibration
                }
            }
        }
        log_infid
    };

    let mut best_map: Option<Vec<usize>> = None;
    let mut best_cost = f64::INFINITY;

    // Evaluate identity embedding as Baseline 0 if it is a valid 0-SWAP embedding.
    let identity_layout = Layout::identity(num_logical, num_physical)?;
    if is_zero_swap_layout(circuit, distances, &identity_layout) {
        let id_active: Vec<usize> = pattern.active_ids.clone();
        best_cost = score_active(&id_active);
        best_map = Some(id_active);
    }

    for active_map in multi.matches {
        let cost = score_active(&active_map);
        if cost + 1e-12 < best_cost {
            best_cost = cost;
            best_map = Some(active_map);
        }
    }

    if let Some(chosen) = best_map {
        let layout =
            complete_layout_from_active(num_logical, num_physical, &pattern.active_ids, &chosen)?;
        Ok(Vf2Outcome::Found(Vf2MatchResult {
            layout,
            is_exact: true,
            calls_used: multi.calls_used,
            exhausted_limit: false,
        }))
    } else if multi.exhausted_limit {
        Ok(Vf2Outcome::CallLimitReached {
            calls_used: multi.calls_used,
        })
    } else {
        Ok(Vf2Outcome::NotEmbeddable {
            calls_used: multi.calls_used,
        })
    }
}

fn is_identity_zero_swap_on_target(
    circuit: &Circuit,
    target: &Target,
    strict_direction: bool,
) -> bool {
    let n_phys = target.num_qubits();
    for node in circuit.graph.nodes() {
        if let Operation::Gate {
            gate_name, qubits, ..
        } = &node.operation
        {
            if qubits.len() == 2 {
                let u = qubits[0].0;
                let v = qubits[1].0;
                if u == v || u >= n_phys || v >= n_phys {
                    return false;
                }
                let pu = PhysicalQubitId::new(u as u32);
                let pv = PhysicalQubitId::new(v as u32);
                let fwd = target.is_valid_operand_tuple(gate_name, &[pu, pv]);
                let ok = if strict_direction {
                    fwd
                } else {
                    fwd || target.is_valid_operand_tuple(gate_name, &[pv, pu])
                };
                if !ok {
                    return false;
                }
            } else if qubits.len() > 2 {
                return false;
            }
        }
    }
    true
}

fn collect_circuit_2q_edges(
    circuit: &Circuit,
    num_logical: usize,
) -> (Vec<(usize, usize)>, Vec<String>) {
    let mut raw_edges = Vec::new();
    let mut gate_names: Vec<String> = Vec::new();
    for node in circuit.graph.nodes() {
        if let Operation::Gate {
            gate_name, qubits, ..
        } = &node.operation
        {
            if qubits.len() == 2 {
                let u = qubits[0].0;
                let v = qubits[1].0;
                if u != v && u < num_logical && v < num_logical {
                    raw_edges.push((u, v));
                    if !gate_names.iter().any(|g| g == gate_name) {
                        gate_names.push(gate_name.clone());
                    }
                }
            } else if qubits.len() > 2 {
                for i in 0..qubits.len() {
                    for j in (i + 1)..qubits.len() {
                        let u = qubits[i].0;
                        let v = qubits[j].0;
                        if u != v && u < num_logical && v < num_logical {
                            raw_edges.push((u, v));
                        }
                    }
                }
            }
        }
    }
    gate_names.sort();
    (raw_edges, gate_names)
}

fn target_can_embed_pattern_undir(target: &Target, pattern: &PatternGraph) -> bool {
    let n = target.num_qubits();
    if pattern.active_ids.len() > n {
        return false;
    }
    let coupling = target.combined_coupling_graph();
    let mut undir_edges: Vec<(usize, usize)> = Vec::with_capacity(coupling.edges.len());
    for &(pu, pv) in &coupling.edges {
        let u = pu.index();
        let v = pv.index();
        if u < n && v < n && u != v {
            undir_edges.push(if u < v { (u, v) } else { (v, u) });
        }
    }
    undir_edges.sort_unstable();
    undir_edges.dedup();
    if pattern.num_undir_edges > undir_edges.len() {
        return false;
    }
    let mut phys_deg = vec![0usize; n];
    for &(u, v) in &undir_edges {
        phys_deg[u] += 1;
        phys_deg[v] += 1;
    }
    let max_pat_deg = pattern.undir_deg.iter().copied().max().unwrap_or(0);
    let max_phys_deg = phys_deg.iter().copied().max().unwrap_or(0);
    max_pat_deg <= max_phys_deg && degree_sequence_dominates(&pattern.undir_deg, &phys_deg)
}

/// Checks whether a candidate `layout` places every two-qubit operation in `circuit`
/// onto physically adjacent qubits according to `distances`.
pub fn is_zero_swap_layout(
    circuit: &Circuit,
    distances: &TopologyDistances,
    layout: &Layout,
) -> bool {
    for node in circuit.graph.nodes() {
        if let Operation::Gate { qubits, .. } = &node.operation {
            if qubits.len() == 2 {
                let p0 = layout.get_physical(qubits[0]);
                let p1 = layout.get_physical(qubits[1]);
                match (p0, p1) {
                    (Some(a), Some(b)) => {
                        if distances.distance(a, b) != Some(1) {
                            return false;
                        }
                    }
                    _ => return false,
                }
            } else if qubits.len() > 2 {
                return false;
            }
        }
    }
    true
}

/// Completes an active-vertex embedding by assigning all isolated/1Q-only logical qubits
/// deterministically in ascending [`QubitId`] order to the lowest-index unused physical qubits.
fn complete_layout_from_active(
    num_logical: usize,
    num_physical: usize,
    active_ids: &[usize],
    active_map: &[usize],
) -> Result<Layout, PlacementError> {
    let mut layout = Layout::new(num_logical, num_physical);
    let mut phys_used = vec![false; num_physical];
    let mut log_assigned = vec![false; num_logical];

    for (&orig_q, &phys_p) in active_ids.iter().zip(active_map.iter()) {
        layout.assign(QubitId(orig_q), PhysicalQubitId::new(phys_p as u32))?;
        phys_used[phys_p] = true;
        log_assigned[orig_q] = true;
    }

    let mut next_free_p = 0usize;
    for (orig_q, &assigned) in log_assigned.iter().enumerate() {
        if assigned {
            continue;
        }
        while next_free_p < num_physical && phys_used[next_free_p] {
            next_free_p += 1;
        }
        layout.assign(QubitId(orig_q), PhysicalQubitId::new(next_free_p as u32))?;
        phys_used[next_free_p] = true;
        next_free_p += 1;
    }

    layout.validate()?;
    Ok(layout)
}

/// Runs bounded deterministic VF2 backtracking collecting up to `max_matches` valid embeddings.
pub(crate) fn find_vf2_matches(
    pattern: &PatternGraph,
    target: &TargetGraph,
    call_limit: usize,
    max_matches: usize,
) -> Vf2MultiMatchResult {
    let k = pattern.active_ids.len();
    let n = target.num_qubits;

    if max_matches == 0 || k == 0 {
        return Vf2MultiMatchResult {
            matches: Vec::new(),
            calls_used: 0,
            exhausted_limit: false,
        };
    }

    // Fast O(V log V + E) necessary-condition pre-pruning (catches K_5 on Heavy-Hex in microseconds).
    if k > n || pattern.num_undir_edges > target.num_undir_edges {
        return Vf2MultiMatchResult {
            matches: Vec::new(),
            calls_used: 0,
            exhausted_limit: false,
        };
    }

    if !degree_sequence_dominates(&pattern.undir_deg, &target.undir_deg) {
        return Vf2MultiMatchResult {
            matches: Vec::new(),
            calls_used: 0,
            exhausted_limit: false,
        };
    }

    if target.dir_mat.is_some() {
        let l_out: Vec<usize> = pattern.out_adj.iter().map(|v| v.len()).collect();
        let l_in: Vec<usize> = pattern.in_adj.iter().map(|v| v.len()).collect();
        if !degree_sequence_dominates(&l_out, &target.out_deg)
            || !degree_sequence_dominates(&l_in, &target.in_deg)
        {
            return Vf2MultiMatchResult {
                matches: Vec::new(),
                calls_used: 0,
                exhausted_limit: false,
            };
        }
    }

    let mut state = Vf2State {
        core_l: vec![usize::MAX; k],
        used_p: vec![false; n],
        calls_used: 0,
        call_limit,
        max_matches,
        exhausted_limit: false,
        matches: Vec::new(),
    };

    vf2_dfs(0, pattern, target, &mut state);

    Vf2MultiMatchResult {
        matches: state.matches,
        calls_used: state.calls_used,
        exhausted_limit: state.exhausted_limit,
    }
}

fn degree_sequence_dominates(pattern_deg: &[usize], target_deg: &[usize]) -> bool {
    if pattern_deg.len() > target_deg.len() {
        return false;
    }
    let mut pd = pattern_deg.to_vec();
    let mut td = target_deg.to_vec();
    pd.sort_unstable_by(|a, b| b.cmp(a));
    td.sort_unstable_by(|a, b| b.cmp(a));
    pd.iter().zip(td.iter()).all(|(&p, &t)| p <= t)
}

struct Vf2State {
    core_l: Vec<usize>,
    used_p: Vec<bool>,
    calls_used: usize,
    call_limit: usize,
    max_matches: usize,
    exhausted_limit: bool,
    matches: Vec<Vec<usize>>,
}

fn vf2_dfs(depth: usize, pattern: &PatternGraph, target: &TargetGraph, state: &mut Vf2State) {
    if state.matches.len() >= state.max_matches {
        return;
    }
    if state.calls_used >= state.call_limit {
        state.exhausted_limit = true;
        return;
    }
    state.calls_used += 1;

    let k = pattern.order.len();
    if depth == k {
        state.matches.push(state.core_l.clone());
        return;
    }

    let u = pattern.order[depth];
    let u_deg = pattern.undir_deg[u];
    let u_out_deg = pattern.out_adj[u].len();
    let u_in_deg = pattern.in_adj[u].len();
    let n = target.num_qubits;

    // Pick the already-mapped neighbor of `u` whose physical image has the smallest degree
    // to minimize candidate branching deterministically.
    let mut anchor_phys: Option<usize> = None;
    let mut best_anchor_deg = usize::MAX;
    for &v in &pattern.undir_adj[u] {
        let pv = state.core_l[v];
        if pv != usize::MAX {
            let deg = target.undir_deg[pv];
            if deg < best_anchor_deg {
                best_anchor_deg = deg;
                anchor_phys = Some(pv);
            }
        }
    }

    let candidates: &[usize] = match anchor_phys {
        Some(pv) => &target.undir_adj[pv],
        None => &target.candidate_order,
    };

    for &p in candidates {
        if state.used_p[p] {
            continue;
        }
        if target.undir_deg[p] < u_deg {
            continue;
        }
        if target.dir_mat.is_some()
            && (target.out_deg[p] < u_out_deg || target.in_deg[p] < u_in_deg)
        {
            continue;
        }

        // Check consistency with all already-mapped neighbors of `u`.
        let mut ok = true;
        if let Some(ref dm) = target.dir_mat {
            for &v in &pattern.out_adj[u] {
                let pv = state.core_l[v];
                if pv != usize::MAX && !dm[p * n + pv] {
                    ok = false;
                    break;
                }
            }
            if ok {
                for &v in &pattern.in_adj[u] {
                    let pv = state.core_l[v];
                    if pv != usize::MAX && !dm[pv * n + p] {
                        ok = false;
                        break;
                    }
                }
            }
        } else {
            for &v in &pattern.undir_adj[u] {
                let pv = state.core_l[v];
                if pv != usize::MAX && !target.undir_mat[p * n + pv] {
                    ok = false;
                    break;
                }
            }
        }
        if !ok {
            continue;
        }

        // 1-step VF2 look-ahead: unmapped neighbors of `p` >= unmapped neighbors of `u`.
        let mut u_unmapped_nbrs = 0usize;
        for &v in &pattern.undir_adj[u] {
            if state.core_l[v] == usize::MAX {
                u_unmapped_nbrs += 1;
            }
        }
        let mut p_unmapped_nbrs = 0usize;
        for &q in &target.undir_adj[p] {
            if !state.used_p[q] {
                p_unmapped_nbrs += 1;
            }
        }
        if p_unmapped_nbrs < u_unmapped_nbrs {
            continue;
        }

        state.core_l[u] = p;
        state.used_p[p] = true;
        vf2_dfs(depth + 1, pattern, target, state);
        state.used_p[p] = false;
        state.core_l[u] = usize::MAX;

        if state.exhausted_limit || state.matches.len() >= state.max_matches {
            return;
        }
    }
}
