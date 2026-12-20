//! Phase 111 (`V4-S05.P111`) tests for dynamic target capabilities and recursive legality.

use qcc::gate_signature::ParameterDomain;
use qcc::ir::control_flow::{
    ClassicalCondition, ClassicalRegisterRef, ControlFlowOp, SwitchCaseArm,
};
use qcc::ir::operation::Operation;
use qcc::ir::wire::{ClassicalBitId, QubitId};
use qcc::ir::Circuit;
use qcc::target::{
    DynamicCapabilities, LegalityError, OperationConnectivity, PhysicalQubitId, Target,
    TargetLegalityError, TargetLegalityValidator, TargetOperationBuilder,
};

fn build_linear_target(caps: Option<DynamicCapabilities>) -> Target {
    let mut builder = Target::builder("linear_3", 3)
        .add_operation(
            TargetOperationBuilder::new("rz", 1)
                .parameter_domains(vec![ParameterDomain::Angle2Pi])
                .connectivity(OperationConnectivity::all_single_qubits(3))
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("sx", 1)
                .connectivity(OperationConnectivity::all_single_qubits(3))
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("x", 1)
                .connectivity(OperationConnectivity::all_single_qubits(3))
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("cx", 2)
                .connectivity(OperationConnectivity::directed_two_qubit([
                    (PhysicalQubitId(0), PhysicalQubitId(1)),
                    (PhysicalQubitId(1), PhysicalQubitId(2)),
                ]))
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("measure", 1)
                .connectivity(OperationConnectivity::all_single_qubits(3))
                .build(),
        );

    if let Some(c) = caps {
        builder = builder.dynamic_capabilities(c);
    }
    builder.build().unwrap()
}

fn empty_nested(name: &str) -> Circuit {
    let mut c = Circuit::new(name);
    c.add_quantum_register("q", 3).unwrap();
    c.add_classical_register("c", 2).unwrap();
    c
}

fn gate_op(name: &str, qubits: Vec<QubitId>) -> Operation {
    Operation::Gate {
        gate_name: name.to_string(),
        qubits,
        parameters: Vec::new(),
    }
}

fn make_all_constructs_circuit() -> Circuit {
    let mut root = empty_nested("dynamic_all");

    let mut then_body = empty_nested("then");
    then_body
        .add_operation(gate_op("x", vec![QubitId(0)]))
        .unwrap();

    let mut else_body = empty_nested("else");
    else_body
        .add_operation(gate_op("cx", vec![QubitId(0), QubitId(1)]))
        .unwrap();

    root.add_operation(Operation::control_flow(ControlFlowOp::IfElse {
        condition: ClassicalCondition::BitEquals {
            bit: ClassicalBitId(0),
            expected: true,
        },
        then_body: Box::new(then_body),
        else_body: Some(Box::new(else_body)),
    }))
    .unwrap();

    let mut loop_body = empty_nested("loop");
    loop_body
        .add_operation(gate_op("sx", vec![QubitId(1)]))
        .unwrap();
    root.add_operation(Operation::control_flow(ControlFlowOp::WhileLoop {
        condition: ClassicalCondition::BitEquals {
            bit: ClassicalBitId(0),
            expected: false,
        },
        body: Box::new(loop_body),
        max_iterations: Some(4),
    }))
    .unwrap();

    let mut arm_body = empty_nested("arm");
    arm_body
        .add_operation(gate_op("cx", vec![QubitId(1), QubitId(2)]))
        .unwrap();
    root.add_operation(Operation::control_flow(ControlFlowOp::SwitchCase {
        register: ClassicalRegisterRef::new("c", vec![ClassicalBitId(0), ClassicalBitId(1)]),
        cases: vec![SwitchCaseArm {
            labels: vec![0, 1],
            body: Box::new(arm_body),
        }],
        default_body: None,
    }))
    .unwrap();

    root
}

#[test]
fn test_static_target_rejects_all_dynamic_constructs() {
    let target = build_linear_target(None);
    assert!(!target.supports_control_flow());
    let json = target.to_json().unwrap();
    assert!(
        !json.contains("dynamic_capabilities"),
        "static target JSON must omit dynamic_capabilities"
    );

    let validator = TargetLegalityValidator::new(target);
    let circuit = make_all_constructs_circuit();
    let err = validator
        .validate_circuit(&circuit)
        .expect_err("static target must reject control flow");
    match err {
        TargetLegalityError::ValidationFailed { violations, .. } => {
            assert_eq!(violations.len(), 3);
            for v in &violations {
                assert_eq!(
                    v.error,
                    LegalityError::UnsupportedOperation("control_flow".to_string())
                );
            }
        }
        other => panic!("unexpected error: {other:?}"),
    }
}

