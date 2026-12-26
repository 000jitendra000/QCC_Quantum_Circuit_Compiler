//! Zero-ancilla Pauli-rotation `T`-merging for unitary `Clifford+T` circuits
//! (`ADR-0015`, Track C Phase C2).
//!
//! Uses Heisenberg frame extraction ([`extract_pbc`]) to represent a unitary `Clifford+T`
//! circuit as an ordered sequence of `π/8` Pauli rotations `exp(-i * k * (pi/8) * P)`
//! (`k ∈ Z_8`, unsigned `P`) followed by a final Clifford frame.
//!
//! Mutually commuting rotations with identical unsigned Pauli strings `P_i = P_j` are merged
//! modulo `8`:
//! - `k = 0`: cancelled completely (`-2` `T` gates).
//! - `k ∈ {2, 4, 6}`: reduced to a `0`-`T` Clifford rotation pushed rightward through later
//!   Pauli rotations (conjugating any anticommuting terms cleanly).
//! - `k ∈ {1, 3, 5, 7}`: merged into a single `T`/`Tdg`-weight rotation (`-1` `T` gate).
//!
//! Strict monotonicity guard: returns the original circuit untouched if
//! `new_t_count >= old_t_count`. Zero `unsafe`, zero external crates, strictly deterministic.

use qcc::ir::circuit::Circuit;
use qcc::ir::operation::Operation;
use qcc::ir::wire::QubitId;

use crate::error::FtqcError;
use crate::lattice_surgery::pbc::{extract_pbc, PauliAxis, PauliTerm, PbcOp};
use crate::resources::{
    classify_rotation_angle, estimate_ftqc_resources, AngleClass, CLIFFORD_T_ANGLE_TOL,
};

/// Unsigned Pauli string with rotation exponent `k8 ∈ Z_8`, representing
/// `exp(-i * k8 * (pi/8) * ⊗_q paulis[q])`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct PauliRotation {
    pauli: PauliTerm, // always normalized to `sign == false`
    k8: u8,           // in `0..8`
}

impl PauliRotation {
    /// Normalizes a possibly signed `PauliTerm` and exponent `k8` so `pauli.sign == false`.
    fn normalized(mut pauli: PauliTerm, k8: u8) -> Self {
        let mut k = k8 % 8;
        if pauli.sign {
            pauli.sign = false;
            k = (8 - k) % 8;
        }
        Self { pauli, k8: k }
    }

    /// Returns `true` iff this Pauli string is the identity on all qubits.
    fn is_identity(&self) -> bool {
        self.pauli.paulis.iter().all(|&p| p == PauliAxis::I)
    }

    /// Returns `true` iff this rotation commutes with `other` in Pauli algebra.
    fn commutes_with(&self, other: &Self) -> bool {
        self.pauli.commutes_with(&other.pauli)
    }
}

/// Statistics returned by [`pauli_t_merge`].
#[derive(Clone, Debug)]
pub struct PauliTMergeResult {
    /// Optimized circuit (identical to input when no strict `T`-count reduction occurred).
    pub circuit: Circuit,
    /// `T`-count before merging.
    pub t_count_before: usize,
    /// `T`-count after merging.
    pub t_count_after: usize,
    /// Number of pairwise Pauli-rotation merges performed.
    pub merges_performed: usize,
    /// Number of pairs that cancelled completely (`k ≡ 0 mod 8`).
    pub zero_cancellations: usize,
    /// Number of pairs collapsed into `0`-`T` Clifford rotations (`k ∈ {2, 4, 6}`).
    pub clifford_collapses: usize,
    /// `true` iff the merged circuit replaced the input (strict `T`-count decrease).
    pub applied: bool,
}

