//! Structured dynamic control-flow IR (`ADR-0012`, `V4-S05.P110`).
//!
//! Provides nested-region [`ControlFlowOp`] (`IfElse`, `WhileLoop`, `SwitchCase`),
//! little-endian unsigned [`ClassicalCondition`] predicates (`<= 64`-bit register width),
//! deterministic `serde` serialization via [`SerializedCircuit`], and pure evaluation
//! helpers used by dynamic validation and future trajectory simulation (Phase 114).

use std::collections::{BTreeSet, HashSet};
use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::ir::circuit::Circuit;
use crate::ir::error::IrValidationError;
use crate::ir::node::OperationId;
use crate::ir::operation::Operation;
use crate::ir::serialize::{circuit_from_serialized, circuit_to_serialized, SerializedCircuit};
use crate::ir::wire::{ClassicalBitId, QubitId};

/// Maximum permitted nesting depth for structured control-flow regions.
pub const MAX_CONTROL_FLOW_DEPTH: usize = 16;

/// Maximum supported classical register bit-width for integer equality predicates and switch labels.
pub const MAX_CLASSICAL_REGISTER_WIDTH: usize = 64;

/// Default safety iteration cap for dynamic `WhileLoop` execution when `max_iterations` is `None`.
pub const DEFAULT_WHILE_MAX_ITERATIONS: u32 = 1024;

/// Serde adapter encoding `Box<Circuit>` deterministically via [`SerializedCircuit`].
mod boxed_circuit_serde {
    use super::*;

    pub fn serialize<S: Serializer>(circuit: &Circuit, s: S) -> Result<S::Ok, S::Error> {
        let ser = circuit_to_serialized(circuit).map_err(serde::ser::Error::custom)?;
        ser.serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Box<Circuit>, D::Error> {
        let ser = SerializedCircuit::deserialize(d)?;
        circuit_from_serialized(ser)
            .map(Box::new)
            .map_err(serde::de::Error::custom)
    }
}

/// Serde adapter encoding `Option<Box<Circuit>>` deterministically via [`SerializedCircuit`].
mod opt_boxed_circuit_serde {
    use super::*;

    pub fn serialize<S: Serializer>(
        circuit: &Option<Box<Circuit>>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        match circuit {
            Some(c) => {
                let ser = circuit_to_serialized(c).map_err(serde::ser::Error::custom)?;
                s.serialize_some(&ser)
            }
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Box<Circuit>>, D::Error> {
        let opt = Option::<SerializedCircuit>::deserialize(d)?;
        match opt {
            Some(ser) => circuit_from_serialized(ser)
                .map(|c| Some(Box::new(c)))
                .map_err(serde::de::Error::custom),
            None => Ok(None),
        }
    }
}

/// Reference to a classical register bit slice (LSB-first: `bits[0]` has weight `2^0`).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ClassicalRegisterRef {
    /// Human-readable register name (e.g., `"c"`).
    pub name: String,
    /// Ordered classical bit IDs in little-endian order (`bits[0]` = LSB, `1..=64` bits).
    pub bits: Vec<ClassicalBitId>,
}

impl ClassicalRegisterRef {
    /// Creates a new classical register reference.
    pub fn new(name: impl Into<String>, bits: Vec<ClassicalBitId>) -> Self {
        Self {
            name: name.into(),
            bits,
        }
    }

    /// Evaluates the register's little-endian unsigned integer value against `clbits`.
    pub fn evaluate_u64(&self, clbits: &[bool]) -> Result<u64, IrValidationError> {
        validate_register_bits(&self.bits, None)?;
        eval_little_endian_u64(&self.bits, clbits)
    }
}

impl fmt::Display for ClassicalRegisterRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.name)
    }
}

