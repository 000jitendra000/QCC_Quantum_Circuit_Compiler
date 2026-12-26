//! Exact Pauli-Based Computation (`PBC`) extraction following Litinski (2019),
//! "A Game of Surface Codes" (`ADR-0015`, `V4-S08.P131.T02`).
//!
//! Pushes all Clifford gates (`H`, `S`, `Sdg`, `X`, `Y`, `Z`, `SX`, `SXdg`, `CX`, `CZ`, `CY`,
//! `SWAP`) through `T`/`Tdg` and terminal `Z`-measurements using exact Heisenberg frame
//! conjugation `C† P C` with signed Pauli tracking. Zero `unsafe`, zero external crates.

use serde::{Deserialize, Serialize};

use qcc::ir::circuit::Circuit;
use qcc::ir::operation::Operation;
use qcc::ir::parameter::ParameterExpr;
use qcc::ir::wire::QubitId;

use crate::error::FtqcError;
use crate::resources::{classify_rotation_angle, AngleClass, CLIFFORD_T_ANGLE_TOL};

/// Single-qubit Pauli operator (`I`, `X`, `Y`, `Z`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum PauliAxis {
    /// Identity `I`.
    I,
    /// Pauli `X`.
    X,
    /// Pauli `Y`.
    Y,
    /// Pauli `Z`.
    Z,
}

impl PauliAxis {
    /// Exact single-qubit Pauli product `self * other = i^{phase_pow4} * result`.
    #[inline]
    pub const fn mul(self, other: Self) -> (Self, u8) {
        match (self, other) {
            (Self::I, p) | (p, Self::I) => (p, 0),
            (Self::X, Self::X) | (Self::Y, Self::Y) | (Self::Z, Self::Z) => (Self::I, 0),
            (Self::X, Self::Y) => (Self::Z, 1), // +i Z
            (Self::Y, Self::X) => (Self::Z, 3), // -i Z
            (Self::Y, Self::Z) => (Self::X, 1), // +i X
            (Self::Z, Self::Y) => (Self::X, 3), // -i X
            (Self::Z, Self::X) => (Self::Y, 1), // +i Y
            (Self::X, Self::Z) => (Self::Y, 3), // -i Y
        }
    }

    /// Returns `true` iff `self` and `other` anticommute.
    #[inline]
    pub const fn anticommutes(self, other: Self) -> bool {
        !matches!(
            (self, other),
            (Self::I, _)
                | (_, Self::I)
                | (Self::X, Self::X)
                | (Self::Y, Self::Y)
                | (Self::Z, Self::Z)
        )
    }

    /// Single-character printable symbol (`'I'`, `'X'`, `'Y'`, `'Z'`).
    #[inline]
    pub const fn symbol(self) -> char {
        match self {
            Self::I => 'I',
            Self::X => 'X',
            Self::Y => 'Y',
            Self::Z => 'Z',
        }
    }
}

/// Signed multi-qubit Hermitian Pauli string `(-1)^sign * ⊗_q paulis[q]`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PauliTerm {
    /// Per-qubit Pauli factor (length = `num_qubits`).
    pub paulis: Vec<PauliAxis>,
    /// `false` for `+1`, `true` for `-1`.
    pub sign: bool,
}

impl PauliTerm {
    /// Identity Pauli string on `num_qubits`.
    pub fn identity(num_qubits: usize) -> Self {
        Self {
            paulis: vec![PauliAxis::I; num_qubits],
            sign: false,
        }
    }

    /// Single-qubit Pauli string `axis` on `qubit`.
    pub fn single(num_qubits: usize, qubit: usize, axis: PauliAxis) -> Self {
        let mut paulis = vec![PauliAxis::I; num_qubits];
        paulis[qubit] = axis;
        Self {
            paulis,
            sign: false,
        }
    }

    /// Negates the sign of this Pauli term.
    #[inline]
    pub fn negated(mut self) -> Self {
        self.sign = !self.sign;
        self
    }

    /// Ordered `(qubit, axis)` pairs for every non-identity qubit in the support.
    pub fn support(&self) -> Vec<(usize, PauliAxis)> {
        self.paulis
            .iter()
            .enumerate()
            .filter_map(|(q, &p)| (p != PauliAxis::I).then_some((q, p)))
            .collect()
    }

    /// Returns `true` iff `self` and `other` commute (`even` number of anticommuting qubits).
    pub fn commutes_with(&self, other: &Self) -> bool {
        let anti = self
            .paulis
            .iter()
            .zip(other.paulis.iter())
            .filter(|(&a, &b)| a.anticommutes(b))
            .count();
        anti % 2 == 0
    }

