//! `kg24`-style linear-`T` / linear-depth `MCX` synthesis for `OneClean`, `TwoClean`,
//! `OneDirty`, and `TwoDirty` modes (`ADR-0015`, `V4-S08.P130.T03`).
//!
//! Built on Barenco Lemma 7.2 (`dirty_vchain`) with paired self-adjoint `emit_rtof` (`4` `T`
//! each) on all internal ladder gates and exact `CCX` (`7` `T` each) on the two target gates:
//! - For `m >= 3` controls and `m - 2` arbitrary dirty qubits: exact unitary `MCX` with
//!   `T`-count `16m - 26` and zero stray phases.
//! - Every clean ancilla returns strictly to `|0⟩` (`ADR-0001`).
//! - Every dirty ancilla returns strictly unchanged to its arbitrary initial state `|ψ⟩`.

use qcc::ir::circuit::Circuit;
use qcc::ir::wire::QubitId;

use crate::error::FtqcError;
use crate::mcx::{emit_ccx, emit_rtof};

/// Exact linear-`T` `MCX(controls, target)` using `controls.len() - 2` arbitrary dirty qubits.
///
/// Handles `controls.len() == 2` (`CCX`) and `controls.len() >= 3` (`4(m - 2)` gates:
/// `2` exact `CCX` on `target` + `4(m - 2) - 2` paired self-adjoint `emit_rtof` gates).
pub fn emit_dirty_vchain(
    circuit: &mut Circuit,
    controls: &[QubitId],
    target: QubitId,
    dirty: &[QubitId],
    expand_toffoli: bool,
) -> Result<(), FtqcError> {
    let m = controls.len();
    debug_assert!(m >= 2);
    if m == 2 {
        return emit_ccx(circuit, controls[0], controls[1], target, expand_toffoli);
    }
    debug_assert!(dirty.len() >= m - 2);
    let d = &dirty[..m - 2];

    // Half-sequence `S`:
    //   1. CCX(controls[m-1], d[m-3], target)            [exact]
    //   2. for i = m-2 down to 2: RTOF(controls[i], d[i-2], d[i-1])
    //   3. RTOF(controls[0], controls[1], d[0])
    //   4. for i = 2 up to m-2:   RTOF(controls[i], d[i-2], d[i-1])
    // Full circuit: S ; S.
    // Every RTOF gate appears in a matched pair seeing identical controls, so all `±i` phases
    // from CCY cancel identically (`Y^2 = I`), while the two exact CCX gates ensure zero phase
    // error even when `dirty` starts in an arbitrary superposition/entangled state.
    for _pass in 0..2 {
        emit_ccx(circuit, controls[m - 1], d[m - 3], target, expand_toffoli)?;
        for i in (2..=(m - 2)).rev() {
            emit_rtof(circuit, controls[i], d[i - 2], d[i - 1])?;
        }
        emit_rtof(circuit, controls[0], controls[1], d[0])?;
        for i in 2..=(m - 2) {
            emit_rtof(circuit, controls[i], d[i - 2], d[i - 1])?;
        }
    }
    Ok(())
}

/// Emits `MCX(controls, target)` using `1` clean ancilla `clean_a` (`|0⟩`), `n >= 3`.
///
/// - For `n == 3`: delegates directly to `VChainClean` (`15` `T`).
/// - For `n >= 4`: splits controls into `left` (`k = (n + 1) / 2`) and `right` (`r = n - k`),
///   computing `clean_a = ∧left`, applying `right + [clean_a] -> target`, and uncomputing
///   `clean_a` back to `|0⟩` (all dirty helper wires come from the opposite half and are
///   restored identically).
pub fn emit_one_clean(
    circuit: &mut Circuit,
    controls: &[QubitId],
    target: QubitId,
    clean_a: QubitId,
    expand_toffoli: bool,
) -> Result<(), FtqcError> {
    let n = controls.len();
    debug_assert!(n >= 3);
    if n == 3 {
        return crate::mcx::vchain::emit_vchain_clean(
            circuit,
            controls,
            target,
            &[clean_a],
            expand_toffoli,
        );
    }

    let k = n.div_ceil(2);
    let left = &controls[..k];
    let right = &controls[k..];

    let mut right_with_a = Vec::with_capacity(right.len() + 1);
    right_with_a.extend_from_slice(right);
    right_with_a.push(clean_a);

    // Note: `dirty_vchain` has `Y^2 = I` self-adjoint phase cancellation only when
    // controls stay unchanged; for `left -> clean_a` we use `emit_dirty_vchain` which is
    // exact unitary (`CCY` pairs cancel completely inside `emit_dirty_vchain`).
    emit_dirty_vchain(circuit, left, clean_a, right, expand_toffoli)?;
    emit_dirty_vchain(circuit, &right_with_a, target, left, expand_toffoli)?;
    emit_dirty_vchain(circuit, left, clean_a, right, expand_toffoli)
}

