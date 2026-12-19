//! Deterministic gFlow-preserving frontier extraction for graph-like [`ZxGraph`]s
//! (`ADR-0011`, `V4-S04.P107`).
//!
//! Follows Backens–Miller-Bakewell–de Felice–Lobski–van de Wetering frontier extraction:
//! peels gates from the output side into `rev_ops` (`D_old = G · D_new`), tracking exact
//! `scalar_phase`, and reverses `rev_ops` at the end into chronological execution order.
//! Fails closed with [`NonLocalError::ExtractionStuck`] if the frontier stalls or
//! [`NonLocalError::BudgetExceeded`] if `max_steps` is reached.

use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::PI;

use crate::ir::operation::Operation;
use crate::ir::parameter::ParameterExpr;
use crate::ir::wire::QubitId;
use crate::optimizer::nonlocal::{
    normalize_rz_angle_with_phase,
    zx_graph::{pauli_phase_bit, wrap_zx_phase, ZX_PHASE_TOL},
    NonLocalError, ZxEdgeType, ZxGraph, ZxVertexKind,
};

#[inline]
fn gate_0p(name: &str, qubits: Vec<QubitId>) -> Operation {
    Operation::Gate {
        gate_name: name.to_string(),
        qubits,
        parameters: Vec::new(),
    }
}

#[inline]
fn gate_1p(name: &str, qubits: Vec<QubitId>, theta: f64) -> Operation {
    Operation::Gate {
        gate_name: name.to_string(),
        qubits,
        parameters: vec![ParameterExpr::constant(theta)],
    }
}

