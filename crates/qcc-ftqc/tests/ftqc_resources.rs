//! Comprehensive Phase 128 tests for `qcc-ftqc` (`V4-S08.P128`).

use std::f64::consts::PI;

use qcc::ir::control_flow::{ClassicalCondition, ControlFlowOp};
use qcc::ir::operation::Operation;
use qcc::ir::parameter::ParameterExpr;
use qcc::ir::wire::{ClassicalBitId, QubitId};
use qcc::Circuit;

use qcc_ftqc::{
    classify_rotation_angle, estimate_ftqc_resources, estimate_logical_error_budget,
    estimate_magic_state_demand, AngleClass, DistillationFactorySpec, FtqcError, SurfaceCodeModel,
    TOFFOLI_T_COUNT, TOFFOLI_T_DEPTH,
};

#[test]
fn resources_parallel_and_causal_t_depth() {
    // 3 parallel T gates -> T-count 3, T-depth 1
    let mut par = Circuit::new("parallel_t");
    par.add_quantum_register("q", 3).unwrap();
    for q in 0..3 {
        par.add_operation(Operation::custom_gate("t", vec![QubitId(q)], vec![]))
            .unwrap();
    }
    let r_par = estimate_ftqc_resources(&par).unwrap();
    assert_eq!(r_par.t_count, 3);
    assert_eq!(r_par.t_depth, 1);
    assert_eq!(r_par.clifford_count, 0);
    assert!(r_par.is_exact_clifford_t);
    assert!(!r_par.has_unbounded_loop);

    // Causal chain: T(q0) -> CX(q0, q1) -> T(q1) => T-count 2, T-depth 2
    let mut chain = Circuit::new("causal_t");
    chain.add_quantum_register("q", 2).unwrap();
    chain
        .add_operation(Operation::custom_gate("t", vec![QubitId(0)], vec![]))
        .unwrap();
    chain
        .add_operation(Operation::custom_gate(
            "cx",
            vec![QubitId(0), QubitId(1)],
            vec![],
        ))
        .unwrap();
    chain
        .add_operation(Operation::custom_gate("tdg", vec![QubitId(1)], vec![]))
        .unwrap();
    let r_chain = estimate_ftqc_resources(&chain).unwrap();
    assert_eq!(r_chain.t_count, 2);
    assert_eq!(r_chain.t_depth, 2);
    assert_eq!(r_chain.cnot_count, 1);
    assert_eq!(r_chain.clifford_count, 1);
    assert!(r_chain.is_exact_clifford_t);

    // Deterministic JSON round-trip
    let j1 = serde_json::to_string(&r_chain).unwrap();
    let decoded: qcc_ftqc::CircuitFtqcResources = serde_json::from_str(&j1).unwrap();
    assert_eq!(decoded, r_chain);
    assert_eq!(serde_json::to_string(&decoded).unwrap(), j1);
}

