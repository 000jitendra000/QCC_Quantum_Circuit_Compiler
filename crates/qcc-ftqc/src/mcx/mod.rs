//! `kg24`-style linear-depth / linear-`T`-count multi-controlled `X` (`MCX`) synthesis
//! (`ADR-0015`, `V4-S08.P130`).
//!
//! Supports all 6 `McxAncillaMode` strategies with strict wire disjointness validation,
//! `ADR-0001` clean-ancilla restoration to `|0⟩`, and arbitrary dirty-ancilla preservation.
//! Zero `unsafe` and zero external crates beyond `qcc`.

pub mod kg24;
pub mod logical_and;
pub mod no_ancilla;
pub mod vchain;

pub use logical_and::{
    emit_logical_and_compute, emit_logical_and_uncompute_measurement,
    emit_logical_and_uncompute_unitary, synthesize_ccz_4t_measurement,
    synthesize_toffoli_4t_measurement, ToffoliDecompositionMode, TOFFOLI_4T_COUNT,
    TOFFOLI_4T_DEPTH,
};

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use qcc::ir::circuit::Circuit;
use qcc::ir::operation::Operation;
use qcc::ir::wire::QubitId;

use crate::error::FtqcError;
use crate::resources::{estimate_ftqc_resources, CircuitFtqcResources};

/// Ancilla strategy for synthesizing an `n`-control `MCX` gate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum McxAncillaMode {
    /// Zero extra ancillas (exact Gray-code `MCZ` conjugated by `H`).
    /// Note: For `n >= 3`, exact `0`-ancilla `MCX` in `{H, S, T, CX}` is impossible by
    /// determinant parity (`det = -1` vs `+1`), so `rz(±pi/2^n)` angles are emitted cleanly
    /// and reported truthfully by [`estimate_ftqc_resources`].
    NoAncilla,
    /// `1` clean ancilla (`|0⟩`), linear `O(n)` `T`-count via `kg24`-style split + `dirty_vchain`.
    OneClean,
    /// `1` dirty ancilla (arbitrary `|ψ⟩`), linear `O(n)` `T`-count via Barenco toggle detection.
    OneDirty,
    /// `2` clean ancillas (`|00⟩`), linear `O(n)` `T`-count via 3-way split + `dirty_vchain`.
    TwoClean,
    /// `2` dirty ancillas (arbitrary `|ψ⟩`), linear `O(n)` `T`-count via Barenco toggle detection.
    TwoDirty,
    /// `n - 2` clean ancillas (`|0⟩^{⊗(n-2)}`), linear `8n - 9` `T`-count compute–uncompute ladder.
    VChainClean,
}

impl McxAncillaMode {
    /// Minimum number of ancilla qubits required for `num_controls` controls.
    pub fn required_ancillas(self, num_controls: usize) -> usize {
        if num_controls <= 2 {
            return 0;
        }
        match self {
            Self::NoAncilla => 0,
            Self::OneClean | Self::OneDirty => 1,
            Self::TwoClean | Self::TwoDirty => 2,
            Self::VChainClean => num_controls - 2,
        }
    }

    /// Returns `true` iff this mode expects clean `|0⟩` ancillas (must be restored to `|0⟩`).
    pub const fn uses_clean_ancillas(self) -> bool {
        matches!(self, Self::OneClean | Self::TwoClean | Self::VChainClean)
    }

    /// Returns `true` iff this mode expects dirty arbitrary-state ancillas (must be preserved).
    pub const fn uses_dirty_ancillas(self) -> bool {
        matches!(self, Self::OneDirty | Self::TwoDirty)
    }
}

/// Complete specification of an `MCX` synthesis request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McxSpec {
    /// Total number of qubits in the output circuit (`> max qubit index`).
    pub num_qubits: usize,
    /// Ordered control qubits (must be pairwise distinct).
    pub controls: Vec<QubitId>,
    /// Target qubit flipped iff all `controls` are `|1⟩`.
    pub target: QubitId,
    /// Clean or dirty ancilla qubits supplied to the synthesizer (disjoint from controls/target).
    pub ancillas: Vec<QubitId>,
    /// Selected ancilla strategy.
    pub mode: McxAncillaMode,
}

