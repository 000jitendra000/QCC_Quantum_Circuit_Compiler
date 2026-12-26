//! Pure-Rust Dawson–Nielsen `SolovayKitaevDecomposition` with exact Clifford and
//! dihedral/`k * pi/4` fast paths (`ADR-0015`, `V4-S08.P129`).
//!
//! Emits exclusively `{h, s, sdg, t, tdg}`, preserves exact global phase bookkeeping,
//! and uses strictly deterministic `Vec`/`BTreeMap` collections with zero `unsafe`.

pub mod base_set;
pub mod commutator;
pub mod exact;

use std::f64::consts::PI;

use serde::{Deserialize, Serialize};

use qcc::ir::circuit::Circuit;
use qcc::ir::operation::Operation;
use qcc::ir::parameter::ParameterExpr;
use qcc::quantum::gate_matrix::{matrix_rx, matrix_ry, matrix_rz, matrix_u3, Matrix2x2};
use qcc::quantum::parameter::Angle;

use crate::error::FtqcError;
use crate::resources::{estimate_ftqc_resources, CircuitFtqcResources};

pub use base_set::{
    count_t_gates, evaluate_sequence_matrix, evaluate_sequence_quat, generate_clifford_group_24,
    generate_single_t_coset, invert_sequence, BasicApproximationNet, CliffordTGate, NetEntry,
};
pub use commutator::{
    group_commutator_decompose, normalize_to_su2, phase_invariant_distance,
    phase_invariant_distance_with_phase, spectral_norm_2x2, Su2Quat, DEFAULT_UNITARITY_TOL,
};
pub use exact::{
    exact_rz_k_pi_4, match_k_pi_4, try_exact_rx, try_exact_ry, try_exact_rz, try_exact_unitary,
};

/// Upper bound on `base_depth` to prevent unbounded BFS memory growth.
pub const MAX_BASE_DEPTH: usize = 16;
/// Upper bound on `recursion_depth` to prevent runaway exponential gate growth.
pub const MAX_RECURSION_DEPTH: usize = 8;

/// Configuration for [`SolovayKitaevDecomposition`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SolovayKitaevConfig {
    /// BFS depth for generating the base `{H, T, Tdg}` approximation net.
    pub base_depth: usize,
    /// Hard cap on deduplicated entries in the base approximation net.
    pub max_base_entries: usize,
    /// Default Dawson–Nielsen recursion depth (`0` = base-net nearest neighbor only).
    pub recursion_depth: usize,
    /// Optional target operator-norm error bound (`None` = return best at `recursion_depth`).
    pub epsilon: Option<f64>,
    /// Tolerance for matching exact Cliffords and `k * pi/4` rotations before recursion.
    pub exact_tolerance: f64,
    /// Safety cap on output gate count per decomposed single-qubit unitary.
    pub max_gates: usize,
}

impl Default for SolovayKitaevConfig {
    fn default() -> Self {
        Self {
            base_depth: 10,
            max_base_entries: 4_096,
            recursion_depth: 3,
            epsilon: None,
            exact_tolerance: 1e-12,
            max_gates: 200_000,
        }
    }
}

impl SolovayKitaevConfig {
    /// Validates all configuration parameters fail-closed.
    pub fn validate(&self) -> Result<(), FtqcError> {
        if self.base_depth > MAX_BASE_DEPTH {
            return Err(FtqcError::InvalidSolovayKitaevConfig(format!(
                "base_depth {} exceeds maximum {}",
                self.base_depth, MAX_BASE_DEPTH
            )));
        }
        if self.max_base_entries < 24 {
            return Err(FtqcError::InvalidSolovayKitaevConfig(format!(
                "max_base_entries {} must be >= 24 to hold the Clifford group",
                self.max_base_entries
            )));
        }
        if self.recursion_depth > MAX_RECURSION_DEPTH {
            return Err(FtqcError::InvalidSolovayKitaevConfig(format!(
                "recursion_depth {} exceeds maximum {}",
                self.recursion_depth, MAX_RECURSION_DEPTH
            )));
        }
        if let Some(eps) = self.epsilon {
            if !eps.is_finite() || eps <= 0.0 {
                return Err(FtqcError::InvalidSolovayKitaevConfig(format!(
                    "epsilon must be finite and > 0 (got {eps})"
                )));
            }
        }
        if !self.exact_tolerance.is_finite() || self.exact_tolerance <= 0.0 {
            return Err(FtqcError::InvalidSolovayKitaevConfig(format!(
                "exact_tolerance must be finite and > 0 (got {})",
                self.exact_tolerance
            )));
        }
        if self.max_gates == 0 {
            return Err(FtqcError::InvalidSolovayKitaevConfig(
                "max_gates must be >= 1".to_string(),
            ));
        }
        Ok(())
    }
}

