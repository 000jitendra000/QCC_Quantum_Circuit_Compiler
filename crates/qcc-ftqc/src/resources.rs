//! Exact `Clifford+T` resource, `T`-count, and DAG `T`-depth estimation (`ADR-0015`, `V4-S08.P128`).
//!
//! Uses deterministic topological DAG traversal (zero `HashMap`/`HashSet`) and never silently
//! drops arbitrary non-`k * pi/4` rotations as zero `T` gates.

use std::collections::BTreeMap;
use std::f64::consts::PI;

use serde::{Deserialize, Serialize};

use qcc::ir::circuit::Circuit;
use qcc::ir::control_flow::ControlFlowOp;
use qcc::ir::operation::Operation;
use qcc::ir::parameter::ParameterExpr;

use crate::error::FtqcError;
use crate::mcx::logical_and::{ToffoliDecompositionMode, TOFFOLI_4T_COUNT, TOFFOLI_4T_DEPTH};

/// Exact tolerance for classifying angles as integer multiples of `pi/4`.
pub const CLIFFORD_T_ANGLE_TOL: f64 = 1e-12;

/// Amy et al. (2013) exact `Clifford+T` decomposition cost for `CCX` / `CCZ`.
pub const TOFFOLI_T_COUNT: usize = 7;
/// Amy et al. (2013) exact `T`-depth for `CCX` / `CCZ`.
pub const TOFFOLI_T_DEPTH: usize = 3;

/// Summary of an angle that does not land on an exact `k * pi/4` `Clifford+T` grid point.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NonCliffordTAngle {
    /// Gate mnemonic (e.g. `"rz"`, `"rx"`, `"ry"`, `"rzz"`).
    pub gate: String,
    /// Normalized finite rotation angle in radians.
    pub angle_rad: f64,
}

/// Exact `Clifford+T` fault-tolerant resource breakdown for a [`Circuit`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CircuitFtqcResources {
    /// Circuit name.
    pub circuit_name: String,
    /// Logical qubit count declared in the circuit.
    pub logical_qubits: usize,
    /// Classical bit count declared in the circuit.
    pub classical_bits: usize,
    /// Total Clifford unitary gate count (`0` `T` gates).
    pub clifford_count: usize,
    /// Exact `T`-count across `{t, tdg}`, odd-`pi/4` rotations, and `ccx`/`ccz` (`7` each).
    pub t_count: usize,
    /// Causal DAG `T`-depth respecting multi-qubit Clifford synchronization.
    pub t_depth: usize,
    /// Total `CNOT` / `CX` count (and `CZ`/`CY` 2Q Clifford count tracked in histogram).
    pub cnot_count: usize,
    /// Total measurement operations.
    pub measure_count: usize,
    /// Total active reset operations.
    pub reset_count: usize,
    /// Total arbitrary non-`k * pi/4` rotations requiring Solovay–Kitaev synthesis (Phase 129).
    pub non_clifford_t_angles: Vec<NonCliffordTAngle>,
    /// `true` iff every unitary gate decomposes exactly into `Clifford+T` without approximation.
    pub is_exact_clifford_t: bool,
    /// `true` iff the circuit contains a `WhileLoop` without an explicit `max_iterations` bound.
    pub has_unbounded_loop: bool,
    /// Deterministic alphabetical gate histogram.
    pub gate_histogram: BTreeMap<String, usize>,
}

/// Exact classification of a single rotation angle relative to the `pi/4` grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AngleClass {
    /// Exact integer multiple of `pi/2` (Clifford: `0` `T`).
    Clifford,
    /// Exact odd multiple of `pi/4` (`1` `T`, `T`-depth `+1`).
    SingleT,
    /// Arbitrary non-`k * pi/4` angle (requires Phase 129 approximation).
    NonCliffordT,
}

/// Evaluates a `ParameterExpr` into a finite `f64`, rejecting symbolic or non-finite values.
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

