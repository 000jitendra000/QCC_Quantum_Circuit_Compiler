//! Inverses registry and gate inverse algebra.
//!
//! Categorizes self-inverse gates, discrete inverse pairs, and parameterized rotation
//! inverses, maintaining exact mathematical rules and rejecting unsupported or non-unitary
//! inversion requests.

use std::collections::HashMap;
use std::f64::consts::PI;

use crate::gate_catalog::GateCatalog;
use crate::gate_signature::{InverseKind, ParameterDomain};
use crate::ir::operation::Operation;
use crate::ir::parameter::ParameterExpr;
use crate::optimizer::algebra::AlgebraError;
use crate::quantum::gate::Gate;

/// Returns `true` if the gate with the given canonical name is mathematically self-inverse ($U^2 = I$).
///
/// Self-inverse gates in QCC's canonical basis are:
/// - Single-qubit: `Id`, `X`, `Y`, `Z`, `H`.
/// - Two-qubit: `CX`, `CZ`, `SWAP`.
#[inline]
pub fn is_self_inverse(gate_name: &str) -> bool {
    crate::gate_catalog::GateCatalog::is_self_inverse(gate_name)
}

/// Returns the canonical inverse gate name if known.
///
/// For rotation gates, the inverted gate shares the same name (with negated parameter).
pub fn invert_gate_name(gate_name: &str) -> Option<&'static str> {
    crate::gate_catalog::GateCatalog::invert_gate_name(gate_name)
}

/// Computes the exact mathematical inverse of a typed [`Gate`].
#[inline]
pub fn invert_gate(gate: &Gate) -> Gate {
    gate.inverse()
}

/// Inverts a concrete [`Operation`].
///
/// # Errors
/// Returns [`AlgebraError::NonUnitaryOperation`] for measurements, resets, barriers, and classical ops.
/// Returns [`AlgebraError::NoInverseRegistered`] for uncatalogued custom gates.
pub fn invert_operation(op: &Operation) -> Result<Operation, AlgebraError> {
    match op {
        Operation::Gate {
            gate_name,
            qubits,
            parameters,
        } => {
            if gate_name == "sx" {
                return Ok(Operation::custom_gate("sxdg", qubits.clone(), vec![]));
            }
            if gate_name == "sxdg" {
                return Ok(Operation::custom_gate("sx", qubits.clone(), vec![]));
            }
            if (gate_name == "rzz" || gate_name == "rxx" || gate_name == "cp" || gate_name == "crz")
                && qubits.len() == 2
                && parameters.len() == 1
            {
                let inv_param = match &parameters[0] {
                    ParameterExpr::Constant(val) => ParameterExpr::Constant(-val),
                    ParameterExpr::Neg(inner) => (**inner).clone(),
                    other => ParameterExpr::Neg(Box::new(other.clone())),
                };
                return Ok(Operation::custom_gate(
                    gate_name.as_str(),
                    qubits.clone(),
                    vec![inv_param],
                ));
            }
            if gate_name == "ecr" && qubits.len() == 2 && parameters.is_empty() {
                return Ok(Operation::custom_gate("ecr", qubits.clone(), vec![]));
            }
            if gate_name == "iswap" && qubits.len() == 2 && parameters.is_empty() {
                return Ok(Operation::custom_gate("iswap_dg", qubits.clone(), vec![]));
            }
            if gate_name == "iswap_dg" && qubits.len() == 2 && parameters.is_empty() {
                return Ok(Operation::custom_gate("iswap", qubits.clone(), vec![]));
            }

            let sig = GateCatalog::lookup(gate_name).ok_or_else(|| {
                AlgebraError::NoInverseRegistered {
                    name: gate_name.clone(),
                }
            })?;
            match sig.inverse_kind {
                InverseKind::SelfInverse => Ok(Operation::Gate {
                    gate_name: sig.name.to_string(),
                    qubits: qubits.clone(),
                    parameters: parameters.clone(),
                }),
                InverseKind::Paired(paired_id) => Ok(Operation::Gate {
                    gate_name: GateCatalog::get(paired_id).name.to_string(),
                    qubits: qubits.clone(),
                    parameters: Vec::new(),
                }),
                InverseKind::ParameterNegation => {
                    let inverted_params = parameters
                        .iter()
                        .map(|p| match p {
                            ParameterExpr::Constant(val) => ParameterExpr::Constant(-val),
                            ParameterExpr::Neg(inner) => (**inner).clone(),
                            other => ParameterExpr::Neg(Box::new(other.clone())),
                        })
                        .collect();
                    Ok(Operation::Gate {
                        gate_name: sig.name.to_string(),
                        qubits: qubits.clone(),
                        parameters: inverted_params,
                    })
                }
                InverseKind::None => Err(AlgebraError::NoInverseRegistered {
                    name: gate_name.clone(),
                }),
            }
        }
        Operation::Measure { .. }
        | Operation::Reset { .. }
        | Operation::Barrier { .. }
        | Operation::BoxBoundary { .. }
        | Operation::Classical { .. }
        | Operation::ControlFlow { .. } => Err(AlgebraError::NonUnitaryOperation),
    }
}