/// Output of decomposing a single-qubit unitary into `{h, s, sdg, t, tdg}`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SolovayKitaevResult {
    /// Simplified gate sequence in execution order (`gates[0]` applied first).
    pub gates: Vec<CliffordTGate>,
    /// Exact number of `T` / `Tdg` gates in `gates`.
    pub t_count: usize,
    /// Achieved phase-invariant spectral operator distance `min_phi ||U - e^{i phi} U_approx||_2`.
    pub error: f64,
    /// `true` iff an exact Clifford or single-`T` dihedral fast path succeeded without recursion.
    pub exact_fast_path: bool,
    /// Recursion depth used (`0` for exact fast paths or base-net lookup).
    pub recursion_depth_used: usize,
    /// Global phase `phi` (radians) minimizing `||U - e^{i phi} U_approx||_2`.
    pub global_phase_rad: f64,
}

/// Summary report returned by [`SolovayKitaevDecomposition::compile_to_clifford_t`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SolovayKitaevReport {
    /// Total single-qubit rotations synthesized into `{h, s, sdg, t, tdg}`.
    pub total_rotations_lowered: usize,
    /// Count of rotations satisfied by exact Clifford / `k * pi/4` fast paths.
    pub exact_fast_path_hits: usize,
    /// Count of rotations requiring recursive Solovay–Kitaev synthesis.
    pub recursive_syntheses: usize,
    /// Maximum spectral operator error across all lowered single-qubit gates.
    pub worst_gate_error: f64,
    /// Triangle-inequality upper bound (sum of per-gate spectral errors).
    pub accumulated_error_bound: f64,
    /// Total `T` / `Tdg` gates emitted for the lowered rotations.
    pub total_t_gates_emitted: usize,
    /// Exact FTQC resource report computed on the output circuit.
    pub resources: CircuitFtqcResources,
}

/// Exact peephole simplifier over `{H, S, Sdg, T, Tdg}` preserving matrix equivalence `< 1e-14`.
///
/// Repeatedly cancels `H H -> I` and collapses adjacent diagonal phase runs `{S, Sdg, T, Tdg}`
/// modulo `T^8 = I` into minimal canonical sequences.
pub fn peephole_simplify(gates: &[CliffordTGate]) -> Vec<CliffordTGate> {
    let mut out: Vec<CliffordTGate> = Vec::with_capacity(gates.len());
    let mut i = 0usize;
    while i < gates.len() {
        if let Some(p) = gates[i].z8_power() {
            let mut acc = p;
            let mut j = i + 1;
            while j < gates.len() {
                if let Some(q) = gates[j].z8_power() {
                    acc = (acc + q) % 8;
                    j += 1;
                } else {
                    break;
                }
            }
            // Merge with any trailing diagonal run already sitting on `out`.
            while let Some(&top) = out.last() {
                if let Some(tp) = top.z8_power() {
                    acc = (acc + tp) % 8;
                    out.pop();
                } else {
                    break;
                }
            }
            out.extend_from_slice(&exact_rz_k_pi_4(acc));
            i = j;
        } else {
            // `H` gate: cancels immediately with a trailing `H`.
            if out.last() == Some(&CliffordTGate::H) {
                out.pop();
            } else {
                out.push(CliffordTGate::H);
            }
            i += 1;
        }
    }
    out
}

/// Pure-Rust Dawson–Nielsen `SolovayKitaevDecomposition` synthesizer.
#[derive(Clone, Debug)]
pub struct SolovayKitaevDecomposition {
    config: SolovayKitaevConfig,
    net: BasicApproximationNet,
}