    /// Exact Hermitian product `self * other` multiplied by `i^{phase_pow4_in}`,
    /// asserting that the result is real-signed (`±1`) and returning the updated `PauliTerm`.
    pub fn multiply_hermitian(&self, other: &Self, initial_phase_pow4: u8) -> Self {
        debug_assert_eq!(self.paulis.len(), other.paulis.len());
        let mut pow4 = initial_phase_pow4 % 4;
        if self.sign {
            pow4 = (pow4 + 2) % 4;
        }
        if other.sign {
            pow4 = (pow4 + 2) % 4;
        }
        let mut paulis = Vec::with_capacity(self.paulis.len());
        for (&a, &b) in self.paulis.iter().zip(other.paulis.iter()) {
            let (p, dp) = a.mul(b);
            paulis.push(p);
            pow4 = (pow4 + dp) % 4;
        }
        debug_assert!(
            pow4 == 0 || pow4 == 2,
            "expected Hermitian Pauli product (got i^{pow4})"
        );
        Self {
            paulis,
            sign: pow4 == 2,
        }
    }
}

/// Elementary instruction in a Pauli-Based Computation (`PBC`) program.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PbcOp {
    /// Non-Clifford `π/8` Pauli rotation `exp(-i * s * (pi/8) * pauli)`,
    /// where `s = +1` if `!is_dagger` and `s = -1` if `is_dagger`.
    /// Requires one distilled magic `|T⟩` state from a `MagicStateFactory`.
    MagicRotation {
        /// Multi-qubit Pauli generator (with sign absorbed into `pauli.sign`).
        pauli: PauliTerm,
        /// `false` for `T`-like (`+π/4`), `true` for `T†`-like (`-π/4`).
        is_dagger: bool,
    },
    /// Multi-qubit Pauli product measurement `M_P`.
    PauliMeasure {
        /// Multi-qubit Hermitian Pauli observable (with sign).
        pauli: PauliTerm,
        /// Target classical bit index.
        clbit: usize,
    },
}

impl PbcOp {
    /// Underlying Pauli term of this operation.
    #[inline]
    pub fn pauli(&self) -> &PauliTerm {
        match self {
            Self::MagicRotation { pauli, .. } | Self::PauliMeasure { pauli, .. } => pauli,
        }
    }

    /// Returns `true` iff this op consumes a distilled magic state.
    #[inline]
    pub const fn requires_factory(&self) -> bool {
        matches!(self, Self::MagicRotation { .. })
    }

    /// Returns `true` iff `self` and `other` commute in Pauli algebra.
    #[inline]
    pub fn commutes_with(&self, other: &Self) -> bool {
        self.pauli().commutes_with(other.pauli())
    }
}

/// Recorded Clifford gate in the final Pauli frame (for exact unitary equivalence testing).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrameCliffordGate {
    /// Lowercase gate mnemonic (`"h"`, `"s"`, `"sdg"`, `"x"`, `"y"`, `"z"`, `"sx"`, `"sxdg"`, `"cx"`, `"cz"`, `"cy"`, `"swap"`).
    pub gate: String,
    /// Logical operand qubit indices.
    pub qubits: Vec<usize>,
}

/// Extracted Pauli-Based Computation (`PBC`) program.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PbcProgram {
    /// Circuit name.
    pub name: String,
    /// Logical qubit count.
    pub num_qubits: usize,
    /// Ordered sequence of `MagicRotation` and `PauliMeasure` operations.
    pub ops: Vec<PbcOp>,
    /// Final Clifford frame (empty of trailing Cliffords after measurements in PBC execution;
    /// retained explicitly for exact unitary verification against pre-PBC circuits).
    pub final_frame_gates: Vec<FrameCliffordGate>,
    /// Number of Clifford gates absorbed into the frame.
    pub absorbed_cliffords: usize,
}

/// Exact Heisenberg frame storing `f(X_q) = C† X_q C` and `f(Z_q) = C† Z_q C`.
///
/// When a new Clifford `G` executes AFTER `C`, `f'(P) = C† (G† P G) C = f(G† P G)`.
struct CliffordFrame {
    num_qubits: usize,
    x_map: Vec<PauliTerm>,
    z_map: Vec<PauliTerm>,
}

impl CliffordFrame {
    fn identity(num_qubits: usize) -> Self {
        let x_map = (0..num_qubits)
            .map(|q| PauliTerm::single(num_qubits, q, PauliAxis::X))
            .collect();
        let z_map = (0..num_qubits)
            .map(|q| PauliTerm::single(num_qubits, q, PauliAxis::Z))
            .collect();
        Self {
            num_qubits,
            x_map,
            z_map,
        }
    }

    /// Evaluates `f(Y_q) = f(i * X_q * Z_q)`.
    fn y_image(&self, q: usize) -> PauliTerm {
        self.x_map[q].multiply_hermitian(&self.z_map[q], 1)
    }

