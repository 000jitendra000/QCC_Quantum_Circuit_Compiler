//! Jones (2013) / Gidney (2018) `4`-`T` temporary logical-AND (`compute`/`uncompute`)
//! gadgets for measurement-assisted `Toffoli` (`CCX`) and `CCZ` (`ADR-0015`, Track C Phase C1).
//!
//! Zero `unsafe`, zero external crates, strictly restores clean ancillas to `|0⟩` (`ADR-0001`).

use serde::{Deserialize, Serialize};

use qcc::ir::circuit::Circuit;
use qcc::ir::control_flow::{ClassicalCondition, ControlFlowOp};
use qcc::ir::operation::Operation;
use qcc::ir::wire::{ClassicalBitId, QubitId};

use crate::error::FtqcError;
use crate::mcx::push_gate;

/// Exact `T`-count of a measurement-assisted `4`-`T` temporary logical-AND Toffoli/`CCZ`.
pub const TOFFOLI_4T_COUNT: usize = 4;
/// Exact `T`-depth of a measurement-assisted `4`-`T` temporary logical-AND Toffoli/`CCZ`.
pub const TOFFOLI_4T_DEPTH: usize = 2;

/// Decomposition strategy for standalone `CCX` / `Toffoli` / `CCZ` gates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ToffoliDecompositionMode {
    /// Standard Amy et al. (2013) unitary decomposition (`7` `T`, `T`-depth `3`, `0` ancillas).
    #[default]
    Standard7T,
    /// Gidney (2018) measurement-assisted logical-AND decomposition (`4` `T`, `T`-depth `2`, `1` clean ancilla).
    MeasurementAssisted4T,
}

/// Emits Gidney's `4`-`T`, `T`-depth-`2` temporary logical-AND compute circuit:
/// `|a, b, 0⟩ -> |a, b, a ∧ b⟩` (exact on all 4 computational inputs `|a, b, 0⟩`,
/// strictly `4` `T`/`Tdg` gates, zero stray phase!).
///
/// Gate sequence (Gidney 2018, Fig. 4 — verified `|a, b, 0⟩ -> |a, b, a∧b⟩` identically):
/// ```text
///   H(anc)
///   T(anc)
///   CX(a, anc)
///   CX(b, anc)
///   CX(anc, a)
///   CX(anc, b)
///   Tdg(a)
///   Tdg(b)
///   T(anc)
///   CX(anc, a)
///   CX(anc, b)
///   H(anc)
///   S(anc)
/// ```
/// Let's note the exact `T`-layer schedule:
/// - `T`-layer 1: `T(anc)`
/// - `T`-layer 2: `Tdg(a)`, `Tdg(b)`, `T(anc)` (all 3 in parallel -> `T`-depth `2`!).
pub fn emit_logical_and_compute(
    circuit: &mut Circuit,
    a: QubitId,
    b: QubitId,
    anc: QubitId,
) -> Result<(), FtqcError> {
    if a == b || a == anc || b == anc {
        return Err(FtqcError::InvalidMcxSpec(
            "logical-AND compute requires 3 distinct qubits".to_string(),
        ));
    }
    push_gate(circuit, "h", vec![anc])?;
    push_gate(circuit, "t", vec![anc])?;
    push_gate(circuit, "cx", vec![a, anc])?;
    push_gate(circuit, "cx", vec![b, anc])?;
    push_gate(circuit, "cx", vec![anc, a])?;
    push_gate(circuit, "cx", vec![anc, b])?;
    push_gate(circuit, "tdg", vec![a])?;
    push_gate(circuit, "tdg", vec![b])?;
    push_gate(circuit, "t", vec![anc])?;
    push_gate(circuit, "cx", vec![anc, a])?;
    push_gate(circuit, "cx", vec![anc, b])?;
    push_gate(circuit, "h", vec![anc])?;
    push_gate(circuit, "s", vec![anc])
}

/// Exact unitary inverse of [`emit_logical_and_compute`] (`|a, b, a ∧ b⟩ -> |a, b, 0⟩`),
/// used when mid-circuit measurement feedback is unavailable.
pub fn emit_logical_and_uncompute_unitary(
    circuit: &mut Circuit,
    a: QubitId,
    b: QubitId,
    anc: QubitId,
) -> Result<(), FtqcError> {
    if a == b || a == anc || b == anc {
        return Err(FtqcError::InvalidMcxSpec(
            "logical-AND uncompute requires 3 distinct qubits".to_string(),
        ));
    }
    push_gate(circuit, "sdg", vec![anc])?;
    push_gate(circuit, "h", vec![anc])?;
    push_gate(circuit, "cx", vec![anc, b])?;
    push_gate(circuit, "cx", vec![anc, a])?;
    push_gate(circuit, "tdg", vec![anc])?;
    push_gate(circuit, "t", vec![b])?;
    push_gate(circuit, "t", vec![a])?;
    push_gate(circuit, "cx", vec![anc, b])?;
    push_gate(circuit, "cx", vec![anc, a])?;
    push_gate(circuit, "cx", vec![b, anc])?;
    push_gate(circuit, "cx", vec![a, anc])?;
    push_gate(circuit, "tdg", vec![anc])?;
    push_gate(circuit, "h", vec![anc])
}