/// Checks whether two operations are exact mathematical inverses of each other ($op_2 \cdot op_1 = I$).
///
/// Both operations must act on the exact same qubit operands and cancel to identity without
/// global phase discrepancy. Uses the default angle tolerance `1e-12` and empty symbol environment.
pub fn are_inverses(op1: &Operation, op2: &Operation) -> bool {
    let empty_env = HashMap::new();
    are_inverses_with_config(op1, op2, 1e-12, &empty_env)
}

/// Checks whether two operations are exact mathematical inverses of each other ($op_2 \cdot op_1 = I$)
/// using a custom angular tolerance and symbol evaluation environment.
pub fn are_inverses_with_config(
    op1: &Operation,
    op2: &Operation,
    tolerance: f64,
    symbol_env: &HashMap<String, f64>,
) -> bool {
    let (g1, q1, p1) = match op1 {
        Operation::Gate {
            gate_name,
            qubits,
            parameters,
        } => (gate_name.as_str(), qubits, parameters),
        _ => return false,
    };
    let (g2, q2, p2) = match op2 {
        Operation::Gate {
            gate_name,
            qubits,
            parameters,
        } => (gate_name.as_str(), qubits, parameters),
        _ => return false,
    };

    // Qubit operands check
    if q1.len() != q2.len() {
        return false;
    }

    let sig1 = match GateCatalog::lookup(g1) {
        Some(s) => s,
        None => return false,
    };
    let sig2 = match GateCatalog::lookup(g2) {
        Some(s) => s,
        None => return false,
    };

    let is_symmetric = sig1.is_symmetric && sig1.id == sig2.id;
    if is_symmetric {
        if q1.len() == 2 && q2.len() == 2 {
            let same = (q1[0] == q2[0] && q1[1] == q2[1]) || (q1[0] == q2[1] && q1[1] == q2[0]);
            if !same {
                return false;
            }
        } else if q1 != q2 {
            return false;
        }
    } else if q1 != q2 {
        return false;
    }

    // Gate relationship check
    match sig1.inverse_kind {
        InverseKind::SelfInverse => sig1.id == sig2.id,
        InverseKind::Paired(paired_id) => sig2.id == paired_id,
        InverseKind::ParameterNegation => {
            if sig1.id != sig2.id || p1.len() != 1 || p2.len() != 1 {
                return false;
            }
            match sig1.parameter_domains[0] {
                ParameterDomain::Angle4Pi => {
                    are_rotation_angles_inverse_with_config(&p1[0], &p2[0], tolerance, symbol_env)
                }
                ParameterDomain::Angle2Pi => {
                    are_phase_angles_inverse_with_config(&p1[0], &p2[0], tolerance, symbol_env)
                }
                ParameterDomain::UnconstrainedReal | ParameterDomain::Interval { .. } => {
                    match (p1[0].eval(symbol_env), p2[0].eval(symbol_env)) {
                        (Ok(v1), Ok(v2)) => (v1 + v2).abs() <= tolerance,
                        _ => false,
                    }
                }
            }
        }
        InverseKind::None => false,
    }
}

/// Helper to verify if two parameter expressions evaluate to inverse rotation angles ($(\theta_1 + \theta_2) = 0 \pmod{4\pi}$).
///
/// Note: exact matrix cancellation requires modulo $4\pi$, because $R_k(2\pi) = -I \neq I$.
fn are_rotation_angles_inverse_with_config(
    p1: &ParameterExpr,
    p2: &ParameterExpr,
    tolerance: f64,
    env: &HashMap<String, f64>,
) -> bool {
    if let (Ok(c1), Ok(c2)) = (p1.eval(env), p2.eval(env)) {
        if !c1.is_finite() || !c2.is_finite() {
            return false;
        }
        let sum = c1 + c2;
        let four_pi = 4.0 * PI;
        let rem = sum.rem_euclid(four_pi);
        let dist = rem.min(four_pi - rem);
        return dist <= tolerance;
    }

    // Direct symbolic negation check: p1 == -p2 or -p1 == p2
    matches!(
        (p1, p2),
        (ParameterExpr::Neg(inner), other) | (other, ParameterExpr::Neg(inner))
            if **inner == *other
    )
}

/// Helper to verify if two parameter expressions evaluate to inverse phase angles ($(\theta_1 + \theta_2) = 0 \pmod{2\pi}$).
fn are_phase_angles_inverse_with_config(
    p1: &ParameterExpr,
    p2: &ParameterExpr,
    tolerance: f64,
    env: &HashMap<String, f64>,
) -> bool {
    if let (Ok(c1), Ok(c2)) = (p1.eval(env), p2.eval(env)) {
        if !c1.is_finite() || !c2.is_finite() {
            return false;
        }
        let sum = c1 + c2;
        let two_pi = 2.0 * PI;
        let rem = sum.rem_euclid(two_pi);
        let dist = rem.min(two_pi - rem);
        return dist <= tolerance;
    }

    matches!(
        (p1, p2),
        (ParameterExpr::Neg(inner), other) | (other, ParameterExpr::Neg(inner))
            if **inner == *other
    )
}
