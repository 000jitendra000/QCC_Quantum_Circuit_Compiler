//! Decomposition rules and extensible rule registry for basis translation.
//!
//! Provides mathematically verified transformations from high-level logical gates to
//! hardware-supported target gates, with full support for symbolic expressions and local equivalence.

use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI};

use crate::gate_catalog::GateCatalog;
use crate::ir::operation::Operation;
use crate::ir::parameter::ParameterExpr;
use crate::optimizer::algebra::simplify_parameter_expr;
use crate::quantum::angle::Angle;
use crate::quantum::gate_matrix::{matrix_sx, matrix_u3, Matrix2x2};
use crate::synthesis::single_qubit::SingleQubitSynthesizer;
use crate::synthesis::templates::{
    CxToCzTemplate, CzToCxTemplate, DecompositionTemplate, SwapToCxTemplate, ToffoliToCxTemplate,
};
use crate::target::model::Target;
use crate::target::operation::PhysicalQubitId;
use crate::target::query::LegalityError;
use crate::translation::direction::{CxDirectionCorrectionRule, CzDirectionCommutationRule};
use crate::translation::TranslationError;

/// Helper to validate legality of an operation with possibly symbolic parameters.
pub fn check_operation_legality_with_exprs(
    target: &Target,
    op_name: &str,
    operands: &[PhysicalQubitId],
    parameters: &[ParameterExpr],
) -> Result<(), LegalityError> {
    if parameters.len() <= 4 {
        let mut stack_params = [0.0f64; 4];
        let mut all_const = true;
        for (i, p) in parameters.iter().enumerate() {
            if let Some(v) = p.as_constant() {
                stack_params[i] = v;
            } else {
                all_const = false;
                break;
            }
        }
        if all_const {
            return target.check_operation_legality(
                op_name,
                operands,
                &stack_params[..parameters.len()],
            );
        }
    } else if let Some(params_f64) = parameters
        .iter()
        .map(|p| p.as_constant())
        .collect::<Option<Vec<f64>>>()
    {
        return target.check_operation_legality(op_name, operands, &params_f64);
    }

    target.check_operand_legality(op_name, operands)?;
    if let Some(desc) = target.operation(op_name) {
        if desc.parameter_count() != parameters.len() {
            return Err(LegalityError::ParameterCountMismatch {
                operation: op_name.to_string(),
                expected: desc.parameter_count(),
                actual: parameters.len(),
            });
        }
        for (i, (param_expr, &domain)) in parameters.iter().zip(&desc.parameter_domains).enumerate()
        {
            if let Some(val) = param_expr.as_constant() {
                if !val.is_finite() {
                    return Err(LegalityError::NonFiniteParameter {
                        index: i,
                        value: val,
                    });
                }
                if !domain.contains(val) {
                    return Err(LegalityError::ParameterDomainViolation {
                        index: i,
                        domain,
                        value: val,
                    });
                }
            } else if domain.is_bounded() {
                return Err(LegalityError::UnresolvedBoundedParameter {
                    operation: op_name.to_string(),
                    index: i,
                    domain,
                });
            }
        }
    }
    Ok(())
}

/// Zero-allocation helper checking whether a circuit `Operation` is legal on `target`.
#[inline]
pub(crate) fn is_operation_legal_on_target(
    target: &Target,
    op: &Operation,
) -> Result<(), LegalityError> {
    let qubits = op.qubits();
    if qubits.len() <= 4 {
        let mut phys_buf = [PhysicalQubitId(0); 4];
        for (i, &q) in qubits.iter().enumerate() {
            phys_buf[i] = PhysicalQubitId(q.0 as u32);
        }
        check_operation_legality_with_exprs(
            target,
            op.name(),
            &phys_buf[..qubits.len()],
            op.parameters(),
        )
    } else {
        let phys: Vec<PhysicalQubitId> =
            qubits.iter().map(|q| PhysicalQubitId(q.0 as u32)).collect();
        check_operation_legality_with_exprs(target, op.name(), &phys, op.parameters())
    }
}

/// A candidate decomposition sequence produced by applying a translation rule.
#[derive(Clone, Debug)]
pub struct DecompositionCandidate {
    /// Identifying name of the rule that generated this decomposition.
    pub rule_name: &'static str,
    /// Decomposed operations in execution order.
    pub operations: Vec<Operation>,
    /// Global phase added by this decomposition in radians $[0, 2\pi)$.
    pub global_phase_delta: f64,
}

/// Pluggable interface for basis translation and decomposition rules.
pub trait TranslationRule: Send + Sync {
    /// Stable canonical rule identifier.
    fn name(&self) -> &'static str;

    /// Gate mnemonic decomposed by this rule (e.g. `"swap"`, `"cx"`, `"cz"`, `"ccx"`, `"rx"`, etc.).
    fn target_gate(&self) -> &'static str;

    /// Expected quantum arity of the operation.
    fn quantum_arity(&self) -> usize;

    /// Returns `true` if this rule can decompose `op` on `target`.
    fn matches(&self, op: &Operation, target: &Target) -> bool;

    /// Decomposes `op` into a candidate sequence.
    fn decompose(
        &self,
        op: &Operation,
        target: &Target,
    ) -> Result<DecompositionCandidate, TranslationError>;
}

// ----------------------------------------------------------------------------
// Built-in Rules
// ----------------------------------------------------------------------------

/// Decomposes `SWAP(a, b)` into three `CX` gates: `CX(a, b); CX(b, a); CX(a, b)`.
#[derive(Clone, Copy, Debug, Default)]
pub struct SwapToCxRule;

impl TranslationRule for SwapToCxRule {
    fn name(&self) -> &'static str {
        "swap_to_cx_forward"
    }

    fn target_gate(&self) -> &'static str {
        "swap"
    }

    fn quantum_arity(&self) -> usize {
        2
    }

    fn matches(&self, op: &Operation, target: &Target) -> bool {
        if !op.name().eq_ignore_ascii_case("swap") || op.qubits().len() != 2 {
            return false;
        }
        let phys = [
            PhysicalQubitId(op.qubits()[0].0 as u32),
            PhysicalQubitId(op.qubits()[1].0 as u32),
        ];
        // Only decompose if SWAP is not already legal on target
        check_operation_legality_with_exprs(target, "swap", &phys, op.parameters()).is_err()
    }

    fn decompose(
        &self,
        op: &Operation,
        _target: &Target,
    ) -> Result<DecompositionCandidate, TranslationError> {
        let template = SwapToCxTemplate;
        let operations = template.expand(op.qubits())?;
        Ok(DecompositionCandidate {
            rule_name: self.name(),
            operations,
            global_phase_delta: template.phase_contribution(),
        })
    }
}