/// Validates that `circuit` is a static unitary `Clifford+T` circuit supported by `pauli_t_merge`.
fn validate_unitary_clifford_t(circuit: &Circuit) -> Result<(), FtqcError> {
    let order = circuit
        .graph
        .deterministic_topological_order()
        .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;

    for op_id in order {
        let Some(node) = circuit.graph.get_node(op_id) else {
            continue;
        };
        match &node.operation {
            Operation::Gate {
                gate_name,
                qubits,
                parameters,
            } => {
                let name = gate_name.to_ascii_lowercase();
                match (name.as_str(), qubits.len(), parameters.len()) {
                    (
                        "id" | "x" | "y" | "z" | "h" | "s" | "sdg" | "sx" | "sxdg" | "t" | "tdg",
                        1,
                        0,
                    )
                    | ("cx" | "cnot" | "cz" | "cy" | "swap", 2, 0)
                    | ("ccx" | "toffoli" | "ccz", 3, 0) => {}
                    ("rz" | "rx" | "ry" | "p" | "u1", 1, 1) | ("rzz", 2, 1) => {
                        let Some(val) = parameters[0].as_constant() else {
                            return Err(FtqcError::SymbolicParameter {
                                context: format!("pauli_t_merge gate '{name}'"),
                                expr: parameters[0].to_string(),
                            });
                        };
                        if !val.is_finite() {
                            return Err(FtqcError::NonFiniteParameter {
                                context: format!("pauli_t_merge gate '{name}'"),
                                value: val.to_string(),
                            });
                        }
                        if classify_rotation_angle(val, CLIFFORD_T_ANGLE_TOL)
                            == AngleClass::NonCliffordT
                        {
                            return Err(FtqcError::UnsupportedOperation {
                                op: name,
                                reason: format!(
                                    "non-Clifford+T angle {val:.6} rad cannot be merged by pauli_t_merge"
                                ),
                            });
                        }
                    }
                    _ => {
                        return Err(FtqcError::UnsupportedOperation {
                            op: name,
                            reason: format!(
                                "gate arity {}/{} is unsupported by pauli_t_merge",
                                qubits.len(),
                                parameters.len()
                            ),
                        });
                    }
                }
            }
            Operation::Barrier { .. } | Operation::BoxBoundary { .. } => {}
            Operation::Measure { .. } => {
                return Err(FtqcError::UnsupportedOperation {
                    op: "measure".to_string(),
                    reason:
                        "pauli_t_merge requires a unitary Clifford+T circuit without measurements"
                            .to_string(),
                });
            }
            Operation::Reset { .. } => {
                return Err(FtqcError::UnsupportedOperation {
                    op: "reset".to_string(),
                    reason: "pauli_t_merge requires a unitary Clifford+T circuit without resets"
                        .to_string(),
                });
            }
            Operation::Classical { .. } | Operation::ControlFlow { .. } => {
                return Err(FtqcError::UnsupportedOperation {
                    op: "control_flow".to_string(),
                    reason: "pauli_t_merge requires a static unitary Clifford+T circuit"
                        .to_string(),
                });
            }
        }
    }
    Ok(())
}

/// Conjugates a subsequent Pauli rotation `target` when pushing a Clifford rotation
/// `R_P(k_cliff * pi/4)` (`k_cliff ∈ {2, 4, 6}`) rightward past `target`.
///
/// In operator order: `R_Q(θ) · R_P(φ) = R_P(φ) · [R_P(-φ) R_Q(θ) R_P(φ)] = R_P(φ) · R_{Q'}(θ)`.
fn conjugate_by_clifford_rotation(
    target: &mut PauliRotation,
    cliff_pauli: &PauliTerm,
    k_cliff: u8,
) {
    if target.pauli.commutes_with(cliff_pauli) {
        return;
    }
    let conjugated = match k_cliff {
        // R_P(-pi/2) Q R_P(pi/2) = +i P Q
        2 => cliff_pauli.multiply_hermitian(&target.pauli, 1),
        // R_P(-pi) Q R_P(pi) = -Q
        4 => target.pauli.clone().negated(),
        // R_P(+pi/2) Q R_P(-pi/2) = -i P Q
        6 => cliff_pauli.multiply_hermitian(&target.pauli, 3),
        _ => unreachable!("expected even k_cliff in {{2, 4, 6}}, got {k_cliff}"),
    };
    *target = PauliRotation::normalized(conjugated, target.k8);
}

fn emit_gate(circuit: &mut Circuit, gate: &str, qubits: Vec<usize>) -> Result<(), FtqcError> {
    circuit
        .add_operation(Operation::custom_gate(
            gate,
            qubits.into_iter().map(QubitId).collect(),
            vec![],
        ))
        .map(|_| ())
        .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))
}