#[test]
fn test_dynamic_target_accepts_valid_and_rejects_disabled_construct() {
    let all_target = build_linear_target(Some(DynamicCapabilities::all_enabled()));
    assert!(all_target.supports_control_flow());
    let roundtrip = Target::from_json(&all_target.to_json().unwrap()).unwrap();
    assert_eq!(
        roundtrip.dynamic_capabilities(),
        Some(&DynamicCapabilities::all_enabled())
    );

    let circuit = make_all_constructs_circuit();
    let report = TargetLegalityValidator::new(all_target)
        .validate_circuit(&circuit)
        .expect("dynamic target must accept valid nested control flow");
    assert!(report.is_valid());
    assert!(report.operations_examined >= 6);

    // Disable while_loop only
    let mut no_while = DynamicCapabilities::all_enabled();
    no_while.while_loop = false;
    let err = TargetLegalityValidator::new(build_linear_target(Some(no_while)))
        .validate_circuit(&circuit)
        .expect_err("while_loop disabled must fail");
    match err {
        TargetLegalityError::ValidationFailed { violations, .. } => {
            assert_eq!(violations.len(), 1);
            assert_eq!(
                violations[0].error,
                LegalityError::UnsupportedOperation("control_flow.while_loop".to_string())
            );
        }
        other => panic!("unexpected error: {other:?}"),
    }
}

#[test]
fn test_dynamic_target_enforces_max_nesting_depth() {
    let mut inner = empty_nested("inner");
    inner.add_operation(gate_op("x", vec![QubitId(0)])).unwrap();

    let mut outer_then = empty_nested("outer_then");
    outer_then
        .add_operation(Operation::control_flow(ControlFlowOp::IfElse {
            condition: ClassicalCondition::BitEquals {
                bit: ClassicalBitId(1),
                expected: true,
            },
            then_body: Box::new(inner),
            else_body: None,
        }))
        .unwrap();

    let mut root = empty_nested("nested_depth_2");
    root.add_operation(Operation::control_flow(ControlFlowOp::IfElse {
        condition: ClassicalCondition::BitEquals {
            bit: ClassicalBitId(0),
            expected: true,
        },
        then_body: Box::new(outer_then),
        else_body: None,
    }))
    .unwrap();

    let mut depth_1 = DynamicCapabilities::all_enabled();
    depth_1.max_nesting_depth = 1;
    let err = TargetLegalityValidator::new(build_linear_target(Some(depth_1)))
        .validate_circuit(&root)
        .expect_err("depth 2 must exceed max_nesting_depth=1");
    match err {
        TargetLegalityError::ValidationFailed { violations, .. } => {
            assert_eq!(violations.len(), 1);
            assert_eq!(
                violations[0].error,
                LegalityError::UnsupportedOperation("control_flow.max_nesting_depth".to_string())
            );
        }
        other => panic!("unexpected error: {other:?}"),
    }

    let mut depth_2 = DynamicCapabilities::all_enabled();
    depth_2.max_nesting_depth = 2;
    assert!(
        TargetLegalityValidator::new(build_linear_target(Some(depth_2)))
            .validate_circuit(&root)
            .is_ok()
    );
}

#[test]
fn test_dynamic_target_catches_illegal_gate_and_coupling_inside_nested_branches() {
    let target = build_linear_target(Some(DynamicCapabilities::all_enabled()));
    let mut root = empty_nested("illegal_nested");

    // Illegal non-native gate `h` inside else branch
    let then_body = empty_nested("then");
    let mut else_body = empty_nested("else");
    else_body
        .add_operation(gate_op("h", vec![QubitId(0)]))
        .unwrap();
    root.add_operation(Operation::control_flow(ControlFlowOp::IfElse {
        condition: ClassicalCondition::BitEquals {
            bit: ClassicalBitId(0),
            expected: true,
        },
        then_body: Box::new(then_body),
        else_body: Some(Box::new(else_body)),
    }))
    .unwrap();

    // Illegal non-adjacent coupling `cx(0, 2)` inside switch case branch
    let mut arm_body = empty_nested("arm");
    arm_body
        .add_operation(gate_op("cx", vec![QubitId(0), QubitId(2)]))
        .unwrap();
    root.add_operation(Operation::control_flow(ControlFlowOp::SwitchCase {
        register: ClassicalRegisterRef::new("c", vec![ClassicalBitId(0), ClassicalBitId(1)]),
        cases: vec![SwitchCaseArm {
            labels: vec![2],
            body: Box::new(arm_body),
        }],
        default_body: None,
    }))
    .unwrap();

    let err = TargetLegalityValidator::new(target)
        .validate_circuit(&root)
        .expect_err("illegal nested ops must be caught");
    match err {
        TargetLegalityError::ValidationFailed { violations, .. } => {
            assert_eq!(violations.len(), 2);
            assert!(violations.iter().any(
                |v| matches!(&v.error, LegalityError::UnsupportedOperation(name) if name == "h")
            ));
            assert!(violations.iter().any(|v| matches!(
                &v.error,
                LegalityError::IllegalCoupling { operation, .. } if operation == "cx"
            )));
        }
        other => panic!("unexpected error: {other:?}"),
    }
}
