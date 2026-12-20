//! Operation representations within QccIR.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::ir::annotation::BoxAnnotation;
use crate::ir::control_flow::ControlFlowOp;
use crate::ir::parameter::ParameterExpr;
use crate::ir::wire::{ClassicalBitId, QubitId};
use crate::quantum::gate::Gate;
use crate::quantum::semantics::{OperationCategory, SemanticClass};

/// Wire effects declaring quantum mutations and classical reads/writes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WireEffects {
    /// Quantum wires whose state is evolved/mutated by this operation.
    pub quantum_writes: Vec<QubitId>,
    /// Classical wires read by this operation (RAW inducing).
    pub classical_reads: Vec<ClassicalBitId>,
    /// Classical wires written by this operation (WAW and WAR inducing).
    pub classical_writes: Vec<ClassicalBitId>,
    /// Whether this operation acts as a synchronization barrier across its quantum wires.
    pub is_barrier: bool,
}

/// Node operations within a QccIR basic-block dependency DAG.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Operation {
    /// Unitary quantum gate application.
    Gate {
        /// Lowercase gate mnemonic (e.g. "h", "cx", "rx").
        gate_name: String,
        /// Ordered operand qubits. For CX, operand 0 is control, operand 1 is target.
        qubits: Vec<QubitId>,
        /// Gate parameters.
        parameters: Vec<ParameterExpr>,
    },
    /// Projective quantum measurement writing to a classical bit destination.
    Measure {
        /// Quantum source qubit measured.
        qubit: QubitId,
        /// Classical destination bit written.
        destination: ClassicalBitId,
    },
    /// Non-unitary active state reset ($|0\rangle$).
    Reset {
        /// Qubit wire reset.
        qubit: QubitId,
    },
    /// Synchronization barrier preventing reordering across designated qubits.
    Barrier {
        /// Qubit wires synchronized.
        qubits: Vec<QubitId>,
    },
    /// Opaque timing-region (`BoxOp`) or stretch-delay ordering boundary (ADR-0010).
    ///
    /// Acts as a barrier across its operand qubits: optimizers must never merge, cancel,
    /// fuse, or commute gates across it, and static unitary simulators fail closed rather
    /// than silently dropping timing constraints.
    BoxBoundary {
        /// Qubit wires bound to this timing region.
        qubits: Vec<QubitId>,
        /// Strict annotation carrying label, optional fixed/stretch duration, and attributes.
        annotation: BoxAnnotation,
    },
    /// Classical computation with declared read and write registers.
    Classical {
        /// Identifier or description of classical operation.
        name: String,
        /// Classical bits read.
        reads: Vec<ClassicalBitId>,
        /// Classical bits written.
        writes: Vec<ClassicalBitId>,
    },
    /// Structured dynamic control-flow region (`ADR-0012`, `V4-S05.P110`).
    ///
    /// Acts as an opaque quantum+classical barrier across all qubits touched in any nested
    /// body and all classical bits read/written by predicates or nested bodies. Static
    /// optimizers must never merge, cancel, fuse, or commute across it, and static
    /// verifiers/simulators/backends fail closed until Phases 111–114 wire dynamic support.
    ControlFlow {
        /// Structured control-flow payload (`IfElse`, `WhileLoop`, `SwitchCase`).
        op: Box<ControlFlowOp>,
        /// Sorted, deduplicated union of all qubits touched inside nested bodies.
        qubits: Vec<QubitId>,
    },
}

impl Operation {
    /// Constructs a gate operation from a canonical Phase 2 [`Gate`].
    pub fn gate(gate: &Gate, qubits: Vec<QubitId>) -> Self {
        let gate_name = gate.name().to_string();
        let parameters = match gate {
            Gate::Rx(theta) | Gate::Ry(theta) | Gate::Rz(theta) => {
                vec![ParameterExpr::constant(theta.radians())]
            }
            _ => Vec::new(),
        };
        Self::Gate {
            gate_name,
            qubits,
            parameters,
        }
    }

    /// Constructs a gate operation with custom parameters.
    pub fn custom_gate(
        gate_name: impl Into<String>,
        qubits: Vec<QubitId>,
        parameters: Vec<ParameterExpr>,
    ) -> Self {
        Self::Gate {
            gate_name: gate_name.into(),
            qubits,
            parameters,
        }
    }

