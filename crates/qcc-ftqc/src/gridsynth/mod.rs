//! Pure-Rust Ross–Selinger / Gridsynth `Rz(theta)` synthesis with `O(log(1/eps))` `T`-count
//! scaling (`ADR-0015`, Track C Phase C1).
//!
//! Zero `unsafe`, zero external crates, strictly deterministic.

pub mod bigint;
pub mod diophantine;
pub mod exact_synth;
pub mod grid;
pub mod ring;

use std::f64::consts::PI;

use serde::{Deserialize, Serialize};

use qcc::ir::circuit::Circuit;
use qcc::ir::operation::Operation;
use qcc::ir::parameter::ParameterExpr;
use qcc::ir::wire::QubitId;
use qcc::quantum::gate_matrix::matrix_rz;
use qcc::quantum::parameter::Angle;

use crate::error::FtqcError;
use crate::gridsynth::diophantine::solve_norm_equation;
use crate::gridsynth::exact_synth::synthesize_exact_domega;
use crate::gridsynth::grid::enumerate_grid_candidates;
use crate::gridsynth::ring::DOmega;
use crate::resources::{estimate_ftqc_resources, CircuitFtqcResources};
use crate::solovay_kitaev::{
    count_t_gates, evaluate_sequence_matrix, peephole_simplify,
    phase_invariant_distance_with_phase, try_exact_rz, CliffordTGate,
};

/// Configuration for Ross–Selinger / Gridsynth `Rz(theta)` synthesis.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GridsynthConfig {
    /// Target upper bound on phase-invariant spectral operator error (`> 0`).
    pub epsilon: f64,
    /// Maximum grid candidates enumerated per exponent `k`.
    pub max_candidates: usize,
    /// Maximum factoring steps per candidate norm equation (easy-factoring budget).
    pub max_factor_steps: usize,
}

impl Default for GridsynthConfig {
    fn default() -> Self {
        Self {
            epsilon: 1e-7,
            max_candidates: 256,
            max_factor_steps: 1_000,
        }
    }
}

impl GridsynthConfig {
    /// Validates all configuration parameters fail-closed.
    pub fn validate(&self) -> Result<(), FtqcError> {
        if !self.epsilon.is_finite() || self.epsilon <= 0.0 || self.epsilon >= 1.0 {
            return Err(FtqcError::GridsynthError(format!(
                "epsilon must be finite in (0, 1) (got {})",
                self.epsilon
            )));
        }
        if self.max_candidates == 0 {
            return Err(FtqcError::GridsynthError(
                "max_candidates must be >= 1".to_string(),
            ));
        }
        if self.max_factor_steps == 0 {
            return Err(FtqcError::GridsynthError(
                "max_factor_steps must be >= 1".to_string(),
            ));
        }
        Ok(())
    }
}

/// Output of synthesizing a single `Rz(theta)` gate via Ross–Selinger / Gridsynth.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GridsynthResult {
    /// Synthesized gate sequence in QCC execution order (`gates[0]` applied first).
    pub gates: Vec<CliffordTGate>,
    /// Exact number of `T` / `Tdg` gates in `gates`.
    pub t_count: usize,
    /// Exact number of Clifford gates (`H`, `S`, `Sdg`) in `gates`.
    pub clifford_count: usize,
    /// Verified phase-invariant spectral operator error `min_phi ||U_approx - e^{i phi} Rz(theta)||_2`.
    pub approx_error: f64,
    /// Global phase `phi` minimizing `||Rz(theta) - e^{i phi} U_approx||_2`.
    pub global_phase_rad: f64,
    /// Exact smallest denominator exponent `k` of the synthesized `D[omega]` matrix (`0` for exact fast paths).
    pub exact_sde: usize,
}

