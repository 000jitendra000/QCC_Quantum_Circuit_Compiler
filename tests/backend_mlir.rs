//! Comprehensive dual-dialect textual MLIR emitter and independent verifier tests (`V4-S07.P123`).

use qcc::backend::mlir::{
    emit_mlir, verify_mlir_module, MlirDialect, MlirEmitOptions, MlirError, MlirVerifyError,
};
use qcc::cli::compile::{execute_compile, parse_compile_args};
use qcc::compiler::sha256_hex;
use qcc::ir::annotation::{BoxAnnotation, DurationSpec, IrDurationUnit};
use qcc::ir::control_flow::{
    ClassicalCondition, ClassicalRegisterRef, ControlFlowOp, SwitchCaseArm,
};
use qcc::ir::operation::Operation;
use qcc::ir::parameter::ParameterExpr;
use qcc::ir::wire::{ClassicalBitId, QubitId};
use qcc::target::heavy_hex_27;
use qcc::{Circuit, CompilerConfig, CompilerPipeline};

fn build_bell_with_phase() -> Circuit {
    let mut c = Circuit::new("bell_phase");
    c.add_quantum_register("q", 2).unwrap();
    c.add_classical_register("c", 2).unwrap();
    c.set_global_phase(ParameterExpr::constant(0.375));
    c.add_operation(Operation::custom_gate("h", vec![QubitId(0)], vec![]))
        .unwrap();
    c.add_operation(Operation::custom_gate(
        "cx",
        vec![QubitId(0), QubitId(1)],
        vec![],
    ))
    .unwrap();
    c.add_operation(Operation::Measure {
        qubit: QubitId(0),
        destination: ClassicalBitId(0),
    })
    .unwrap();
    c.add_operation(Operation::Measure {
        qubit: QubitId(1),
        destination: ClassicalBitId(1),
    })
    .unwrap();
    c
}

fn build_qft4() -> Circuit {
    let mut c = Circuit::new("qft4");
    c.add_quantum_register("q", 4).unwrap();
    let pi = std::f64::consts::PI;
    for i in 0..4 {
        c.add_operation(Operation::custom_gate("h", vec![QubitId(i)], vec![]))
            .unwrap();
        for j in (i + 1)..4 {
            let theta = pi / (1u64 << (j - i)) as f64;
            let half = theta * 0.5;
            c.add_operation(Operation::custom_gate(
                "rz",
                vec![QubitId(i)],
                vec![ParameterExpr::constant(half)],
            ))
            .unwrap();
            c.add_operation(Operation::custom_gate(
                "rz",
                vec![QubitId(j)],
                vec![ParameterExpr::constant(half)],
            ))
            .unwrap();
            c.add_operation(Operation::custom_gate(
                "cx",
                vec![QubitId(i), QubitId(j)],
                vec![],
            ))
            .unwrap();
            c.add_operation(Operation::custom_gate(
                "rz",
                vec![QubitId(j)],
                vec![ParameterExpr::constant(-half)],
            ))
            .unwrap();
            c.add_operation(Operation::custom_gate(
                "cx",
                vec![QubitId(i), QubitId(j)],
                vec![],
            ))
            .unwrap();
        }
    }
    c
}

fn build_heron_fractional_and_box() -> Circuit {
    let mut c = Circuit::new("heron_frac_box");
    c.add_quantum_register("q", 3).unwrap();
    c.add_operation(Operation::custom_gate(
        "rx",
        vec![QubitId(0)],
        vec![ParameterExpr::constant(0.5)],
    ))
    .unwrap();
    c.add_operation(Operation::custom_gate(
        "rzz",
        vec![QubitId(0), QubitId(1)],
        vec![ParameterExpr::constant(0.75)],
    ))
    .unwrap();
    c.add_operation(Operation::custom_gate(
        "cz",
        vec![QubitId(1), QubitId(2)],
        vec![],
    ))
    .unwrap();
    c.add_operation(Operation::Barrier {
        qubits: vec![QubitId(0), QubitId(1), QubitId(2)],
    })
    .unwrap();
    let ann = BoxAnnotation::new("idle_region")
        .with_duration(DurationSpec::fixed(120.0, IrDurationUnit::Ns))
        .with_attribute("tag", "dd_anchor");
    c.add_operation(Operation::BoxBoundary {
        qubits: vec![QubitId(0), QubitId(1)],
        annotation: ann,
    })
    .unwrap();
    c.add_operation(Operation::custom_gate("sx", vec![QubitId(2)], vec![]))
        .unwrap();
    c.add_operation(Operation::custom_gate(
        "rz",
        vec![QubitId(2)],
        vec![ParameterExpr::constant(-0.25)],
    ))
    .unwrap();
    c
}