/// Emits `exp(-i * k8 * (pi/8) * pauli)` (assuming `pauli.sign == false` and `k8 ∈ 1..8`)
/// using minimal basis-change Cliffords, a CNOT parity ladder onto the lowest-depth qubit in
/// `supp` (minimizing serialized `T`-depth), a single-qubit diagonal gate, and the inverse ladder.
fn emit_pauli_rotation(
    circuit: &mut Circuit,
    pauli: &PauliTerm,
    k8: u8,
    qubit_t_depth: &mut [usize],
) -> Result<(), FtqcError> {
    let k = k8 % 8;
    if k == 0 {
        return Ok(());
    }
    let supp = pauli.support();
    if supp.is_empty() {
        return Ok(());
    }

    // Basis-change each qubit in support into the Z basis.
    for &(q, axis) in &supp {
        match axis {
            PauliAxis::X => emit_gate(circuit, "h", vec![q])?,
            PauliAxis::Y => {
                emit_gate(circuit, "sdg", vec![q])?;
                emit_gate(circuit, "h", vec![q])?;
            }
            PauliAxis::Z | PauliAxis::I => {}
        }
    }

    // Pick the support qubit with the lowest current T-depth (tie-break deterministically by last
    // qubit index so single-axis ladders stay canonical when tied).
    let pivot = supp
        .iter()
        .min_by_key(|&&(q, _)| {
            (
                qubit_t_depth.get(q).copied().unwrap_or(0),
                std::cmp::Reverse(q),
            )
        })
        .map(|&(q, _)| q)
        .expect("supp non-empty");

    // Parity ladder onto `pivot`.
    for &(q, _) in &supp {
        if q != pivot {
            emit_gate(circuit, "cx", vec![q, pivot])?;
        }
    }

    // Diagonal Z rotation exp(-i * k * (pi/8) * Z).
    match k {
        1 => emit_gate(circuit, "t", vec![pivot])?,
        2 => emit_gate(circuit, "s", vec![pivot])?,
        3 => {
            emit_gate(circuit, "s", vec![pivot])?;
            emit_gate(circuit, "t", vec![pivot])?;
        }
        4 => emit_gate(circuit, "z", vec![pivot])?,
        5 => {
            emit_gate(circuit, "z", vec![pivot])?;
            emit_gate(circuit, "t", vec![pivot])?;
        }
        6 => emit_gate(circuit, "sdg", vec![pivot])?,
        7 => emit_gate(circuit, "tdg", vec![pivot])?,
        _ => unreachable!(),
    }

    // Update approximate T-depth synchronization across support when emitting a T-weight rotation.
    if k % 2 == 1 {
        let max_d = supp
            .iter()
            .filter_map(|&(q, _)| qubit_t_depth.get(q).copied())
            .max()
            .unwrap_or(0);
        let new_d = max_d + 1;
        for &(q, _) in &supp {
            if let Some(slot) = qubit_t_depth.get_mut(q) {
                *slot = new_d;
            }
        }
    }

    // Uncompute parity ladder.
    for &(q, _) in supp.iter().rev() {
        if q != pivot {
            emit_gate(circuit, "cx", vec![q, pivot])?;
        }
    }

    // Undo basis change.
    for &(q, axis) in &supp {
        match axis {
            PauliAxis::X => emit_gate(circuit, "h", vec![q])?,
            PauliAxis::Y => {
                emit_gate(circuit, "h", vec![q])?;
                emit_gate(circuit, "s", vec![q])?;
            }
            PauliAxis::Z | PauliAxis::I => {}
        }
    }

    Ok(())
}