    /// Applies exact Clifford conjugation rule `G† P G` onto `self`.
    fn apply_clifford(&mut self, gate: &str, qubits: &[usize]) -> Result<(), FtqcError> {
        match (gate, qubits) {
            ("id", [_]) => {}
            ("x", &[q]) => {
                // X† X X = X, X† Z X = -Z
                self.z_map[q] = self.z_map[q].clone().negated();
            }
            ("y", &[q]) => {
                // Y† X Y = -X, Y† Z Y = -Z
                self.x_map[q] = self.x_map[q].clone().negated();
                self.z_map[q] = self.z_map[q].clone().negated();
            }
            ("z", &[q]) => {
                // Z† X Z = -X, Z† Z Z = Z
                self.x_map[q] = self.x_map[q].clone().negated();
            }
            ("h", &[q]) => {
                // H† X H = Z, H† Z H = X
                std::mem::swap(&mut self.x_map[q], &mut self.z_map[q]);
            }
            ("s", &[q]) => {
                // S† X S = -Y, S† Z S = Z
                let ny = self.y_image(q).negated();
                self.x_map[q] = ny;
            }
            ("sdg", &[q]) => {
                // S X S† = +Y, S Z S† = Z
                let py = self.y_image(q);
                self.x_map[q] = py;
            }
            ("sx", &[q]) => {
                // SX† X SX = X, SX† Z SX = +Y
                let py = self.y_image(q);
                self.z_map[q] = py;
            }
            ("sxdg", &[q]) => {
                // SX X SX† = X, SX Z SX† = -Y
                let ny = self.y_image(q).negated();
                self.z_map[q] = ny;
            }
            ("cx" | "cnot", &[c, t]) => {
                // CX X_c CX = X_c X_t, CX Z_t CX = Z_c Z_t
                let new_xc = self.x_map[c].multiply_hermitian(&self.x_map[t], 0);
                let new_zt = self.z_map[c].multiply_hermitian(&self.z_map[t], 0);
                self.x_map[c] = new_xc;
                self.z_map[t] = new_zt;
            }
            ("cz", &[a, b]) => {
                // CZ X_a CZ = X_a Z_b, CZ X_b CZ = Z_a X_b
                let new_xa = self.x_map[a].multiply_hermitian(&self.z_map[b], 0);
                let new_xb = self.z_map[a].multiply_hermitian(&self.x_map[b], 0);
                self.x_map[a] = new_xa;
                self.x_map[b] = new_xb;
            }
            ("cy", &[c, t]) => {
                // CY = S_t CX(c,t) Sdg_t -> update via exact sequence `Sdg_t; CX(c,t); S_t`.
                self.apply_clifford("sdg", &[t])?;
                self.apply_clifford("cx", &[c, t])?;
                self.apply_clifford("s", &[t])?;
            }
            ("swap", &[a, b]) => {
                self.x_map.swap(a, b);
                self.z_map.swap(a, b);
            }
            ("ecr", &[_a, _b]) => {
                // ECR(a, b) = (1/sqrt(2)) (IX - XY) = CX(a,b) * SX(a) * ...
                // Refuse cleanly rather than risk sign mismatch.
                return Err(FtqcError::LatticeSurgeryError(
                    "ECR is not supported directly in PBC frame extraction; lower to {h,s,cx} first"
                        .to_string(),
                ));
            }
            _ => {
                return Err(FtqcError::LatticeSurgeryError(format!(
                    "unsupported Clifford gate '{gate}' on {qubits:?}"
                )));
            }
        }
        Ok(())
    }

    fn map_single(&self, q: usize, axis: PauliAxis) -> PauliTerm {
        match axis {
            PauliAxis::I => PauliTerm::identity(self.num_qubits),
            PauliAxis::X => self.x_map[q].clone(),
            PauliAxis::Z => self.z_map[q].clone(),
            PauliAxis::Y => self.y_image(q),
        }
    }
}

fn eval_finite(expr: &ParameterExpr, context: &str) -> Result<f64, FtqcError> {
    let Some(val) = expr.as_constant() else {
        return Err(FtqcError::SymbolicParameter {
            context: context.to_string(),
            expr: expr.to_string(),
        });
    };
    if !val.is_finite() {
        return Err(FtqcError::NonFiniteParameter {
            context: context.to_string(),
            value: val.to_string(),
        });
    }
    Ok(if val == 0.0 { 0.0 } else { val })
}