fn build_teleport_if_else() -> Circuit {
    let mut c = Circuit::new("teleport");
    c.add_quantum_register("q", 3).unwrap();
    c.add_classical_register("c", 2).unwrap();
    c.add_operation(Operation::custom_gate("h", vec![QubitId(1)], vec![]))
        .unwrap();
    c.add_operation(Operation::custom_gate(
        "cx",
        vec![QubitId(1), QubitId(2)],
        vec![],
    ))
    .unwrap();
    c.add_operation(Operation::custom_gate(
        "cx",
        vec![QubitId(0), QubitId(1)],
        vec![],
    ))
    .unwrap();
    c.add_operation(Operation::custom_gate("h", vec![QubitId(0)], vec![]))
        .unwrap();
    c.add_operation(Operation::Measure {
        qubit: QubitId(0),
        destination: ClassicalBitId(0),
    })
    .unwrap();
    c.add_operation(Operation::Measure {
        qubit: QubitId(1),
        destination: ClassicalBitId(1),
    })
    .unwrap();

    let mut then_x = Circuit::new("then_x");
    then_x.add_quantum_register("q", 3).unwrap();
    then_x
        .add_operation(Operation::custom_gate("x", vec![QubitId(2)], vec![]))
        .unwrap();
    let mut else_z = Circuit::new("else_z");
    else_z.add_quantum_register("q", 3).unwrap();
    else_z
        .add_operation(Operation::custom_gate("z", vec![QubitId(2)], vec![]))
        .unwrap();
    c.add_operation(Operation::ControlFlow {
        op: Box::new(ControlFlowOp::IfElse {
            condition: ClassicalCondition::BitEquals {
                bit: ClassicalBitId(1),
                expected: true,
            },
            then_body: Box::new(then_x),
            else_body: Some(Box::new(else_z)),
        }),
        qubits: vec![QubitId(2)],
    })
    .unwrap();

    let mut then_z = Circuit::new("then_z");
    then_z.add_quantum_register("q", 3).unwrap();
    then_z
        .add_operation(Operation::custom_gate("z", vec![QubitId(2)], vec![]))
        .unwrap();
    c.add_operation(Operation::ControlFlow {
        op: Box::new(ControlFlowOp::IfElse {
            condition: ClassicalCondition::BitEquals {
                bit: ClassicalBitId(0),
                expected: true,
            },
            then_body: Box::new(then_z),
            else_body: None,
        }),
        qubits: vec![QubitId(2)],
    })
    .unwrap();
    c
}

fn build_nested_if_else() -> Circuit {
    let mut c = Circuit::new("nested_if");
    c.add_quantum_register("q", 2).unwrap();
    c.add_classical_register("c", 2).unwrap();

    let mut inner_then = Circuit::new("inner_then");
    inner_then.add_quantum_register("q", 2).unwrap();
    inner_then
        .add_operation(Operation::custom_gate("x", vec![QubitId(0)], vec![]))
        .unwrap();

    let mut outer_then = Circuit::new("outer_then");
    outer_then.add_quantum_register("q", 2).unwrap();
    outer_then.add_classical_register("c", 2).unwrap();
    outer_then
        .add_operation(Operation::ControlFlow {
            op: Box::new(ControlFlowOp::IfElse {
                condition: ClassicalCondition::BitEquals {
                    bit: ClassicalBitId(1),
                    expected: true,
                },
                then_body: Box::new(inner_then),
                else_body: None,
            }),
            qubits: vec![QubitId(0)],
        })
        .unwrap();

    let mut outer_else = Circuit::new("outer_else");
    outer_else.add_quantum_register("q", 2).unwrap();
    outer_else
        .add_operation(Operation::custom_gate("z", vec![QubitId(0)], vec![]))
        .unwrap();

    c.add_operation(Operation::ControlFlow {
        op: Box::new(ControlFlowOp::IfElse {
            condition: ClassicalCondition::BitEquals {
                bit: ClassicalBitId(0),
                expected: true,
            },
            then_body: Box::new(outer_then),
            else_body: Some(Box::new(outer_else)),
        }),
        qubits: vec![QubitId(0)],
    })
    .unwrap();
    c
}

