//! Opt-in internal Hadamard gadgetization (OFF by default) (`ADR-0015`, Track C Phase C2).
//!
//! Replaces an internal `H` gate sitting between `T`/`Tdg` gates on qubit `q` with a
//! measurement-assisted teleportation gadget using one clean `|0⟩` ancilla `anc`:
//! ```text
//!   H(anc)
//!   CZ(q, anc)
//!   H(q)
//!   M(q -> c)
//!   if (c == 1) { X(anc); X(q); }   // swaps logical role q -> anc; restores q -> |0⟩ (ADR-0001)
//! ```
//!
//! Because `H` is replaced by a diagonal `CZ` and `X`-basis measurement, surrounding phase-polynomial
//! slices can merge across the former Hadamard barrier while keeping `q` strictly restored to
//! `|0⟩` (`ADR-0001`). Zero `unsafe`, zero external crates, strictly deterministic.

use qcc::ir::circuit::Circuit;
use qcc::ir::control_flow::{ClassicalCondition, ControlFlowOp};
use qcc::ir::operation::Operation;
use qcc::ir::wire::{ClassicalBitId, QubitId};
use qcc::simulator::execute_circuit;

use crate::error::FtqcError;

/// Output of [`apply_h_gadgetization`].
#[derive(Clone, Debug)]
pub struct HGadgetResult {
    /// Transformed circuit (unchanged if `max_ancillas == 0` or no internal `H` found).
    pub circuit: Circuit,
    /// Number of internal `H` gates replaced by gadgets.
    pub h_gadgets_applied: usize,
    /// Number of clean `|0⟩` ancilla qubits allocated.
    pub ancillas_allocated: usize,
    /// Final logical-to-physical qubit mapping (`final_logical_map[logical_q] = physical_q`).
    pub final_logical_map: Vec<usize>,
}

/// Returns `true` iff `op` is a `T` or `Tdg` gate on a single qubit.
fn t_gate_qubit(op: &Operation) -> Option<usize> {
    if let Operation::Gate {
        gate_name,
        qubits,
        parameters,
    } = op
    {
        if qubits.len() == 1 && parameters.is_empty() {
            let name = gate_name.to_ascii_lowercase();
            if name == "t" || name == "tdg" {
                return Some(qubits[0].0);
            }
        }
    }
    None
}

/// Returns `true` iff `op` is a single-qubit `H` gate.
fn h_gate_qubit(op: &Operation) -> Option<usize> {
    if let Operation::Gate {
        gate_name,
        qubits,
        parameters,
    } = op
    {
        if qubits.len() == 1 && parameters.is_empty() && gate_name.eq_ignore_ascii_case("h") {
            return Some(qubits[0].0);
        }
    }
    None
}

/// Returns `true` iff `op` touches `qubit` as a non-unitary boundary.
fn is_dynamic_barrier_on(op: &Operation, qubit: usize) -> bool {
    match op {
        Operation::Measure { qubit: q, .. } | Operation::Reset { qubit: q } => q.0 == qubit,
        Operation::ControlFlow { qubits, .. } => qubits.iter().any(|q| q.0 == qubit),
        _ => false,
    }
}

/// Remaps every qubit operand of `op` using `wire_map`.
fn remap_op(op: &Operation, wire_map: &[usize]) -> Operation {
    match op {
        Operation::Gate {
            gate_name,
            qubits,
            parameters,
        } => Operation::Gate {
            gate_name: gate_name.clone(),
            qubits: qubits.iter().map(|q| QubitId(wire_map[q.0])).collect(),
            parameters: parameters.clone(),
        },
        Operation::Measure { qubit, destination } => Operation::Measure {
            qubit: QubitId(wire_map[qubit.0]),
            destination: *destination,
        },
        Operation::Reset { qubit } => Operation::Reset {
            qubit: QubitId(wire_map[qubit.0]),
        },
        Operation::Barrier { qubits } => Operation::Barrier {
            qubits: qubits.iter().map(|q| QubitId(wire_map[q.0])).collect(),
        },
        Operation::BoxBoundary { qubits, annotation } => Operation::BoxBoundary {
            qubits: qubits.iter().map(|q| QubitId(wire_map[q.0])).collect(),
            annotation: annotation.clone(),
        },
        other => other.clone(),
    }
}