impl SolovayKitaevDecomposition {
    /// Constructs a new synthesizer, precomputing the deterministic Clifford+T basic net.
    pub fn new(config: SolovayKitaevConfig) -> Result<Self, FtqcError> {
        config.validate()?;
        let net = BasicApproximationNet::build(config.base_depth, config.max_base_entries);
        Ok(Self { config, net })
    }

    /// Accessor for the active configuration.
    #[inline]
    pub fn config(&self) -> &SolovayKitaevConfig {
        &self.config
    }

    /// Accessor for the precomputed basic approximation net.
    #[inline]
    pub fn net(&self) -> &BasicApproximationNet {
        &self.net
    }

    /// Recursive Dawson–Nielsen synthesis returning an unsimplified sequence matching `target`
    /// in `SU(2)` up to global phase.
    fn sk_recurse(
        &self,
        target: &Matrix2x2,
        depth: usize,
    ) -> Result<Vec<CliffordTGate>, FtqcError> {
        let q_target = Su2Quat::from_su2_matrix(target);
        if depth == 0 {
            let (entry, _) = self.net.find_nearest(q_target);
            return Ok(entry.gates.clone());
        }

        // Exact shortcut inside recursion keeps sub-approximations exact when hit.
        if let Some((exact_seq, _)) =
            try_exact_unitary(q_target, &self.net, self.config.exact_tolerance)
        {
            return Ok(exact_seq);
        }

        let u_prev_seq = self.sk_recurse(target, depth - 1)?;
        let u_prev_mat = evaluate_sequence_quat(&u_prev_seq).to_matrix();
        let delta = target.matmul(&u_prev_mat.adjoint());

        // Fast exit if already exact within tolerance.
        if phase_invariant_distance(&delta, &Matrix2x2::identity()) <= self.config.exact_tolerance {
            return Ok(u_prev_seq);
        }

        let (v, w) = group_commutator_decompose(&delta)?;
        let v_seq = self.sk_recurse(&v, depth - 1)?;
        let w_seq = self.sk_recurse(&w, depth - 1)?;
        let v_inv = invert_sequence(&v_seq);
        let w_inv = invert_sequence(&w_seq);

        // Execution order for `V W V† W† U_{n-1}` is `[U_{n-1}, W†, V†, W, V]`.
        let raw_len = u_prev_seq.len() + w_inv.len() + v_inv.len() + w_seq.len() + v_seq.len();
        let mut combined = Vec::with_capacity(raw_len);
        combined.extend_from_slice(&u_prev_seq);
        combined.extend_from_slice(&w_inv);
        combined.extend_from_slice(&v_inv);
        combined.extend_from_slice(&w_seq);
        combined.extend_from_slice(&v_seq);
        let simplified = peephole_simplify(&combined);
        if simplified.len() > self.config.max_gates {
            return Err(FtqcError::InvalidSolovayKitaevConfig(format!(
                "synthesized gate count {} exceeded max_gates {}",
                simplified.len(),
                self.config.max_gates
            )));
        }
        Ok(simplified)
    }

    /// Decomposes an arbitrary `2x2` unitary matrix using `self.config.recursion_depth`.
    pub fn decompose_unitary(&self, u: &Matrix2x2) -> Result<SolovayKitaevResult, FtqcError> {
        self.decompose_unitary_at_depth(u, self.config.recursion_depth)
    }