/// Synthesis configuration options.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct McxConfig {
    /// When `true`, expand exact `ccx` gates into elementary `{h, t, tdg, cx}` (`7 T` each).
    /// When `false` (default), emit native `ccx` operations (`7 T, depth 3` in `resources.rs`).
    pub expand_toffoli: bool,
}

/// Output of `synthesize_mcx`.
#[derive(Clone, Debug)]
pub struct McxSynthesisResult {
    /// Synthesized `qcc::Circuit` implementing `MCX(controls, target)`.
    pub circuit: Circuit,
    /// Active ancilla mode used.
    pub mode: McxAncillaMode,
    /// Number of ancilla qubits required and validated for this synthesis.
    pub ancillas_used: usize,
    /// Exact FTQC resource summary of `circuit`.
    pub resources: CircuitFtqcResources,
}

/// Validates wire bounds, pairwise disjointness, and required ancilla counts fail-closed.
pub fn validate_mcx_spec(spec: &McxSpec) -> Result<(), FtqcError> {
    if spec.target.0 >= spec.num_qubits {
        return Err(FtqcError::InvalidMcxSpec(format!(
            "target qubit {} out of bounds (num_qubits = {})",
            spec.target.0, spec.num_qubits
        )));
    }
    let mut seen = BTreeSet::new();
    seen.insert(spec.target.0);

    for &c in &spec.controls {
        if c.0 >= spec.num_qubits {
            return Err(FtqcError::InvalidMcxSpec(format!(
                "control qubit {} out of bounds (num_qubits = {})",
                c.0, spec.num_qubits
            )));
        }
        if !seen.insert(c.0) {
            return Err(FtqcError::InvalidMcxSpec(format!(
                "duplicate or overlapping control/target qubit {}",
                c.0
            )));
        }
    }

    for &a in &spec.ancillas {
        if a.0 >= spec.num_qubits {
            return Err(FtqcError::InvalidMcxSpec(format!(
                "ancilla qubit {} out of bounds (num_qubits = {})",
                a.0, spec.num_qubits
            )));
        }
        if !seen.insert(a.0) {
            return Err(FtqcError::InvalidMcxSpec(format!(
                "overlapping ancilla qubit {}",
                a.0
            )));
        }
    }

    let req = spec.mode.required_ancillas(spec.controls.len());
    if spec.ancillas.len() < req {
        return Err(FtqcError::InvalidMcxSpec(format!(
            "mode {:?} with {} controls requires at least {} ancilla(s), got {}",
            spec.mode,
            spec.controls.len(),
            req,
            spec.ancillas.len()
        )));
    }
    Ok(())
}

/// Helper: appends a single gate operation to `circuit`.
#[inline]
pub(crate) fn push_gate(
    circuit: &mut Circuit,
    name: &str,
    qubits: Vec<QubitId>,
) -> Result<(), FtqcError> {
    circuit
        .add_operation(Operation::custom_gate(name, qubits, vec![]))
        .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
    Ok(())
}

/// Emits an exact `CCX` (either native `"ccx"` or expanded Nielsen–Chuang `7`-`T` Clifford+T).
pub(crate) fn emit_ccx(
    circuit: &mut Circuit,
    c0: QubitId,
    c1: QubitId,
    target: QubitId,
    expand_toffoli: bool,
) -> Result<(), FtqcError> {
    if !expand_toffoli {
        return push_gate(circuit, "ccx", vec![c0, c1, target]);
    }
    push_gate(circuit, "h", vec![target])?;
    push_gate(circuit, "cx", vec![c1, target])?;
    push_gate(circuit, "tdg", vec![target])?;
    push_gate(circuit, "cx", vec![c0, target])?;
    push_gate(circuit, "t", vec![target])?;
    push_gate(circuit, "cx", vec![c1, target])?;
    push_gate(circuit, "tdg", vec![target])?;
    push_gate(circuit, "cx", vec![c0, target])?;
    push_gate(circuit, "t", vec![c1])?;
    push_gate(circuit, "t", vec![target])?;
    push_gate(circuit, "h", vec![target])?;
    push_gate(circuit, "cx", vec![c0, c1])?;
    push_gate(circuit, "t", vec![c0])?;
    push_gate(circuit, "tdg", vec![c1])?;
    push_gate(circuit, "cx", vec![c0, c1])
}