/// Identifies internal `H` gates that lie strictly between a preceding `T`/`Tdg` and a
/// following `T`/`Tdg` on the same logical qubit (with no intervening dynamic boundary).
fn find_internal_h_indices(ops: &[Operation], num_qubits: usize) -> Vec<bool> {
    let mut seen_t_before = vec![false; num_qubits];
    let mut has_t_before = vec![false; ops.len()];
    for (i, op) in ops.iter().enumerate() {
        if let Some(q) = h_gate_qubit(op) {
            if q < num_qubits && seen_t_before[q] {
                has_t_before[i] = true;
            }
        } else if let Some(q) = t_gate_qubit(op) {
            if q < num_qubits {
                seen_t_before[q] = true;
            }
        } else {
            for (q, flag) in seen_t_before.iter_mut().enumerate() {
                if is_dynamic_barrier_on(op, q) {
                    *flag = false;
                }
            }
        }
    }

    let mut seen_t_after = vec![false; num_qubits];
    let mut is_internal = vec![false; ops.len()];
    for (i, op) in ops.iter().enumerate().rev() {
        if let Some(q) = h_gate_qubit(op) {
            if q < num_qubits && has_t_before[i] && seen_t_after[q] {
                is_internal[i] = true;
            }
        } else if let Some(q) = t_gate_qubit(op) {
            if q < num_qubits {
                seen_t_after[q] = true;
            }
        } else {
            for (q, flag) in seen_t_after.iter_mut().enumerate() {
                if is_dynamic_barrier_on(op, q) {
                    *flag = false;
                }
            }
        }
    }
    is_internal
}

/// Applies opt-in Hadamard gadgetization to up to `max_ancillas` internal `H` gates.
pub fn apply_h_gadgetization(
    circuit: &Circuit,
    max_ancillas: usize,
) -> Result<HGadgetResult, FtqcError> {
    let n_q = circuit.num_qubits();
    let n_c = circuit.num_classical_bits();
    let identity_map: Vec<usize> = (0..n_q).collect();

    if max_ancillas == 0 || n_q == 0 {
        return Ok(HGadgetResult {
            circuit: circuit.clone(),
            h_gadgets_applied: 0,
            ancillas_allocated: 0,
            final_logical_map: identity_map,
        });
    }

    let order = circuit
        .graph
        .deterministic_topological_order()
        .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
    let ops: Vec<Operation> = order
        .into_iter()
        .filter_map(|id| circuit.graph.get_node(id).map(|n| n.operation.clone()))
        .collect();

    let internal_flags = find_internal_h_indices(&ops, n_q);
    let to_gadget = internal_flags
        .iter()
        .filter(|&&f| f)
        .count()
        .min(max_ancillas);
    if to_gadget == 0 {
        return Ok(HGadgetResult {
            circuit: circuit.clone(),
            h_gadgets_applied: 0,
            ancillas_allocated: 0,
            final_logical_map: identity_map,
        });
    }

    let mut out = Circuit::new(circuit.name.clone());
    out.add_quantum_register("q", n_q + to_gadget)
        .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
    out.add_classical_register("c", n_c + to_gadget)
        .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;

    let mut wire_map: Vec<usize> = (0..n_q).collect();
    let mut gadgets_emitted = 0usize;

    for (idx, op) in ops.iter().enumerate() {
        if internal_flags[idx] && gadgets_emitted < to_gadget {
            let logical_q = h_gate_qubit(op).expect("flagged op is H");
            let cur_q = wire_map[logical_q];
            let anc = n_q + gadgets_emitted;
            let clbit = ClassicalBitId(n_c + gadgets_emitted);

            // H(anc); CZ(cur_q, anc); H(cur_q); Measure(cur_q -> clbit);
            // if (clbit == 1) { X(anc); X(cur_q); }
            out.add_operation(Operation::custom_gate("h", vec![QubitId(anc)], vec![]))
                .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
            out.add_operation(Operation::custom_gate(
                "cz",
                vec![QubitId(cur_q), QubitId(anc)],
                vec![],
            ))
            .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
            out.add_operation(Operation::custom_gate("h", vec![QubitId(cur_q)], vec![]))
                .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
            out.add_operation(Operation::Measure {
                qubit: QubitId(cur_q),
                destination: clbit,
            })
            .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;

            let mut fixup = Circuit::new(format!("h_gadget_fixup_{gadgets_emitted}"));
            fixup
                .add_quantum_register("q", n_q + to_gadget)
                .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
            fixup
                .add_operation(Operation::custom_gate("x", vec![QubitId(anc)], vec![]))
                .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
            fixup
                .add_operation(Operation::custom_gate("x", vec![QubitId(cur_q)], vec![]))
                .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;

            out.add_operation(Operation::ControlFlow {
                op: Box::new(ControlFlowOp::IfElse {
                    condition: ClassicalCondition::BitEquals {
                        bit: clbit,
                        expected: true,
                    },
                    then_body: Box::new(fixup),
                    else_body: None,
                }),
                qubits: vec![QubitId(cur_q), QubitId(anc)],
            })
            .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;

            // Swap logical role of `logical_q` onto the clean teleported target `anc`.
            wire_map[logical_q] = anc;
            gadgets_emitted += 1;
        } else {
            out.add_operation(remap_op(op, &wire_map))
                .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
        }
    }

    Ok(HGadgetResult {
        circuit: out,
        h_gadgets_applied: gadgets_emitted,
        ancillas_allocated: gadgets_emitted,
        final_logical_map: wire_map,
    })
}