    /// Decomposes an arbitrary `2x2` unitary matrix at an explicit recursion `depth`.
    pub fn decompose_unitary_at_depth(
        &self,
        u: &Matrix2x2,
        depth: usize,
    ) -> Result<SolovayKitaevResult, FtqcError> {
        if depth > MAX_RECURSION_DEPTH {
            return Err(FtqcError::InvalidSolovayKitaevConfig(format!(
                "recursion_depth {} exceeds maximum {}",
                depth, MAX_RECURSION_DEPTH
            )));
        }
        let (u_su2, _) = normalize_to_su2(u, "decompose_unitary")?;
        let q_target = Su2Quat::from_su2_matrix(&u_su2);

        // 1. Exact Clifford (0 T) / single-T dihedral (1 T) fast paths.
        if let Some((exact_seq, _)) =
            try_exact_unitary(q_target, &self.net, self.config.exact_tolerance)
        {
            let simplified = peephole_simplify(&exact_seq);
            let approx = evaluate_sequence_matrix(&simplified);
            let (error, global_phase_rad) = phase_invariant_distance_with_phase(u, &approx);
            return Ok(SolovayKitaevResult {
                t_count: count_t_gates(&simplified),
                gates: simplified,
                error,
                exact_fast_path: true,
                recursion_depth_used: 0,
                global_phase_rad,
            });
        }

        // 2. Recursive Dawson–Nielsen synthesis.
        let raw = self.sk_recurse(&u_su2, depth)?;
        let simplified = peephole_simplify(&raw);
        let approx = evaluate_sequence_matrix(&simplified);
        let (error, global_phase_rad) = phase_invariant_distance_with_phase(u, &approx);

        if let Some(target_eps) = self.config.epsilon {
            if error > target_eps {
                return Err(FtqcError::ApproximationNotConverged {
                    achieved: error,
                    target: target_eps,
                    depth,
                });
            }
        }

        Ok(SolovayKitaevResult {
            t_count: count_t_gates(&simplified),
            gates: simplified,
            error,
            exact_fast_path: false,
            recursion_depth_used: depth,
            global_phase_rad,
        })
    }

    /// Helper for lowering a single-qubit `rz`/`rx`/`ry` rotation with exact `k*pi/4` shortcut.
    fn lower_axis_rotation(
        &self,
        gate: &str,
        angle_rad: f64,
        depth: usize,
    ) -> Result<SolovayKitaevResult, FtqcError> {
        let exact_opt = match gate {
            "rz" | "p" | "u1" => try_exact_rz(angle_rad, self.config.exact_tolerance),
            "rx" => try_exact_rx(angle_rad, self.config.exact_tolerance),
            "ry" => try_exact_ry(angle_rad, self.config.exact_tolerance),
            _ => None,
        };
        let target_mat = match gate {
            "rz" | "p" | "u1" => matrix_rz(Angle::from_radians(angle_rad)),
            "rx" => matrix_rx(Angle::from_radians(angle_rad)),
            "ry" => matrix_ry(Angle::from_radians(angle_rad)),
            _ => unreachable!(),
        };
        if let Some(seq) = exact_opt {
            let simplified = peephole_simplify(&seq);
            let approx = evaluate_sequence_matrix(&simplified);
            let (error, global_phase_rad) =
                phase_invariant_distance_with_phase(&target_mat, &approx);
            let p_shift = if matches!(gate, "p" | "u1") {
                0.5 * angle_rad
            } else {
                0.0
            };
            return Ok(SolovayKitaevResult {
                t_count: count_t_gates(&simplified),
                gates: simplified,
                error,
                exact_fast_path: true,
                recursion_depth_used: 0,
                global_phase_rad: wrap_phase(global_phase_rad + p_shift),
            });
        }

        let mut res = self.decompose_unitary_at_depth(&target_mat, depth)?;
        if matches!(gate, "p" | "u1") {
            res.global_phase_rad = wrap_phase(res.global_phase_rad + 0.5 * angle_rad);
        }
        Ok(res)
    }