/// Lowers exact `k * pi/4` rotation on `(q, axis)` into frame updates + optional `MagicRotation`.
fn push_rotation(
    frame: &mut CliffordFrame,
    final_frame_gates: &mut Vec<FrameCliffordGate>,
    ops: &mut Vec<PbcOp>,
    absorbed_cliffords: &mut usize,
    q: usize,
    axis: PauliAxis,
    angle_rad: f64,
) -> Result<(), FtqcError> {
    let class = classify_rotation_angle(angle_rad, CLIFFORD_T_ANGLE_TOL);
    if class == AngleClass::NonCliffordT {
        return Err(FtqcError::LatticeSurgeryError(format!(
            "non-Clifford+T angle {angle_rad:.6} rad cannot be extracted into PBC directly; run SolovayKitaevDecomposition first"
        )));
    }
    let quarter_pi = std::f64::consts::PI * 0.25;
    let k = (angle_rad / quarter_pi).round() as i64;
    let k8 = k.rem_euclid(8) as u8;

    let emit_cliff = |frame: &mut CliffordFrame,
                      fg: &mut Vec<FrameCliffordGate>,
                      abs_c: &mut usize,
                      g: &str,
                      qs: Vec<usize>|
     -> Result<(), FtqcError> {
        frame.apply_clifford(g, &qs)?;
        fg.push(FrameCliffordGate {
            gate: g.to_string(),
            qubits: qs,
        });
        *abs_c += 1;
        Ok(())
    };

    // Conjugate axis into Z basis:
    // - X = H Z H
    // - Y = S H Z H Sdg
    let emit_z_k = |frame: &mut CliffordFrame,
                    fg: &mut Vec<FrameCliffordGate>,
                    ops: &mut Vec<PbcOp>,
                    abs_c: &mut usize,
                    q: usize,
                    k8: u8|
     -> Result<(), FtqcError> {
        match k8 {
            0 => {}
            1 => {
                let p = frame.map_single(q, PauliAxis::Z);
                ops.push(PbcOp::MagicRotation {
                    pauli: p,
                    is_dagger: false,
                });
            }
            2 => emit_cliff(frame, fg, abs_c, "s", vec![q])?,
            3 => {
                emit_cliff(frame, fg, abs_c, "s", vec![q])?;
                let p = frame.map_single(q, PauliAxis::Z);
                ops.push(PbcOp::MagicRotation {
                    pauli: p,
                    is_dagger: false,
                });
            }
            4 => emit_cliff(frame, fg, abs_c, "z", vec![q])?,
            5 => {
                emit_cliff(frame, fg, abs_c, "z", vec![q])?;
                let p = frame.map_single(q, PauliAxis::Z);
                ops.push(PbcOp::MagicRotation {
                    pauli: p,
                    is_dagger: false,
                });
            }
            6 => emit_cliff(frame, fg, abs_c, "sdg", vec![q])?,
            7 => {
                let p = frame.map_single(q, PauliAxis::Z);
                ops.push(PbcOp::MagicRotation {
                    pauli: p,
                    is_dagger: true,
                });
            }
            _ => unreachable!(),
        }
        Ok(())
    };

    if k8 == 0 {
        return Ok(());
    }
    match axis {
        PauliAxis::Z => emit_z_k(frame, final_frame_gates, ops, absorbed_cliffords, q, k8)?,
        PauliAxis::X => {
            emit_cliff(frame, final_frame_gates, absorbed_cliffords, "h", vec![q])?;
            emit_z_k(frame, final_frame_gates, ops, absorbed_cliffords, q, k8)?;
            emit_cliff(frame, final_frame_gates, absorbed_cliffords, "h", vec![q])?;
        }
        PauliAxis::Y => {
            // Execution order for `S H RZ(theta) H S†`: `[S†, H, RZ, H, S]`.
            emit_cliff(frame, final_frame_gates, absorbed_cliffords, "sdg", vec![q])?;
            emit_cliff(frame, final_frame_gates, absorbed_cliffords, "h", vec![q])?;
            emit_z_k(frame, final_frame_gates, ops, absorbed_cliffords, q, k8)?;
            emit_cliff(frame, final_frame_gates, absorbed_cliffords, "h", vec![q])?;
            emit_cliff(frame, final_frame_gates, absorbed_cliffords, "s", vec![q])?;
        }
        PauliAxis::I => {}
    }
    Ok(())
}