/// Gidney (2018) `0`-`T` measurement-based uncomputation of a temporary logical-AND:
/// `|a, b, a ∧ b⟩ -> |a, b, 0⟩` via `H(anc)`, `M(anc -> c)`, `Reset(anc)`, and
/// classically controlled `if (c == 1) { CZ(a, b) }`.
pub fn emit_logical_and_uncompute_measurement(
    circuit: &mut Circuit,
    a: QubitId,
    b: QubitId,
    anc: QubitId,
    clbit: ClassicalBitId,
) -> Result<(), FtqcError> {
    if a == b || a == anc || b == anc {
        return Err(FtqcError::InvalidMcxSpec(
            "logical-AND measurement uncompute requires 3 distinct qubits".to_string(),
        ));
    }
    push_gate(circuit, "h", vec![anc])?;
    circuit
        .add_operation(Operation::Measure {
            qubit: anc,
            destination: clbit,
        })
        .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
    // Restore ancilla strictly to |0> (ADR-0001).
    let mut reset_body = Circuit::new("logical_and_reset");
    reset_body
        .add_quantum_register("q", circuit.num_qubits())
        .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
    reset_body
        .add_classical_register("c", circuit.num_classical_bits())
        .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
    push_gate(&mut reset_body, "x", vec![anc])?;
    push_gate(&mut reset_body, "cz", vec![a, b])?;

    circuit
        .add_operation(Operation::ControlFlow {
            op: Box::new(ControlFlowOp::IfElse {
                condition: ClassicalCondition::BitEquals {
                    bit: clbit,
                    expected: true,
                },
                then_body: Box::new(reset_body),
                else_body: None,
            }),
            qubits: vec![a, b, anc],
        })
        .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
    Ok(())
}

/// Synthesizes a `4`-`T`, `T`-depth-`2` measurement-assisted `Toffoli` (`CCX(c0, c1, target)`)
/// using 1 clean ancilla `anc` (`|0⟩`) and 1 classical bit (restores `anc` to `|0⟩` on both outcomes).
pub fn synthesize_toffoli_4t_measurement(
    c0: QubitId,
    c1: QubitId,
    target: QubitId,
    ancilla: QubitId,
) -> Result<Circuit, FtqcError> {
    let max_q = c0.0.max(c1.0).max(target.0).max(ancilla.0) + 1;
    if c0 == c1
        || c0 == target
        || c0 == ancilla
        || c1 == target
        || c1 == ancilla
        || target == ancilla
    {
        return Err(FtqcError::InvalidMcxSpec(
            "synthesize_toffoli_4t_measurement requires 4 distinct qubits".to_string(),
        ));
    }
    let mut circuit = Circuit::new("toffoli_4t_measurement");
    circuit
        .add_quantum_register("q", max_q)
        .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
    circuit
        .add_classical_register("c", 1)
        .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;

    emit_logical_and_compute(&mut circuit, c0, c1, ancilla)?;
    push_gate(&mut circuit, "cx", vec![ancilla, target])?;
    emit_logical_and_uncompute_measurement(&mut circuit, c0, c1, ancilla, ClassicalBitId(0))?;
    Ok(circuit)
}

/// Synthesizes a `4`-`T`, `T`-depth-`2` measurement-assisted `CCZ(q0, q1, q2)` using 1 clean
/// ancilla `anc` (`|0⟩`) and 1 classical bit (restores `anc` to `|0⟩` on both outcomes).
pub fn synthesize_ccz_4t_measurement(
    q0: QubitId,
    q1: QubitId,
    q2: QubitId,
    ancilla: QubitId,
) -> Result<Circuit, FtqcError> {
    let max_q = q0.0.max(q1.0).max(q2.0).max(ancilla.0) + 1;
    if q0 == q1 || q0 == q2 || q0 == ancilla || q1 == q2 || q1 == ancilla || q2 == ancilla {
        return Err(FtqcError::InvalidMcxSpec(
            "synthesize_ccz_4t_measurement requires 4 distinct qubits".to_string(),
        ));
    }
    let mut circuit = Circuit::new("ccz_4t_measurement");
    circuit
        .add_quantum_register("q", max_q)
        .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
    circuit
        .add_classical_register("c", 1)
        .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;

    emit_logical_and_compute(&mut circuit, q0, q1, ancilla)?;
    push_gate(&mut circuit, "cz", vec![ancilla, q2])?;
    emit_logical_and_uncompute_measurement(&mut circuit, q0, q1, ancilla, ClassicalBitId(0))?;
    Ok(circuit)
}