/// Result of lowering an entire [`Circuit`] to exact `Clifford+T` using Gridsynth.
#[derive(Clone, Debug)]
pub struct GridsynthCircuitResult {
    /// Synthesized `Clifford+T` circuit (`{h, s, sdg, t, tdg, cx, ccx, ccz, ...}`).
    pub circuit: Circuit,
    /// Total single-qubit `Rz`-equivalent rotations lowered.
    pub total_rotations_lowered: usize,
    /// Exact `k * pi/4` fast-path hits (`0` or `1` `T`).
    pub exact_fast_path_hits: usize,
    /// Per-rotation error budget used (`epsilon / max(1, non_exact_rotations)`).
    pub per_rotation_epsilon: f64,
    /// Worst verified per-rotation operator-norm error.
    pub worst_gate_error: f64,
    /// Triangle-inequality upper bound across all lowered rotations.
    pub accumulated_error_bound: f64,
    /// Exact FTQC resource summary on `circuit`.
    pub resources: CircuitFtqcResources,
}

#[inline]
fn wrap_angle(theta: f64) -> f64 {
    let w = (theta + PI).rem_euclid(2.0 * PI) - PI;
    if w == 0.0 {
        0.0
    } else {
        w
    }
}

/// Synthesizes `Rz(theta)` into `{H, S, Sdg, T, Tdg}` with guaranteed
/// `phase_invariant_distance <= config.epsilon` and `O(log(1/epsilon))` `T`-count scaling.
pub fn synthesize_rz_gridsynth(
    theta: f64,
    config: &GridsynthConfig,
) -> Result<GridsynthResult, FtqcError> {
    config.validate()?;
    if !theta.is_finite() {
        return Err(FtqcError::NonFiniteParameter {
            context: "synthesize_rz_gridsynth".to_string(),
            value: theta.to_string(),
        });
    }

    let theta_norm = wrap_angle(theta);
    let target_mat = matrix_rz(Angle::from_radians(theta_norm));

    // 1. O(1) exact fast path for Clifford (k*pi/2 -> 0 T) and odd k*pi/4 (1 T) angles.
    if let Some(exact_seq) = try_exact_rz(theta_norm, 1e-12_f64.min(config.epsilon * 0.1)) {
        let simplified = peephole_simplify(&exact_seq);
        let approx = evaluate_sequence_matrix(&simplified);
        let (err, gphase) = phase_invariant_distance_with_phase(&target_mat, &approx);
        if err <= config.epsilon {
            let t_count = count_t_gates(&simplified);
            let clifford_count = simplified.len() - t_count;
            return Ok(GridsynthResult {
                gates: simplified,
                t_count,
                clifford_count,
                approx_error: err,
                global_phase_rad: gphase,
                exact_sde: 0,
            });
        }
    }

    // 2. Ross–Selinger search over denominator exponent `k` starting near `1.5 * log2(1/eps)`.
    //    Since `s = sqrt(2)^k`, the 4D region volume scales as `s^4 * eps^3 = 2^(2k) * eps^3`,
    //    so solutions first appear at `k ≈ 1.5 * log2(1/eps)` with optimal `T ≈ 3 * log2(1/eps)`.
    let log_inv_eps = (1.0 / config.epsilon).log2();
    let k_start = ((1.5 * log_inv_eps).floor() as isize).max(2) as usize;
    let k_max = k_start + 32;

    for k in k_start..=k_max {
        let candidates =
            enumerate_grid_candidates(theta_norm, config.epsilon, k, config.max_candidates);
        for (u_hat, xi) in candidates {
            let Some(t_hat) = solve_norm_equation(&xi, config.max_factor_steps) else {
                continue;
            };
            let u = DOmega::new(u_hat, k);
            let t = DOmega::new(t_hat, k);
            if !DOmega::is_unit_column(&u, &t) {
                continue;
            }
            let sde = u.sde_abs_sq().max(t.sde_abs_sq());
            let Ok(gates) = synthesize_exact_domega(&u, &t) else {
                continue;
            };
            let approx = evaluate_sequence_matrix(&gates);
            let (err, gphase) = phase_invariant_distance_with_phase(&target_mat, &approx);
            if err <= config.epsilon {
                let t_count = count_t_gates(&gates);
                let clifford_count = gates.len() - t_count;
                return Ok(GridsynthResult {
                    gates,
                    t_count,
                    clifford_count,
                    approx_error: err,
                    global_phase_rad: gphase,
                    exact_sde: sde,
                });
            }
        }
    }

    Err(FtqcError::GridsynthError(format!(
        "failed to synthesize Rz({theta}) within epsilon={:.3e} up to k={k_max}",
        config.epsilon
    )))
}