/// Decomposes `SWAP(a, b)` with reversed orientation: `CX(b, a); CX(a, b); CX(b, a)`.
#[derive(Clone, Copy, Debug, Default)]
pub struct SwapToCxReversedRule;

impl TranslationRule for SwapToCxReversedRule {
    fn name(&self) -> &'static str {
        "swap_to_cx_reversed"
    }

    fn target_gate(&self) -> &'static str {
        "swap"
    }

    fn quantum_arity(&self) -> usize {
        2
    }

    fn matches(&self, op: &Operation, target: &Target) -> bool {
        if !op.name().eq_ignore_ascii_case("swap") || op.qubits().len() != 2 {
            return false;
        }
        let phys = [
            PhysicalQubitId(op.qubits()[0].0 as u32),
            PhysicalQubitId(op.qubits()[1].0 as u32),
        ];
        check_operation_legality_with_exprs(target, "swap", &phys, op.parameters()).is_err()
    }

    fn decompose(
        &self,
        op: &Operation,
        _target: &Target,
    ) -> Result<DecompositionCandidate, TranslationError> {
        let a = op.qubits()[0];
        let b = op.qubits()[1];
        let operations = vec![
            Operation::custom_gate("cx", vec![b, a], vec![]),
            Operation::custom_gate("cx", vec![a, b], vec![]),
            Operation::custom_gate("cx", vec![b, a], vec![]),
        ];
        Ok(DecompositionCandidate {
            rule_name: self.name(),
            operations,
            global_phase_delta: 0.0,
        })
    }
}

/// Decomposes `CX(c, t)` into `H(t); CZ(c, t); H(t)`.
#[derive(Clone, Copy, Debug, Default)]
pub struct CxToCzRule;

impl TranslationRule for CxToCzRule {
    fn name(&self) -> &'static str {
        "cx_to_cz"
    }

    fn target_gate(&self) -> &'static str {
        "cx"
    }

    fn quantum_arity(&self) -> usize {
        2
    }

    fn matches(&self, op: &Operation, target: &Target) -> bool {
        if !op.name().eq_ignore_ascii_case("cx") || op.qubits().len() != 2 {
            return false;
        }
        let phys = [
            PhysicalQubitId(op.qubits()[0].0 as u32),
            PhysicalQubitId(op.qubits()[1].0 as u32),
        ];
        // Decompose if CX is not legal on this pair and target has CZ
        check_operation_legality_with_exprs(target, "cx", &phys, op.parameters()).is_err()
            && target.is_operation_supported("cz")
    }

    fn decompose(
        &self,
        op: &Operation,
        _target: &Target,
    ) -> Result<DecompositionCandidate, TranslationError> {
        let template = CxToCzTemplate;
        let operations = template.expand(op.qubits())?;
        Ok(DecompositionCandidate {
            rule_name: self.name(),
            operations,
            global_phase_delta: template.phase_contribution(),
        })
    }
}

/// Decomposes `CZ(c, t)` into `H(t); CX(c, t); H(t)`.
#[derive(Clone, Copy, Debug, Default)]
pub struct CzToCxRule;

impl TranslationRule for CzToCxRule {
    fn name(&self) -> &'static str {
        "cz_to_cx"
    }

    fn target_gate(&self) -> &'static str {
        "cz"
    }

    fn quantum_arity(&self) -> usize {
        2
    }

    fn matches(&self, op: &Operation, target: &Target) -> bool {
        if !op.name().eq_ignore_ascii_case("cz") || op.qubits().len() != 2 {
            return false;
        }
        let phys = [
            PhysicalQubitId(op.qubits()[0].0 as u32),
            PhysicalQubitId(op.qubits()[1].0 as u32),
        ];
        check_operation_legality_with_exprs(target, "cz", &phys, op.parameters()).is_err()
            && (target.is_operation_supported("cx")
                || target.is_operation_supported("iswap")
                || target.is_operation_supported("rxx")
                || target.is_operation_supported("rzz")
                || target.is_operation_supported("ecr"))
    }

    fn decompose(
        &self,
        op: &Operation,
        _target: &Target,
    ) -> Result<DecompositionCandidate, TranslationError> {
        let template = CzToCxTemplate;
        let operations = template.expand(op.qubits())?;
        Ok(DecompositionCandidate {
            rule_name: self.name(),
            operations,
            global_phase_delta: template.phase_contribution(),
        })
    }
}

/// Decomposes `CCX` / `Toffoli` into 15 elementary gates (6 CX, 2 H, 4 T, 3 Tdg).
#[derive(Clone, Copy, Debug, Default)]
pub struct ToffoliToCxRule;

impl TranslationRule for ToffoliToCxRule {
    fn name(&self) -> &'static str {
        "toffoli_to_cx"
    }

    fn target_gate(&self) -> &'static str {
        "ccx"
    }

    fn quantum_arity(&self) -> usize {
        3
    }

    fn matches(&self, op: &Operation, target: &Target) -> bool {
        let name = op.name();
        if (!name.eq_ignore_ascii_case("ccx") && !name.eq_ignore_ascii_case("toffoli"))
            || op.qubits().len() != 3
        {
            return false;
        }
        let phys = [
            PhysicalQubitId(op.qubits()[0].0 as u32),
            PhysicalQubitId(op.qubits()[1].0 as u32),
            PhysicalQubitId(op.qubits()[2].0 as u32),
        ];
        check_operation_legality_with_exprs(target, name, &phys, op.parameters()).is_err()
    }

    fn decompose(
        &self,
        op: &Operation,
        _target: &Target,
    ) -> Result<DecompositionCandidate, TranslationError> {
        let template = ToffoliToCxTemplate;
        let operations = template.expand(op.qubits())?;
        Ok(DecompositionCandidate {
            rule_name: self.name(),
            operations,
            global_phase_delta: template.phase_contribution(),
        })
    }
}

/// Synthesizes single-qubit unitaries with constant parameters into the target's native 1Q basis.
#[derive(Clone, Copy, Debug, Default)]
pub struct SingleQubitSynthesisRule;

impl SingleQubitSynthesisRule {
    /// Evaluates the concrete $2 \times 2$ unitary matrix for single-qubit operation `op`.
    pub fn evaluate_matrix(op: &Operation) -> Option<Matrix2x2> {
        let name = op.name().to_ascii_lowercase();
        let params: Vec<f64> = op
            .parameters()
            .iter()
            .map(|p| p.as_constant())
            .collect::<Option<Vec<f64>>>()?;

        if let Some(sig) = GateCatalog::lookup(&name) {
            GateCatalog::matrix_for_gate_1q(sig.id, &params)
        } else if name == "sx" {
            Some(matrix_sx())
        } else if name == "u3" || name == "u" {
            if params.len() == 3 {
                Some(matrix_u3(
                    Angle::from_radians(params[0]),
                    Angle::from_radians(params[1]),
                    Angle::from_radians(params[2]),
                ))
            } else {
                None
            }
        } else {
            None
        }
    }
}