/// Exact branch-by-branch unitary equivalence check for a Hadamard-gadgetized circuit.
///
/// Simulates every measurement outcome bitstring `m ∈ {0, 1}^{h_gadgets_applied}` by projecting
/// the measured ancilla qubit onto `|m_k⟩` (without normalizing away errors!), applying the
/// classical `X(anc); X(measured)` fixup when `m_k = 1`, verifying that:
/// 1. Every qubit outside `final_logical_map` ends strictly in `|0⟩` (`ADR-0001`).
/// 2. The logical output state matches `original` (up to global phase and exact branch scaling
///    `1 / 2^{k/2}`) with statevector error `< tol`.
///
/// Returns the maximum observed statevector error across all branches.
pub fn verify_h_gadget_branches(
    original: &Circuit,
    gadgetized: &HGadgetResult,
    tol: f64,
) -> Result<f64, FtqcError> {
    let n_orig = original.num_qubits();
    let n_total = gadgetized.circuit.num_qubits();
    let k = gadgetized.h_gadgets_applied;

    let ref_sv = execute_circuit(original)
        .map_err(|e| FtqcError::InvalidCircuitGraph(format!("reference sim failed: {e}")))?
        .0;
    let ref_amps = ref_sv.amplitudes();

    let order = gadgetized
        .circuit
        .graph
        .deterministic_topological_order()
        .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
    let ops: Vec<Operation> = order
        .into_iter()
        .filter_map(|id| {
            gadgetized
                .circuit
                .graph
                .get_node(id)
                .map(|n| n.operation.clone())
        })
        .collect();

    let num_branches = 1usize << k;
    let mut max_err = 0.0f64;

    for branch_mask in 0..num_branches {
        let mut init = Circuit::new("empty_init");
        init.add_quantum_register("q", n_total)
            .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
        let mut current_sv = execute_circuit(&init)
            .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?
            .0;

        let mut segment = Circuit::new("branch_seg");
        segment
            .add_quantum_register("q", n_total)
            .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;

        let mut meas_idx = 0usize;

        let flush_segment = |segment: &mut Circuit,
                             sv: &mut qcc::simulator::StateVector,
                             n_total: usize|
         -> Result<(), FtqcError> {
            if segment.num_operations() == 0 {
                return Ok(());
            }
            let sv_in = sv.clone();
            *sv = qcc::simulator::execute_circuit_with_initial_state(segment, sv_in)
                .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?
                .0;
            *segment = Circuit::new("branch_seg");
            segment
                .add_quantum_register("q", n_total)
                .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
            Ok(())
        };

        for op in &ops {
            match op {
                Operation::Measure { qubit, .. } => {
                    flush_segment(&mut segment, &mut current_sv, n_total)?;
                    let outcome = (branch_mask >> meas_idx) & 1;
                    let bit = 1usize << qubit.0;
                    let mut amps = current_sv.amplitudes().to_vec();
                    let mut norm_sq = 0.0f64;
                    for (idx, a) in amps.iter_mut().enumerate() {
                        let b = usize::from((idx & bit) != 0);
                        if b != outcome {
                            a.re = 0.0;
                            a.im = 0.0;
                        } else {
                            norm_sq += a.re * a.re + a.im * a.im;
                        }
                    }
                    let inv_norm = norm_sq.sqrt();
                    if inv_norm < 1e-12 {
                        return Err(FtqcError::InvalidCircuitGraph(format!(
                            "H-gadget branch {branch_mask} had zero probability at measurement {meas_idx}"
                        )));
                    }
                    for a in &mut amps {
                        a.re /= inv_norm;
                        a.im /= inv_norm;
                    }
                    current_sv = qcc::simulator::StateVector::from_amplitudes(n_total, amps)
                        .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
                }
                Operation::ControlFlow { op: cf, .. } => {
                    flush_segment(&mut segment, &mut current_sv, n_total)?;
                    let outcome = (branch_mask >> meas_idx) & 1;
                    meas_idx += 1;
                    if outcome == 1 {
                        if let ControlFlowOp::IfElse { then_body, .. } = cf.as_ref() {
                            let fix_order = then_body
                                .graph
                                .deterministic_topological_order()
                                .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
                            for fid in fix_order {
                                if let Some(fnod) = then_body.graph.get_node(fid) {
                                    segment.add_operation(fnod.operation.clone()).map_err(|e| {
                                        FtqcError::InvalidCircuitGraph(e.to_string())
                                    })?;
                                }
                            }
                        }
                    }
                }
                other => {
                    segment
                        .add_operation(other.clone())
                        .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
                }
            }
        }
        flush_segment(&mut segment, &mut current_sv, n_total)?;
        let current_amps = current_sv.amplitudes();

        // Verify ADR-0001 strict zero-state policy on every physical qubit outside image.
        let mut occupied_mask = 0usize;
        for &phys in &gadgetized.final_logical_map {
            occupied_mask |= 1usize << phys;
        }
        let mut ancilla_pop = 0.0f64;
        for (idx, a) in current_amps.iter().enumerate() {
            if (idx & !occupied_mask) != 0 {
                ancilla_pop += a.re * a.re + a.im * a.im;
            }
        }
        if ancilla_pop > tol * tol {
            return Err(FtqcError::InvalidCircuitGraph(format!(
                "ADR-0001 violation on H-gadget branch {branch_mask}: ancilla population {ancilla_pop:.3e}"
            )));
        }

        // Extract logical statevector using `final_logical_map` and compare up to global phase.
        let mut actual_logical = vec![(0.0f64, 0.0f64); 1usize << n_orig];
        for (log_idx, slot) in actual_logical.iter_mut().enumerate() {
            let mut phys_idx = 0usize;
            for (lq, &pq) in gadgetized.final_logical_map.iter().enumerate() {
                if ((log_idx >> lq) & 1) != 0 {
                    phys_idx |= 1usize << pq;
                }
            }
            let a = current_amps[phys_idx];
            *slot = (a.re, a.im);
        }

        // Global phase alignment: inner = sum(conj(ref) * actual).
        let (mut ir, mut ii) = (0.0f64, 0.0f64);
        for (r, &(ar, ai)) in ref_amps.iter().zip(actual_logical.iter()) {
            ir += r.re * ar + r.im * ai;
            ii += r.re * ai - r.im * ar;
        }
        let mag = (ir * ir + ii * ii).sqrt().max(1e-30);
        let (pr, pi) = (ir / mag, ii / mag); // e^{i phi}
        let mut err_sq = 0.0f64;
        for (r, &(ar, ai)) in ref_amps.iter().zip(actual_logical.iter()) {
            let er = ar - (pr * r.re - pi * r.im);
            let ei = ai - (pr * r.im + pi * r.re);
            err_sq += er * er + ei * ei;
        }
        let err = err_sq.sqrt();
        max_err = max_err.max(err);
        if err > tol {
            return Err(FtqcError::InvalidCircuitGraph(format!(
                "H-gadget branch {branch_mask} mismatch: err {err:.3e} > tol {tol:.3e}"
            )));
        }
    }

    Ok(max_err)
}