/// Extracts an executable QCC gate sequence `(ops, global_phase_delta)` from a strictly
/// graph-like [`ZxGraph`] over global `qubits`.
pub fn extract_circuit_from_graph_like(
    input_graph: &ZxGraph,
    qubits: &[QubitId],
    max_steps: usize,
) -> Result<(Vec<Operation>, f64), NonLocalError> {
    if qubits.len() != input_graph.num_qubits {
        return Err(NonLocalError::QubitWidthMismatch {
            expected: input_graph.num_qubits,
            actual: qubits.len(),
        });
    }

    let k = input_graph.num_qubits;
    if k == 0 {
        return Ok((Vec::new(), wrap_zx_phase(input_graph.scalar_phase)));
    }

    let mut g = input_graph.clone();
    g.to_graph_like()?;

    let mut rev_ops: Vec<Operation> = Vec::new();
    let mut scalar_phase = g.scalar_phase;
    let mut frontier: Vec<Option<usize>> = vec![None; k];
    // Maps output local qubit -> input local qubit once its wire completes.
    let mut completed: BTreeMap<usize, usize> = BTreeMap::new();
    let mut used_frontiers: BTreeSet<usize> = BTreeSet::new();

    // Initialize frontier from output boundaries.
    for q in 0..k {
        let out_id = g.outputs[q];
        let (nbr, etype) = g.vertices[out_id]
            .as_ref()
            .and_then(|v| v.neighbors.iter().next().map(|(&n, &e)| (n, e)))
            .ok_or_else(|| NonLocalError::ExtractionStuck {
                reason: format!("output boundary {q} disconnected"),
            })?;

        match g.vertices[nbr].as_ref().map(|v| v.kind) {
            Some(ZxVertexKind::BoundaryInput(in_q)) => {
                // Direct input-to-output wire.
                if etype == ZxEdgeType::Hadamard {
                    rev_ops.push(gate_0p("h", vec![qubits[q]]));
                }
                g.remove_edge(nbr, out_id);
                completed.insert(q, in_q);
            }
            Some(ZxVertexKind::ZSpider { .. }) => {
                // If two output boundaries share the same spider, fail closed cleanly.
                if !used_frontiers.insert(nbr) {
                    return Err(NonLocalError::ExtractionStuck {
                        reason: format!("shared output frontier spider {nbr}"),
                    });
                }
                if etype == ZxEdgeType::Hadamard {
                    rev_ops.push(gate_0p("h", vec![qubits[q]]));
                }
                g.remove_edge(nbr, out_id);
                frontier[q] = Some(nbr);
            }
            _ => {
                return Err(NonLocalError::ExtractionStuck {
                    reason: format!("unexpected output neighbor kind at qubit {q}"),
                });
            }
        }
    }

    let mut steps = 0usize;
    loop {
        // 1. Clean frontier vertex phases and frontier-frontier Hadamard edges.
        for (q, f_opt) in frontier.iter().enumerate() {
            let Some(f) = *f_opt else {
                continue;
            };
            let phase = g.phase(f).unwrap_or(0.0);
            if phase.abs() > ZX_PHASE_TOL {
                if pauli_phase_bit(phase) == Some(1) {
                    // Z(π) = diag(1, -1) = Z gate (zero global phase change).
                    rev_ops.push(gate_0p("z", vec![qubits[q]]));
                } else {
                    // Z(α) = e^{+iα/2} RZ(α).
                    rev_ops.push(gate_1p("rz", vec![qubits[q]], phase));
                    scalar_phase = wrap_zx_phase(scalar_phase + 0.5 * phase);
                }
                g.set_phase(f, 0.0);
            }
        }

        for q1 in 0..k {
            let Some(f1) = frontier[q1] else {
                continue;
            };
            for q2 in (q1 + 1)..k {
                let Some(f2) = frontier[q2] else {
                    continue;
                };
                let edge = g.vertices[f1]
                    .as_ref()
                    .and_then(|v| v.neighbors.get(&f2).copied());
                if edge == Some(ZxEdgeType::Hadamard) {
                    g.remove_edge(f1, f2);
                    rev_ops.push(gate_0p("cz", vec![qubits[q1], qubits[q2]]));
                } else if edge == Some(ZxEdgeType::Simple) {
                    return Err(NonLocalError::ExtractionStuck {
                        reason: format!("unexpected Simple frontier edge ({f1}, {f2})"),
                    });
                }
            }
        }

        // Check if all output wires are finished.
        let active_rows: Vec<(usize, usize)> = frontier
            .iter()
            .enumerate()
            .filter_map(|(q, &f)| f.map(|id| (q, id)))
            .collect();
        if active_rows.is_empty() {
            break;
        }

        if steps >= max_steps {
            return Err(NonLocalError::BudgetExceeded {
                kind: "extract_steps",
                limit: max_steps,
            });
        }
        steps += 1;

        let frontier_set: BTreeSet<usize> = active_rows.iter().map(|&(_, id)| id).collect();

        // 2. Immediately extract any frontier spider with exactly 1 unextracted neighbor.
        let mut progressed = false;
        for &(q, f) in &active_rows {
            let unext: Vec<(usize, ZxEdgeType)> = g.vertices[f]
                .as_ref()
                .unwrap()
                .neighbors
                .iter()
                .filter(|&(&n, _)| !frontier_set.contains(&n) && !g.is_output(n))
                .map(|(&n, &e)| (n, e))
                .collect();

            if unext.is_empty() {
                return Err(NonLocalError::ExtractionStuck {
                    reason: format!(
                        "frontier spider {f} at qubit {q} has zero unextracted neighbors"
                    ),
                });
            }

            if unext.len() == 1 {
                let (nxt, etype) = unext[0];
                if etype == ZxEdgeType::Hadamard {
                    rev_ops.push(gate_0p("h", vec![qubits[q]]));
                }
                g.remove_vertex(f);
                match g.vertices[nxt].as_ref().map(|v| v.kind) {
                    Some(ZxVertexKind::BoundaryInput(in_q)) => {
                        completed.insert(q, in_q);
                        frontier[q] = None;
                    }
                    Some(ZxVertexKind::ZSpider { .. }) => {
                        frontier[q] = Some(nxt);
                    }
                    _ => {
                        return Err(NonLocalError::ExtractionStuck {
                            reason: format!("unexpected unextracted neighbor {nxt}"),
                        });
                    }
                }
                progressed = true;
                break;
            }
        }
        if progressed {
            continue;
        }

        // 3. Ensure all edges from active frontier vertices to unextracted neighbors are Hadamard
        //    (insert a degree-2 Z(0) with two H edges on any Simple edge to a BoundaryInput).
        for &(_, f) in &active_rows {
            let simple_inputs: Vec<usize> = g.vertices[f]
                .as_ref()
                .unwrap()
                .neighbors
                .iter()
                .filter(|&(&n, &e)| {
                    e == ZxEdgeType::Simple
                        && matches!(
                            g.vertices[n].as_ref().map(|v| v.kind),
                            Some(ZxVertexKind::BoundaryInput(_))
                        )
                })
                .map(|(&n, _)| n)
                .collect();
            for inp in simple_inputs {
                g.remove_edge(f, inp);
                let buf = g.add_vertex(ZxVertexKind::ZSpider { phase: 0.0 })?;
                g.add_edge_reducing(inp, buf, ZxEdgeType::Hadamard);
                g.add_edge_reducing(buf, f, ZxEdgeType::Hadamard);
            }
        }

        // 4. Build biadjacency matrix B between active frontier rows and unextracted columns.
        let mut col_set: BTreeSet<usize> = BTreeSet::new();
        for &(_, f) in &active_rows {
            for (&n, &e) in &g.vertices[f].as_ref().unwrap().neighbors {
                if !frontier_set.contains(&n) && !g.is_output(n) {
                    if e != ZxEdgeType::Hadamard {
                        return Err(NonLocalError::ExtractionStuck {
                            reason: format!("non-Hadamard edge ({f}, {n}) during biadjacency step"),
                        });
                    }
                    col_set.insert(n);
                }
            }
        }
        let cols: Vec<usize> = col_set.into_iter().collect();
        let nrows = active_rows.len();
        let ncols = cols.len();
        if ncols == 0 {
            return Err(NonLocalError::ExtractionStuck {
                reason: "empty unextracted neighborhood".to_string(),
            });
        }
        let col_idx: BTreeMap<usize, usize> =
            cols.iter().enumerate().map(|(i, &c)| (c, i)).collect();

        let words_cols = ncols.div_ceil(64);
        let words_rows = nrows.div_ceil(64);
        let mut work: Vec<Vec<u64>> = vec![vec![0u64; words_cols]; nrows];
        let mut track: Vec<Vec<u64>> = vec![vec![0u64; words_rows]; nrows];
        for (ri, &(_, f)) in active_rows.iter().enumerate() {
            track[ri][ri / 64] |= 1u64 << (ri % 64);
            for &n in g.vertices[f].as_ref().unwrap().neighbors.keys() {
                if let Some(&ci) = col_idx.get(&n) {
                    work[ri][ci / 64] |= 1u64 << (ci % 64);
                }
            }
        }

        // Gauss-Jordan row elimination over GF(2), tracking exact row XOR combinations in `track`.
        let mut pivot_row = 0usize;
        for ci in 0..ncols {
            if pivot_row >= nrows {
                break;
            }
            let Some(found) =
                (pivot_row..nrows).find(|&r| ((work[r][ci / 64] >> (ci % 64)) & 1) == 1)
            else {
                continue;
            };
            if found != pivot_row {
                work.swap(pivot_row, found);
                track.swap(pivot_row, found);
            }
            let pw = work[pivot_row].clone();
            let pt = track[pivot_row].clone();
            for r in 0..nrows {
                if r != pivot_row && ((work[r][ci / 64] >> (ci % 64)) & 1) == 1 {
                    for w in 0..words_cols {
                        work[r][w] ^= pw[w];
                    }
                    for w in 0..words_rows {
                        track[r][w] ^= pt[w];
                    }
                }
            }
            pivot_row += 1;
        }

        // Find a reduced row of Hamming weight 1 with the fewest combined source rows (fewest CXs).
        let mut best_combo: Option<(usize, Vec<usize>)> = None;
        for r in 0..nrows {
            let wt: u32 = work[r].iter().map(|w| w.count_ones()).sum();
            if wt == 1 {
                let mut members = Vec::new();
                for (wi, &word) in track[r].iter().enumerate() {
                    let mut bits = word;
                    while bits != 0 {
                        let b = bits.trailing_zeros() as usize;
                        members.push(wi * 64 + b);
                        bits &= bits - 1;
                    }
                }
                if members.is_empty() {
                    continue;
                }
                let take = match &best_combo {
                    None => true,
                    Some((prev_len, _)) => members.len() < *prev_len,
                };
                if take {
                    best_combo = Some((members.len(), members));
                }
            }
        }

        if let Some((_, members)) = best_combo {
            // Apply CX(ctrl=pivot, targ=other) in rev_ops <=> row[pivot] ^= row[other].
            let c_row = members[0];
            let (q_c, f_c) = active_rows[c_row];
            for &t_row in &members[1..] {
                let (q_t, f_t) = active_rows[t_row];
                let nbrs_t: Vec<usize> = g.vertices[f_t]
                    .as_ref()
                    .unwrap()
                    .neighbors
                    .keys()
                    .copied()
                    .filter(|n| !frontier_set.contains(n) && !g.is_output(*n))
                    .collect();
                for u in nbrs_t {
                    g.toggle_hadamard_edge(f_c, u);
                }
                rev_ops.push(gate_0p("cx", vec![qubits[q_c], qubits[q_t]]));
            }
            continue;
        }

        // Fail closed cleanly when frontier cannot find a weight-1 row.
        return Err(NonLocalError::ExtractionStuck {
            reason: "no weight-1 row found in frontier biadjacency matrix".to_string(),
        });
    }

    // 5. Synthesize final input-to-output wire permutation via SWAPs.
    if completed.len() != k {
        return Err(NonLocalError::ExtractionStuck {
            reason: format!("completed {}/{k} wires", completed.len()),
        });
    }
    // `cur_holds[out_q] = in_q` starts as identity `[0, 1, ..., k-1]` and we swap until
    // `cur_holds[out_q] == completed[out_q]`. Emit in reverse into `rev_ops` so that after
    // `rev_ops.reverse()` the swaps execute in exact forward order on the input wires.
    let mut cur_holds: Vec<usize> = (0..k).collect();
    let mut pos_of_in: Vec<usize> = (0..k).collect();
    let mut perm_swaps: Vec<Operation> = Vec::new();
    for out_q in 0..k {
        let want_in = completed[&out_q];
        let at_q = pos_of_in[want_in];
        if at_q != out_q {
            let displaced_in = cur_holds[out_q];
            cur_holds.swap(out_q, at_q);
            pos_of_in[want_in] = out_q;
            pos_of_in[displaced_in] = at_q;
            perm_swaps.push(gate_0p("swap", vec![qubits[out_q], qubits[at_q]]));
        }
    }
    rev_ops.extend(perm_swaps.into_iter().rev());

    // Reverse from output-to-input order into chronological execution order.
    rev_ops.reverse();

    // Lightweight local peephole cleanup (H;H, CZ;CZ, CX;CX, Z;Z, SWAP;SWAP, RZ;RZ).
    let peep_phase = peephole_zx_ops(&mut rev_ops, ZX_PHASE_TOL);
    scalar_phase = wrap_zx_phase(scalar_phase + peep_phase);

    Ok((rev_ops, scalar_phase))
}