/// Runs zero-ancilla Pauli-rotation `T`-merging on a unitary `Clifford+T` circuit.
///
/// Preserves exact unitary semantics up to global phase (`< 1e-12`). Never allocates ancillas.
/// Returns the original circuit untouched if `new_t_count >= old_t_count`.
pub fn pauli_t_merge(circuit: &Circuit) -> Result<PauliTMergeResult, FtqcError> {
    validate_unitary_clifford_t(circuit)?;
    let before = estimate_ftqc_resources(circuit)?;
    let t_before = before.t_count;

    if t_before < 2 {
        return Ok(PauliTMergeResult {
            circuit: circuit.clone(),
            t_count_before: t_before,
            t_count_after: t_before,
            merges_performed: 0,
            zero_cancellations: 0,
            clifford_collapses: 0,
            applied: false,
        });
    }

    let pbc = extract_pbc(circuit)?;
    let mut rots: Vec<PauliRotation> = Vec::with_capacity(pbc.ops.len());
    for op in pbc.ops {
        if let PbcOp::MagicRotation { pauli, is_dagger } = op {
            let k8 = if is_dagger { 7 } else { 1 };
            let r = PauliRotation::normalized(pauli, k8);
            if !r.is_identity() && r.k8 != 0 {
                rots.push(r);
            }
        }
    }

    // Trailing Clifford rotations pushed rightward out of `rots`, stored in reverse execution
    // order (so iterating `.iter().rev()` emits them in true execution order).
    let mut trailing_cliffords_rev: Vec<PauliRotation> = Vec::new();
    let mut merges_performed = 0usize;
    let mut zero_cancellations = 0usize;
    let mut clifford_collapses = 0usize;

    // Repeatedly find the first deterministic pair `(i, j)` with `i < j`, identical unsigned
    // Pauli strings, and mutual commutativity with every intervening rotation `m ∈ (i+1)..j`.
    loop {
        let mut merged_pair: Option<(usize, usize)> = None;
        'outer: for i in 0..rots.len() {
            for j in (i + 1)..rots.len() {
                // Can `rots[i]` commute rightward past `rots[j]`?
                // Wait: as soon as `rots[j-1]` anticommutes with `rots[i]`, no later `j` can
                // commute past `rots[j-1]` to meet `rots[i]`.
                if rots[i].pauli.paulis == rots[j].pauli.paulis {
                    merged_pair = Some((i, j));
                    break 'outer;
                }
                if !rots[i].commutes_with(&rots[j]) {
                    break;
                }
            }
        }

        let Some((i, j)) = merged_pair else {
            break;
        };

        let new_k = (rots[i].k8 + rots[j].k8) % 8;
        let merged_pauli = rots[i].pauli.clone();
        rots.remove(j);
        merges_performed += 1;

        match new_k {
            0 => {
                rots.remove(i);
                zero_cancellations += 1;
            }
            2 | 4 | 6 => {
                rots.remove(i);
                // Push this 0-T Clifford rotation rightward through `rots[i..]` so it sits
                // immediately after `rots` and before any previously pushed Cliffords.
                for r in &mut rots[i..] {
                    conjugate_by_clifford_rotation(r, &merged_pauli, new_k);
                }
                trailing_cliffords_rev.push(PauliRotation {
                    pauli: merged_pauli,
                    k8: new_k,
                });
                clifford_collapses += 1;
            }
            1 | 3 | 5 | 7 => {
                rots[i].k8 = new_k;
            }
            _ => unreachable!(),
        }
    }

    // Re-check identity rotations (should never happen for unitary merges, kept defensive).
    rots.retain(|r| !r.is_identity() && r.k8 != 0);

    // Every remaining rotation in `rots` has odd `k8` => exactly 1 `T`/`Tdg` gate each.
    let new_t_count = rots.len();
    if new_t_count >= t_before {
        return Ok(PauliTMergeResult {
            circuit: circuit.clone(),
            t_count_before: t_before,
            t_count_after: t_before,
            merges_performed: 0,
            zero_cancellations: 0,
            clifford_collapses: 0,
            applied: false,
        });
    }

    let mut out = Circuit::new(circuit.name.clone());
    out.add_quantum_register("q", pbc.num_qubits)
        .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
    if circuit.num_classical_bits() > 0 {
        out.add_classical_register("c", circuit.num_classical_bits())
            .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
    }

    let mut qubit_t_depth = vec![0usize; pbc.num_qubits];
    for r in &rots {
        emit_pauli_rotation(&mut out, &r.pauli, r.k8, &mut qubit_t_depth)?;
    }
    for c_rot in trailing_cliffords_rev.iter().rev() {
        emit_pauli_rotation(&mut out, &c_rot.pauli, c_rot.k8, &mut qubit_t_depth)?;
    }
    for fg in &pbc.final_frame_gates {
        emit_gate(&mut out, &fg.gate, fg.qubits.clone())?;
    }

    let after = estimate_ftqc_resources(&out)?;
    if after.t_count >= t_before {
        return Ok(PauliTMergeResult {
            circuit: circuit.clone(),
            t_count_before: t_before,
            t_count_after: t_before,
            merges_performed: 0,
            zero_cancellations: 0,
            clifford_collapses: 0,
            applied: false,
        });
    }

    Ok(PauliTMergeResult {
        circuit: out,
        t_count_before: t_before,
        t_count_after: after.t_count,
        merges_performed,
        zero_cancellations,
        clifford_collapses,
        applied: true,
    })
}