/// Classifies `angle_rad` against the exact `k * pi/4` lattice within `tol`.
pub fn classify_rotation_angle(angle_rad: f64, tol: f64) -> AngleClass {
    let quarter_pi = PI * 0.25;
    let scaled = angle_rad / quarter_pi;
    let nearest = scaled.round();
    if (scaled - nearest).abs() <= tol / quarter_pi.max(1e-12) {
        let k = (nearest as i64).rem_euclid(8);
        if k % 2 == 0 {
            AngleClass::Clifford
        } else {
            AngleClass::SingleT
        }
    } else {
        AngleClass::NonCliffordT
    }
}

#[derive(Default)]
struct Accumulator {
    clifford_count: usize,
    t_count: usize,
    cnot_count: usize,
    measure_count: usize,
    reset_count: usize,
    non_clifford_t_angles: Vec<NonCliffordTAngle>,
    has_unbounded_loop: bool,
    gate_histogram: BTreeMap<String, usize>,
}

impl Accumulator {
    fn merge_scaled(&mut self, other: &Accumulator, factor: usize) {
        self.clifford_count = self
            .clifford_count
            .saturating_add(other.clifford_count.saturating_mul(factor));
        self.t_count = self
            .t_count
            .saturating_add(other.t_count.saturating_mul(factor));
        self.cnot_count = self
            .cnot_count
            .saturating_add(other.cnot_count.saturating_mul(factor));
        self.measure_count = self
            .measure_count
            .saturating_add(other.measure_count.saturating_mul(factor));
        self.reset_count = self
            .reset_count
            .saturating_add(other.reset_count.saturating_mul(factor));
        if other.has_unbounded_loop {
            self.has_unbounded_loop = true;
        }
        for _ in 0..factor {
            self.non_clifford_t_angles
                .extend(other.non_clifford_t_angles.iter().cloned());
        }
        for (k, v) in &other.gate_histogram {
            *self.gate_histogram.entry(k.clone()).or_default() += v.saturating_mul(factor);
        }
    }

    fn max_with(&mut self, other: &Accumulator) {
        self.clifford_count = self.clifford_count.max(other.clifford_count);
        self.t_count = self.t_count.max(other.t_count);
        self.cnot_count = self.cnot_count.max(other.cnot_count);
        self.measure_count = self.measure_count.max(other.measure_count);
        self.reset_count = self.reset_count.max(other.reset_count);
        if other.has_unbounded_loop {
            self.has_unbounded_loop = true;
        }
        if other.non_clifford_t_angles.len() > self.non_clifford_t_angles.len() {
            self.non_clifford_t_angles = other.non_clifford_t_angles.clone();
        }
        for (k, &v) in &other.gate_histogram {
            let entry = self.gate_histogram.entry(k.clone()).or_default();
            *entry = (*entry).max(v);
        }
    }
}