/// Extracts an exact [`PbcProgram`] from a static `Clifford+T` [`Circuit`].
///
/// Supports `{id, x, y, z, h, s, sdg, sx, sxdg, t, tdg, cx, cnot, cz, cy, swap, ccx, toffoli, ccz}`,
/// exact `k * pi/4` `{rz, rx, ry, p, u1, rzz}`, barriers, and terminal `Measure` operations.
/// Fails closed on non-`Clifford+T` angles, symbolic parameters, resets, or control flow.
pub fn extract_pbc(circuit: &Circuit) -> Result<PbcProgram, FtqcError> {
    let n_q = circuit.num_qubits();
    let order = circuit
        .graph
        .deterministic_topological_order()
        .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;

    let mut frame = CliffordFrame::identity(n_q);
    let mut ops = Vec::new();
    let mut final_frame_gates = Vec::new();
    let mut absorbed_cliffords = 0usize;

    let push_cliff = |frame: &mut CliffordFrame,
                      fg: &mut Vec<FrameCliffordGate>,
                      abs_c: &mut usize,
                      gate: &str,
                      qs: &[QubitId]|
     -> Result<(), FtqcError> {
        let qidx: Vec<usize> = qs.iter().map(|q| q.0).collect();
        frame.apply_clifford(gate, &qidx)?;
        fg.push(FrameCliffordGate {
            gate: gate.to_string(),
            qubits: qidx,
        });
        *abs_c += 1;
        Ok(())
    };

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
                for q in qubits {
                    if q.0 >= n_q {
                        return Err(FtqcError::InvalidWireIndex {
                            kind: "qubit",
                            index: q.0,
                            capacity: n_q,
                        });
                    }
                }
                match (name.as_str(), qubits.len(), parameters.len()) {
                    ("id" | "x" | "y" | "z" | "h" | "s" | "sdg" | "sx" | "sxdg", 1, 0)
                    | ("cx" | "cnot" | "cz" | "cy" | "swap", 2, 0) => {
                        push_cliff(
                            &mut frame,
                            &mut final_frame_gates,
                            &mut absorbed_cliffords,
                            &name,
                            qubits,
                        )?;
                    }
                    ("t", 1, 0) => {
                        let p = frame.map_single(qubits[0].0, PauliAxis::Z);
                        ops.push(PbcOp::MagicRotation {
                            pauli: p,
                            is_dagger: false,
                        });
                    }
                    ("tdg", 1, 0) => {
                        let p = frame.map_single(qubits[0].0, PauliAxis::Z);
                        ops.push(PbcOp::MagicRotation {
                            pauli: p,
                            is_dagger: true,
                        });
                    }
                    ("ccx" | "toffoli" | "ccz", 3, 0) => {
                        let (c0, c1, tgt) = (qubits[0], qubits[1], qubits[2]);
                        let is_ccz = name == "ccz";
                        if !is_ccz {
                            push_cliff(
                                &mut frame,
                                &mut final_frame_gates,
                                &mut absorbed_cliffords,
                                "h",
                                &[tgt],
                            )?;
                        }
                        // Exact Amy et al. (2013) 7-T CCZ sequence.
                        push_cliff(
                            &mut frame,
                            &mut final_frame_gates,
                            &mut absorbed_cliffords,
                            "cx",
                            &[c1, tgt],
                        )?;
                        ops.push(PbcOp::MagicRotation {
                            pauli: frame.map_single(tgt.0, PauliAxis::Z),
                            is_dagger: true,
                        });
                        push_cliff(
                            &mut frame,
                            &mut final_frame_gates,
                            &mut absorbed_cliffords,
                            "cx",
                            &[c0, tgt],
                        )?;
                        ops.push(PbcOp::MagicRotation {
                            pauli: frame.map_single(tgt.0, PauliAxis::Z),
                            is_dagger: false,
                        });
                        push_cliff(
                            &mut frame,
                            &mut final_frame_gates,
                            &mut absorbed_cliffords,
                            "cx",
                            &[c1, tgt],
                        )?;
                        ops.push(PbcOp::MagicRotation {
                            pauli: frame.map_single(tgt.0, PauliAxis::Z),
                            is_dagger: true,
                        });
                        push_cliff(
                            &mut frame,
                            &mut final_frame_gates,
                            &mut absorbed_cliffords,
                            "cx",
                            &[c0, tgt],
                        )?;
                        ops.push(PbcOp::MagicRotation {
                            pauli: frame.map_single(c1.0, PauliAxis::Z),
                            is_dagger: false,
                        });
                        ops.push(PbcOp::MagicRotation {
                            pauli: frame.map_single(tgt.0, PauliAxis::Z),
                            is_dagger: false,
                        });
                        if !is_ccz {
                            push_cliff(
                                &mut frame,
                                &mut final_frame_gates,
                                &mut absorbed_cliffords,
                                "h",
                                &[tgt],
                            )?;
                        }
                        push_cliff(
                            &mut frame,
                            &mut final_frame_gates,
                            &mut absorbed_cliffords,
                            "cx",
                            &[c0, c1],
                        )?;
                        ops.push(PbcOp::MagicRotation {
                            pauli: frame.map_single(c0.0, PauliAxis::Z),
                            is_dagger: false,
                        });
                        ops.push(PbcOp::MagicRotation {
                            pauli: frame.map_single(c1.0, PauliAxis::Z),
                            is_dagger: true,
                        });
                        push_cliff(
                            &mut frame,
                            &mut final_frame_gates,
                            &mut absorbed_cliffords,
                            "cx",
                            &[c0, c1],
                        )?;
                    }
                    ("rz" | "p" | "u1", 1, 1) => {
                        let angle = eval_finite(&parameters[0], &name)?;
                        push_rotation(
                            &mut frame,
                            &mut final_frame_gates,
                            &mut ops,
                            &mut absorbed_cliffords,
                            qubits[0].0,
                            PauliAxis::Z,
                            angle,
                        )?;
                    }
                    ("rx", 1, 1) => {
                        let angle = eval_finite(&parameters[0], &name)?;
                        push_rotation(
                            &mut frame,
                            &mut final_frame_gates,
                            &mut ops,
                            &mut absorbed_cliffords,
                            qubits[0].0,
                            PauliAxis::X,
                            angle,
                        )?;
                    }
                    ("ry", 1, 1) => {
                        let angle = eval_finite(&parameters[0], &name)?;
                        push_rotation(
                            &mut frame,
                            &mut final_frame_gates,
                            &mut ops,
                            &mut absorbed_cliffords,
                            qubits[0].0,
                            PauliAxis::Y,
                            angle,
                        )?;
                    }
                    ("rzz", 2, 1) => {
                        let angle = eval_finite(&parameters[0], &name)?;
                        push_cliff(
                            &mut frame,
                            &mut final_frame_gates,
                            &mut absorbed_cliffords,
                            "cx",
                            qubits,
                        )?;
                        push_rotation(
                            &mut frame,
                            &mut final_frame_gates,
                            &mut ops,
                            &mut absorbed_cliffords,
                            qubits[1].0,
                            PauliAxis::Z,
                            angle,
                        )?;
                        push_cliff(
                            &mut frame,
                            &mut final_frame_gates,
                            &mut absorbed_cliffords,
                            "cx",
                            qubits,
                        )?;
                    }
                    _ => {
                        return Err(FtqcError::LatticeSurgeryError(format!(
                            "gate '{name}' (arity {}, params {}) unsupported in PBC extraction",
                            qubits.len(),
                            parameters.len()
                        )));
                    }
                }
            }
            Operation::Measure { qubit, destination } => {
                if qubit.0 >= n_q {
                    return Err(FtqcError::InvalidWireIndex {
                        kind: "qubit",
                        index: qubit.0,
                        capacity: n_q,
                    });
                }
                let p = frame.map_single(qubit.0, PauliAxis::Z);
                ops.push(PbcOp::PauliMeasure {
                    pauli: p,
                    clbit: destination.0,
                });
            }
            Operation::Barrier { .. } | Operation::BoxBoundary { .. } => {}
            Operation::Reset { .. }
            | Operation::Classical { .. }
            | Operation::ControlFlow { .. } => {
                return Err(FtqcError::LatticeSurgeryError(
                    "dynamic/reset operations must be decomposed per basic block before PBC extraction"
                        .to_string(),
                ));
            }
        }
    }

    Ok(PbcProgram {
        name: circuit.name.clone(),
        num_qubits: n_q,
        ops,
        final_frame_gates,
        absorbed_cliffords,
    })
}