impl TranslationRule for SingleQubitSynthesisRule {
    fn name(&self) -> &'static str {
        "single_qubit_synthesis"
    }

    fn target_gate(&self) -> &'static str {
        "*"
    }

    fn quantum_arity(&self) -> usize {
        1
    }

    fn matches(&self, op: &Operation, target: &Target) -> bool {
        if op.qubits().len() != 1 {
            return false;
        }
        let phys = PhysicalQubitId(op.qubits()[0].0 as u32);

        // Check if already legal on target
        if check_operation_legality_with_exprs(target, op.name(), &[phys], op.parameters()).is_ok()
        {
            return false;
        }

        // Must have at least one supported single-qubit basis on this qubit
        if target.preferred_single_qubit_basis(phys).is_none() {
            return false;
        }

        // Must be able to evaluate concrete 2x2 matrix
        Self::evaluate_matrix(op).is_some()
    }

    fn decompose(
        &self,
        op: &Operation,
        target: &Target,
    ) -> Result<DecompositionCandidate, TranslationError> {
        let phys = PhysicalQubitId(op.qubits()[0].0 as u32);
        let matrix =
            Self::evaluate_matrix(op).ok_or_else(|| TranslationError::NoViableTranslation {
                op_name: op.name().to_string(),
                operands: vec![phys],
                candidates_tried: 1,
                reason: "cannot evaluate concrete 2x2 unitary matrix".to_string(),
            })?;

        let synthesizer = SingleQubitSynthesizer::default();
        let seq = synthesizer.synthesize(&matrix, phys, target)?;

        Ok(DecompositionCandidate {
            rule_name: self.name(),
            operations: seq.operations().to_vec(),
            global_phase_delta: seq.global_phase().angle().radians(),
        })
    }
}

/// Decomposes `H` using specialized RZ-SX synthesis:
/// $$H = e^{i\pi/4} \left( R_z(\pi/2) \cdot SX \cdot R_z(\pi/2) \right)$$
#[derive(Clone, Copy, Debug, Default)]
pub struct HadamardToRzSxRule;

impl TranslationRule for HadamardToRzSxRule {
    fn name(&self) -> &'static str {
        "hadamard_to_rz_sx"
    }

    fn target_gate(&self) -> &'static str {
        "h"
    }

    fn quantum_arity(&self) -> usize {
        1
    }

    fn matches(&self, op: &Operation, target: &Target) -> bool {
        if !op.name().eq_ignore_ascii_case("h") || op.qubits().len() != 1 {
            return false;
        }
        let phys = PhysicalQubitId(op.qubits()[0].0 as u32);
        check_operation_legality_with_exprs(target, "h", &[phys], op.parameters()).is_err()
            && target.is_operation_supported("rz")
            && target.is_operation_supported("sx")
    }

    fn decompose(
        &self,
        op: &Operation,
        _target: &Target,
    ) -> Result<DecompositionCandidate, TranslationError> {
        let q = op.qubits()[0];
        let half_pi = ParameterExpr::Constant(FRAC_PI_2);
        let operations = vec![
            Operation::custom_gate("rz", vec![q], vec![half_pi.clone()]),
            Operation::custom_gate("sx", vec![q], vec![]),
            Operation::custom_gate("rz", vec![q], vec![half_pi]),
        ];
        Ok(DecompositionCandidate {
            rule_name: self.name(),
            operations,
            global_phase_delta: FRAC_PI_4,
        })
    }
}

/// Decomposes `Rx(theta)` preserving symbolic parameter expressions.
///
/// On `RZ-SX` targets:
/// $$R_x(\theta) = e^{i\pi/2} \left( R_z(\pi/2) \cdot SX \cdot R_z(\theta + \pi) \cdot SX \cdot R_z(\pi/2) \right)$$
#[derive(Clone, Copy, Debug, Default)]
pub struct SymbolicRxRule;

impl TranslationRule for SymbolicRxRule {
    fn name(&self) -> &'static str {
        "symbolic_rx_to_rz_sx"
    }

    fn target_gate(&self) -> &'static str {
        "rx"
    }

    fn quantum_arity(&self) -> usize {
        1
    }

    fn matches(&self, op: &Operation, target: &Target) -> bool {
        if !op.name().eq_ignore_ascii_case("rx")
            || op.qubits().len() != 1
            || op.parameters().is_empty()
        {
            return false;
        }
        let phys = PhysicalQubitId(op.qubits()[0].0 as u32);
        check_operation_legality_with_exprs(target, "rx", &[phys], op.parameters()).is_err()
            && target.is_operation_supported("rz")
            && target.is_operation_supported("sx")
    }

    fn decompose(
        &self,
        op: &Operation,
        _target: &Target,
    ) -> Result<DecompositionCandidate, TranslationError> {
        let q = op.qubits()[0];
        let theta = &op.parameters()[0];

        let half_pi = ParameterExpr::Constant(FRAC_PI_2);
        let theta_plus_pi = simplify_parameter_expr(&(theta.clone() + ParameterExpr::Constant(PI)));

        // Execution order (left multiplication B @ A):
        // 1. Rz(pi/2)
        // 2. SX
        // 3. Rz(theta + pi)
        // 4. SX
        // 5. Rz(pi/2)
        let operations = vec![
            Operation::custom_gate("rz", vec![q], vec![half_pi.clone()]),
            Operation::custom_gate("sx", vec![q], vec![]),
            Operation::custom_gate("rz", vec![q], vec![theta_plus_pi]),
            Operation::custom_gate("sx", vec![q], vec![]),
            Operation::custom_gate("rz", vec![q], vec![half_pi]),
        ];

        Ok(DecompositionCandidate {
            rule_name: self.name(),
            operations,
            global_phase_delta: PI / 2.0,
        })
    }
}

/// Decomposes `Ry(theta)` preserving symbolic parameter expressions.
///
/// On `RZ-SX` targets:
/// $$R_y(\theta) = e^{i\pi/2} \left( SX \cdot R_z(\theta + \pi) \cdot SX \cdot R_z(\pi) \right)$$
#[derive(Clone, Copy, Debug, Default)]
pub struct SymbolicRyRule;