fn accumulate_circuit(
    circuit: &Circuit,
    num_qubits: usize,
    num_clbits: usize,
    qubit_t_depth: &mut [usize],
    acc: &mut Accumulator,
    toffoli_mode: ToffoliDecompositionMode,
) -> Result<(), FtqcError> {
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
                for q in qubits {
                    if q.0 >= num_qubits {
                        return Err(FtqcError::InvalidWireIndex {
                            kind: "qubit",
                            index: q.0,
                            capacity: num_qubits,
                        });
                    }
                }
                *acc.gate_histogram.entry(name.clone()).or_default() += 1;

                match (name.as_str(), qubits.len(), parameters.len()) {
                    ("id" | "x" | "y" | "z" | "h" | "s" | "sdg", 1, 0) => {
                        acc.clifford_count += 1;
                    }
                    ("cx" | "cnot" | "cz" | "cy" | "swap" | "ecr", 2, 0) => {
                        acc.clifford_count += 1;
                        if matches!(name.as_str(), "cx" | "cnot") {
                            acc.cnot_count += 1;
                        } else if name == "swap" {
                            acc.cnot_count += 3;
                        }
                        let sync = qubit_t_depth[qubits[0].0].max(qubit_t_depth[qubits[1].0]);
                        qubit_t_depth[qubits[0].0] = sync;
                        qubit_t_depth[qubits[1].0] = sync;
                    }
                    ("t" | "tdg", 1, 0) => {
                        acc.t_count += 1;
                        qubit_t_depth[qubits[0].0] += 1;
                    }
                    ("ccx" | "toffoli" | "ccz", 3, 0) => {
                        let (tc, td) = match toffoli_mode {
                            ToffoliDecompositionMode::Standard7T => {
                                (TOFFOLI_T_COUNT, TOFFOLI_T_DEPTH)
                            }
                            ToffoliDecompositionMode::MeasurementAssisted4T => {
                                (TOFFOLI_4T_COUNT, TOFFOLI_4T_DEPTH)
                            }
                        };
                        acc.t_count += tc;
                        let sync = qubit_t_depth[qubits[0].0]
                            .max(qubit_t_depth[qubits[1].0])
                            .max(qubit_t_depth[qubits[2].0])
                            + td;
                        for q in qubits {
                            qubit_t_depth[q.0] = sync;
                        }
                    }
                    ("cs" | "csdg" | "csx", 2, 0) => {
                        // CS(a, b) = T(a) T(b) CX(a, b) Tdg(b) CX(a, b) -> 3 T, T-depth 2.
                        acc.t_count += 3;
                        acc.cnot_count += 2;
                        let sync = qubit_t_depth[qubits[0].0].max(qubit_t_depth[qubits[1].0]) + 2;
                        qubit_t_depth[qubits[0].0] = sync;
                        qubit_t_depth[qubits[1].0] = sync;
                    }
                    ("sx" | "sxdg", 1, 0) => {
                        // SX = exp(-i pi/4) H S H (Clifford, 0 T)
                        acc.clifford_count += 1;
                    }
                    ("rz" | "rx" | "ry" | "p" | "u1", 1, 1) => {
                        let angle = eval_finite(&parameters[0], &name)?;
                        match classify_rotation_angle(angle, CLIFFORD_T_ANGLE_TOL) {
                            AngleClass::Clifford => acc.clifford_count += 1,
                            AngleClass::SingleT => {
                                acc.t_count += 1;
                                qubit_t_depth[qubits[0].0] += 1;
                            }
                            AngleClass::NonCliffordT => {
                                acc.non_clifford_t_angles.push(NonCliffordTAngle {
                                    gate: name,
                                    angle_rad: angle,
                                });
                            }
                        }
                    }
                    ("cp" | "crz" | "rzz", 2, 1) => {
                        let angle = eval_finite(&parameters[0], &name)?;
                        let sync = qubit_t_depth[qubits[0].0].max(qubit_t_depth[qubits[1].0]);
                        match classify_rotation_angle(angle, CLIFFORD_T_ANGLE_TOL) {
                            AngleClass::Clifford => {
                                acc.clifford_count += 1;
                                qubit_t_depth[qubits[0].0] = sync;
                                qubit_t_depth[qubits[1].0] = sync;
                            }
                            AngleClass::SingleT => {
                                // `RZZ(pi/4)` lowers via `CX; RZ(pi/4); CX` -> 1 T, 2 CX.
                                // `CP(pi/4)` / `CRZ(pi/4)` lowers with `±pi/8` halves -> non-Clifford+T.
                                if name == "rzz" {
                                    acc.t_count += 1;
                                    acc.cnot_count += 2;
                                    let d = sync + 1;
                                    qubit_t_depth[qubits[0].0] = d;
                                    qubit_t_depth[qubits[1].0] = d;
                                } else {
                                    acc.non_clifford_t_angles.push(NonCliffordTAngle {
                                        gate: name,
                                        angle_rad: angle,
                                    });
                                    qubit_t_depth[qubits[0].0] = sync;
                                    qubit_t_depth[qubits[1].0] = sync;
                                }
                            }
                            AngleClass::NonCliffordT => {
                                acc.non_clifford_t_angles.push(NonCliffordTAngle {
                                    gate: name,
                                    angle_rad: angle,
                                });
                                qubit_t_depth[qubits[0].0] = sync;
                                qubit_t_depth[qubits[1].0] = sync;
                            }
                        }
                    }
                    _ => {
                        return Err(FtqcError::UnsupportedOperation {
                            op: name,
                            reason: format!(
                                "arity {} with {} parameter(s) has no exact Clifford+T model",
                                qubits.len(),
                                parameters.len()
                            ),
                        });
                    }
                }
            }
            Operation::Measure { qubit, destination } => {
                if qubit.0 >= num_qubits {
                    return Err(FtqcError::InvalidWireIndex {
                        kind: "qubit",
                        index: qubit.0,
                        capacity: num_qubits,
                    });
                }
                if destination.0 >= num_clbits {
                    return Err(FtqcError::InvalidWireIndex {
                        kind: "classical bit",
                        index: destination.0,
                        capacity: num_clbits,
                    });
                }
                acc.measure_count += 1;
            }
            Operation::Reset { qubit } => {
                if qubit.0 >= num_qubits {
                    return Err(FtqcError::InvalidWireIndex {
                        kind: "qubit",
                        index: qubit.0,
                        capacity: num_qubits,
                    });
                }
                acc.reset_count += 1;
            }
            Operation::Barrier { qubits } | Operation::BoxBoundary { qubits, .. } => {
                for q in qubits {
                    if q.0 >= num_qubits {
                        return Err(FtqcError::InvalidWireIndex {
                            kind: "qubit",
                            index: q.0,
                            capacity: num_qubits,
                        });
                    }
                }
            }
            Operation::Classical { .. } => {}
            Operation::ControlFlow { op: cf, .. } => {
                accumulate_control_flow(
                    cf,
                    num_qubits,
                    num_clbits,
                    qubit_t_depth,
                    acc,
                    toffoli_mode,
                )?;
            }
        }
    }
    Ok(())
}