/// Reconstructs an executable `qcc::Circuit` from a [`PbcProgram`] (synthesizing each
/// `exp(-i (±pi/8) P)` via basis-change Cliffords + CNOT parity ladder + `T`/`Tdg`, followed
/// by `final_frame_gates`) for independent statevector equivalence verification.
pub fn pbc_to_verification_circuit(pbc: &PbcProgram) -> Result<Circuit, FtqcError> {
    let mut c = Circuit::new(format!("{}_pbc_verify", pbc.name));
    c.add_quantum_register("q", pbc.num_qubits)
        .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;

    let emit = |c: &mut Circuit, g: &str, qs: Vec<usize>| -> Result<(), FtqcError> {
        c.add_operation(Operation::custom_gate(
            g,
            qs.into_iter().map(QubitId).collect(),
            vec![],
        ))
        .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
        Ok(())
    };

    for op in &pbc.ops {
        if let PbcOp::MagicRotation { pauli, is_dagger } = op {
            let supp = pauli.support();
            if supp.is_empty() {
                continue;
            }
            // Basis-change each qubit to Z basis.
            for &(q, axis) in &supp {
                match axis {
                    PauliAxis::X => emit(&mut c, "h", vec![q])?,
                    PauliAxis::Y => {
                        emit(&mut c, "sdg", vec![q])?;
                        emit(&mut c, "h", vec![q])?;
                    }
                    PauliAxis::Z | PauliAxis::I => {}
                }
            }
            // Parity ladder onto last qubit in support.
            let pivot = supp[supp.len() - 1].0;
            for &(q, _) in &supp[..supp.len() - 1] {
                emit(&mut c, "cx", vec![q, pivot])?;
            }
            let effective_dg = *is_dagger ^ pauli.sign;
            emit(&mut c, if effective_dg { "tdg" } else { "t" }, vec![pivot])?;
            for &(q, _) in supp[..supp.len() - 1].iter().rev() {
                emit(&mut c, "cx", vec![q, pivot])?;
            }
            // Undo basis change.
            for &(q, axis) in &supp {
                match axis {
                    PauliAxis::X => emit(&mut c, "h", vec![q])?,
                    PauliAxis::Y => {
                        emit(&mut c, "h", vec![q])?;
                        emit(&mut c, "s", vec![q])?;
                    }
                    PauliAxis::Z | PauliAxis::I => {}
                }
            }
        }
    }

    for fg in &pbc.final_frame_gates {
        emit(&mut c, &fg.gate, fg.qubits.clone())?;
    }
    Ok(c)
}