impl TranslationRule for SymbolicRyRule {
    fn name(&self) -> &'static str {
        "symbolic_ry_to_rz_sx"
    }

    fn target_gate(&self) -> &'static str {
        "ry"
    }

    fn quantum_arity(&self) -> usize {
        1
    }

    fn matches(&self, op: &Operation, target: &Target) -> bool {
        if !op.name().eq_ignore_ascii_case("ry")
            || op.qubits().len() != 1
            || op.parameters().is_empty()
        {
            return false;
        }
        let phys = PhysicalQubitId(op.qubits()[0].0 as u32);
        check_operation_legality_with_exprs(target, "ry", &[phys], op.parameters()).is_err()
            && target.is_operation_supported("rz")
            && target.is_operation_supported("sx")
    }

    fn decompose(
        &self,
        op: &Operation,
        _target: &Target,
    ) -> Result<DecompositionCandidate, TranslationError> {
        let q = op.qubits()[0];
        let theta = &op.parameters()[0];

        let pi_param = ParameterExpr::Constant(PI);
        let theta_plus_pi = simplify_parameter_expr(&(theta.clone() + ParameterExpr::Constant(PI)));

        // Execution order:
        // 1. SX
        // 2. Rz(theta + pi)
        // 3. SX
        // 4. Rz(pi)
        let operations = vec![
            Operation::custom_gate("sx", vec![q], vec![]),
            Operation::custom_gate("rz", vec![q], vec![theta_plus_pi]),
            Operation::custom_gate("sx", vec![q], vec![]),
            Operation::custom_gate("rz", vec![q], vec![pi_param]),
        ];

        Ok(DecompositionCandidate {
            rule_name: self.name(),
            operations,
            global_phase_delta: PI / 2.0,
        })
    }
}

/// Decomposes `P(lambda)` / `U1(lambda)` into `Rz(lambda)` with global phase $\lambda/2$.
#[derive(Clone, Copy, Debug, Default)]
pub struct SymbolicPhaseRule;

impl TranslationRule for SymbolicPhaseRule {
    fn name(&self) -> &'static str {
        "symbolic_phase_to_rz"
    }

    fn target_gate(&self) -> &'static str {
        "p"
    }

    fn quantum_arity(&self) -> usize {
        1
    }

    fn matches(&self, op: &Operation, target: &Target) -> bool {
        let name = op.name();
        if (!name.eq_ignore_ascii_case("p") && !name.eq_ignore_ascii_case("u1"))
            || op.qubits().len() != 1
            || op.parameters().is_empty()
        {
            return false;
        }
        let phys = PhysicalQubitId(op.qubits()[0].0 as u32);
        check_operation_legality_with_exprs(target, name, &[phys], op.parameters()).is_err()
            && target.is_operation_supported("rz")
    }

    fn decompose(
        &self,
        op: &Operation,
        _target: &Target,
    ) -> Result<DecompositionCandidate, TranslationError> {
        let q = op.qubits()[0];
        let lambda = &op.parameters()[0];
        let operations = vec![Operation::custom_gate("rz", vec![q], vec![lambda.clone()])];

        let phase_delta = if let Some(val) = lambda.as_constant() {
            Angle::from_radians(val / 2.0).radians()
        } else {
            0.0
        };

        Ok(DecompositionCandidate {
            rule_name: self.name(),
            operations,
            global_phase_delta: phase_delta,
        })
    }
}

// ----------------------------------------------------------------------------
// Rule Registry
// ----------------------------------------------------------------------------

/// Decomposes `CP(θ)(c, t)` into native Z-diagonal `RZ`/`RZZ` (or `RZ`/`CX`) gates with exact
/// global phase delta $+θ/4$.
///
/// Matches constant finite angles so the global phase delta is always preserved without silent
/// phase loss. On targets supporting native `rzz` (e.g., Heron), emits a single `rzz(-θ/2)` gate
/// (which [`RzzFoldRule`] folds into bounded domains like `(0, π/2]` if needed).
#[derive(Clone, Copy, Debug, Default)]
pub struct CpToCxRule;

impl TranslationRule for CpToCxRule {
    fn name(&self) -> &'static str {
        "cp_to_native"
    }

    fn target_gate(&self) -> &'static str {
        "cp"
    }

    fn quantum_arity(&self) -> usize {
        2
    }

    fn matches(&self, op: &Operation, target: &Target) -> bool {
        op.name().eq_ignore_ascii_case("cp")
            && op.qubits().len() == 2
            && op.parameters().len() == 1
            && op.parameters()[0].as_constant().is_some_and(f64::is_finite)
            && !target.is_operation_supported("cp")
            && (target.is_operation_supported("rzz")
                || target.is_operation_supported("cx")
                || target.is_operation_supported("cz")
                || target.is_operation_supported("iswap")
                || target.is_operation_supported("rxx")
                || target.is_operation_supported("ecr"))
    }

    fn decompose(
        &self,
        op: &Operation,
        target: &Target,
    ) -> Result<DecompositionCandidate, TranslationError> {
        let c = op.qubits()[0];
        let t = op.qubits()[1];
        let theta = op.parameters()[0].as_constant().ok_or_else(|| {
            TranslationError::NoViableTranslation {
                op_name: op.name().to_string(),
                operands: vec![PhysicalQubitId(c.0 as u32), PhysicalQubitId(t.0 as u32)],
                candidates_tried: 1,
                reason: "cp_to_native requires a constant finite angle".to_string(),
            }
        })?;
        let half = ParameterExpr::Constant(0.5 * theta);
        let neg_half = ParameterExpr::Constant(-0.5 * theta);
        let operations = if target.is_operation_supported("rzz") {
            vec![
                Operation::custom_gate("rz", vec![c], vec![half.clone()]),
                Operation::custom_gate("rz", vec![t], vec![half]),
                Operation::custom_gate("rzz", vec![c, t], vec![neg_half]),
            ]
        } else {
            vec![
                Operation::custom_gate("rz", vec![c], vec![half.clone()]),
                Operation::custom_gate("rz", vec![t], vec![half]),
                Operation::custom_gate("cx", vec![c, t], vec![]),
                Operation::custom_gate("rz", vec![t], vec![neg_half]),
                Operation::custom_gate("cx", vec![c, t], vec![]),
            ]
        };
        Ok(DecompositionCandidate {
            rule_name: self.name(),
            operations,
            global_phase_delta: Angle::from_radians(0.25 * theta).radians(),
        })
    }
}

/// Decomposes `CRZ(θ)(c, t)` into native Z-diagonal `RZ`/`RZZ` (or `RZ`/`CX`) gates with zero
/// global phase delta.
///
/// Exact for both constant and symbolic angles:
/// - With native `rzz`: `RZ(θ/2)_t ; RZZ(-θ/2)_{c, t}`
/// - Without native `rzz`: `RZ(θ/2)_t ; CX(c, t) ; RZ(-θ/2)_t ; CX(c, t)`
#[derive(Clone, Copy, Debug, Default)]
pub struct CrzToCxRule;