/// ZYZ Euler decomposition of `U3(theta, phi, lambda) = Rz(phi) Ry(theta) Rz(lambda)`
/// (in execution order: `[Rz(lambda), H, Rz(theta), H, Rz(phi)]` up to global phase).
/// Note: `Ry(theta) = S * H * Rz(theta) * H * Sdg`, so in QCC execution order:
/// `[Sdg, H, Rz(theta), H, S]`.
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

fn push_gate(circuit: &mut Circuit, name: &str, qubits: Vec<QubitId>) -> Result<(), FtqcError> {
    circuit
        .add_operation(Operation::custom_gate(name, qubits, vec![]))
        .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
    Ok(())
}

fn emit_seq(circuit: &mut Circuit, q: QubitId, gates: &[CliffordTGate]) -> Result<(), FtqcError> {
    for g in gates {
        push_gate(circuit, g.mnemonic(), vec![q])?;
    }
    Ok(())
}

fn emit_cs(circuit: &mut Circuit, c: QubitId, t: QubitId, dagger: bool) -> Result<(), FtqcError> {
    // Exact CS(c, t) = T(c) T(t) CX(c, t) Tdg(t) CX(c, t) -> 3 T, T-depth 2.
    if !dagger {
        push_gate(circuit, "t", vec![c])?;
        push_gate(circuit, "t", vec![t])?;
        push_gate(circuit, "cx", vec![c, t])?;
        push_gate(circuit, "tdg", vec![t])?;
        push_gate(circuit, "cx", vec![c, t])
    } else {
        push_gate(circuit, "cx", vec![c, t])?;
        push_gate(circuit, "t", vec![t])?;
        push_gate(circuit, "cx", vec![c, t])?;
        push_gate(circuit, "tdg", vec![t])?;
        push_gate(circuit, "tdg", vec![c])
    }
}

