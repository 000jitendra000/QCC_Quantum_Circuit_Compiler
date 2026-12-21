//! `VChainClean` linear-`T` / linear-depth `MCX` synthesis using `n - 2` clean ancillas
//! (`ADR-0015`, `V4-S08.P130.T02`).
//!
//! Uses self-adjoint controlled-controlled-`Y` (`CCY` = `emit_rtof`, `4` `T` gates) for the
//! forward compute ladder and its exact inverse for the uncompute ladder, plus one exact
//! `CCX` (`7` `T` gates) on the target:
//! - Total `T`-count: `8n - 9` (`n >= 3`), strictly linear `O(n)`
//! - Exact unitary equivalence `< 1e-12` (zero stray relative phases)
//! - Clean ancillas strictly restored to `|0⟩` (`ADR-0001`).

use qcc::ir::circuit::Circuit;
use qcc::ir::wire::QubitId;

use crate::error::FtqcError;
use crate::mcx::{emit_ccx, emit_rtof};

/// Emits `MCX(controls, target)` using `controls.len() - 2` clean `|0⟩` ancillas.
///
/// Caller guarantees `controls.len() >= 3`, `clean_ancillas.len() == controls.len() - 2`,
/// and all wires are pairwise disjoint.
pub fn emit_vchain_clean(
    circuit: &mut Circuit,
    controls: &[QubitId],
    target: QubitId,
    clean_ancillas: &[QubitId],
    expand_toffoli: bool,
) -> Result<(), FtqcError> {
    let n = controls.len();
    debug_assert!(n >= 3);
    debug_assert_eq!(clean_ancillas.len(), n - 2);

    // Forward compute ladder (`n - 2` self-adjoint CCY / relative-phase Toffolis, 4 T each).
    emit_rtof(circuit, controls[0], controls[1], clean_ancillas[0])?;
    for i in 1..(n - 2) {
        emit_rtof(
            circuit,
            clean_ancillas[i - 1],
            controls[i + 1],
            clean_ancillas[i],
        )?;
    }

    // Exact target flip controlled on `clean_ancillas[n - 3]` and `controls[n - 1]`.
    emit_ccx(
        circuit,
        clean_ancillas[n - 3],
        controls[n - 1],
        target,
        expand_toffoli,
    )?;

    // Reverse uncompute ladder: `emit_rtof` is self-adjoint (CCY^2 = I), restoring every
    // clean ancilla to `|0⟩` and cancelling all phases to `+1` identically.
    for i in (1..(n - 2)).rev() {
        emit_rtof(
            circuit,
            clean_ancillas[i - 1],
            controls[i + 1],
            clean_ancillas[i],
        )?;
    }
    emit_rtof(circuit, controls[0], controls[1], clean_ancillas[0])
}