    /// Lowers all arbitrary static single-qubit rotations (and 2Q `rzz`/`cp`/`crz` rotations)
    /// in `circuit` into `{h, s, sdg, t, tdg}`, preserving 2Q Clifford/Toffoli structure,
    /// measurements, resets, barriers, and global phase bookkeeping.
    ///
    /// Guarantees the resulting circuit passes [`estimate_ftqc_resources`] with
    /// `is_exact_clifford_t == true` (when no unbounded loops or unsupported gates exist).
    pub fn compile_to_clifford_t(
        &self,
        circuit: &Circuit,
    ) -> Result<(Circuit, SolovayKitaevReport), FtqcError> {
        let n_q = circuit.num_qubits();
        let n_c = circuit.num_classical_bits();
        let mut out = Circuit::new(format!("{}_clifford_t", circuit.name));
        for reg in &circuit.quantum_registers {
            out.add_quantum_register(&reg.name, reg.size)
                .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
        }
        for reg in &circuit.classical_registers {
            out.add_classical_register(&reg.name, reg.size)
                .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
        }
        let mut gphase = eval_finite(&circuit.global_phase, "circuit.global_phase")?;
        let mut total_rotations_lowered = 0usize;
        let mut exact_fast_path_hits = 0usize;
        let mut recursive_syntheses = 0usize;
        let mut worst_gate_error = 0.0f64;
        let mut accumulated_error_bound = 0.0f64;
        let mut total_t_gates_emitted = 0usize;

        let order = circuit
            .graph
            .deterministic_topological_order()
            .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;

        let emit_seq = |out: &mut Circuit,
                        q: qcc::ir::QubitId,
                        seq: &[CliffordTGate]|
         -> Result<(), FtqcError> {
            for g in seq {
                out.add_operation(Operation::custom_gate(g.mnemonic(), vec![q], vec![]))
                    .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
            }
            Ok(())
        };

        let mut record_res = |res: &SolovayKitaevResult| {
            total_rotations_lowered += 1;
            if res.exact_fast_path {
                exact_fast_path_hits += 1;
            } else {
                recursive_syntheses += 1;
            }
            worst_gate_error = worst_gate_error.max(res.error);
            accumulated_error_bound += res.error;
            total_t_gates_emitted += res.t_count;
            gphase += res.global_phase_rad;
        };

        let depth = self.config.recursion_depth;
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
                        ("rz" | "rx" | "ry" | "p" | "u1", 1, 1) => {
                            let angle = eval_finite(&parameters[0], &name)?;
                            let res = self.lower_axis_rotation(&name, angle, depth)?;
                            emit_seq(&mut out, qubits[0], &res.gates)?;
                            record_res(&res);
                        }
                        ("u" | "u3", 1, 3) => {
                            let t = eval_finite(&parameters[0], &name)?;
                            let p = eval_finite(&parameters[1], &name)?;
                            let l = eval_finite(&parameters[2], &name)?;
                            let mat = matrix_u3(
                                Angle::from_radians(t),
                                Angle::from_radians(p),
                                Angle::from_radians(l),
                            );
                            let res = self.decompose_unitary_at_depth(&mat, depth)?;
                            emit_seq(&mut out, qubits[0], &res.gates)?;
                            record_res(&res);
                        }
                        ("rzz", 2, 1) => {
                            let angle = eval_finite(&parameters[0], &name)?;
                            let res = self.lower_axis_rotation("rz", angle, depth)?;
                            out.add_operation(Operation::custom_gate(
                                "cx",
                                vec![qubits[0], qubits[1]],
                                vec![],
                            ))
                            .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
                            emit_seq(&mut out, qubits[1], &res.gates)?;
                            out.add_operation(Operation::custom_gate(
                                "cx",
                                vec![qubits[0], qubits[1]],
                                vec![],
                            ))
                            .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
                            record_res(&res);
                        }
                        ("crz", 2, 1) => {
                            let angle = eval_finite(&parameters[0], &name)?;
                            let r1 = self.lower_axis_rotation("rz", 0.5 * angle, depth)?;
                            let r2 = self.lower_axis_rotation("rz", -0.5 * angle, depth)?;
                            emit_seq(&mut out, qubits[1], &r1.gates)?;
                            out.add_operation(Operation::custom_gate(
                                "cx",
                                vec![qubits[0], qubits[1]],
                                vec![],
                            ))
                            .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
                            emit_seq(&mut out, qubits[1], &r2.gates)?;
                            out.add_operation(Operation::custom_gate(
                                "cx",
                                vec![qubits[0], qubits[1]],
                                vec![],
                            ))
                            .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
                            record_res(&r1);
                            record_res(&r2);
                        }
                        ("cp", 2, 1) => {
                            let angle = eval_finite(&parameters[0], &name)?;
                            let half = 0.5 * angle;
                            // CP(theta) = P(half)(c) P(half)(t) CX(c,t) P(-half)(t) CX(c,t)
                            let r_c = self.lower_axis_rotation("p", half, depth)?;
                            let r_t1 = self.lower_axis_rotation("p", half, depth)?;
                            let r_t2 = self.lower_axis_rotation("p", -half, depth)?;
                            emit_seq(&mut out, qubits[0], &r_c.gates)?;
                            emit_seq(&mut out, qubits[1], &r_t1.gates)?;
                            out.add_operation(Operation::custom_gate(
                                "cx",
                                vec![qubits[0], qubits[1]],
                                vec![],
                            ))
                            .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
                            emit_seq(&mut out, qubits[1], &r_t2.gates)?;
                            out.add_operation(Operation::custom_gate(
                                "cx",
                                vec![qubits[0], qubits[1]],
                                vec![],
                            ))
                            .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
                            record_res(&r_c);
                            record_res(&r_t1);
                            record_res(&r_t2);
                        }
                        ("cs", 2, 0) => {
                            let c = qubits[0];
                            let t = qubits[1];
                            for (g, qs) in [
                                ("t", vec![c]),
                                ("t", vec![t]),
                                ("cx", vec![c, t]),
                                ("tdg", vec![t]),
                                ("cx", vec![c, t]),
                            ] {
                                out.add_operation(Operation::custom_gate(g, qs, vec![]))
                                    .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
                            }
                        }
                        ("csdg", 2, 0) => {
                            let c = qubits[0];
                            let t = qubits[1];
                            for (g, qs) in [
                                ("cx", vec![c, t]),
                                ("t", vec![t]),
                                ("cx", vec![c, t]),
                                ("tdg", vec![t]),
                                ("tdg", vec![c]),
                            ] {
                                out.add_operation(Operation::custom_gate(g, qs, vec![]))
                                    .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
                            }
                        }
                        ("csx", 2, 0) => {
                            let c = qubits[0];
                            let t = qubits[1];
                            for (g, qs) in [
                                ("h", vec![t]),
                                ("t", vec![c]),
                                ("t", vec![t]),
                                ("cx", vec![c, t]),
                                ("tdg", vec![t]),
                                ("cx", vec![c, t]),
                                ("h", vec![t]),
                            ] {
                                out.add_operation(Operation::custom_gate(g, qs, vec![]))
                                    .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
                            }
                        }
                        (
                            "id" | "x" | "y" | "z" | "h" | "s" | "sdg" | "t" | "tdg" | "sx"
                            | "sxdg",
                            1,
                            0,
                        )
                        | ("cx" | "cnot" | "cz" | "cy" | "swap" | "ecr", 2, 0)
                        | ("ccx" | "toffoli" | "ccz", 3, 0) => {
                            out.add_operation(Operation::custom_gate(
                                &name,
                                qubits.clone(),
                                parameters.clone(),
                            ))
                            .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
                        }
                        _ => {
                            return Err(FtqcError::UnsupportedOperation {
                                op: name,
                                reason: format!(
                                    "arity {} with {} parameter(s) unsupported by Solovay-Kitaev lowering",
                                    qubits.len(),
                                    parameters.len()
                                ),
                            });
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
                    if destination.0 >= n_c {
                        return Err(FtqcError::InvalidWireIndex {
                            kind: "classical bit",
                            index: destination.0,
                            capacity: n_c,
                        });
                    }
                    out.add_operation(Operation::Measure {
                        qubit: *qubit,
                        destination: *destination,
                    })
                    .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
                }
                Operation::Reset { qubit } => {
                    out.add_operation(Operation::Reset { qubit: *qubit })
                        .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
                }
                Operation::Barrier { qubits } => {
                    out.add_operation(Operation::Barrier {
                        qubits: qubits.clone(),
                    })
                    .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
                }
                Operation::BoxBoundary { .. } => {
                    out.add_operation(node.operation.clone())
                        .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
                }
                Operation::Classical { .. } | Operation::ControlFlow { .. } => {
                    return Err(FtqcError::UnsupportedOperation {
                        op: format!("{:?}", node.operation),
                        reason: "dynamic/classical ops must be lowered per basic block".to_string(),
                    });
                }
            }
        }

        out.set_global_phase(ParameterExpr::constant(wrap_phase(gphase)));
        let resources = estimate_ftqc_resources(&out)?;
        let report = SolovayKitaevReport {
            total_rotations_lowered,
            exact_fast_path_hits,
            recursive_syntheses,
            worst_gate_error,
            accumulated_error_bound,
            total_t_gates_emitted,
            resources,
        };
        Ok((out, report))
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

#[inline]
fn wrap_phase(phi: f64) -> f64 {
    let w = (phi + PI).rem_euclid(2.0 * PI) - PI;
    if w == 0.0 {
        0.0
    } else {
        w
    }
}