/// Pure boolean classical condition over declared classical bits (`ADR-0012`).
///
/// Multi-bit comparisons use **little-endian unsigned integer order** matching OpenQASM 3 and
/// Qiskit (`bits[0]` is LSB with weight `2^0`).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ClassicalCondition {
    /// Single classical bit equality: `c[bit] == expected`.
    BitEquals {
        /// Referenced classical bit.
        bit: ClassicalBitId,
        /// Expected boolean value.
        expected: bool,
    },
    /// Little-endian unsigned register equality: `reg(bits) == value`.
    RegisterEquals {
        /// Ordered classical bits (`bits[0]` = LSB, `1..=64` bits).
        bits: Vec<ClassicalBitId>,
        /// Unsigned constant target (must satisfy `< 2^bits.len()` when `bits.len() < 64`).
        value: u64,
    },
    /// Little-endian unsigned register inequality: `reg(bits) != value`.
    RegisterNotEquals {
        /// Ordered classical bits (`bits[0]` = LSB, `1..=64` bits).
        bits: Vec<ClassicalBitId>,
        /// Unsigned constant target (must satisfy `< 2^bits.len()` when `bits.len() < 64`).
        value: u64,
    },
    /// Logical negation (`!cond`).
    Not(Box<ClassicalCondition>),
    /// Logical conjunction (`lhs && rhs`).
    And(Box<ClassicalCondition>, Box<ClassicalCondition>),
    /// Logical disjunction (`lhs || rhs`).
    Or(Box<ClassicalCondition>, Box<ClassicalCondition>),
    /// Logical exclusive-OR (`lhs ^ rhs`).
    Xor(Box<ClassicalCondition>, Box<ClassicalCondition>),
}

fn validate_register_bits(
    bits: &[ClassicalBitId],
    value: Option<u64>,
) -> Result<(), IrValidationError> {
    if bits.is_empty() {
        return Err(IrValidationError::InvalidControlFlow {
            reason: "classical register predicate must reference at least 1 bit".to_string(),
        });
    }
    if bits.len() > MAX_CLASSICAL_REGISTER_WIDTH {
        return Err(IrValidationError::InvalidControlFlow {
            reason: format!(
                "classical register width {} exceeds maximum supported width {MAX_CLASSICAL_REGISTER_WIDTH}",
                bits.len()
            ),
        });
    }
    if let Some(v) = value {
        if bits.len() < MAX_CLASSICAL_REGISTER_WIDTH {
            let limit = 1u64 << bits.len();
            if v >= limit {
                return Err(IrValidationError::InvalidControlFlow {
                    reason: format!(
                        "constant value {v} out of range for {}-bit unsigned classical register (must be < {limit})",
                        bits.len()
                    ),
                });
            }
        }
    }
    Ok(())
}

fn eval_little_endian_u64(
    bits: &[ClassicalBitId],
    clbits: &[bool],
) -> Result<u64, IrValidationError> {
    let mut acc = 0u64;
    for (i, &bit_id) in bits.iter().enumerate() {
        let &val = clbits
            .get(bit_id.0)
            .ok_or_else(|| IrValidationError::InvalidControlFlow {
                reason: format!(
                    "classical bit {} out of bounds for state slice of length {}",
                    bit_id.0,
                    clbits.len()
                ),
            })?;
        if val {
            acc |= 1u64 << i;
        }
    }
    Ok(acc)
}

impl ClassicalCondition {
    /// Evaluates this predicate deterministically against a flat classical bit state slice.
    pub fn evaluate(&self, clbits: &[bool]) -> Result<bool, IrValidationError> {
        match self {
            Self::BitEquals { bit, expected } => {
                let &actual =
                    clbits
                        .get(bit.0)
                        .ok_or_else(|| IrValidationError::InvalidControlFlow {
                            reason: format!(
                                "classical bit {} out of bounds for state slice of length {}",
                                bit.0,
                                clbits.len()
                            ),
                        })?;
                Ok(actual == *expected)
            }
            Self::RegisterEquals { bits, value } => {
                validate_register_bits(bits, Some(*value))?;
                Ok(eval_little_endian_u64(bits, clbits)? == *value)
            }
            Self::RegisterNotEquals { bits, value } => {
                validate_register_bits(bits, Some(*value))?;
                Ok(eval_little_endian_u64(bits, clbits)? != *value)
            }
            Self::Not(inner) => Ok(!inner.evaluate(clbits)?),
            Self::And(a, b) => Ok(a.evaluate(clbits)? && b.evaluate(clbits)?),
            Self::Or(a, b) => Ok(a.evaluate(clbits)? || b.evaluate(clbits)?),
            Self::Xor(a, b) => Ok(a.evaluate(clbits)? ^ b.evaluate(clbits)?),
        }
    }