impl TranslationRule for CrzToCxRule {
    fn name(&self) -> &'static str {
        "crz_to_native"
    }

    fn target_gate(&self) -> &'static str {
        "crz"
    }

    fn quantum_arity(&self) -> usize {
        2
    }

    fn matches(&self, op: &Operation, target: &Target) -> bool {
        op.name().eq_ignore_ascii_case("crz")
            && op.qubits().len() == 2
            && op.parameters().len() == 1
            && !target.is_operation_supported("crz")
            && (target.is_operation_supported("rzz")
                || target.is_operation_supported("cx")
                || target.is_operation_supported("cz")
                || target.is_operation_supported("iswap")
                || target.is_operation_supported("rxx")
                || target.is_operation_supported("ecr"))
    }

    fn decompose(
        &self,
        op: &Operation,
        target: &Target,
    ) -> Result<DecompositionCandidate, TranslationError> {
        let c = op.qubits()[0];
        let t = op.qubits()[1];
        let theta = &op.parameters()[0];
        let half = match theta.as_constant() {
            Some(v) => ParameterExpr::Constant(0.5 * v),
            None => ParameterExpr::Constant(0.5) * theta.clone(),
        };
        let neg_half = match theta.as_constant() {
            Some(v) => ParameterExpr::Constant(-0.5 * v),
            None => ParameterExpr::Constant(-0.5) * theta.clone(),
        };
        let operations = if target.is_operation_supported("rzz") {
            vec![
                Operation::custom_gate("rz", vec![t], vec![half]),
                Operation::custom_gate("rzz", vec![c, t], vec![neg_half]),
            ]
        } else {
            vec![
                Operation::custom_gate("rz", vec![t], vec![half]),
                Operation::custom_gate("cx", vec![c, t], vec![]),
                Operation::custom_gate("rz", vec![t], vec![neg_half]),
                Operation::custom_gate("cx", vec![c, t], vec![]),
            ]
        };
        Ok(DecompositionCandidate {
            rule_name: self.name(),
            operations,
            global_phase_delta: 0.0,
        })
    }
}

/// Decomposes `RZZ(θ)(a, b)` into `CX(a, b); RZ(θ)(b); CX(a, b)` on targets without native `rzz`.
///
/// Exact match with OpenQASM 3 / Qiskit $R_{ZZ}(\theta) = \exp(-i\frac{\theta}{2} Z \otimes Z)$
/// and zero extra global phase. Works for both constant and symbolic angles.
#[derive(Clone, Copy, Debug, Default)]
pub struct RzzToCxRule;

impl TranslationRule for RzzToCxRule {
    fn name(&self) -> &'static str {
        "rzz_to_cx"
    }

    fn target_gate(&self) -> &'static str {
        "rzz"
    }

    fn quantum_arity(&self) -> usize {
        2
    }

    fn matches(&self, op: &Operation, target: &Target) -> bool {
        op.name().eq_ignore_ascii_case("rzz")
            && op.qubits().len() == 2
            && op.parameters().len() == 1
            && !target.is_operation_supported("rzz")
            && !target.is_operation_supported("rxx")
            && (target.is_operation_supported("cx")
                || target.is_operation_supported("cz")
                || target.is_operation_supported("iswap")
                || target.is_operation_supported("ecr"))
    }

    fn decompose(
        &self,
        op: &Operation,
        _target: &Target,
    ) -> Result<DecompositionCandidate, TranslationError> {
        let a = op.qubits()[0];
        let b = op.qubits()[1];
        let theta = op.parameters()[0].clone();
        Ok(DecompositionCandidate {
            rule_name: self.name(),
            operations: vec![
                Operation::custom_gate("cx", vec![a, b], vec![]),
                Operation::custom_gate("rz", vec![b], vec![theta]),
                Operation::custom_gate("cx", vec![a, b], vec![]),
            ],
            global_phase_delta: 0.0,
        })
    }
}

/// Folds out-of-domain constant `RZZ(θ)` gates into legal `(0, π/2]` `rzz` (or `cz` / 1Q Paulis)
/// on targets declaring a bounded `rzz` domain (ADR-0009).
#[derive(Clone, Copy, Debug, Default)]
pub struct RzzFoldRule;

impl TranslationRule for RzzFoldRule {
    fn name(&self) -> &'static str {
        "rzz_domain_fold"
    }

    fn target_gate(&self) -> &'static str {
        "rzz"
    }

    fn quantum_arity(&self) -> usize {
        2
    }

    fn matches(&self, op: &Operation, target: &Target) -> bool {
        if !op.name().eq_ignore_ascii_case("rzz")
            || op.qubits().len() != 2
            || op.parameters().len() != 1
            || !target.is_operation_supported("rzz")
        {
            return false;
        }
        let Some(theta) = op.parameters()[0].as_constant() else {
            return false;
        };
        if !theta.is_finite() {
            return false;
        }
        // Only fold if the parameter fails target domain validation.
        target.check_parameter_legality("rzz", &[theta]).is_err()
    }

    fn decompose(
        &self,
        op: &Operation,
        target: &Target,
    ) -> Result<DecompositionCandidate, TranslationError> {
        let q0 = op.qubits()[0];
        let q1 = op.qubits()[1];
        let theta = op.parameters()[0].as_constant().ok_or_else(|| {
            TranslationError::NoViableTranslation {
                op_name: op.name().to_string(),
                operands: vec![PhysicalQubitId(q0.0 as u32), PhysicalQubitId(q1.0 as u32)],
                candidates_tried: 1,
                reason: "rzz_domain_fold requires a constant finite angle".to_string(),
            }
        })?;
        let prefer_cz = target.is_operation_supported("cz");
        let (operations, global_phase_delta) =
            crate::synthesis::fractional::expand_rzz_to_legal_ops(
                theta,
                q0,
                q1,
                crate::synthesis::fractional::DEFAULT_RZZ_ZERO_TOLERANCE,
                prefer_cz,
            );
        Ok(DecompositionCandidate {
            rule_name: self.name(),
            operations,
            global_phase_delta,
        })
    }
}

/// Decomposes `iSWAP(0, 1)` into `CX` gates matching Qiskit's exact `iSwapGate` definition
/// (`global_phase_delta = 0.0`):
/// `S(0); S(1); H(0); CX(0, 1); CX(1, 0); H(1)`.
#[derive(Clone, Copy, Debug, Default)]
pub struct IswapToCxRule;

