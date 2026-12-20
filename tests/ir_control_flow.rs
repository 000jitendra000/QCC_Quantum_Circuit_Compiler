//! Targeted integration tests for structured dynamic `ControlFlow` IR (`ADR-0012`, `V4-S05.P110`).

use qcc::backend::openqasm::{EmitterOptions, OpenQasmEmitter};
use qcc::ir::{
    circuit_from_json, circuit_to_json, Circuit, ClassicalBitId, ClassicalCondition,
    ClassicalRegisterRef, ControlFlowOp, IrError, IrValidationError, Operation, ParameterExpr,
    QubitId, SwitchCaseArm, MAX_CONTROL_FLOW_DEPTH,
};
use qcc::optimizer::config::OptimizationLevel;
use qcc::optimizer::passes::kak_resynthesis::KakResynthesisPass;
use qcc::optimizer::passes::pauli_network::PauliNetworkPass;
use qcc::optimizer::passes::phase_polynomial::PhasePolynomialPass;
use qcc::optimizer::passes::zx_simplify::ZxSimplifyPass;
use qcc::optimizer::pipeline::OptimizerPipeline;
use qcc::quantum::semantics::{OperationCategory, SemanticClass};
use qcc::simulator::execute_circuit;
use qcc::verification::EquivalenceChecker;

fn empty_body(name: &str, nq: usize, nc: usize) -> Circuit {
    let mut c = Circuit::new(name);
    if nq > 0 {
        c.add_quantum_register("q", nq).unwrap();
    }
    if nc > 0 {
        c.add_classical_register("c", nc).unwrap();
    }
    c
}

#[test]
fn test_classical_condition_truth_tables_and_little_endian() {
    let c_bits = vec![true, false, true, false]; // little-endian value = 1*1 + 0*2 + 1*4 + 0*8 = 5
    let reg = vec![
        ClassicalBitId(0),
        ClassicalBitId(1),
        ClassicalBitId(2),
        ClassicalBitId(3),
    ];

    let bit0_t = ClassicalCondition::BitEquals {
        bit: ClassicalBitId(0),
        expected: true,
    };
    let bit1_t = ClassicalCondition::BitEquals {
        bit: ClassicalBitId(1),
        expected: true,
    };
    assert!(bit0_t.evaluate(&c_bits).unwrap());
    assert!(!bit1_t.evaluate(&c_bits).unwrap());

    // Little-endian register value checks
    let eq5 = ClassicalCondition::RegisterEquals {
        bits: reg.clone(),
        value: 5,
    };
    let eq10 = ClassicalCondition::RegisterEquals {
        bits: reg.clone(),
        value: 10,
    };
    let neq3 = ClassicalCondition::RegisterNotEquals {
        bits: reg.clone(),
        value: 3,
    };
    let neq5 = ClassicalCondition::RegisterNotEquals {
        bits: reg.clone(),
        value: 5,
    };
    assert!(eq5.evaluate(&c_bits).unwrap());
    assert!(!eq10.evaluate(&c_bits).unwrap());
    assert!(neq3.evaluate(&c_bits).unwrap());
    assert!(!neq5.evaluate(&c_bits).unwrap());

    // Register ref helper matches
    let rref = ClassicalRegisterRef::new("c", reg);
    assert_eq!(rref.evaluate_u64(&c_bits).unwrap(), 5);

    // Boolean combinators: Not / And / Or / Xor
    assert!(!ClassicalCondition::Not(Box::new(bit0_t.clone()))
        .evaluate(&c_bits)
        .unwrap());
    assert!(
        !ClassicalCondition::And(Box::new(bit0_t.clone()), Box::new(bit1_t.clone()))
            .evaluate(&c_bits)
            .unwrap()
    );
    assert!(
        ClassicalCondition::Or(Box::new(bit0_t.clone()), Box::new(bit1_t.clone()))
            .evaluate(&c_bits)
            .unwrap()
    );
    assert!(
        ClassicalCondition::Xor(Box::new(bit0_t.clone()), Box::new(bit1_t.clone()))
            .evaluate(&c_bits)
            .unwrap()
    );
    assert!(
        !ClassicalCondition::Xor(Box::new(bit0_t.clone()), Box::new(bit0_t))
            .evaluate(&c_bits)
            .unwrap()
    );
}