/// Emits `MCX(controls, target)` using `2` clean ancillas `a0, a1` (`|00⟩`), `n >= 3`.
///
/// - For `n == 3` or `n == 4`: delegates to `VChainClean` (`15` / `23` `T`).
/// - For `n >= 5`: 3-way split `(k1, k2, k3)` with `k1 = (n + 1) / 4`, `k2 = (n + 1) / 4`,
///   `k3 = n - k1 - k2` (ensuring `k1 + k2 >= k3` and `k1 >= 2`, `k2 >= 2` for `n >= 5`),
///   computing `a0 = ∧part1`, `a1 = ∧part2` (using `RTOF` when `len == 2`!), applying
///   `part3 + [a0, a1] -> target`, and uncomputing `a1` and `a0` back to `|00⟩`.
pub fn emit_two_clean(
    circuit: &mut Circuit,
    controls: &[QubitId],
    target: QubitId,
    a0: QubitId,
    a1: QubitId,
    expand_toffoli: bool,
) -> Result<(), FtqcError> {
    let n = controls.len();
    debug_assert!(n >= 3);
    if n == 3 {
        return crate::mcx::vchain::emit_vchain_clean(
            circuit,
            controls,
            target,
            &[a0],
            expand_toffoli,
        );
    }
    if n == 4 {
        return crate::mcx::vchain::emit_vchain_clean(
            circuit,
            controls,
            target,
            &[a0, a1],
            expand_toffoli,
        );
    }

    // Choose balanced 3-way split with `k1 >= 2`, `k2 >= 2`, `k3 >= 1`, `k1 + k2 >= k3`.
    let k1 = (n.div_ceil(4)).max(2);
    let k2 = (n.div_ceil(4)).max(2);
    let (k1, k2) = if k1 + k2 < n - (k1 + k2) {
        let half = n.div_ceil(2);
        (half / 2, half - half / 2)
    } else {
        (k1, k2)
    };
    let k3 = n - k1 - k2;

    let part1 = &controls[..k1];
    let part2 = &controls[k1..k1 + k2];
    let part3 = &controls[k1 + k2..];

    let mut dirty1 = Vec::with_capacity(part2.len() + part3.len());
    dirty1.extend_from_slice(part2);
    dirty1.extend_from_slice(part3);

    let mut dirty2 = Vec::with_capacity(part1.len() + part3.len());
    dirty2.extend_from_slice(part1);
    dirty2.extend_from_slice(part3);

    let mut dirty3 = Vec::with_capacity(part1.len() + part2.len());
    dirty3.extend_from_slice(part1);
    dirty3.extend_from_slice(part2);

    let mut p3_with_anc = Vec::with_capacity(k3 + 2);
    p3_with_anc.extend_from_slice(part3);
    p3_with_anc.push(a0);
    p3_with_anc.push(a1);

    // Compute `a0 = ∧part1` and `a1 = ∧part2`.
    // For size-2 parts, `emit_rtof` (`4` `T`) is self-adjoint (`CCY^2 = I`) and cancels
    // identically upon uncomputation!
    if part1.len() == 2 {
        emit_rtof(circuit, part1[0], part1[1], a0)?;
    } else {
        emit_dirty_vchain(circuit, part1, a0, &dirty1, expand_toffoli)?;
    }
    if part2.len() == 2 {
        emit_rtof(circuit, part2[0], part2[1], a1)?;
    } else {
        emit_dirty_vchain(circuit, part2, a1, &dirty2, expand_toffoli)?;
    }

    // Target flip controlled on `part3`, `a0`, and `a1`.
    emit_dirty_vchain(circuit, &p3_with_anc, target, &dirty3, expand_toffoli)?;

    // Uncompute `a1` and `a0` back to `|00⟩`.
    if part2.len() == 2 {
        emit_rtof(circuit, part2[0], part2[1], a1)?;
    } else {
        emit_dirty_vchain(circuit, part2, a1, &dirty2, expand_toffoli)?;
    }
    if part1.len() == 2 {
        emit_rtof(circuit, part1[0], part1[1], a0)?;
    } else {
        emit_dirty_vchain(circuit, part1, a0, &dirty1, expand_toffoli)?;
    }
    Ok(())
}