fn accumulate_control_flow(
    cf: &ControlFlowOp,
    num_qubits: usize,
    num_clbits: usize,
    qubit_t_depth: &mut [usize],
    acc: &mut Accumulator,
    toffoli_mode: ToffoliDecompositionMode,
) -> Result<(), FtqcError> {
    match cf {
        ControlFlowOp::IfElse {
            then_body,
            else_body,
            ..
        } => {
            let mut then_depths = qubit_t_depth.to_vec();
            let mut then_acc = Accumulator::default();
            accumulate_circuit(
                then_body,
                num_qubits,
                num_clbits,
                &mut then_depths,
                &mut then_acc,
                toffoli_mode,
            )?;

            let mut else_depths = qubit_t_depth.to_vec();
            let mut else_acc = Accumulator::default();
            if let Some(eb) = else_body {
                accumulate_circuit(
                    eb,
                    num_qubits,
                    num_clbits,
                    &mut else_depths,
                    &mut else_acc,
                    toffoli_mode,
                )?;
            }

            then_acc.max_with(&else_acc);
            acc.merge_scaled(&then_acc, 1);
            for (d, (td, ed)) in qubit_t_depth
                .iter_mut()
                .zip(then_depths.iter().zip(else_depths.iter()))
            {
                *d = (*td).max(*ed);
            }
        }
        ControlFlowOp::SwitchCase {
            cases,
            default_body,
            ..
        } => {
            let mut worst_acc = Accumulator::default();
            let mut worst_depths = qubit_t_depth.to_vec();
            for arm in cases {
                let mut arm_depths = qubit_t_depth.to_vec();
                let mut arm_acc = Accumulator::default();
                accumulate_circuit(
                    &arm.body,
                    num_qubits,
                    num_clbits,
                    &mut arm_depths,
                    &mut arm_acc,
                    toffoli_mode,
                )?;
                worst_acc.max_with(&arm_acc);
                for (wd, ad) in worst_depths.iter_mut().zip(arm_depths.iter()) {
                    *wd = (*wd).max(*ad);
                }
            }
            if let Some(db) = default_body {
                let mut def_depths = qubit_t_depth.to_vec();
                let mut def_acc = Accumulator::default();
                accumulate_circuit(
                    db,
                    num_qubits,
                    num_clbits,
                    &mut def_depths,
                    &mut def_acc,
                    toffoli_mode,
                )?;
                worst_acc.max_with(&def_acc);
                for (wd, dd) in worst_depths.iter_mut().zip(def_depths.iter()) {
                    *wd = (*wd).max(*dd);
                }
            }
            acc.merge_scaled(&worst_acc, 1);
            qubit_t_depth.copy_from_slice(&worst_depths);
        }
        ControlFlowOp::WhileLoop {
            body,
            max_iterations,
            ..
        } => {
            let mut body_depths = qubit_t_depth.to_vec();
            let mut body_acc = Accumulator::default();
            accumulate_circuit(
                body,
                num_qubits,
                num_clbits,
                &mut body_depths,
                &mut body_acc,
                toffoli_mode,
            )?;
            match max_iterations {
                Some(0) => {
                    return Err(FtqcError::UnsupportedOperation {
                        op: "while".to_string(),
                        reason: "max_iterations cannot be 0".to_string(),
                    });
                }
                Some(n) => {
                    let factor = *n as usize;
                    acc.merge_scaled(&body_acc, factor);
                    for (d, bd) in qubit_t_depth.iter_mut().zip(body_depths.iter()) {
                        let delta = bd.saturating_sub(*d);
                        *d = d.saturating_add(delta.saturating_mul(factor));
                    }
                }
                None => {
                    acc.has_unbounded_loop = true;
                    acc.merge_scaled(&body_acc, 1);
                    qubit_t_depth.copy_from_slice(&body_depths);
                }
            }
        }
    }
    Ok(())
}