    /// Constructs a measurement operation.
    pub fn measure(qubit: QubitId, destination: ClassicalBitId) -> Self {
        Self::Measure { qubit, destination }
    }

    /// Constructs a reset operation.
    pub fn reset(qubit: QubitId) -> Self {
        Self::Reset { qubit }
    }

    /// Constructs a barrier operation.
    pub fn barrier(qubits: Vec<QubitId>) -> Self {
        Self::Barrier { qubits }
    }

    /// Constructs an opaque timing-region (`BoxOp`) or stretch-delay boundary.
    pub fn box_boundary(qubits: Vec<QubitId>, annotation: BoxAnnotation) -> Self {
        Self::BoxBoundary { qubits, annotation }
    }

    /// Constructs a classical operation with declared reads and writes.
    pub fn classical(
        name: impl Into<String>,
        reads: Vec<ClassicalBitId>,
        writes: Vec<ClassicalBitId>,
    ) -> Self {
        Self::Classical {
            name: name.into(),
            reads,
            writes,
        }
    }

    /// Constructs a structured dynamic control-flow operation, caching its sorted touched-qubit union.
    pub fn control_flow(op: ControlFlowOp) -> Self {
        let qubits = op.touched_qubits();
        Self::ControlFlow {
            op: Box::new(op),
            qubits,
        }
    }

    /// Returns the wire effects induced by this operation for dependency graph construction.
    pub fn wire_effects(&self) -> WireEffects {
        match self {
            Self::Gate { qubits, .. } => WireEffects {
                quantum_writes: qubits.clone(),
                classical_reads: Vec::new(),
                classical_writes: Vec::new(),
                is_barrier: false,
            },
            Self::Measure { qubit, destination } => WireEffects {
                quantum_writes: vec![*qubit],
                classical_reads: Vec::new(),
                classical_writes: vec![*destination],
                is_barrier: false,
            },
            Self::Reset { qubit } => WireEffects {
                quantum_writes: vec![*qubit],
                classical_reads: Vec::new(),
                classical_writes: Vec::new(),
                is_barrier: false,
            },
            Self::Barrier { qubits } | Self::BoxBoundary { qubits, .. } => WireEffects {
                quantum_writes: qubits.clone(),
                classical_reads: Vec::new(),
                classical_writes: Vec::new(),
                is_barrier: true,
            },
            Self::Classical { reads, writes, .. } => WireEffects {
                quantum_writes: Vec::new(),
                classical_reads: reads.clone(),
                classical_writes: writes.clone(),
                is_barrier: false,
            },
            Self::ControlFlow { op, qubits } => WireEffects {
                quantum_writes: qubits.clone(),
                classical_reads: op.read_clbits(),
                classical_writes: op.written_clbits(),
                is_barrier: true,
            },
        }
    }

    /// Returns a slice of the qubits touched by this operation, if any.
    pub fn qubits(&self) -> &[QubitId] {
        match self {
            Self::Gate { qubits, .. }
            | Self::Barrier { qubits }
            | Self::BoxBoundary { qubits, .. }
            | Self::ControlFlow { qubits, .. } => qubits,
            Self::Measure { qubit, .. } | Self::Reset { qubit } => std::slice::from_ref(qubit),
            Self::Classical { .. } => &[],
        }
    }

    /// Returns a slice of the gate parameters of this operation, if any.
    pub fn parameters(&self) -> &[ParameterExpr] {
        match self {
            Self::Gate { parameters, .. } => parameters,
            _ => &[],
        }
    }

    /// Returns the operation's display name.
    pub fn name(&self) -> &str {
        match self {
            Self::Gate { gate_name, .. } => gate_name,
            Self::Measure { .. } => "measure",
            Self::Reset { .. } => "reset",
            Self::Barrier { .. } => "barrier",
            Self::BoxBoundary { annotation, .. } => annotation.label.as_str(),
            Self::Classical { name, .. } => name,
            Self::ControlFlow { op, .. } => match op.as_ref() {
                ControlFlowOp::IfElse { .. } => "control_flow:if_else",
                ControlFlowOp::WhileLoop { .. } => "control_flow:while_loop",
                ControlFlowOp::SwitchCase { .. } => "control_flow:switch_case",
            },
        }
    }

    /// Returns the top-level operational category ([`OperationCategory`]) of this operation.
    #[inline]
    pub fn category(&self) -> OperationCategory {
        self.semantic_class().category()
    }