/// Lowers an entire static [`Circuit`] into `{H, S, Sdg, T, Tdg, CX, ...}` using Ross–Selinger
/// Gridsynth, splitting `config.epsilon` evenly across all arbitrary single-qubit rotations.
pub fn decompose_circuit_gridsynth(
    circuit: &Circuit,
    config: &GridsynthConfig,
) -> Result<GridsynthCircuitResult, FtqcError> {
    config.validate()?;
    let n_q = circuit.num_qubits();
    let n_c = circuit.num_classical_bits();
    let order = circuit
        .graph
        .deterministic_topological_order()
        .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;

    // First pass: count how many arbitrary Rz syntheses will be required for exact error budgeting.
    let mut approx_rot_count = 0usize;
    let exact_tol = 1e-12_f64.min(config.epsilon * 0.1);
    for &op_id in &order {
        let Some(node) = circuit.graph.get_node(op_id) else {
            continue;
        };
        if let Operation::Gate {
            gate_name,
            qubits,
            parameters,
        } = &node.operation
        {
            let name = gate_name.to_ascii_lowercase();
            match (name.as_str(), qubits.len(), parameters.len()) {
                ("rz" | "rx" | "ry" | "p" | "u1" | "rzz", _, 1) => {
                    let ang = eval_finite(&parameters[0], &name)?;
                    if try_exact_rz(ang, exact_tol).is_none() {
                        approx_rot_count += 1;
                    }
                }
                ("crz", 2, 1) => {
                    let half = 0.5 * eval_finite(&parameters[0], &name)?;
                    if try_exact_rz(half, exact_tol).is_none() {
                        approx_rot_count += 2;
                    }
                }
                ("cp", 2, 1) => {
                    let half = 0.5 * eval_finite(&parameters[0], &name)?;
                    if try_exact_rz(half, exact_tol).is_none() {
                        approx_rot_count += 3;
                    }
                }
                ("u" | "u3", 1, 3) => {
                    let t = eval_finite(&parameters[0], &name)?;
                    let p = eval_finite(&parameters[1], &name)?;
                    let l = eval_finite(&parameters[2], &name)?;
                    for ang in [t, p, l] {
                        if try_exact_rz(ang, exact_tol).is_none() {
                            approx_rot_count += 1;
                        }
                    }
                }
                _ => {}
            }
        }
    }

    let per_rot_eps = config.epsilon / (approx_rot_count.max(1) as f64);
    let rot_cfg = GridsynthConfig {
        epsilon: per_rot_eps,
        max_candidates: config.max_candidates,
        max_factor_steps: config.max_factor_steps,
    };

    let mut out = Circuit::new(format!("{}_gridsynth", circuit.name));
    for reg in &circuit.quantum_registers {
        out.add_quantum_register(&reg.name, reg.size)
            .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
    }
    for reg in &circuit.classical_registers {
        out.add_classical_register(&reg.name, reg.size)
            .map_err(|e| FtqcError::InvalidCircuitGraph(e.to_string()))?;
    }

    let mut gphase = eval_finite(&circuit.global_phase, "circuit.global_phase")?;
    let mut extra_gphase = 0.0f64;
    let mut total_rotations_lowered = 0usize;
    let mut exact_fast_path_hits = 0usize;
    let mut worst_gate_error = 0.0f64;
    let mut accumulated_error_bound = 0.0f64;

    let mut record = |res: &GridsynthResult| {
        total_rotations_lowered += 1;
        if res.exact_sde == 0 {
            exact_fast_path_hits += 1;
        }
        worst_gate_error = worst_gate_error.max(res.approx_error);
        accumulated_error_bound += res.approx_error;
        gphase += res.global_phase_rad;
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
                    ("rz", 1, 1) => {
                        let ang = eval_finite(&parameters[0], &name)?;
                        let res = synthesize_rz_gridsynth(ang, &rot_cfg)?;
                        emit_seq(&mut out, qubits[0], &res.gates)?;
                        record(&res);
                    }
                    ("p" | "u1", 1, 1) => {
                        let ang = eval_finite(&parameters[0], &name)?;
                        let res = synthesize_rz_gridsynth(ang, &rot_cfg)?;
                        emit_seq(&mut out, qubits[0], &res.gates)?;
                        record(&res);
                        extra_gphase += 0.5 * ang;
                    }
                    ("rx", 1, 1) => {
                        let ang = eval_finite(&parameters[0], &name)?;
                        let res = synthesize_rz_gridsynth(ang, &rot_cfg)?;
                        push_gate(&mut out, "h", vec![qubits[0]])?;
                        emit_seq(&mut out, qubits[0], &res.gates)?;
                        push_gate(&mut out, "h", vec![qubits[0]])?;
                        record(&res);
                    }
                    ("ry", 1, 1) => {
                        let ang = eval_finite(&parameters[0], &name)?;
                        let res = synthesize_rz_gridsynth(ang, &rot_cfg)?;
                        push_gate(&mut out, "sdg", vec![qubits[0]])?;
                        push_gate(&mut out, "h", vec![qubits[0]])?;
                        emit_seq(&mut out, qubits[0], &res.gates)?;
                        push_gate(&mut out, "h", vec![qubits[0]])?;
                        push_gate(&mut out, "s", vec![qubits[0]])?;
                        record(&res);
                    }
                    ("u" | "u3", 1, 3) => {
                        let t = eval_finite(&parameters[0], &name)?;
                        let p = eval_finite(&parameters[1], &name)?;
                        let l = eval_finite(&parameters[2], &name)?;
                        // U3(t,p,l) = e^{i(p+l)/2} Rz(p) Ry(t) Rz(l)
                        let rl = synthesize_rz_gridsynth(l, &rot_cfg)?;
                        let rt = synthesize_rz_gridsynth(t, &rot_cfg)?;
                        let rp = synthesize_rz_gridsynth(p, &rot_cfg)?;
                        emit_seq(&mut out, qubits[0], &rl.gates)?;
                        push_gate(&mut out, "sdg", vec![qubits[0]])?;
                        push_gate(&mut out, "h", vec![qubits[0]])?;
                        emit_seq(&mut out, qubits[0], &rt.gates)?;
                        push_gate(&mut out, "h", vec![qubits[0]])?;
                        push_gate(&mut out, "s", vec![qubits[0]])?;
                        emit_seq(&mut out, qubits[0], &rp.gates)?;
                        record(&rl);
                        record(&rt);
                        record(&rp);
                        extra_gphase += 0.5 * (p + l);
                    }
                    ("rzz", 2, 1) => {
                        let ang = eval_finite(&parameters[0], &name)?;
                        let res = synthesize_rz_gridsynth(ang, &rot_cfg)?;
                        push_gate(&mut out, "cx", vec![qubits[0], qubits[1]])?;
                        emit_seq(&mut out, qubits[1], &res.gates)?;
                        push_gate(&mut out, "cx", vec![qubits[0], qubits[1]])?;
                        record(&res);
                    }
                    ("crz", 2, 1) => {
                        let half = 0.5 * eval_finite(&parameters[0], &name)?;
                        let r1 = synthesize_rz_gridsynth(half, &rot_cfg)?;
                        let r2 = synthesize_rz_gridsynth(-half, &rot_cfg)?;
                        emit_seq(&mut out, qubits[1], &r1.gates)?;
                        push_gate(&mut out, "cx", vec![qubits[0], qubits[1]])?;
                        emit_seq(&mut out, qubits[1], &r2.gates)?;
                        push_gate(&mut out, "cx", vec![qubits[0], qubits[1]])?;
                        record(&r1);
                        record(&r2);
                    }
                    ("cp", 2, 1) => {
                        let half = 0.5 * eval_finite(&parameters[0], &name)?;
                        let rc = synthesize_rz_gridsynth(half, &rot_cfg)?;
                        let rt1 = synthesize_rz_gridsynth(half, &rot_cfg)?;
                        let rt2 = synthesize_rz_gridsynth(-half, &rot_cfg)?;
                        emit_seq(&mut out, qubits[0], &rc.gates)?;
                        emit_seq(&mut out, qubits[1], &rt1.gates)?;
                        push_gate(&mut out, "cx", vec![qubits[0], qubits[1]])?;
                        emit_seq(&mut out, qubits[1], &rt2.gates)?;
                        push_gate(&mut out, "cx", vec![qubits[0], qubits[1]])?;
                        record(&rc);
                        record(&rt1);
                        record(&rt2);
                        extra_gphase += 0.5 * half; // P(half)*P(half)*P(-half) phase shift = half/2
                    }
                    ("cs", 2, 0) => emit_cs(&mut out, qubits[0], qubits[1], false)?,
                    ("csdg", 2, 0) => emit_cs(&mut out, qubits[0], qubits[1], true)?,
                    ("csx", 2, 0) => {
                        push_gate(&mut out, "h", vec![qubits[1]])?;
                        emit_cs(&mut out, qubits[0], qubits[1], false)?;
                        push_gate(&mut out, "h", vec![qubits[1]])?;
                    }
                    (
                        "id" | "x" | "y" | "z" | "h" | "s" | "sdg" | "t" | "tdg" | "sx" | "sxdg",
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
                                "arity {} with {} parameter(s) unsupported by Gridsynth lowering",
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

    out.set_global_phase(ParameterExpr::constant(wrap_angle(gphase + extra_gphase)));
    let resources = estimate_ftqc_resources(&out)?;
    Ok(GridsynthCircuitResult {
        circuit: out,
        total_rotations_lowered,
        exact_fast_path_hits,
        per_rotation_epsilon: per_rot_eps,
        worst_gate_error,
        accumulated_error_bound,
        resources,
    })
}