/// Emits the exact `4`-`T` controlled-controlled-`Y` (`CCY` / relative-phase Toffoli).
///
/// Action on ALL computational basis states `(c0, c1, t)` (works for both clean and dirty `t`!):
/// - `(c0, c1) != (1, 1)` -> `|c0, c1, t⟩` (phase `+1`)
/// - `(c0, c1) == (1, 1)`: `|1, 1, 0⟩ -> +i |1, 1, 1⟩`, `|1, 1, 1⟩ -> -i |1, 1, 0⟩`
///
/// Because `CCY` is Hermitian and self-adjoint (`Y^2 = I`), in any compute–uncompute pair
/// `RTOF(c0, c1, a) ... RTOF(c0, c1, a)` where `(c0, c1)` are unchanged between the pair,
/// the `±i` phases cancel identically to `+1` (`(+i)(-i) = 1`).
pub(crate) fn emit_rtof(
    circuit: &mut Circuit,
    c0: QubitId,
    c1: QubitId,
    target: QubitId,
) -> Result<(), FtqcError> {
    push_gate(circuit, "h", vec![target])?;
    push_gate(circuit, "t", vec![target])?;
    push_gate(circuit, "cx", vec![c1, target])?;
    push_gate(circuit, "tdg", vec![target])?;
    push_gate(circuit, "cx", vec![c0, target])?;
    push_gate(circuit, "t", vec![target])?;
    push_gate(circuit, "cx", vec![c1, target])?;
    push_gate(circuit, "tdg", vec![target])?;
    push_gate(circuit, "h", vec![target])
}

/// Synthesizes `MCX(controls, target)` for any [`McxSpec`] and [`McxConfig`].
pub fn synthesize_mcx(spec: &McxSpec, config: &McxConfig) -> Result<McxSynthesisResult, FtqcError> {
    validate_mcx_spec(spec)?;

    let mut circuit = Circuit::new(format!("mcx_n{}_{:?}", spec.controls.len(), spec.mode));
    circuit
        .add_quantum_register("q", spec.num_qubits)
        .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;

    let n = spec.controls.len();
    match n {
        0 => push_gate(&mut circuit, "x", vec![spec.target])?,
        1 => push_gate(&mut circuit, "cx", vec![spec.controls[0], spec.target])?,
        2 => emit_ccx(
            &mut circuit,
            spec.controls[0],
            spec.controls[1],
            spec.target,
            config.expand_toffoli,
        )?,
        _ => match spec.mode {
            McxAncillaMode::NoAncilla => {
                no_ancilla::emit_no_ancilla(&mut circuit, &spec.controls, spec.target)?;
            }
            McxAncillaMode::VChainClean => {
                vchain::emit_vchain_clean(
                    &mut circuit,
                    &spec.controls,
                    spec.target,
                    &spec.ancillas[..n - 2],
                    config.expand_toffoli,
                )?;
            }
            McxAncillaMode::OneClean => {
                kg24::emit_one_clean(
                    &mut circuit,
                    &spec.controls,
                    spec.target,
                    spec.ancillas[0],
                    config.expand_toffoli,
                )?;
            }
            McxAncillaMode::TwoClean => {
                kg24::emit_two_clean(
                    &mut circuit,
                    &spec.controls,
                    spec.target,
                    spec.ancillas[0],
                    spec.ancillas[1],
                    config.expand_toffoli,
                )?;
            }
            McxAncillaMode::OneDirty => {
                kg24::emit_one_dirty(
                    &mut circuit,
                    &spec.controls,
                    spec.target,
                    spec.ancillas[0],
                    config.expand_toffoli,
                )?;
            }
            McxAncillaMode::TwoDirty => {
                kg24::emit_two_dirty(
                    &mut circuit,
                    &spec.controls,
                    spec.target,
                    spec.ancillas[0],
                    spec.ancillas[1],
                    config.expand_toffoli,
                )?;
            }
        },
    }

    let resources = estimate_ftqc_resources(&circuit)?;
    Ok(McxSynthesisResult {
        circuit,
        mode: spec.mode,
        ancillas_used: spec.mode.required_ancillas(n),
        resources,
    })
}