impl TranslationRule for IswapToCxRule {
    fn name(&self) -> &'static str {
        "iswap_to_cx"
    }

    fn target_gate(&self) -> &'static str {
        "iswap"
    }

    fn quantum_arity(&self) -> usize {
        2
    }

    fn matches(&self, op: &Operation, target: &Target) -> bool {
        op.name().eq_ignore_ascii_case("iswap")
            && op.qubits().len() == 2
            && !target.is_operation_supported("iswap")
            && (target.is_operation_supported("cx")
                || target.is_operation_supported("cz")
                || target.is_operation_supported("ecr")
                || target.is_operation_supported("rxx")
                || target.is_operation_supported("rzz"))
    }

    fn decompose(
        &self,
        op: &Operation,
        _target: &Target,
    ) -> Result<DecompositionCandidate, TranslationError> {
        let a = op.qubits()[0];
        let b = op.qubits()[1];
        Ok(DecompositionCandidate {
            rule_name: self.name(),
            operations: vec![
                Operation::custom_gate("s", vec![a], vec![]),
                Operation::custom_gate("s", vec![b], vec![]),
                Operation::custom_gate("h", vec![a], vec![]),
                Operation::custom_gate("cx", vec![a, b], vec![]),
                Operation::custom_gate("cx", vec![b, a], vec![]),
                Operation::custom_gate("h", vec![b], vec![]),
            ],
            global_phase_delta: 0.0,
        })
    }
}

/// Decomposes `iSWAP^†(a, b)` into `Z(a); Z(b); iSWAP(a, b)` (`global_phase_delta = 0.0`).
#[derive(Clone, Copy, Debug, Default)]
pub struct IswapDgToIswapRule;

impl TranslationRule for IswapDgToIswapRule {
    fn name(&self) -> &'static str {
        "iswap_dg_to_iswap"
    }

    fn target_gate(&self) -> &'static str {
        "iswap_dg"
    }

    fn quantum_arity(&self) -> usize {
        2
    }

    fn matches(&self, op: &Operation, target: &Target) -> bool {
        op.name().eq_ignore_ascii_case("iswap_dg")
            && op.qubits().len() == 2
            && !target.is_operation_supported("iswap_dg")
    }

    fn decompose(
        &self,
        op: &Operation,
        _target: &Target,
    ) -> Result<DecompositionCandidate, TranslationError> {
        let a = op.qubits()[0];
        let b = op.qubits()[1];
        Ok(DecompositionCandidate {
            rule_name: self.name(),
            operations: vec![
                Operation::custom_gate("z", vec![a], vec![]),
                Operation::custom_gate("z", vec![b], vec![]),
                Operation::custom_gate("iswap", vec![a, b], vec![]),
            ],
            global_phase_delta: 0.0,
        })
    }
}

/// Decomposes `CX(c, t)` into 2 `iSWAP` gates with exact `global_phase_delta = +π/4`:
/// `RZ(-π/2)_c; RX(π/2)_t; RZ(π/2)_t; iSWAP(c, t); RX(π/2)_c; iSWAP(c, t); RZ(π/2)_t`.
#[derive(Clone, Copy, Debug, Default)]
pub struct CxToIswapRule;

impl TranslationRule for CxToIswapRule {
    fn name(&self) -> &'static str {
        "cx_to_iswap"
    }

    fn target_gate(&self) -> &'static str {
        "cx"
    }

    fn quantum_arity(&self) -> usize {
        2
    }

    fn matches(&self, op: &Operation, target: &Target) -> bool {
        op.name().eq_ignore_ascii_case("cx")
            && op.qubits().len() == 2
            && !target.is_operation_supported("cx")
            && !target.is_operation_supported("cz")
            && !target.is_operation_supported("rzz")
            && !target.is_operation_supported("rxx")
            && !target.is_operation_supported("ecr")
            && target.is_operation_supported("iswap")
    }

    fn decompose(
        &self,
        op: &Operation,
        _target: &Target,
    ) -> Result<DecompositionCandidate, TranslationError> {
        let c = op.qubits()[0];
        let t = op.qubits()[1];
        let hpi = std::f64::consts::FRAC_PI_2;
        Ok(DecompositionCandidate {
            rule_name: self.name(),
            operations: vec![
                Operation::custom_gate("rz", vec![c], vec![ParameterExpr::Constant(-hpi)]),
                Operation::custom_gate("rx", vec![t], vec![ParameterExpr::Constant(hpi)]),
                Operation::custom_gate("rz", vec![t], vec![ParameterExpr::Constant(hpi)]),
                Operation::custom_gate("iswap", vec![c, t], vec![]),
                Operation::custom_gate("rx", vec![c], vec![ParameterExpr::Constant(hpi)]),
                Operation::custom_gate("iswap", vec![c, t], vec![]),
                Operation::custom_gate("rz", vec![t], vec![ParameterExpr::Constant(hpi)]),
            ],
            global_phase_delta: std::f64::consts::FRAC_PI_4,
        })
    }
}

/// Decomposes `RXX(θ)(a, b)` into `H(a); H(b); CX(a, b); RZ(θ)(b); CX(a, b); H(a); H(b)`
/// (`global_phase_delta = 0.0`).
#[derive(Clone, Copy, Debug, Default)]
pub struct RxxToCxRule;

impl TranslationRule for RxxToCxRule {
    fn name(&self) -> &'static str {
        "rxx_to_cx"
    }

    fn target_gate(&self) -> &'static str {
        "rxx"
    }

    fn quantum_arity(&self) -> usize {
        2
    }

    fn matches(&self, op: &Operation, target: &Target) -> bool {
        op.name().eq_ignore_ascii_case("rxx")
            && op.qubits().len() == 2
            && op.parameters().len() == 1
            && !target.is_operation_supported("rxx")
            && (target.is_operation_supported("cx")
                || target.is_operation_supported("cz")
                || target.is_operation_supported("rzz")
                || target.is_operation_supported("iswap")
                || target.is_operation_supported("ecr"))
    }

    fn decompose(
        &self,
        op: &Operation,
        _target: &Target,
    ) -> Result<DecompositionCandidate, TranslationError> {
        let a = op.qubits()[0];
        let b = op.qubits()[1];
        let theta = op.parameters()[0].clone();
        Ok(DecompositionCandidate {
            rule_name: self.name(),
            operations: vec![
                Operation::custom_gate("h", vec![a], vec![]),
                Operation::custom_gate("h", vec![b], vec![]),
                Operation::custom_gate("cx", vec![a, b], vec![]),
                Operation::custom_gate("rz", vec![b], vec![theta]),
                Operation::custom_gate("cx", vec![a, b], vec![]),
                Operation::custom_gate("h", vec![a], vec![]),
                Operation::custom_gate("h", vec![b], vec![]),
            ],
            global_phase_delta: 0.0,
        })
    }
}

/// Decomposes `RZZ(θ)(a, b)` into `H(a); H(b); RXX(θ)(a, b); H(a); H(b)`
/// (`global_phase_delta = 0.0`) on targets with native `rxx` and no `rzz`.
#[derive(Clone, Copy, Debug, Default)]
pub struct RzzToRxxRule;