#[test]
fn test_if_else_while_switch_serde_roundtrip_and_strict_eq() {
    let mut parent = empty_body("teleport_rus", 3, 2);
    let q0 = QubitId(0);
    let q1 = QubitId(1);
    let q2 = QubitId(2);
    let c0 = ClassicalBitId(0);
    let c1 = ClassicalBitId(1);

    parent
        .add_operation(Operation::custom_gate("h", vec![q1], vec![]))
        .unwrap();
    parent.add_operation(Operation::measure(q0, c0)).unwrap();

    // IfElse with else body
    let mut then_b = empty_body("then_z", 3, 2);
    then_b
        .add_operation(Operation::custom_gate("z", vec![q2], vec![]))
        .unwrap();
    let mut else_b = empty_body("else_x", 3, 2);
    else_b
        .add_operation(Operation::custom_gate("x", vec![q2], vec![]))
        .unwrap();
    let if_op = Operation::control_flow(ControlFlowOp::IfElse {
        condition: ClassicalCondition::BitEquals {
            bit: c0,
            expected: true,
        },
        then_body: Box::new(then_b.clone()),
        else_body: Some(Box::new(else_b)),
    });
    assert!(!if_op.is_unitary());
    assert_eq!(if_op.category(), OperationCategory::NonUnitary);
    assert_eq!(if_op.semantic_class(), SemanticClass::ClassicalControl);
    assert!(if_op.wire_effects().is_barrier);
    assert_eq!(if_op.qubits(), &[q2]);
    parent.add_operation(if_op.clone()).unwrap();

    // One-armed IfElse differs strictly from two-armed IfElse
    let if_no_else = Operation::control_flow(ControlFlowOp::IfElse {
        condition: ClassicalCondition::BitEquals {
            bit: c0,
            expected: true,
        },
        then_body: Box::new(then_b),
        else_body: None,
    });
    assert_ne!(if_op, if_no_else);

    // Nested IfElse inside WhileLoop (RUS skeleton)
    let mut inner_if_body = empty_body("inner_if", 3, 2);
    inner_if_body
        .add_operation(Operation::custom_gate("x", vec![q1], vec![]))
        .unwrap();
    let mut while_body = empty_body("rus_body", 3, 2);
    while_body.add_operation(Operation::reset(q0)).unwrap();
    while_body
        .add_operation(Operation::measure(q0, c1))
        .unwrap();
    while_body
        .add_operation(Operation::control_flow(ControlFlowOp::IfElse {
            condition: ClassicalCondition::BitEquals {
                bit: c1,
                expected: true,
            },
            then_body: Box::new(inner_if_body),
            else_body: None,
        }))
        .unwrap();
    let while_cf = ControlFlowOp::WhileLoop {
        condition: ClassicalCondition::BitEquals {
            bit: c1,
            expected: false,
        },
        body: Box::new(while_body.clone()),
        max_iterations: Some(8),
    };
    assert_eq!(while_cf.max_nesting_depth(), 2);
    assert!(while_cf.is_dynamic());
    parent
        .add_operation(Operation::control_flow(while_cf.clone()))
        .unwrap();

    // Strict PartialEq distinguishes max_iterations
    let while_diff_bound = ControlFlowOp::WhileLoop {
        condition: ClassicalCondition::BitEquals {
            bit: c1,
            expected: false,
        },
        body: Box::new(while_body),
        max_iterations: Some(16),
    };
    assert_ne!(while_cf, while_diff_bound);

    // SwitchCase with default arm
    let mut arm0 = empty_body("arm0", 3, 2);
    arm0.add_operation(Operation::custom_gate("h", vec![q2], vec![]))
        .unwrap();
    let mut arm1 = empty_body("arm1", 3, 2);
    arm1.add_operation(Operation::custom_gate(
        "rz",
        vec![q2],
        vec![ParameterExpr::constant(0.5)],
    ))
    .unwrap();
    let mut def = empty_body("default_arm", 3, 2);
    def.add_operation(Operation::custom_gate("z", vec![q2], vec![]))
        .unwrap();
    parent
        .add_operation(Operation::control_flow(ControlFlowOp::SwitchCase {
            register: ClassicalRegisterRef::new("c", vec![c0, c1]),
            cases: vec![
                SwitchCaseArm {
                    labels: vec![0, 2],
                    body: Box::new(arm0),
                },
                SwitchCaseArm {
                    labels: vec![1],
                    body: Box::new(arm1),
                },
            ],
            default_body: Some(Box::new(def)),
        }))
        .unwrap();

    parent.validate().expect("valid dynamic circuit");

    // Deterministic JSON serde round-trip
    let json1 = circuit_to_json(&parent).expect("serialize 1");
    let roundtrip = circuit_from_json(&json1).expect("deserialize");
    let json2 = circuit_to_json(&roundtrip).expect("serialize 2");
    assert_eq!(
        json1, json2,
        "JSON serialization must be byte-deterministic"
    );
    assert_eq!(parent, roundtrip);
}