fn build_rus_while() -> Circuit {
    let mut c = Circuit::new("rus_while");
    c.add_quantum_register("q", 2).unwrap();
    c.add_classical_register("c", 1).unwrap();
    let mut body = Circuit::new("while_body");
    body.add_quantum_register("q", 2).unwrap();
    body.add_classical_register("c", 1).unwrap();
    body.add_operation(Operation::Reset { qubit: QubitId(0) })
        .unwrap();
    body.add_operation(Operation::custom_gate("h", vec![QubitId(0)], vec![]))
        .unwrap();
    body.add_operation(Operation::custom_gate(
        "cx",
        vec![QubitId(0), QubitId(1)],
        vec![],
    ))
    .unwrap();
    body.add_operation(Operation::Measure {
        qubit: QubitId(0),
        destination: ClassicalBitId(0),
    })
    .unwrap();

    c.add_operation(Operation::ControlFlow {
        op: Box::new(ControlFlowOp::WhileLoop {
            condition: ClassicalCondition::BitEquals {
                bit: ClassicalBitId(0),
                expected: true,
            },
            body: Box::new(body),
            max_iterations: Some(16),
        }),
        qubits: vec![QubitId(0), QubitId(1)],
    })
    .unwrap();
    c
}

fn build_switch_case() -> Circuit {
    let mut c = Circuit::new("switch_3arm");
    c.add_quantum_register("q", 2).unwrap();
    c.add_classical_register("c", 2).unwrap();

    let mut arm0 = Circuit::new("arm0");
    arm0.add_quantum_register("q", 2).unwrap();
    arm0.add_operation(Operation::custom_gate("x", vec![QubitId(0)], vec![]))
        .unwrap();
    let mut arm1 = Circuit::new("arm1");
    arm1.add_quantum_register("q", 2).unwrap();
    arm1.add_operation(Operation::custom_gate("y", vec![QubitId(0)], vec![]))
        .unwrap();
    let mut def = Circuit::new("default_arm");
    def.add_quantum_register("q", 2).unwrap();
    def.add_operation(Operation::custom_gate("z", vec![QubitId(0)], vec![]))
        .unwrap();

    c.add_operation(Operation::ControlFlow {
        op: Box::new(ControlFlowOp::SwitchCase {
            register: ClassicalRegisterRef::new("c", vec![ClassicalBitId(0), ClassicalBitId(1)]),
            cases: vec![
                SwitchCaseArm {
                    labels: vec![0],
                    body: Box::new(arm0),
                },
                SwitchCaseArm {
                    labels: vec![1, 2],
                    body: Box::new(arm1),
                },
            ],
            default_body: Some(Box::new(def)),
        }),
        qubits: vec![QubitId(0)],
    })
    .unwrap();
    c
}

#[test]
fn dual_dialect_positive_suite_and_determinism() {
    let target_hh27 = heavy_hex_27();
    let compiled_hh27 = CompilerPipeline::new(CompilerConfig::default())
        .compile(&build_qft4(), &target_hh27)
        .expect("heavy_hex_27 compile must succeed")
        .physical_circuit;

    let circuits = vec![
        ("bell_phase", build_bell_with_phase()),
        ("qft4", build_qft4()),
        ("heron_frac_box", build_heron_fractional_and_box()),
        ("compiled_hh27", compiled_hh27),
        ("teleport_if_else", build_teleport_if_else()),
        ("nested_if_else", build_nested_if_else()),
        ("rus_while", build_rus_while()),
        ("switch_3arm", build_switch_case()),
    ];

    for (label, circuit) in &circuits {
        for dialect in [MlirDialect::ImperativeRef, MlirDialect::SsaValue] {
            let opts = MlirEmitOptions::for_dialect(dialect);
            let run1 = emit_mlir(circuit, &opts).unwrap_or_else(|e| {
                panic!("emit_mlir failed for {label} ({dialect}): {e}");
            });
            let run2 = emit_mlir(circuit, &opts).expect("second emit must succeed");
            assert_eq!(
                sha256_hex(run1.as_bytes()),
                sha256_hex(run2.as_bytes()),
                "non-deterministic MLIR output for {label} ({dialect})"
            );

            let report = verify_mlir_module(&run1).unwrap_or_else(|e| {
                panic!("verify_mlir_module failed for {label} ({dialect}): {e}\n{run1}");
            });
            assert_eq!(report.dialect, dialect);
            if dialect == MlirDialect::SsaValue {
                assert_eq!(
                    report.num_linear_qubits_allocated,
                    circuit.num_qubits(),
                    "alloc mismatch for {label}"
                );
                assert_eq!(
                    report.num_linear_qubits_deallocated,
                    circuit.num_qubits(),
                    "dealloc mismatch for {label}"
                );
                assert!(run1.contains("!qcc.val_qubit"));
            } else {
                assert!(run1.contains("!qcc.qubit"));
            }
            println!(
                "[MLIR OK] {label:<18} dialect={dialect:<14} ssa_defs={} regions={} max_depth={}",
                report.num_ssa_defs, report.num_regions, report.max_region_depth
            );
        }
    }

    // Spot-check key attributes & syntax elements
    let bell_ref = emit_mlir(
        &build_bell_with_phase(),
        &MlirEmitOptions::for_dialect(MlirDialect::ImperativeRef),
    )
    .unwrap();
    assert!(bell_ref.contains("qcc.global_phase = 0.375 : f64"));
    assert!(bell_ref.contains("qcc.gphase(0.375 : f64)"));

    let heron_val = emit_mlir(
        &build_heron_fractional_and_box(),
        &MlirEmitOptions::for_dialect(MlirDialect::SsaValue),
    )
    .unwrap();
    assert!(heron_val.contains("qcc.val_gate \"rzz\""));
    assert!(heron_val.contains("qcc.val_gate \"cz\""));
    assert!(heron_val.contains("qcc.val_gate \"rx\""));
    assert!(heron_val.contains("qcc.val_box \"idle_region\""));
}