impl TranslationRule for RzzToRxxRule {
    fn name(&self) -> &'static str {
        "rzz_to_rxx"
    }

    fn target_gate(&self) -> &'static str {
        "rzz"
    }

    fn quantum_arity(&self) -> usize {
        2
    }

    fn matches(&self, op: &Operation, target: &Target) -> bool {
        op.name().eq_ignore_ascii_case("rzz")
            && op.qubits().len() == 2
            && op.parameters().len() == 1
            && !target.is_operation_supported("rzz")
            && target.is_operation_supported("rxx")
    }

    fn decompose(
        &self,
        op: &Operation,
        _target: &Target,
    ) -> Result<DecompositionCandidate, TranslationError> {
        let a = op.qubits()[0];
        let b = op.qubits()[1];
        let theta = op.parameters()[0].clone();
        Ok(DecompositionCandidate {
            rule_name: self.name(),
            operations: vec![
                Operation::custom_gate("h", vec![a], vec![]),
                Operation::custom_gate("h", vec![b], vec![]),
                Operation::custom_gate("rxx", vec![a, b], vec![theta]),
                Operation::custom_gate("h", vec![a], vec![]),
                Operation::custom_gate("h", vec![b], vec![]),
            ],
            global_phase_delta: 0.0,
        })
    }
}

/// Decomposes `CX(c, t)` into a single `RZZ(π/2)` gate on standalone `RZZ`-only targets
/// (e.g., trapped-ion `ion_rzz`) with exact `global_phase_delta = -π/4`:
/// `H(t); RZ(-π/2)_c; RZ(-π/2)_t; RZZ(π/2)_{c, t}; H(t)`.
#[derive(Clone, Copy, Debug, Default)]
pub struct CxToRzzRule;

impl TranslationRule for CxToRzzRule {
    fn name(&self) -> &'static str {
        "cx_to_rzz"
    }

    fn target_gate(&self) -> &'static str {
        "cx"
    }

    fn quantum_arity(&self) -> usize {
        2
    }

    fn matches(&self, op: &Operation, target: &Target) -> bool {
        op.name().eq_ignore_ascii_case("cx")
            && op.qubits().len() == 2
            && !target.is_operation_supported("cx")
            && !target.is_operation_supported("cz")
            && target.is_operation_supported("rzz")
    }

    fn decompose(
        &self,
        op: &Operation,
        _target: &Target,
    ) -> Result<DecompositionCandidate, TranslationError> {
        let c = op.qubits()[0];
        let t = op.qubits()[1];
        let hpi = std::f64::consts::FRAC_PI_2;
        Ok(DecompositionCandidate {
            rule_name: self.name(),
            operations: vec![
                Operation::custom_gate("h", vec![t], vec![]),
                Operation::custom_gate("rz", vec![c], vec![ParameterExpr::Constant(-hpi)]),
                Operation::custom_gate("rz", vec![t], vec![ParameterExpr::Constant(-hpi)]),
                Operation::custom_gate("rzz", vec![c, t], vec![ParameterExpr::Constant(hpi)]),
                Operation::custom_gate("h", vec![t], vec![]),
            ],
            global_phase_delta: -std::f64::consts::FRAC_PI_4,
        })
    }
}

/// Decomposes `CX(c, t)` into a single `RXX(π/2)` Mølmer–Sørensen entangler
/// (`global_phase_delta = -π/4`):
/// `RY(π/2)_c; RXX(π/2)_{c, t}; RX(-π/2)_c; RY(-π/2)_c; RX(-π/2)_t`.
#[derive(Clone, Copy, Debug, Default)]
pub struct CxToRxxRule;

impl TranslationRule for CxToRxxRule {
    fn name(&self) -> &'static str {
        "cx_to_rxx"
    }

    fn target_gate(&self) -> &'static str {
        "cx"
    }

    fn quantum_arity(&self) -> usize {
        2
    }

    fn matches(&self, op: &Operation, target: &Target) -> bool {
        op.name().eq_ignore_ascii_case("cx")
            && op.qubits().len() == 2
            && !target.is_operation_supported("cx")
            && !target.is_operation_supported("cz")
            && !target.is_operation_supported("rzz")
            && !target.is_operation_supported("ecr")
            && target.is_operation_supported("rxx")
    }

    fn decompose(
        &self,
        op: &Operation,
        _target: &Target,
    ) -> Result<DecompositionCandidate, TranslationError> {
        let c = op.qubits()[0];
        let t = op.qubits()[1];
        let hpi = std::f64::consts::FRAC_PI_2;
        Ok(DecompositionCandidate {
            rule_name: self.name(),
            operations: vec![
                Operation::custom_gate("ry", vec![c], vec![ParameterExpr::Constant(hpi)]),
                Operation::custom_gate("rxx", vec![c, t], vec![ParameterExpr::Constant(hpi)]),
                Operation::custom_gate("rx", vec![c], vec![ParameterExpr::Constant(-hpi)]),
                Operation::custom_gate("ry", vec![c], vec![ParameterExpr::Constant(-hpi)]),
                Operation::custom_gate("rx", vec![t], vec![ParameterExpr::Constant(-hpi)]),
            ],
            global_phase_delta: -std::f64::consts::FRAC_PI_4,
        })
    }
}

/// Decomposes IBM `ECR(c, t)` into `S(c); RX(π/2)_t; CX(c, t); X(c)` (`global_phase_delta = 0.0`).
#[derive(Clone, Copy, Debug, Default)]
pub struct EcrToCxRule;

impl TranslationRule for EcrToCxRule {
    fn name(&self) -> &'static str {
        "ecr_to_cx"
    }

    fn target_gate(&self) -> &'static str {
        "ecr"
    }

    fn quantum_arity(&self) -> usize {
        2
    }

    fn matches(&self, op: &Operation, target: &Target) -> bool {
        op.name().eq_ignore_ascii_case("ecr")
            && op.qubits().len() == 2
            && !target.is_operation_supported("ecr")
            && (target.is_operation_supported("cx")
                || target.is_operation_supported("cz")
                || target.is_operation_supported("rzz")
                || target.is_operation_supported("rxx")
                || target.is_operation_supported("iswap"))
    }

    fn decompose(
        &self,
        op: &Operation,
        _target: &Target,
    ) -> Result<DecompositionCandidate, TranslationError> {
        let c = op.qubits()[0];
        let t = op.qubits()[1];
        Ok(DecompositionCandidate {
            rule_name: self.name(),
            operations: vec![
                Operation::custom_gate("s", vec![c], vec![]),
                Operation::custom_gate(
                    "rx",
                    vec![t],
                    vec![ParameterExpr::Constant(std::f64::consts::FRAC_PI_2)],
                ),
                Operation::custom_gate("cx", vec![c, t], vec![]),
                Operation::custom_gate("x", vec![c], vec![]),
            ],
            global_phase_delta: 0.0,
        })
    }
}