    /// Returns the sorted set of all classical bits referenced by this predicate.
    pub fn referenced_clbits(&self) -> BTreeSet<ClassicalBitId> {
        let mut out = BTreeSet::new();
        self.collect_clbits(&mut out);
        out
    }

    fn collect_clbits(&self, out: &mut BTreeSet<ClassicalBitId>) {
        match self {
            Self::BitEquals { bit, .. } => {
                out.insert(*bit);
            }
            Self::RegisterEquals { bits, .. } | Self::RegisterNotEquals { bits, .. } => {
                for &b in bits {
                    out.insert(b);
                }
            }
            Self::Not(inner) => inner.collect_clbits(out),
            Self::And(a, b) | Self::Or(a, b) | Self::Xor(a, b) => {
                a.collect_clbits(out);
                b.collect_clbits(out);
            }
        }
    }

    /// Validates register widths, constant ranges, and classical bit bounds against `total_bits`.
    pub fn validate(&self, op_id: OperationId, total_bits: usize) -> Result<(), IrValidationError> {
        match self {
            Self::BitEquals { bit, .. } => {
                if bit.0 >= total_bits {
                    return Err(IrValidationError::UndeclaredClassicalBit { op_id, bit: bit.0 });
                }
            }
            Self::RegisterEquals { bits, value } | Self::RegisterNotEquals { bits, value } => {
                validate_register_bits(bits, Some(*value))?;
                for &b in bits {
                    if b.0 >= total_bits {
                        return Err(IrValidationError::UndeclaredClassicalBit { op_id, bit: b.0 });
                    }
                }
            }
            Self::Not(inner) => inner.validate(op_id, total_bits)?,
            Self::And(a, b) | Self::Or(a, b) | Self::Xor(a, b) => {
                a.validate(op_id, total_bits)?;
                b.validate(op_id, total_bits)?;
            }
        }
        Ok(())
    }
}

impl fmt::Display for ClassicalCondition {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BitEquals { bit, expected } => {
                write!(f, "{bit} == {}", u8::from(*expected))
            }
            Self::RegisterEquals { bits, value } => {
                write!(f, "reg[{}b] == {value}", bits.len())
            }
            Self::RegisterNotEquals { bits, value } => {
                write!(f, "reg[{}b] != {value}", bits.len())
            }
            Self::Not(inner) => write!(f, "!({inner})"),
            Self::And(a, b) => write!(f, "({a} && {b})"),
            Self::Or(a, b) => write!(f, "({a} || {b})"),
            Self::Xor(a, b) => write!(f, "({a} ^ {b})"),
        }
    }
}

/// One labeled arm inside a [`ControlFlowOp::SwitchCase`] statement.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SwitchCaseArm {
    /// Non-empty list of unsigned integer case labels matching this arm (unique across the switch).
    pub labels: Vec<u64>,
    /// Body executed when the switch register equals any label in `labels`.
    #[serde(with = "boxed_circuit_serde")]
    pub body: Box<Circuit>,
}