#[test]
fn non_finite_and_symbolic_parameters_fail_closed() {
    let mut c_nan = Circuit::new("bad_nan");
    c_nan.add_quantum_register("q", 1).unwrap();
    c_nan
        .add_operation(Operation::custom_gate(
            "rz",
            vec![QubitId(0)],
            vec![ParameterExpr::constant(f64::NAN)],
        ))
        .unwrap();
    assert!(matches!(
        emit_mlir(&c_nan, &MlirEmitOptions::for_dialect(MlirDialect::SsaValue)),
        Err(MlirError::NonFiniteParameter { .. })
    ));

    let mut c_sym = Circuit::new("bad_sym");
    c_sym.add_quantum_register("q", 1).unwrap();
    c_sym
        .add_operation(Operation::custom_gate(
            "rz",
            vec![QubitId(0)],
            vec![ParameterExpr::symbol("theta")],
        ))
        .unwrap();
    assert!(matches!(
        emit_mlir(
            &c_sym,
            &MlirEmitOptions::for_dialect(MlirDialect::ImperativeRef)
        ),
        Err(MlirError::SymbolicParameter { .. })
    ));
}

#[test]
fn adversarial_mlir_verifier_catches_all_faults() {
    let bell_ssa = emit_mlir(
        &build_bell_with_phase(),
        &MlirEmitOptions::for_dialect(MlirDialect::SsaValue),
    )
    .unwrap();
    verify_mlir_module(&bell_ssa).expect("baseline valid SSA MLIR must pass");

    // 1. Qubit cloning: consume %q0_1 twice
    let cloned = bell_ssa.replace(
        "%q0_2, %q1_1 = qcc.val_gate \"cx\"(%q0_1, %q1_0)",
        "%q0_2, %q1_1 = qcc.val_gate \"cx\"(%q0_1, %q0_1)",
    );
    assert_ne!(cloned, bell_ssa);
    assert!(matches!(
        verify_mlir_module(&cloned),
        Err(MlirVerifyError::QubitCloned { .. })
    ));

    // 2. Leaked/unconsumed live qubit: drop qcc.val_dealloc on qubit 1
    let leaked: String = bell_ssa
        .lines()
        .filter(|l| !l.contains("qcc.val_dealloc %q1_"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(matches!(
        verify_mlir_module(&leaked),
        Err(MlirVerifyError::LeakedQubit { .. })
    ));

    // 3. Use-before-definition / dominance violation
    let use_before_def = bell_ssa.replace(
        "%q0_1 = qcc.val_gate \"h\"(%q0_0)",
        "%q0_1 = qcc.val_gate \"h\"(%q99_0)",
    );
    assert!(matches!(
        verify_mlir_module(&use_before_def),
        Err(MlirVerifyError::UseBeforeDef { .. })
    ));

    // 4. Duplicate SSA definition violating single assignment
    let dup_def = bell_ssa.replace(
        "%q0_1 = qcc.val_gate \"h\"(%q0_0)",
        "%q0_0 = qcc.val_gate \"h\"(%q0_0)",
    );
    assert!(matches!(
        verify_mlir_module(&dup_def),
        Err(MlirVerifyError::DuplicateSsaDef { .. })
    ));

    // 5. Mismatched scf.yield arity/types between then and else branches
    let tp_ssa = emit_mlir(
        &build_teleport_if_else(),
        &MlirEmitOptions::for_dialect(MlirDialect::SsaValue),
    )
    .unwrap();
    let bad_yield = tp_ssa.replacen(
        "scf.yield %q2_2 : !qcc.val_qubit",
        "scf.yield %q2_2 : !qcc.val_qubit, !qcc.val_qubit",
        1,
    );
    assert_ne!(bad_yield, tp_ssa);
    assert!(matches!(
        verify_mlir_module(&bad_yield),
        Err(MlirVerifyError::YieldMismatch { .. })
    ));

    // 6. Unbalanced region braces
    let unbalanced = format!("{bell_ssa}\n}}\n");
    assert!(matches!(
        verify_mlir_module(&unbalanced),
        Err(MlirVerifyError::UnbalancedBraces { .. })
    ));

    // 7. Asymmetric branch outer-qubit consumption (leak in else)
    let asym = r#"module @asym attributes {qcc.dialect = "ssa_value"} {
  func.func @main() {
    %q0_0 = qcc.val_alloc : !qcc.val_qubit
    %q1_0 = qcc.val_alloc : !qcc.val_qubit
    %c0 = qcc.alloc_bit : !qcc.bit
    %cond_0 = qcc.eval_cond "c[0] == 1"(%c0) : (!qcc.bit) -> i1
    %q0_1 = scf.if %cond_0 -> (!qcc.val_qubit) {
      %q0_2 = qcc.val_gate "x"(%q0_0) : (!qcc.val_qubit) -> (!qcc.val_qubit)
      scf.yield %q0_2 : !qcc.val_qubit
    } else {
      %q1_1 = qcc.val_gate "z"(%q1_0) : (!qcc.val_qubit) -> (!qcc.val_qubit)
      scf.yield %q1_1 : !qcc.val_qubit
    }
    qcc.val_dealloc %q0_1 : !qcc.val_qubit
    return
  }
}"#;
    assert!(matches!(
        verify_mlir_module(asym),
        Err(MlirVerifyError::LeakedQubit { .. })
    ));
    println!("[MLIR FAULTS] Caught 7/7 adversarial MLIR verifier mutations");
}

#[test]
fn cli_emit_mlir_supports_both_dialects_and_rejects_invalid() {
    let args_ref = vec![
        "--emit-mlir".to_string(),
        "ref".to_string(),
        "examples/bell.qasm".to_string(),
    ];
    let opts_ref = parse_compile_args(&args_ref).expect("ref dialect must parse");
    assert_eq!(opts_ref.emit_mlir, Some(MlirDialect::ImperativeRef));

    let args_val = vec![
        "--emit-mlir".to_string(),
        "value".to_string(),
        "examples/bell.qasm".to_string(),
    ];
    let opts_val = parse_compile_args(&args_val).expect("value dialect must parse");
    assert_eq!(opts_val.emit_mlir, Some(MlirDialect::SsaValue));

    let args_bad = vec![
        "--emit-mlir".to_string(),
        "bogus".to_string(),
        "examples/bell.qasm".to_string(),
    ];
    assert!(parse_compile_args(&args_bad).is_err());

    // Execute end-to-end CLI writing to target temp files
    let out_ref = std::env::temp_dir().join("qcc_p123_cli_ref.mlir");
    let out_val = std::env::temp_dir().join("qcc_p123_cli_val.mlir");
    let opts_out_ref = parse_compile_args(&[
        "--emit-mlir".to_string(),
        "ref".to_string(),
        "--output".to_string(),
        out_ref.to_string_lossy().to_string(),
        "examples/routing.qasm".to_string(),
    ])
    .expect("cli ref args must parse");
    let opts_out_val = parse_compile_args(&[
        "--emit-mlir".to_string(),
        "value".to_string(),
        "--output".to_string(),
        out_val.to_string_lossy().to_string(),
        "examples/routing.qasm".to_string(),
    ])
    .expect("cli value args must parse");
    let rc_ref = execute_compile(&opts_out_ref);
    let rc_val = execute_compile(&opts_out_val);
    assert_eq!(rc_ref as i32, 0);
    assert_eq!(rc_val as i32, 0);
    let txt_ref = std::fs::read_to_string(&out_ref).unwrap();
    let txt_val = std::fs::read_to_string(&out_val).unwrap();
    verify_mlir_module(&txt_ref).unwrap();
    verify_mlir_module(&txt_val).unwrap();
    let _ = std::fs::remove_file(out_ref);
    let _ = std::fs::remove_file(out_val);
}