#[test]
fn test_fail_closed_validation_rejects_malformed_control_flow() {
    // 1. Out-of-bounds classical bit in condition
    {
        let mut c = empty_body("oob_clbit", 1, 1);
        let op = Operation::control_flow(ControlFlowOp::IfElse {
            condition: ClassicalCondition::BitEquals {
                bit: ClassicalBitId(2),
                expected: true,
            },
            then_body: Box::new(empty_body("b", 1, 1)),
            else_body: None,
        });
        assert!(matches!(
            c.add_operation(op),
            Err(IrError::InvalidClassicalBit { bit: 2, total: 1 })
        ));
    }

    // 2. Empty register predicate and >64-bit register predicate
    {
        let mut c = empty_body("bad_width", 1, 65);
        let empty_op = Operation::control_flow(ControlFlowOp::IfElse {
            condition: ClassicalCondition::RegisterEquals {
                bits: vec![],
                value: 0,
            },
            then_body: Box::new(empty_body("b", 1, 1)),
            else_body: None,
        });
        c.add_operation(empty_op).unwrap();
        assert!(matches!(
            c.validate(),
            Err(IrValidationError::InvalidControlFlow { .. })
        ));

        let mut c65 = empty_body("w65", 1, 65);
        let wide_bits: Vec<_> = (0..65).map(ClassicalBitId).collect();
        let wide_op = Operation::control_flow(ControlFlowOp::IfElse {
            condition: ClassicalCondition::RegisterEquals {
                bits: wide_bits,
                value: 1,
            },
            then_body: Box::new(empty_body("b", 1, 1)),
            else_body: None,
        });
        c65.add_operation(wide_op).unwrap();
        assert!(matches!(
            c65.validate(),
            Err(IrValidationError::InvalidControlFlow { .. })
        ));
    }

    // 3. Out-of-range constant (value >= 2^k)
    {
        let mut c = empty_body("oob_const", 1, 2);
        let op = Operation::control_flow(ControlFlowOp::IfElse {
            condition: ClassicalCondition::RegisterEquals {
                bits: vec![ClassicalBitId(0), ClassicalBitId(1)],
                value: 4, // 2 bits hold 0..=3
            },
            then_body: Box::new(empty_body("b", 1, 2)),
            else_body: None,
        });
        c.add_operation(op).unwrap();
        assert!(matches!(
            c.validate(),
            Err(IrValidationError::InvalidControlFlow { .. })
        ));
    }

    // 4. Duplicate SwitchCase labels & empty SwitchCase
    {
        let mut c = empty_body("dup_switch", 1, 2);
        let op = Operation::control_flow(ControlFlowOp::SwitchCase {
            register: ClassicalRegisterRef::new("c", vec![ClassicalBitId(0), ClassicalBitId(1)]),
            cases: vec![
                SwitchCaseArm {
                    labels: vec![1, 2],
                    body: Box::new(empty_body("a", 1, 2)),
                },
                SwitchCaseArm {
                    labels: vec![2],
                    body: Box::new(empty_body("b", 1, 2)),
                },
            ],
            default_body: None,
        });
        c.add_operation(op).unwrap();
        assert!(matches!(
            c.validate(),
            Err(IrValidationError::InvalidControlFlow { .. })
        ));

        let mut c_empty = empty_body("empty_switch", 1, 1);
        c_empty
            .add_operation(Operation::control_flow(ControlFlowOp::SwitchCase {
                register: ClassicalRegisterRef::new("c", vec![ClassicalBitId(0)]),
                cases: vec![],
                default_body: None,
            }))
            .unwrap();
        assert!(matches!(
            c_empty.validate(),
            Err(IrValidationError::InvalidControlFlow { .. })
        ));
    }

    // 5. WhileLoop max_iterations == Some(0)
    {
        let mut c = empty_body("zero_iter", 1, 1);
        c.add_operation(Operation::control_flow(ControlFlowOp::WhileLoop {
            condition: ClassicalCondition::BitEquals {
                bit: ClassicalBitId(0),
                expected: true,
            },
            body: Box::new(empty_body("b", 1, 1)),
            max_iterations: Some(0),
        }))
        .unwrap();
        assert!(matches!(
            c.validate(),
            Err(IrValidationError::InvalidControlFlow { .. })
        ));
    }

    // 6. Nesting depth exceeding MAX_CONTROL_FLOW_DEPTH (16)
    {
        let mut inner = empty_body("leaf", 1, 1);
        for _ in 0..(MAX_CONTROL_FLOW_DEPTH + 1) {
            let mut wrapper = empty_body("wrap", 1, 1);
            wrapper
                .add_operation(Operation::control_flow(ControlFlowOp::IfElse {
                    condition: ClassicalCondition::BitEquals {
                        bit: ClassicalBitId(0),
                        expected: true,
                    },
                    then_body: Box::new(inner),
                    else_body: None,
                }))
                .unwrap();
            inner = wrapper;
        }
        assert!(matches!(
            inner.validate(),
            Err(IrValidationError::InvalidControlFlow { .. })
        ));
    }

    // 7. Invalid inner body op (nested body exceeds parent qubit capacity)
    {
        let mut parent = empty_body("small_parent", 1, 1);
        let mut big_body = empty_body("big_child", 2, 1);
        big_body
            .add_operation(Operation::custom_gate("h", vec![QubitId(0)], vec![]))
            .unwrap();
        parent
            .add_operation(Operation::control_flow(ControlFlowOp::IfElse {
                condition: ClassicalCondition::BitEquals {
                    bit: ClassicalBitId(0),
                    expected: true,
                },
                then_body: Box::new(big_body),
                else_body: None,
            }))
            .unwrap();
        assert!(matches!(
            parent.validate(),
            Err(IrValidationError::InvalidControlFlow { .. })
        ));
    }
}