/// Emits `MCX(controls, target)` using `1` dirty ancilla `d0` (arbitrary `|ψ⟩`), `n >= 3`.
///
/// - For `n == 3`: direct `emit_dirty_vchain` (`22` `T`).
/// - For `n >= 4`: Barenco toggle detection `A; B; A; B` with exact unitary `dirty_vchain`,
///   guaranteeing `d0` and all control helper qubits return strictly unchanged.
pub fn emit_one_dirty(
    circuit: &mut Circuit,
    controls: &[QubitId],
    target: QubitId,
    d0: QubitId,
    expand_toffoli: bool,
) -> Result<(), FtqcError> {
    let n = controls.len();
    debug_assert!(n >= 3);
    if n == 3 {
        return emit_dirty_vchain(circuit, controls, target, &[d0], expand_toffoli);
    }

    let k = n.div_ceil(2);
    let left = &controls[..k];
    let right = &controls[k..];

    let mut right_with_d0 = Vec::with_capacity(right.len() + 1);
    right_with_d0.extend_from_slice(right);
    right_with_d0.push(d0);

    for _pass in 0..2 {
        emit_dirty_vchain(circuit, &right_with_d0, target, left, expand_toffoli)?;
        emit_dirty_vchain(circuit, left, d0, right, expand_toffoli)?;
    }
    Ok(())
}

/// Emits `MCX(controls, target)` using `2` dirty ancillas `d0, d1` (arbitrary `|ψ⟩`), `n >= 3`.
///
/// - For `n == 3` or `n == 4`: direct `emit_dirty_vchain` (`22` / `38` `T`, zero toggle cost).
/// - For `n >= 5`: Barenco toggle detection on `d0` with `d1` extending the dirty helper pool
///   of both halves so splits remain balanced and strictly linear `O(n)`.
pub fn emit_two_dirty(
    circuit: &mut Circuit,
    controls: &[QubitId],
    target: QubitId,
    d0: QubitId,
    d1: QubitId,
    expand_toffoli: bool,
) -> Result<(), FtqcError> {
    let n = controls.len();
    debug_assert!(n >= 3);
    if n == 3 {
        return emit_dirty_vchain(circuit, controls, target, &[d0], expand_toffoli);
    }
    if n == 4 {
        return emit_dirty_vchain(circuit, controls, target, &[d0, d1], expand_toffoli);
    }

    let k = n.div_ceil(2);
    let left = &controls[..k];
    let right = &controls[k..];

    let mut right_with_d0 = Vec::with_capacity(right.len() + 1);
    right_with_d0.extend_from_slice(right);
    right_with_d0.push(d0);

    let mut dirty_for_a = Vec::with_capacity(left.len() + 1);
    dirty_for_a.push(d1);
    dirty_for_a.extend_from_slice(left);

    let mut dirty_for_b = Vec::with_capacity(right.len() + 1);
    dirty_for_b.push(d1);
    dirty_for_b.extend_from_slice(right);

    for _pass in 0..2 {
        emit_dirty_vchain(
            circuit,
            &right_with_d0,
            target,
            &dirty_for_a,
            expand_toffoli,
        )?;
        emit_dirty_vchain(circuit, left, d0, &dirty_for_b, expand_toffoli)?;
    }
    Ok(())
}
