//! Interaction-weighted initial placement.
//!
//! Optimizes physical layout by directly prioritizing frequently interacting
//! pairs of logical qubits, anchoring heavy interaction edges across candidate
//! target sites and minimizing total weighted physical routing distance.

use crate::ir::wire::QubitId;
use crate::routing::layout_map::Layout;
use crate::routing::placement::distance::TopologyDistances;
use crate::routing::placement::interaction_graph::InteractionGraph;
use crate::routing::placement::score::PlacementScore;
use crate::routing::placement::strategy::{PlacementError, PlacementResult, PlacementStrategy};
use crate::target::operation::PhysicalQubitId;

/// Interaction-weighted placement directly minimizing weighted physical distance.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WeightedPlacer;

struct PlacementScratch {
    placed: Vec<bool>,
    assigned_p: Vec<bool>,
    logical_affinity: Vec<usize>,
    log_to_phys: Vec<usize>,
    cost_buf: Vec<usize>,
}

impl PlacementScratch {
    fn new(m: usize, n: usize) -> Self {
        Self {
            placed: vec![false; m],
            assigned_p: vec![false; n],
            logical_affinity: vec![0; m],
            log_to_phys: vec![0; m],
            cost_buf: vec![0; n],
        }
    }

    fn reset(&mut self) {
        self.placed.fill(false);
        self.assigned_p.fill(false);
        self.logical_affinity.fill(0);
    }
}

impl WeightedPlacer {
    /// Creates a new `WeightedPlacer`.
    pub fn new() -> Self {
        Self
    }

    /// Computes the interaction-weighted placement by evaluating candidate physical anchor edges
    /// for the heaviest logical interaction edge and greedily growing the layout.
    pub fn place(
        &self,
        interactions: &InteractionGraph,
        distances: &TopologyDistances,
    ) -> Result<PlacementResult, PlacementError> {
        self.place_with_threads(interactions, distances, None)
    }

