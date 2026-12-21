//! Zero-ancilla `MCX` synthesis via exact Gray-code `MCZ` phase polynomial
//! (`ADR-0015`, `V4-S08.P130.T04`).
//!
//! Uses zero extra ancillas and exact global-phase tracking (`e^{+i pi / 2^n}`).
//! Note: By determinant parity (`det(MCX_n) = -1` vs `det(g) = +1` for all `g in {H,S,T,CX}`
//! on `>= 4` qubits), exact `0`-ancilla `MCX` for `n >= 3` requires `rz(±pi / 2^{n-1})`
//! angles, which are reported transparently by `estimate_ftqc_resources`.

use std::f64::consts::PI;

use qcc::ir::circuit::Circuit;
use qcc::ir::operation::Operation;
use qcc::ir::parameter::ParameterExpr;
use qcc::ir::wire::QubitId;

use crate::error::FtqcError;
use crate::mcx::push_gate;

/// Safety cap preventing accidental exponential circuit allocation in `NoAncilla` mode.
pub const MAX_NO_ANCILLA_CONTROLS: usize = 12;

/// Emits exact `0`-ancilla `MCX(controls, target)` using `H`, `CX`, and `RZ(±pi/2^n)`.
pub fn emit_no_ancilla(
    circuit: &mut Circuit,
    controls: &[QubitId],
    target: QubitId,
) -> Result<(), FtqcError> {
    let n = controls.len();
    if n > MAX_NO_ANCILLA_CONTROLS {
        return Err(FtqcError::InvalidMcxSpec(format!(
            "NoAncilla mode supports at most {MAX_NO_ANCILLA_CONTROLS} controls (got {n}); use an ancilla-assisted mode for linear scaling"
        )));
    }

    let mut qubits = Vec::with_capacity(n + 1);
    qubits.extend_from_slice(controls);
    qubits.push(target);
    let m = qubits.len(); // total qubits including target (m = n + 1 >= 4)

    // MCX = H(target) * MCZ(controls + [target]) * H(target)
    push_gate(circuit, "h", vec![target])?;

    let theta = PI / (1u64 << (m - 1)) as f64;
    let total_masks = 1usize << m;

    // Emit phase polynomial `sum_{mask != 0} (-1)^{popcount(mask)-1} * theta` in parity form.
    // For each mask, accumulate parity onto the highest set qubit using CXs, apply RZ, uncompute.
    for mask in 1..total_masks {
        let sign = if mask.count_ones() % 2 == 1 {
            1.0
        } else {
            -1.0
        };
        let piv_idx = (usize::BITS - 1 - mask.leading_zeros()) as usize;
        let piv = qubits[piv_idx];

        let mut others = Vec::new();
        for (bit, &q) in qubits.iter().enumerate().take(piv_idx) {
            if (mask >> bit) & 1 == 1 {
                others.push(q);
            }
        }
        for &q in &others {
            push_gate(circuit, "cx", vec![q, piv])?;
        }
        circuit
            .add_operation(Operation::custom_gate(
                "rz",
                vec![piv],
                vec![ParameterExpr::constant(sign * theta)],
            ))
            .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
        for &q in others.iter().rev() {
            push_gate(circuit, "cx", vec![q, piv])?;
        }
    }

    push_gate(circuit, "h", vec![target])?;
    // Exact global phase correction: `sum(P(sign*theta)) = e^{+i theta / 2} prod(RZ(sign*theta))`.
    circuit.add_global_phase(ParameterExpr::constant(0.5 * theta));
    Ok(())
}