/// Structured dynamic control-flow operation embedded in `QccIR` (`ADR-0012`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ControlFlowOp {
    /// Conditional branch: executes `then_body` if `condition` holds, otherwise `else_body` (if any).
    IfElse {
        /// Branch predicate evaluated at runtime.
        condition: ClassicalCondition,
        /// Body executed when `condition` evaluates to `true`.
        #[serde(with = "boxed_circuit_serde")]
        then_body: Box<Circuit>,
        /// Optional body executed when `condition` evaluates to `false`.
        #[serde(default, with = "opt_boxed_circuit_serde")]
        else_body: Option<Box<Circuit>>,
    },
    /// Condition-controlled loop with optional explicit iteration bound.
    WhileLoop {
        /// Loop continuation predicate checked before each iteration.
        condition: ClassicalCondition,
        /// Loop body executed while `condition` evaluates to `true`.
        #[serde(with = "boxed_circuit_serde")]
        body: Box<Circuit>,
        /// Optional explicit iteration bound (`Some(0)` is rejected; `None` uses simulator safety cap).
        #[serde(default)]
        max_iterations: Option<u32>,
    },
    /// Multi-way branch over a little-endian unsigned classical register (`<= 64` bits).
    SwitchCase {
        /// Switched classical register reference (LSB-first, `1..=64` bits).
        register: ClassicalRegisterRef,
        /// Deterministically ordered labeled arms.
        cases: Vec<SwitchCaseArm>,
        /// Optional fallback body when no arm label matches.
        #[serde(default, with = "opt_boxed_circuit_serde")]
        default_body: Option<Box<Circuit>>,
    },
}

impl ControlFlowOp {
    /// Returns references to all immediate nested body [`Circuit`]s in deterministic order.
    pub fn immediate_bodies(&self) -> Vec<&Circuit> {
        let mut bodies = Vec::new();
        match self {
            Self::IfElse {
                then_body,
                else_body,
                ..
            } => {
                bodies.push(then_body.as_ref());
                if let Some(eb) = else_body {
                    bodies.push(eb.as_ref());
                }
            }
            Self::WhileLoop { body, .. } => {
                bodies.push(body.as_ref());
            }
            Self::SwitchCase {
                cases,
                default_body,
                ..
            } => {
                for arm in cases {
                    bodies.push(arm.body.as_ref());
                }
                if let Some(db) = default_body {
                    bodies.push(db.as_ref());
                }
            }
        }
        bodies
    }

    /// Returns the sorted, deduplicated union of all qubits touched anywhere inside nested bodies.
    pub fn touched_qubits(&self) -> Vec<QubitId> {
        let mut set = BTreeSet::new();
        for body in self.immediate_bodies() {
            for node in body.graph.nodes() {
                for &q in &node.operation.wire_effects().quantum_writes {
                    set.insert(q);
                }
            }
        }
        set.into_iter().collect()
    }

    /// Returns the sorted, deduplicated union of all classical bits read by predicates/switch
    /// or inside nested bodies.
    pub fn read_clbits(&self) -> Vec<ClassicalBitId> {
        let mut set = BTreeSet::new();
        match self {
            Self::IfElse { condition, .. } | Self::WhileLoop { condition, .. } => {
                set.extend(condition.referenced_clbits());
            }
            Self::SwitchCase { register, .. } => {
                set.extend(register.bits.iter().copied());
            }
        }
        for body in self.immediate_bodies() {
            for node in body.graph.nodes() {
                for c in node.operation.wire_effects().classical_reads {
                    set.insert(c);
                }
            }
        }
        set.into_iter().collect()
    }

    /// Returns the sorted, deduplicated union of all classical bits written inside nested bodies.
    pub fn written_clbits(&self) -> Vec<ClassicalBitId> {
        let mut set = BTreeSet::new();
        for body in self.immediate_bodies() {
            for node in body.graph.nodes() {
                for c in node.operation.wire_effects().classical_writes {
                    set.insert(c);
                }
            }
        }
        set.into_iter().collect()
    }

    /// Returns the maximum control-flow nesting depth rooted at this operation (`>= 1`).
    pub fn max_nesting_depth(&self) -> usize {
        let mut child_max = 0usize;
        for body in self.immediate_bodies() {
            for node in body.graph.nodes() {
                if let Operation::ControlFlow { op, .. } = &node.operation {
                    child_max = child_max.max(op.max_nesting_depth());
                }
            }
        }
        1 + child_max
    }

    /// Always returns `true` for structured dynamic control-flow operations.
    #[inline]
    pub const fn is_dynamic(&self) -> bool {
        true
    }