/// Converts a Clifford Pauli rotation `exp(-i * k8 * (pi/8) * pauli)` (`k8 ∈ {2, 4, 6}`,
/// `pauli.sign == false`) into exact `{h, s, sdg, z, cx}` frame gates.
fn clifford_rotation_to_frame_gates(pauli: &PauliTerm, k8: u8) -> Vec<FrameCliffordGate> {
    let supp = pauli.support();
    if supp.is_empty() || !matches!(k8 % 8, 2 | 4 | 6) {
        return Vec::new();
    }
    let mut gates = Vec::new();
    let push = |gates: &mut Vec<FrameCliffordGate>, g: &str, qs: Vec<usize>| {
        gates.push(FrameCliffordGate {
            gate: g.to_string(),
            qubits: qs,
        });
    };
    for &(q, axis) in &supp {
        match axis {
            PauliAxis::X => push(&mut gates, "h", vec![q]),
            PauliAxis::Y => {
                push(&mut gates, "sdg", vec![q]);
                push(&mut gates, "h", vec![q]);
            }
            PauliAxis::Z | PauliAxis::I => {}
        }
    }
    let pivot = supp[supp.len() - 1].0;
    for &(q, _) in &supp[..supp.len() - 1] {
        push(&mut gates, "cx", vec![q, pivot]);
    }
    match k8 % 8 {
        2 => push(&mut gates, "s", vec![pivot]),
        4 => push(&mut gates, "z", vec![pivot]),
        6 => push(&mut gates, "sdg", vec![pivot]),
        _ => unreachable!(),
    }
    for &(q, _) in supp[..supp.len() - 1].iter().rev() {
        push(&mut gates, "cx", vec![q, pivot]);
    }
    for &(q, axis) in &supp {
        match axis {
            PauliAxis::X => push(&mut gates, "h", vec![q]),
            PauliAxis::Y => {
                push(&mut gates, "h", vec![q]);
                push(&mut gates, "s", vec![q]);
            }
            PauliAxis::Z | PauliAxis::I => {}
        }
    }
    gates
}

/// Conjugates a subsequent Pauli term `target` when pushing a Clifford Pauli rotation
/// `R_P(k_cliff * pi/4)` (`k_cliff ∈ {2, 4, 6}`) rightward past `target`.
fn conjugate_term_by_clifford_rot(
    target: &PauliTerm,
    cliff_pauli: &PauliTerm,
    k_cliff: u8,
) -> PauliTerm {
    if target.commutes_with(cliff_pauli) {
        return target.clone();
    }
    match k_cliff {
        2 => cliff_pauli.multiply_hermitian(target, 1),
        4 => target.clone().negated(),
        6 => cliff_pauli.multiply_hermitian(target, 3),
        _ => unreachable!("expected k_cliff in {{2, 4, 6}}"),
    }
}

#[derive(Clone, Debug)]
enum CompOp {
    /// Unsigned Pauli rotation `exp(-i * k8 * (pi/8) * pauli)` (`pauli.sign == false`, `k8 ∈ {1, 7}`).
    Rot { pauli: PauliTerm, k8: u8 },
    /// Signed Hermitian Pauli measurement `M_P`.
    Meas { pauli: PauliTerm, clbit: usize },
}

impl CompOp {
    fn pauli(&self) -> &PauliTerm {
        match self {
            Self::Rot { pauli, .. } | Self::Meas { pauli, .. } => pauli,
        }
    }

    fn normalize_rot(mut pauli: PauliTerm, k8: u8) -> Self {
        let mut k = k8 % 8;
        if pauli.sign {
            pauli.sign = false;
            k = (8 - k) % 8;
        }
        Self::Rot { pauli, k8: k }
    }
}