    /// Returns `true` if this operation represents a reversible, norm-preserving unitary transformation.
    #[inline]
    pub fn is_unitary(&self) -> bool {
        matches!(self.category(), OperationCategory::Unitary)
    }

    /// Returns the fine-grained semantic classification ([`SemanticClass`]) of this operation.
    pub fn semantic_class(&self) -> SemanticClass {
        match self {
            Self::Gate { .. } => SemanticClass::UnitaryGate,
            Self::Measure { .. } => SemanticClass::Measurement,
            Self::Reset { .. } => SemanticClass::Reset,
            Self::Barrier { .. } | Self::BoxBoundary { .. } => SemanticClass::Barrier,
            Self::Classical { .. } | Self::ControlFlow { .. } => SemanticClass::ClassicalControl,
        }
    }
}

impl fmt::Display for Operation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Gate {
                gate_name,
                qubits,
                parameters,
            } => {
                write!(f, "{gate_name}")?;
                if !parameters.is_empty() {
                    write!(f, "(")?;
                    for (i, p) in parameters.iter().enumerate() {
                        if i > 0 {
                            write!(f, ", ")?;
                        }
                        write!(f, "{p}")?;
                    }
                    write!(f, ")")?;
                }
                for q in qubits {
                    write!(f, " {q}")?;
                }
                Ok(())
            }
            Self::Measure { qubit, destination } => {
                write!(f, "measure {qubit} -> {destination}")
            }
            Self::Reset { qubit } => write!(f, "reset {qubit}"),
            Self::Barrier { qubits } => {
                write!(f, "barrier")?;
                for q in qubits {
                    write!(f, " {q}")?;
                }
                Ok(())
            }
            Self::BoxBoundary { qubits, annotation } => {
                write!(f, "{annotation}")?;
                for q in qubits {
                    write!(f, " {q}")?;
                }
                Ok(())
            }
            Self::Classical {
                name,
                reads,
                writes,
            } => {
                write!(f, "classical {name}")?;
                if !reads.is_empty() {
                    write!(f, " reads [")?;
                    for (i, r) in reads.iter().enumerate() {
                        if i > 0 {
                            write!(f, ", ")?;
                        }
                        write!(f, "{r}")?;
                    }
                    write!(f, "]")?;
                }
                if !writes.is_empty() {
                    write!(f, " writes [")?;
                    for (i, w) in writes.iter().enumerate() {
                        if i > 0 {
                            write!(f, ", ")?;
                        }
                        write!(f, "{w}")?;
                    }
                    write!(f, "]")?;
                }
                Ok(())
            }
            Self::ControlFlow { op, .. } => write!(f, "{op}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_operation_category_and_semantic_class() {
        let gate_op = Operation::Gate {
            gate_name: "h".to_string(),
            qubits: vec![QubitId(0)],
            parameters: vec![],
        };
        assert_eq!(gate_op.category(), OperationCategory::Unitary);
        assert_eq!(gate_op.semantic_class(), SemanticClass::UnitaryGate);
        assert!(gate_op.is_unitary());

        let measure_op = Operation::Measure {
            qubit: QubitId(0),
            destination: ClassicalBitId(0),
        };
        assert_eq!(measure_op.category(), OperationCategory::NonUnitary);
        assert_eq!(measure_op.semantic_class(), SemanticClass::Measurement);
        assert!(!measure_op.is_unitary());

        let reset_op = Operation::Reset { qubit: QubitId(0) };
        assert_eq!(reset_op.category(), OperationCategory::NonUnitary);
        assert_eq!(reset_op.semantic_class(), SemanticClass::Reset);
        assert!(!reset_op.is_unitary());

        let barrier_op = Operation::Barrier {
            qubits: vec![QubitId(0)],
        };
        assert_eq!(barrier_op.category(), OperationCategory::NonUnitary);
        assert_eq!(barrier_op.semantic_class(), SemanticClass::Barrier);
        assert!(!barrier_op.is_unitary());

        let classical_op = Operation::Classical {
            name: "test".to_string(),
            reads: vec![],
            writes: vec![],
        };
        assert_eq!(classical_op.category(), OperationCategory::NonUnitary);
        assert_eq!(
            classical_op.semantic_class(),
            SemanticClass::ClassicalControl
        );
        assert!(!classical_op.is_unitary());
    }
}