impl ZxGraph {
    /// Returns `true` if `v` is an output boundary.
    #[inline]
    pub(crate) fn is_output(&self, v: usize) -> bool {
        matches!(
            self.vertices
                .get(v)
                .and_then(|o| o.as_ref())
                .map(|x| x.kind),
            Some(ZxVertexKind::BoundaryOutput(_))
        )
    }
}

fn peephole_zx_ops(ops: &mut Vec<Operation>, tolerance: f64) -> f64 {
    let mut phase_delta = 0.0_f64;
    let mut i = 0;
    while i < ops.len() {
        let mut changed = false;
        let qi: Vec<QubitId> = ops[i].qubits().to_vec();
        for j in (i + 1)..ops.len() {
            let qj = ops[j].qubits();
            if ops_cancel_exact(&ops[i], &ops[j]) {
                ops.remove(j);
                ops.remove(i);
                i = i.saturating_sub(1);
                changed = true;
                break;
            }
            if qi.len() == 1 && qj.len() == 1 && qi[0] == qj[0] {
                if let (Some(a1), Some(a2)) = (const_rz(&ops[i]), const_rz(&ops[j])) {
                    let (norm_opt, spinor) = normalize_rz_angle_with_phase(a1 + a2, tolerance);
                    phase_delta = wrap_zx_phase(phase_delta + spinor);
                    ops.remove(j);
                    match norm_opt {
                        Some(theta) => {
                            if (theta.abs() - PI).abs() <= tolerance {
                                ops[i] = gate_0p("z", vec![qi[0]]);
                                phase_delta = wrap_zx_phase(
                                    phase_delta + if theta >= 0.0 { -0.5 * PI } else { 0.5 * PI },
                                );
                            } else {
                                ops[i] = gate_1p("rz", vec![qi[0]], theta);
                            }
                        }
                        None => {
                            ops.remove(i);
                            i = i.saturating_sub(1);
                        }
                    }
                    changed = true;
                    break;
                }
            }
            if qi.iter().any(|qa| qj.contains(qa)) {
                break;
            }
        }
        if !changed {
            i += 1;
        }
    }
    phase_delta
}

fn const_rz(op: &Operation) -> Option<f64> {
    if !op.name().eq_ignore_ascii_case("rz") {
        return None;
    }
    let Operation::Gate { parameters, .. } = op else {
        return None;
    };
    if parameters.len() != 1 {
        return None;
    }
    parameters[0].as_constant()
}

fn ops_cancel_exact(a: &Operation, b: &Operation) -> bool {
    let qa = a.qubits();
    let qb = b.qubits();
    let na = a.name();
    let nb = b.name();
    if na == nb {
        match na {
            "h" | "z" | "x" | "cx" => return qa == qb,
            "cz" | "swap" => {
                return qa.len() == 2
                    && qb.len() == 2
                    && ((qa[0] == qb[0] && qa[1] == qb[1]) || (qa[0] == qb[1] && qa[1] == qb[0]));
            }
            _ => {}
        }
    }
    false
}