/// Decomposes `CX(c, t)` into a single IBM `ECR(c, t)` gate (`global_phase_delta = 0.0`):
/// `RX(-π/2)_t; Sdg(c); ECR(c, t); X(c)`.
#[derive(Clone, Copy, Debug, Default)]
pub struct CxToEcrRule;

impl TranslationRule for CxToEcrRule {
    fn name(&self) -> &'static str {
        "cx_to_ecr"
    }

    fn target_gate(&self) -> &'static str {
        "cx"
    }

    fn quantum_arity(&self) -> usize {
        2
    }

    fn matches(&self, op: &Operation, target: &Target) -> bool {
        op.name().eq_ignore_ascii_case("cx")
            && op.qubits().len() == 2
            && !target.is_operation_supported("cx")
            && !target.is_operation_supported("cz")
            && !target.is_operation_supported("rzz")
            && target.is_operation_supported("ecr")
    }

    fn decompose(
        &self,
        op: &Operation,
        _target: &Target,
    ) -> Result<DecompositionCandidate, TranslationError> {
        let c = op.qubits()[0];
        let t = op.qubits()[1];
        Ok(DecompositionCandidate {
            rule_name: self.name(),
            operations: vec![
                Operation::custom_gate(
                    "rx",
                    vec![t],
                    vec![ParameterExpr::Constant(-std::f64::consts::FRAC_PI_2)],
                ),
                Operation::custom_gate("sdg", vec![c], vec![]),
                Operation::custom_gate("ecr", vec![c, t], vec![]),
                Operation::custom_gate("x", vec![c], vec![]),
            ],
            global_phase_delta: 0.0,
        })
    }
}

/// Reverses a directed `ECR(u, v)` gate onto the legal physical edge `ECR(v, u)`
/// (`global_phase_delta = 0.0`).
#[derive(Clone, Copy, Debug, Default)]
pub struct EcrDirectionCorrectionRule;

impl TranslationRule for EcrDirectionCorrectionRule {
    fn name(&self) -> &'static str {
        "ecr_direction_reversal"
    }

    fn target_gate(&self) -> &'static str {
        "ecr"
    }

    fn quantum_arity(&self) -> usize {
        2
    }

    fn matches(&self, op: &Operation, target: &Target) -> bool {
        if !op.name().eq_ignore_ascii_case("ecr") || op.qubits().len() != 2 {
            return false;
        }
        let u = PhysicalQubitId(op.qubits()[0].0 as u32);
        let v = PhysicalQubitId(op.qubits()[1].0 as u32);
        target.is_operation_supported("ecr")
            && !target.is_valid_operand_tuple("ecr", &[u, v])
            && target.is_valid_operand_tuple("ecr", &[v, u])
    }

    fn decompose(
        &self,
        op: &Operation,
        _target: &Target,
    ) -> Result<DecompositionCandidate, TranslationError> {
        let u = op.qubits()[0];
        let v = op.qubits()[1];
        let hpi = std::f64::consts::FRAC_PI_2;
        Ok(DecompositionCandidate {
            rule_name: self.name(),
            operations: vec![
                Operation::custom_gate("s", vec![u], vec![]),
                Operation::custom_gate("rx", vec![v], vec![ParameterExpr::Constant(hpi)]),
                Operation::custom_gate("h", vec![u], vec![]),
                Operation::custom_gate("h", vec![v], vec![]),
                Operation::custom_gate("sdg", vec![v], vec![]),
                Operation::custom_gate("rx", vec![u], vec![ParameterExpr::Constant(-hpi)]),
                Operation::custom_gate("ecr", vec![v, u], vec![]),
                Operation::custom_gate("x", vec![v], vec![]),
                Operation::custom_gate("h", vec![u], vec![]),
                Operation::custom_gate("h", vec![v], vec![]),
                Operation::custom_gate("x", vec![u], vec![]),
            ],
            global_phase_delta: 0.0,
        })
    }
}

/// Registry of verified basis translation and decomposition rules.
pub struct TranslationRuleRegistry {
    rules: Vec<Box<dyn TranslationRule>>,
}

impl Default for TranslationRuleRegistry {
    fn default() -> Self {
        Self::with_default_rules()
    }
}

impl TranslationRuleRegistry {
    /// Creates an empty rule registry.
    pub fn empty() -> Self {
        Self { rules: Vec::new() }
    }

    /// Creates a registry pre-populated with all verified standard rules.
    pub fn with_default_rules() -> Self {
        let mut reg = Self::empty();
        reg.register(Box::new(SwapToCxRule));
        reg.register(Box::new(SwapToCxReversedRule));
        reg.register(Box::new(CxToCzRule));
        reg.register(Box::new(CzToCxRule));
        reg.register(Box::new(RzzFoldRule));
        reg.register(Box::new(RzzToRxxRule));
        reg.register(Box::new(RzzToCxRule));
        reg.register(Box::new(CxToRzzRule));
        reg.register(Box::new(RxxToCxRule));
        reg.register(Box::new(CxToRxxRule));
        reg.register(Box::new(IswapDgToIswapRule));
        reg.register(Box::new(IswapToCxRule));
        reg.register(Box::new(CxToIswapRule));
        reg.register(Box::new(EcrToCxRule));
        reg.register(Box::new(CxToEcrRule));
        reg.register(Box::new(EcrDirectionCorrectionRule));
        reg.register(Box::new(CpToCxRule));
        reg.register(Box::new(CrzToCxRule));
        reg.register(Box::new(ToffoliToCxRule));
        reg.register(Box::new(HadamardToRzSxRule));
        reg.register(Box::new(SingleQubitSynthesisRule));
        reg.register(Box::new(SymbolicRxRule));
        reg.register(Box::new(SymbolicRyRule));
        reg.register(Box::new(SymbolicPhaseRule));
        reg.register(Box::new(CxDirectionCorrectionRule));
        reg.register(Box::new(CzDirectionCommutationRule));
        reg
    }

    /// Registers a custom translation rule.
    pub fn register(&mut self, rule: Box<dyn TranslationRule>) {
        self.rules.push(rule);
    }

    /// Returns all registered rules that match `op` on `target`.
    pub fn find_rules_for_operation(
        &self,
        op: &Operation,
        target: &Target,
    ) -> Vec<&dyn TranslationRule> {
        self.rules
            .iter()
            .filter(|rule| rule.matches(op, target))
            .map(|rule| rule.as_ref())
            .collect()
    }

    /// Returns the number of registered rules.
    pub fn len(&self) -> usize {
        self.rules.len()
    }

    /// Returns `true` if no rules are registered.
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }
}