    /// Validates this control-flow operation fail-closed within a parent circuit of
    /// `(parent_qubits, parent_clbits)` at current nesting `depth` (`1` at top level).
    pub fn validate(
        &self,
        op_id: OperationId,
        parent_qubits: usize,
        parent_clbits: usize,
        depth: usize,
    ) -> Result<(), IrValidationError> {
        if depth > MAX_CONTROL_FLOW_DEPTH {
            return Err(IrValidationError::InvalidControlFlow {
                reason: format!(
                    "control-flow nesting depth {depth} exceeds maximum {MAX_CONTROL_FLOW_DEPTH}"
                ),
            });
        }

        match self {
            Self::IfElse { condition, .. } => {
                condition.validate(op_id, parent_clbits)?;
            }
            Self::WhileLoop {
                condition,
                max_iterations,
                ..
            } => {
                condition.validate(op_id, parent_clbits)?;
                if *max_iterations == Some(0) {
                    return Err(IrValidationError::InvalidControlFlow {
                        reason: "WhileLoop max_iterations cannot be Some(0)".to_string(),
                    });
                }
            }
            Self::SwitchCase {
                register,
                cases,
                default_body,
            } => {
                validate_register_bits(&register.bits, None)?;
                for &b in &register.bits {
                    if b.0 >= parent_clbits {
                        return Err(IrValidationError::UndeclaredClassicalBit { op_id, bit: b.0 });
                    }
                }
                if cases.is_empty() && default_body.is_none() {
                    return Err(IrValidationError::InvalidControlFlow {
                        reason: "SwitchCase must have at least one case arm or a default body"
                            .to_string(),
                    });
                }
                let mut seen_labels = HashSet::new();
                for (arm_idx, arm) in cases.iter().enumerate() {
                    if arm.labels.is_empty() {
                        return Err(IrValidationError::InvalidControlFlow {
                            reason: format!("SwitchCase arm {arm_idx} has empty label list"),
                        });
                    }
                    for &label in &arm.labels {
                        validate_register_bits(&register.bits, Some(label))?;
                        if !seen_labels.insert(label) {
                            return Err(IrValidationError::InvalidControlFlow {
                                reason: format!(
                                    "duplicate SwitchCase label {label} in arm {arm_idx}"
                                ),
                            });
                        }
                    }
                }
            }
        }

        for body in self.immediate_bodies() {
            if body.num_qubits() > parent_qubits {
                return Err(IrValidationError::InvalidControlFlow {
                    reason: format!(
                        "nested control-flow body '{}' declares {} qubits, exceeding parent circuit capacity {parent_qubits}",
                        body.name,
                        body.num_qubits()
                    ),
                });
            }
            if body.num_classical_bits() > parent_clbits {
                return Err(IrValidationError::InvalidControlFlow {
                    reason: format!(
                        "nested control-flow body '{}' declares {} classical bits, exceeding parent circuit capacity {parent_clbits}",
                        body.name,
                        body.num_classical_bits()
                    ),
                });
            }
            crate::ir::validation::validate_circuit_with_depth(body, depth)?;
        }

        Ok(())
    }
}

impl fmt::Display for ControlFlowOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::IfElse {
                condition,
                else_body,
                ..
            } => {
                if else_body.is_some() {
                    write!(f, "if ({condition}) {{ ... }} else {{ ... }}")
                } else {
                    write!(f, "if ({condition}) {{ ... }}")
                }
            }
            Self::WhileLoop {
                condition,
                max_iterations,
                ..
            } => match max_iterations {
                Some(m) => write!(f, "while ({condition}) [max={m}] {{ ... }}"),
                None => write!(f, "while ({condition}) {{ ... }}"),
            },
            Self::SwitchCase {
                register,
                cases,
                default_body,
            } => {
                write!(
                    f,
                    "switch ({register}) [{} cases{}]",
                    cases.len(),
                    if default_body.is_some() {
                        " + default"
                    } else {
                        ""
                    }
                )
            }
        }
    }
}