#[test]
fn test_optimizers_treat_control_flow_as_opaque_barrier_and_static_consumers_fail_closed() {
    let mut base = empty_body("barrier_cf", 2, 1);
    let (q0, q1) = (QubitId(0), QubitId(1));
    let c0 = ClassicalBitId(0);

    let mut body = empty_body("cf_body", 2, 1);
    body.add_operation(Operation::custom_gate("x", vec![q0], vec![]))
        .unwrap();

    base.add_operation(Operation::custom_gate("h", vec![q0], vec![]))
        .unwrap();
    base.add_operation(Operation::control_flow(ControlFlowOp::IfElse {
        condition: ClassicalCondition::BitEquals {
            bit: c0,
            expected: true,
        },
        then_body: Box::new(body),
        else_body: None,
    }))
    .unwrap();
    base.add_operation(Operation::custom_gate("h", vec![q0], vec![]))
        .unwrap();
    base.add_operation(Operation::custom_gate("cx", vec![q0, q1], vec![]))
        .unwrap();

    // O1 / O2 / O3 must preserve H -> ControlFlow -> H intact!
    for level in [
        OptimizationLevel::O1,
        OptimizationLevel::O2,
        OptimizationLevel::O3,
    ] {
        let mut c = base.clone();
        OptimizerPipeline::for_level(level)
            .optimize(&mut c)
            .unwrap_or_else(|e| panic!("{level} failed: {e}"));
        c.validate().unwrap();
        let h_count = c
            .graph
            .nodes()
            .filter(|n| n.operation.name().eq_ignore_ascii_case("h"))
            .count();
        let cf_count = c
            .graph
            .nodes()
            .filter(|n| matches!(n.operation, Operation::ControlFlow { .. }))
            .count();
        assert_eq!(h_count, 2, "{level} must not cancel H across ControlFlow");
        assert_eq!(cf_count, 1, "{level} must preserve ControlFlow");
    }

    // Direct standalone non-local & KAK passes must also preserve ControlFlow intact
    let mut c_solo = base.clone();
    PhasePolynomialPass::new()
        .run_with_stats(&mut c_solo)
        .unwrap();
    PauliNetworkPass::new().run_with_stats(&mut c_solo).unwrap();
    ZxSimplifyPass::new().run_with_stats(&mut c_solo).unwrap();
    let _ = KakResynthesisPass::new();
    assert_eq!(c_solo.num_operations(), 4);

    // Static unitary verifier fails closed naming control_flow
    let err_ver = EquivalenceChecker::new()
        .check_equivalence(&base, &base)
        .expect_err("static unitary verifier must reject control_flow");
    assert!(
        err_ver.to_string().contains("control_flow"),
        "expected 'control_flow' in error: {err_ver}"
    );

    // Static simulator fails closed naming control_flow
    let err_sim =
        execute_circuit(&base).expect_err("static statevector simulator must reject control_flow");
    assert!(
        err_sim.to_string().contains("control_flow"),
        "expected 'control_flow' in error: {err_sim}"
    );

    // Phase 111: OpenQASM 3 emitter now emits structured dynamic control_flow cleanly.
    let emitted = OpenQasmEmitter::with_options(EmitterOptions::default())
        .emit(&base)
        .expect("dynamic OpenQASM3 emitter must emit control_flow");
    assert!(
        emitted.contains("if (c[0] == true) {"),
        "expected emitted dynamic if block, got:\n{emitted}"
    );
}