#[test]
fn resources_toffoli_and_rotation_angle_classification() {
    assert_eq!(classify_rotation_angle(0.0, 1e-12), AngleClass::Clifford);
    assert_eq!(
        classify_rotation_angle(PI * 0.5, 1e-12),
        AngleClass::Clifford
    );
    assert_eq!(
        classify_rotation_angle(-PI * 0.25, 1e-12),
        AngleClass::SingleT
    );
    assert_eq!(
        classify_rotation_angle(3.0 * PI * 0.25, 1e-12),
        AngleClass::SingleT
    );
    assert_eq!(
        classify_rotation_angle(0.37, 1e-12),
        AngleClass::NonCliffordT
    );

    let mut c = Circuit::new("ccx_and_rot");
    c.add_quantum_register("q", 3).unwrap();
    c.add_operation(Operation::custom_gate(
        "ccx",
        vec![QubitId(0), QubitId(1), QubitId(2)],
        vec![],
    ))
    .unwrap();
    c.add_operation(Operation::custom_gate(
        "rz",
        vec![QubitId(0)],
        vec![ParameterExpr::constant(PI * 0.25)],
    ))
    .unwrap();
    c.add_operation(Operation::custom_gate(
        "rz",
        vec![QubitId(1)],
        vec![ParameterExpr::constant(PI * 0.5)],
    ))
    .unwrap();
    c.add_operation(Operation::custom_gate(
        "rz",
        vec![QubitId(2)],
        vec![ParameterExpr::constant(0.37)],
    ))
    .unwrap();

    let r = estimate_ftqc_resources(&c).unwrap();
    assert_eq!(r.t_count, TOFFOLI_T_COUNT + 1);
    assert_eq!(r.t_depth, TOFFOLI_T_DEPTH + 1);
    assert_eq!(r.clifford_count, 1);
    assert!(!r.is_exact_clifford_t);
    assert_eq!(r.non_clifford_t_angles.len(), 1);
    assert_eq!(r.non_clifford_t_angles[0].gate, "rz");

    // Non-finite & symbolic fail closed
    let mut bad_nan = Circuit::new("bad_nan");
    bad_nan.add_quantum_register("q", 1).unwrap();
    bad_nan
        .add_operation(Operation::custom_gate(
            "rz",
            vec![QubitId(0)],
            vec![ParameterExpr::constant(f64::NAN)],
        ))
        .unwrap();
    assert!(matches!(
        estimate_ftqc_resources(&bad_nan),
        Err(FtqcError::NonFiniteParameter { .. })
    ));

    let mut bad_sym = Circuit::new("bad_sym");
    bad_sym.add_quantum_register("q", 1).unwrap();
    bad_sym
        .add_operation(Operation::custom_gate(
            "rz",
            vec![QubitId(0)],
            vec![ParameterExpr::symbol("theta")],
        ))
        .unwrap();
    assert!(matches!(
        estimate_ftqc_resources(&bad_sym),
        Err(FtqcError::SymbolicParameter { .. })
    ));
}

#[test]
fn resources_control_flow_bounded_and_unbounded() {
    let mut body = Circuit::new("wbody");
    body.add_quantum_register("q", 1).unwrap();
    body.add_operation(Operation::custom_gate("t", vec![QubitId(0)], vec![]))
        .unwrap();

    let mut bounded = Circuit::new("bounded_while");
    bounded.add_quantum_register("q", 1).unwrap();
    bounded.add_classical_register("c", 1).unwrap();
    bounded
        .add_operation(Operation::ControlFlow {
            op: Box::new(ControlFlowOp::WhileLoop {
                condition: ClassicalCondition::BitEquals {
                    bit: ClassicalBitId(0),
                    expected: true,
                },
                body: Box::new(body.clone()),
                max_iterations: Some(5),
            }),
            qubits: vec![QubitId(0)],
        })
        .unwrap();
    let rb = estimate_ftqc_resources(&bounded).unwrap();
    assert_eq!(rb.t_count, 5);
    assert_eq!(rb.t_depth, 5);
    assert!(!rb.has_unbounded_loop);

    let mut unbounded = Circuit::new("unbounded_while");
    unbounded.add_quantum_register("q", 1).unwrap();
    unbounded.add_classical_register("c", 1).unwrap();
    unbounded
        .add_operation(Operation::ControlFlow {
            op: Box::new(ControlFlowOp::WhileLoop {
                condition: ClassicalCondition::BitEquals {
                    bit: ClassicalBitId(0),
                    expected: true,
                },
                body: Box::new(body),
                max_iterations: None,
            }),
            qubits: vec![QubitId(0)],
        })
        .unwrap();
    let ru = estimate_ftqc_resources(&unbounded).unwrap();
    assert!(ru.has_unbounded_loop);
}