    /// Computes the interaction-weighted placement using the specified optional thread policy.
    ///
    /// Small devices (`n < 40` or `< 80` candidate anchors) and `threads == Some(1)` run
    /// strictly sequentially. Larger sweeps evaluate candidate anchors in parallel when the
    /// `parallel` feature is enabled while preserving exact `(score, anchor_idx)` tie-breaking.
    pub fn place_with_threads(
        &self,
        interactions: &InteractionGraph,
        distances: &TopologyDistances,
        threads: Option<usize>,
    ) -> Result<PlacementResult, PlacementError> {
        let m = interactions.num_qubits();
        let n = distances.num_qubits();

        if m > n {
            return Err(PlacementError::InsufficientCapacity {
                required: m,
                available: n,
            });
        }

        if m == 0 {
            let layout = Layout::new(0, n);
            let score = PlacementScore::evaluate(&layout, interactions, distances);
            return Ok(PlacementResult {
                layout,
                strategy: PlacementStrategy::Weighted,
                score,
                logical_qubits: 0,
                physical_qubits: n,
            });
        }

        // If no interactions exist at all in the circuit, fall back to sequential physical assignment
        if !interactions.has_interactions() || m == 1 {
            let mut mappings = Vec::with_capacity(m);
            for i in 0..m {
                mappings.push((QubitId(i), PhysicalQubitId::new(i as u32)));
            }
            let layout = Layout::from_mappings(m, n, mappings)?;
            let score = PlacementScore::evaluate(&layout, interactions, distances);
            return Ok(PlacementResult {
                layout,
                strategy: PlacementStrategy::Weighted,
                score,
                logical_qubits: m,
                physical_qubits: n,
            });
        }

        let sorted_edges = interactions.sorted_edges_by_weight_descending();
        let (q_a, q_b) = sorted_edges[0].0;

        // Precompute dense interaction adjacency and flat edge list once.
        let mut adj: Vec<Vec<(usize, usize)>> = vec![Vec::new(); m];
        let mut weighted_deg = vec![0usize; m];
        let mut edges_flat = Vec::with_capacity(interactions.edges().len());
        let mut total_interactions = 0usize;

        for (&(u, v), &w) in interactions.edges() {
            adj[u.0].push((v.0, w));
            adj[v.0].push((u.0, w));
            weighted_deg[u.0] += w;
            weighted_deg[v.0] += w;
            edges_flat.push((u.0, v.0, w));
            total_interactions += w;
        }
        let total_edges = edges_flat.len();

        // Precompute dense distance matrix (disconnected -> penalty) and physical degrees.
        let penalty = distances.disconnected_penalty();
        let raw_dist = distances.raw_distances();
        let mut flat_dist = Vec::with_capacity(n * n);
        let mut flat_is_connected = Vec::with_capacity(n * n);
        for d_opt in raw_dist {
            match d_opt {
                Some(d) => {
                    flat_dist.push(*d);
                    flat_is_connected.push(true);
                }
                None => {
                    flat_dist.push(penalty);
                    flat_is_connected.push(false);
                }
            }
        }

        let mut phys_deg = Vec::with_capacity(n);
        let mut candidate_anchors: Vec<(usize, usize)> = Vec::new();
        for u_idx in 0..n {
            let u = PhysicalQubitId::new(u_idx as u32);
            phys_deg.push(distances.degree(u));
            for &v in distances.neighbors(u) {
                candidate_anchors.push((u_idx, v.index()));
            }
        }

        // If topology has no edges, fallback to first two physical qubits
        if candidate_anchors.is_empty() {
            candidate_anchors.push((0, 1));
        }

        let (best_score, best_log_to_phys) = {
            #[cfg(feature = "parallel")]
            let use_parallel = threads != Some(1) && n >= 40 && candidate_anchors.len() >= 80;
            #[cfg(not(feature = "parallel"))]
            let use_parallel = {
                let _ = threads;
                false
            };

            #[cfg(feature = "parallel")]
            if use_parallel {
                use rayon::prelude::*;
                let best = crate::routing::parallel::run_in_thread_pool(threads, || {
                    candidate_anchors
                        .par_iter()
                        .enumerate()
                        .fold(
                            || {
                                (
                                    None::<(usize, PlacementScore, Vec<usize>)>,
                                    PlacementScratch::new(m, n),
                                )
                            },
                            |(mut best, mut scratch), (anchor_idx, &(p_a, p_b))| {
                                let score = self.place_with_anchor_dense(
                                    &adj,
                                    &weighted_deg,
                                    &edges_flat,
                                    total_interactions,
                                    total_edges,
                                    &flat_dist,
                                    &flat_is_connected,
                                    &phys_deg,
                                    penalty,
                                    m,
                                    n,
                                    (q_a.0, q_b.0),
                                    (p_a, p_b),
                                    &mut scratch,
                                );

                                let take = match &best {
                                    None => true,
                                    Some((best_idx, best_score, _)) => {
                                        (score, anchor_idx) < (*best_score, *best_idx)
                                    }
                                };
                                if take {
                                    let mut layout_vec = best
                                        .map(|(_, _, v)| v)
                                        .unwrap_or_else(|| Vec::with_capacity(m));
                                    layout_vec.clear();
                                    layout_vec.extend_from_slice(&scratch.log_to_phys);
                                    best = Some((anchor_idx, score, layout_vec));
                                }
                                (best, scratch)
                            },
                        )
                        .map(|(best, _)| best)
                        .reduce(
                            || None,
                            |a, b| match (a, b) {
                                (None, x) | (x, None) => x,
                                (Some(la), Some(lb)) => {
                                    if (lb.1, lb.0) < (la.1, la.0) {
                                        Some(lb)
                                    } else {
                                        Some(la)
                                    }
                                }
                            },
                        )
                });
                let (_, score, layout_vec) = best.expect("candidate anchors list was non-empty");
                (score, layout_vec)
            } else {
                self.select_best_anchor_sequential(
                    &candidate_anchors,
                    &adj,
                    &weighted_deg,
                    &edges_flat,
                    total_interactions,
                    total_edges,
                    &flat_dist,
                    &flat_is_connected,
                    &phys_deg,
                    penalty,
                    m,
                    n,
                    (q_a.0, q_b.0),
                )
            }

            #[cfg(not(feature = "parallel"))]
            {
                let _ = use_parallel;
                self.select_best_anchor_sequential(
                    &candidate_anchors,
                    &adj,
                    &weighted_deg,
                    &edges_flat,
                    total_interactions,
                    total_edges,
                    &flat_dist,
                    &flat_is_connected,
                    &phys_deg,
                    penalty,
                    m,
                    n,
                    (q_a.0, q_b.0),
                )
            }
        };

        let mappings: Vec<(QubitId, PhysicalQubitId)> = best_log_to_phys
            .iter()
            .enumerate()
            .map(|(q_idx, &p_idx)| (QubitId(q_idx), PhysicalQubitId::new(p_idx as u32)))
            .collect();
        let layout = Layout::from_mappings(m, n, mappings)?;

        Ok(PlacementResult {
            layout,
            strategy: PlacementStrategy::Weighted,
            score: best_score,
            logical_qubits: m,
            physical_qubits: n,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn select_best_anchor_sequential(
        &self,
        candidate_anchors: &[(usize, usize)],
        adj: &[Vec<(usize, usize)>],
        weighted_deg: &[usize],
        edges_flat: &[(usize, usize, usize)],
        total_interactions: usize,
        total_edges: usize,
        flat_dist: &[usize],
        flat_is_connected: &[bool],
        phys_deg: &[usize],
        penalty: usize,
        m: usize,
        n: usize,
        anchor_q: (usize, usize),
    ) -> (PlacementScore, Vec<usize>) {
        let mut scratch = PlacementScratch::new(m, n);
        let mut best_score: Option<PlacementScore> = None;
        let mut best_log_to_phys: Vec<usize> = Vec::new();

        for &(p_a, p_b) in candidate_anchors {
            let score = self.place_with_anchor_dense(
                adj,
                weighted_deg,
                edges_flat,
                total_interactions,
                total_edges,
                flat_dist,
                flat_is_connected,
                phys_deg,
                penalty,
                m,
                n,
                anchor_q,
                (p_a, p_b),
                &mut scratch,
            );

            let take = match best_score {
                None => true,
                Some(curr) => score < curr,
            };
            if take {
                best_score = Some(score);
                best_log_to_phys.clear();
                best_log_to_phys.extend_from_slice(&scratch.log_to_phys);
            }
        }

        (
            best_score.expect("candidate anchors list was non-empty"),
            best_log_to_phys,
        )
    }

    /// Constructs a placement greedily using dense array structures and incremental affinity,
    /// producing selections bit-for-bit identical to the exact weighted greedy rule.
    #[allow(clippy::too_many_arguments)]
    fn place_with_anchor_dense(
        &self,
        adj: &[Vec<(usize, usize)>],
        weighted_deg: &[usize],
        edges_flat: &[(usize, usize, usize)],
        total_interactions: usize,
        total_edges: usize,
        flat_dist: &[usize],
        flat_is_connected: &[bool],
        phys_deg: &[usize],
        penalty: usize,
        m: usize,
        n: usize,
        anchor_q: (usize, usize),
        anchor_p: (usize, usize),
        scratch: &mut PlacementScratch,
    ) -> PlacementScore {
        scratch.reset();

        let (q_a, q_b) = anchor_q;
        let (p_a, p_b) = anchor_p;

        scratch.placed[q_a] = true;
        scratch.assigned_p[p_a] = true;
        scratch.log_to_phys[q_a] = p_a;
        for &(nbr, w) in &adj[q_a] {
            if !scratch.placed[nbr] {
                scratch.logical_affinity[nbr] += w;
            }
        }

        scratch.placed[q_b] = true;
        scratch.assigned_p[p_b] = true;
        scratch.log_to_phys[q_b] = p_b;
        for &(nbr, w) in &adj[q_b] {
            if !scratch.placed[nbr] {
                scratch.logical_affinity[nbr] += w;
            }
        }

        for _placed_count in 2..m {
            let mut next_q = 0usize;
            let mut best_affinity = (0usize, 0usize, 0usize);
            let mut found_q = false;

            for (q_idx, &w_deg) in weighted_deg.iter().enumerate().take(m) {
                if scratch.placed[q_idx] {
                    continue;
                }
                let score_tuple = (scratch.logical_affinity[q_idx], w_deg, usize::MAX - q_idx);
                if !found_q || score_tuple > best_affinity {
                    best_affinity = score_tuple;
                    next_q = q_idx;
                    found_q = true;
                }
            }

            // Accumulate weighted physical distance cost across already-placed logical neighbors
            // via contiguous row slices (`cost_buf[p] += w * row[p]`).
            scratch.cost_buf.fill(0);
            for &(nbr_q, w) in &adj[next_q] {
                if scratch.placed[nbr_q] {
                    let row_start = scratch.log_to_phys[nbr_q] * n;
                    let row = &flat_dist[row_start..row_start + n];
                    for (dst, &d) in scratch.cost_buf[..n].iter_mut().zip(row.iter()) {
                        *dst += w * d;
                    }
                }
            }

            let mut chosen_p = 0usize;
            let mut best_cost = (0usize, 0usize, 0usize);
            let mut found_p = false;
            for (p_idx, &p_deg) in phys_deg.iter().enumerate().take(n) {
                if scratch.assigned_p[p_idx] {
                    continue;
                }
                let cost_tuple = (scratch.cost_buf[p_idx], usize::MAX - p_deg, p_idx);
                if !found_p || cost_tuple < best_cost {
                    best_cost = cost_tuple;
                    chosen_p = p_idx;
                    found_p = true;
                }
            }

            scratch.placed[next_q] = true;
            scratch.assigned_p[chosen_p] = true;
            scratch.log_to_phys[next_q] = chosen_p;
            for &(nbr, w) in &adj[next_q] {
                if !scratch.placed[nbr] {
                    scratch.logical_affinity[nbr] += w;
                }
            }
        }

        // Evaluate PlacementScore directly from flat arrays without allocating Layout/BTreeMaps.
        let mut disconnected_pairs = 0usize;
        let mut weighted_distance_sum = 0usize;
        let mut unweighted_distance_sum = 0usize;
        let mut max_distance = 0usize;
        let mut direct_edges = 0usize;
        let mut direct_interactions = 0usize;

        for &(q0, q1, weight) in edges_flat {
            let slot = scratch.log_to_phys[q0] * n + scratch.log_to_phys[q1];
            if flat_is_connected[slot] {
                let d = flat_dist[slot];
                weighted_distance_sum += weight * d;
                unweighted_distance_sum += d;
                if d > max_distance {
                    max_distance = d;
                }
                if d == 1 {
                    direct_edges += 1;
                    direct_interactions += weight;
                }
            } else {
                disconnected_pairs += 1;
                weighted_distance_sum += weight * penalty;
                unweighted_distance_sum += penalty;
                if penalty > max_distance {
                    max_distance = penalty;
                }
            }
        }

        PlacementScore {
            disconnected_pairs,
            weighted_distance_sum,
            unweighted_distance_sum,
            max_distance,
            direct_edges,
            direct_interactions,
            total_interactions,
            total_edges,
        }
    }
}