/// Computes exact `Clifford+T` resource counts and causal DAG `T`-depth for `circuit`
/// using the default [`ToffoliDecompositionMode::Standard7T`] model.
pub fn estimate_ftqc_resources(circuit: &Circuit) -> Result<CircuitFtqcResources, FtqcError> {
    estimate_ftqc_resources_with_mode(circuit, ToffoliDecompositionMode::Standard7T)
}

/// Computes exact `Clifford+T` resource counts and causal DAG `T`-depth for `circuit`
/// under the selected [`ToffoliDecompositionMode`].
pub fn estimate_ftqc_resources_with_mode(
    circuit: &Circuit,
    toffoli_mode: ToffoliDecompositionMode,
) -> Result<CircuitFtqcResources, FtqcError> {
    let n_q = circuit.num_qubits();
    let n_c = circuit.num_classical_bits();
    let mut qubit_t_depth = vec![0usize; n_q];
    let mut acc = Accumulator::default();
    accumulate_circuit(
        circuit,
        n_q,
        n_c,
        &mut qubit_t_depth,
        &mut acc,
        toffoli_mode,
    )?;
    let t_depth = qubit_t_depth.into_iter().max().unwrap_or(0);
    let is_exact_clifford_t = acc.non_clifford_t_angles.is_empty();

    Ok(CircuitFtqcResources {
        circuit_name: circuit.name.clone(),
        logical_qubits: n_q,
        classical_bits: n_c,
        clifford_count: acc.clifford_count,
        t_count: acc.t_count,
        t_depth,
        cnot_count: acc.cnot_count,
        measure_count: acc.measure_count,
        reset_count: acc.reset_count,
        non_clifford_t_angles: acc.non_clifford_t_angles,
        is_exact_clifford_t,
        has_unbounded_loop: acc.has_unbounded_loop,
        gate_histogram: acc.gate_histogram,
    })
}