#[test]
fn magic_state_demand_explicit_unknown_and_fail_closed() {
    let mut c = Circuit::new("t_heavy");
    c.add_quantum_register("q", 3).unwrap();
    c.add_operation(Operation::custom_gate("t", vec![QubitId(0)], vec![]))
        .unwrap();
    c.add_operation(Operation::custom_gate(
        "ccx",
        vec![QubitId(0), QubitId(1), QubitId(2)],
        vec![],
    ))
    .unwrap();
    let res = estimate_ftqc_resources(&c).unwrap();
    assert_eq!(res.t_count, 8);

    // Optional timing/footprint stay None
    let factory_min = DistillationFactorySpec {
        name: "15to1_minimal".to_string(),
        code_distance: 11,
        output_error_rate: 1e-10,
        t_states_per_round: 3,
        cycle_time_ns: None,
        footprint_qubits: None,
    };
    let d_min = estimate_magic_state_demand(&res, &factory_min).unwrap();
    assert_eq!(d_min.t_states_required, 8);
    assert_eq!(d_min.distillation_rounds, 3); // ceil(8 / 3)
    assert_eq!(d_min.estimated_time_ns, None);
    assert_eq!(d_min.estimated_footprint_qubits, None);
    assert!(d_min.is_exact_bound);

    // Full factory spec
    let factory_full = DistillationFactorySpec {
        cycle_time_ns: Some(15_000.0),
        footprint_qubits: Some(2_400),
        ..factory_min.clone()
    };
    let d_full = estimate_magic_state_demand(&res, &factory_full).unwrap();
    assert_eq!(d_full.estimated_time_ns, Some(45_000.0));
    assert_eq!(d_full.estimated_footprint_qubits, Some(2_400));

    // Invalid factory rejected
    let bad = DistillationFactorySpec {
        t_states_per_round: 0,
        ..factory_min
    };
    assert!(matches!(
        estimate_magic_state_demand(&res, &bad),
        Err(FtqcError::InvalidFactorySpec(_))
    ));
}

#[test]
fn error_budget_formula_explicit_unknown_and_fail_closed() {
    let mut c = Circuit::new("ec");
    c.add_quantum_register("q", 10).unwrap();
    c.add_operation(Operation::custom_gate("h", vec![QubitId(0)], vec![]))
        .unwrap();
    let res = estimate_ftqc_resources(&c).unwrap();

    // Explicit Unknown: None model or None cycles -> Ok(None)
    assert_eq!(
        estimate_logical_error_budget(&res, None, Some(100), None).unwrap(),
        None
    );
    let model = SurfaceCodeModel {
        physical_error_rate: 1e-3,
        threshold_error_rate: 1e-2,
        prefactor_a: 0.1,
        code_distance: 5,
        syndrome_cycle_ns: Some(1_000.0),
    };
    assert_eq!(
        estimate_logical_error_budget(&res, Some(&model), None, None).unwrap(),
        None
    );

    // Closed-form verification: d=5 => (d+1)/2 = 3 => eps_L = 0.1 * (0.1)^3 = 1e-4
    let b = estimate_logical_error_budget(&res, Some(&model), Some(100), Some(1e-3))
        .unwrap()
        .unwrap();
    assert!((b.logical_error_per_cycle - 1e-4).abs() < 1e-16);
    assert_eq!(b.total_spacetime_volume_cycles, 1_000);
    let expected_fail = 1.0 - (1.0f64 - 1e-4).powi(1_000);
    assert!((b.estimated_circuit_failure_prob - expected_fail).abs() < 1e-12);
    assert_eq!(b.total_runtime_ns, Some(100_000.0));
    // d=5 gives ~0.095 > 1e-3; d=7 gives eps_L=1e-5 => ~0.00995; d=9 gives eps_L=1e-6 => ~0.0009995 <= 1e-3
    assert_eq!(b.recommended_min_distance, Some(9));

    // Above threshold rejected fail-closed
    let above_th = SurfaceCodeModel {
        physical_error_rate: 0.02,
        ..model.clone()
    };
    assert!(matches!(
        estimate_logical_error_budget(&res, Some(&above_th), Some(100), None),
        Err(FtqcError::InvalidErrorModel(_))
    ));

    // Even distance rejected fail-closed
    let even_d = SurfaceCodeModel {
        code_distance: 6,
        ..model
    };
    assert!(matches!(
        estimate_logical_error_budget(&res, Some(&even_d), Some(100), None),
        Err(FtqcError::InvalidErrorModel(_))
    ));
}