/// Compresses a [`PbcProgram`] by commuting mutually commuting `MagicRotation` entries to
/// merge identical unsigned Pauli strings modulo `8`:
/// - `k ≡ 0 (mod 8)`: dropped completely (`-2` `T` rotations).
/// - `k ∈ {2, 4, 6} (mod 8)`: collapsed into a `0`-`T` Clifford Pauli rotation pushed rightward
///   via exact Heisenberg conjugation through all subsequent rotations and measurements into
///   `final_frame_gates` (zero magic-state cycles!).
/// - `k ∈ {1, 3, 5, 7} (mod 8)`: reduced to a single `T`/`Tdg` rotation (pushing the even
///   Clifford part rightward when `k ∈ {3, 5}`).
///
/// Preserves exact unitary and measurement semantics (`< 1e-12`).
pub fn compress_pbc(program: &PbcProgram) -> PbcProgram {
    let mut ops: Vec<CompOp> = Vec::with_capacity(program.ops.len());
    for op in &program.ops {
        match op {
            PbcOp::MagicRotation { pauli, is_dagger } => {
                let k8 = if *is_dagger { 7 } else { 1 };
                let norm = CompOp::normalize_rot(pauli.clone(), k8);
                if let CompOp::Rot { ref pauli, k8 } = norm {
                    if k8 != 0 && !pauli.support().is_empty() {
                        ops.push(norm);
                    }
                }
            }
            PbcOp::PauliMeasure { pauli, clbit } => {
                ops.push(CompOp::Meas {
                    pauli: pauli.clone(),
                    clbit: *clbit,
                });
            }
        }
    }

    // Stored in reverse push order (newest pushed Clifford executes BEFORE older ones).
    let mut extra_cliffords_rev: Vec<(PauliTerm, u8)> = Vec::new();
    let mut absorbed = program.absorbed_cliffords;

    let push_cliff_right = |ops: &mut [CompOp],
                            start: usize,
                            cliff_p: &PauliTerm,
                            k_cliff: u8,
                            extra_rev: &mut Vec<(PauliTerm, u8)>,
                            absorbed: &mut usize| {
        for op in &mut ops[start..] {
            match op {
                CompOp::Rot { pauli, k8 } => {
                    let conj = conjugate_term_by_clifford_rot(pauli, cliff_p, k_cliff);
                    *op = CompOp::normalize_rot(conj, *k8);
                }
                CompOp::Meas { pauli, .. } => {
                    *pauli = conjugate_term_by_clifford_rot(pauli, cliff_p, k_cliff);
                }
            }
        }
        extra_rev.push((cliff_p.clone(), k_cliff));
        *absorbed += 1;
    };

    loop {
        let mut found: Option<(usize, usize)> = None;
        'outer: for i in 0..ops.len() {
            let CompOp::Rot { pauli: pi, .. } = &ops[i] else {
                continue;
            };
            for (j, op_j) in ops.iter().enumerate().skip(i + 1) {
                if !pi.commutes_with(op_j.pauli()) {
                    break;
                }
                if let CompOp::Rot { pauli: pj, .. } = op_j {
                    if pi.paulis == pj.paulis {
                        found = Some((i, j));
                        break 'outer;
                    }
                }
            }
        }

        let Some((i, j)) = found else {
            break;
        };

        let (merged_pauli, ki) = match &ops[i] {
            CompOp::Rot { pauli, k8 } => (pauli.clone(), *k8),
            CompOp::Meas { .. } => unreachable!(),
        };
        let kj = match &ops[j] {
            CompOp::Rot { k8, .. } => *k8,
            CompOp::Meas { .. } => unreachable!(),
        };
        let new_k = (ki + kj) % 8;
        ops.remove(j);

        match new_k {
            0 => {
                ops.remove(i);
            }
            2 | 4 | 6 => {
                ops.remove(i);
                push_cliff_right(
                    &mut ops,
                    i,
                    &merged_pauli,
                    new_k,
                    &mut extra_cliffords_rev,
                    &mut absorbed,
                );
            }
            1 | 7 => {
                ops[i] = CompOp::Rot {
                    pauli: merged_pauli,
                    k8: new_k,
                };
            }
            3 => {
                // 3 = 1 (T) + 2 (S)
                ops[i] = CompOp::Rot {
                    pauli: merged_pauli.clone(),
                    k8: 1,
                };
                push_cliff_right(
                    &mut ops,
                    i + 1,
                    &merged_pauli,
                    2,
                    &mut extra_cliffords_rev,
                    &mut absorbed,
                );
            }
            5 => {
                // 5 = 1 (T) + 4 (Z)
                ops[i] = CompOp::Rot {
                    pauli: merged_pauli.clone(),
                    k8: 1,
                };
                push_cliff_right(
                    &mut ops,
                    i + 1,
                    &merged_pauli,
                    4,
                    &mut extra_cliffords_rev,
                    &mut absorbed,
                );
            }
            _ => unreachable!(),
        }
    }

    let out_ops: Vec<PbcOp> = ops
        .into_iter()
        .map(|op| match op {
            CompOp::Rot { pauli, k8 } => {
                debug_assert!(k8 == 1 || k8 == 7);
                PbcOp::MagicRotation {
                    pauli,
                    is_dagger: k8 == 7,
                }
            }
            CompOp::Meas { pauli, clbit } => PbcOp::PauliMeasure { pauli, clbit },
        })
        .collect();

    // Emit extra pushed Clifford rotations in true execution order, immediately before the
    // original `final_frame_gates`.
    let mut final_frame_gates = Vec::new();
    for (p, k_cliff) in extra_cliffords_rev.iter().rev() {
        final_frame_gates.extend(clifford_rotation_to_frame_gates(p, *k_cliff));
    }
    final_frame_gates.extend(program.final_frame_gates.iter().cloned());

    PbcProgram {
        name: program.name.clone(),
        num_qubits: program.num_qubits,
        ops: out_ops,
        final_frame_gates,
        absorbed_cliffords: absorbed,
    }
}
