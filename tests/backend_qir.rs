//! Comprehensive QIR 2.0 opaque-pointer emitter and independent verifier tests (`V4-S07.P124`).

use qcc::backend::qir::{
    emit_qir, verify_qir_module, QirEmitOptions, QirError, QirProfile, QirVerifyError,
};
use qcc::cli::compile::{execute_compile, parse_compile_args};
use qcc::compiler::sha256_hex;
use qcc::ir::control_flow::{
    ClassicalCondition, ClassicalRegisterRef, ControlFlowOp, SwitchCaseArm,
};
use qcc::ir::operation::Operation;
use qcc::ir::parameter::ParameterExpr;
use qcc::ir::wire::{ClassicalBitId, QubitId};
use qcc::optimizer::passes::McmrQubitReusePass;
use qcc::target::heavy_hex_27;
use qcc::{Circuit, CompilerConfig, CompilerPipeline};

fn build_bell_meas() -> Circuit {
    let mut c = Circuit::new("bell_meas");
    c.add_quantum_register("q", 2).unwrap();
    c.add_classical_register("c", 2).unwrap();
    c.set_global_phase(ParameterExpr::constant(0.5));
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

fn build_heron_fractional() -> Circuit {
    let mut c = Circuit::new("heron_frac");
    c.add_quantum_register("q", 3).unwrap();
    c.add_classical_register("c", 3).unwrap();
    c.add_operation(Operation::custom_gate(
        "rx",
        vec![QubitId(0)],
        vec![ParameterExpr::constant(0.25)],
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
    c.add_operation(Operation::custom_gate("sx", vec![QubitId(2)], vec![]))
        .unwrap();
    c.add_operation(Operation::custom_gate(
        "rz",
        vec![QubitId(2)],
        vec![ParameterExpr::constant(-0.5)],
    ))
    .unwrap();
    for q in 0..3 {
        c.add_operation(Operation::Measure {
            qubit: QubitId(q),
            destination: ClassicalBitId(q),
        })
        .unwrap();
    }
    c
}

fn build_teleport() -> Circuit {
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
    c.add_operation(Operation::ControlFlow {
        op: Box::new(ControlFlowOp::IfElse {
            condition: ClassicalCondition::BitEquals {
                bit: ClassicalBitId(1),
                expected: true,
            },
            then_body: Box::new(then_x),
            else_body: None,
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

fn build_rus_while() -> Circuit {
    let mut c = Circuit::new("rus_while");
    c.add_quantum_register("q", 2).unwrap();
    c.add_classical_register("c", 1).unwrap();
    let mut body = Circuit::new("body");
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
            max_iterations: Some(32),
        }),
        qubits: vec![QubitId(0), QubitId(1)],
    })
    .unwrap();
    c
}

fn build_switch_3arm() -> Circuit {
    let mut c = Circuit::new("switch_3arm");
    c.add_quantum_register("q", 2).unwrap();
    c.add_classical_register("c", 2).unwrap();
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

    let mut a0 = Circuit::new("a0");
    a0.add_quantum_register("q", 2).unwrap();
    a0.add_operation(Operation::custom_gate("x", vec![QubitId(0)], vec![]))
        .unwrap();
    let mut a1 = Circuit::new("a1");
    a1.add_quantum_register("q", 2).unwrap();
    a1.add_operation(Operation::custom_gate("y", vec![QubitId(0)], vec![]))
        .unwrap();
    let mut df = Circuit::new("df");
    df.add_quantum_register("q", 2).unwrap();
    df.add_operation(Operation::custom_gate("z", vec![QubitId(0)], vec![]))
        .unwrap();

    c.add_operation(Operation::ControlFlow {
        op: Box::new(ControlFlowOp::SwitchCase {
            register: ClassicalRegisterRef::new("c", vec![ClassicalBitId(0), ClassicalBitId(1)]),
            cases: vec![
                SwitchCaseArm {
                    labels: vec![0],
                    body: Box::new(a0),
                },
                SwitchCaseArm {
                    labels: vec![1, 2],
                    body: Box::new(a1),
                },
            ],
            default_body: Some(Box::new(df)),
        }),
        qubits: vec![QubitId(0)],
    })
    .unwrap();
    c
}

fn build_nested_if_in_while() -> Circuit {
    let mut c = Circuit::new("nested_if_while");
    c.add_quantum_register("q", 2).unwrap();
    c.add_classical_register("c", 2).unwrap();

    let mut inner_then = Circuit::new("inner_then");
    inner_then.add_quantum_register("q", 2).unwrap();
    inner_then
        .add_operation(Operation::custom_gate("x", vec![QubitId(1)], vec![]))
        .unwrap();

    let mut inner_else = Circuit::new("inner_else");
    inner_else.add_quantum_register("q", 2).unwrap();
    inner_else
        .add_operation(Operation::custom_gate("z", vec![QubitId(1)], vec![]))
        .unwrap();

    let mut wbody = Circuit::new("wbody");
    wbody.add_quantum_register("q", 2).unwrap();
    wbody.add_classical_register("c", 2).unwrap();
    wbody
        .add_operation(Operation::Reset { qubit: QubitId(0) })
        .unwrap();
    wbody
        .add_operation(Operation::Measure {
            qubit: QubitId(0),
            destination: ClassicalBitId(1),
        })
        .unwrap();
    wbody
        .add_operation(Operation::ControlFlow {
            op: Box::new(ControlFlowOp::IfElse {
                condition: ClassicalCondition::And(
                    Box::new(ClassicalCondition::BitEquals {
                        bit: ClassicalBitId(0),
                        expected: true,
                    }),
                    Box::new(ClassicalCondition::Not(Box::new(
                        ClassicalCondition::BitEquals {
                            bit: ClassicalBitId(1),
                            expected: false,
                        },
                    ))),
                ),
                then_body: Box::new(inner_then),
                else_body: Some(Box::new(inner_else)),
            }),
            qubits: vec![QubitId(1)],
        })
        .unwrap();

    c.add_operation(Operation::ControlFlow {
        op: Box::new(ControlFlowOp::WhileLoop {
            condition: ClassicalCondition::RegisterNotEquals {
                bits: vec![ClassicalBitId(0), ClassicalBitId(1)],
                value: 0,
            },
            body: Box::new(wbody),
            max_iterations: Some(8),
        }),
        qubits: vec![QubitId(0), QubitId(1)],
    })
    .unwrap();
    c
}

fn build_mcmr_bv_5q_to_2q() -> Circuit {
    let mut c = Circuit::new("bv_5q");
    c.add_quantum_register("q", 5).unwrap();
    c.add_classical_register("c", 4).unwrap();
    // Target qubit q[4] in |->
    c.add_operation(Operation::custom_gate("x", vec![QubitId(4)], vec![]))
        .unwrap();
    c.add_operation(Operation::custom_gate("h", vec![QubitId(4)], vec![]))
        .unwrap();
    for q in 0..4 {
        c.add_operation(Operation::custom_gate("h", vec![QubitId(q)], vec![]))
            .unwrap();
        c.add_operation(Operation::custom_gate(
            "cx",
            vec![QubitId(q), QubitId(4)],
            vec![],
        ))
        .unwrap();
        c.add_operation(Operation::custom_gate("h", vec![QubitId(q)], vec![]))
            .unwrap();
        c.add_operation(Operation::Measure {
            qubit: QubitId(q),
            destination: ClassicalBitId(q),
        })
        .unwrap();
    }
    let report = McmrQubitReusePass::new()
        .run(&mut c)
        .expect("MCMR reuse must succeed");
    assert_eq!(report.stats.qubits_before, 5);
    assert_eq!(report.stats.qubits_after, 2);
    c
}

#[test]
fn base_profile_positive_suite_and_determinism() {
    let hh27 = CompilerPipeline::new(CompilerConfig::default())
        .compile(&build_qft4(), &heavy_hex_27())
        .expect("hh27 compile")
        .physical_circuit;

    let mut direct_cp = Circuit::new("direct_cp");
    direct_cp.add_quantum_register("q", 2).unwrap();
    direct_cp
        .add_operation(Operation::custom_gate(
            "cp",
            vec![QubitId(0), QubitId(1)],
            vec![ParameterExpr::constant(0.5)],
        ))
        .unwrap();
    direct_cp
        .add_operation(Operation::custom_gate(
            "p",
            vec![QubitId(0)],
            vec![ParameterExpr::constant(0.25)],
        ))
        .unwrap();
    direct_cp
        .add_operation(Operation::custom_gate("id", vec![QubitId(1)], vec![]))
        .unwrap();

    let cases = vec![
        ("bell_meas", build_bell_meas(), 2, 2),
        ("qft4", build_qft4(), 4, 0),
        ("direct_cp_p_id", direct_cp, 2, 0),
        ("heron_frac", build_heron_fractional(), 3, 3),
        ("compiled_hh27", hh27, 27, 0),
    ];

    for (label, circuit, exp_q, exp_r) in cases {
        let opts = QirEmitOptions::for_profile(QirProfile::Base);
        let ir1 = emit_qir(&circuit, &opts).unwrap_or_else(|e| {
            panic!("emit_qir(Base) failed for {label}: {e}");
        });
        let ir2 = emit_qir(&circuit, &opts).expect("second emit");
        assert_eq!(sha256_hex(ir1.as_bytes()), sha256_hex(ir2.as_bytes()));

        let rep = verify_qir_module(&ir1).unwrap_or_else(|e| {
            panic!("verify_qir_module failed for {label}: {e}\n{ir1}");
        });
        assert_eq!(rep.profile, QirProfile::Base);
        assert_eq!(rep.required_num_qubits, exp_q);
        assert_eq!(rep.required_num_results, exp_r);
        assert!(!ir1.contains("%Qubit*"));
        assert!(!ir1.contains("%Result*"));
        assert!(!ir1.contains("i8*"));
        println!(
            "[QIR BASE OK] {label:<16} q={exp_q} r={exp_r} decls={} calls={} blocks={}",
            rep.num_declarations, rep.num_calls, rep.num_basic_blocks
        );
    }

    let bell_ir = emit_qir(
        &build_bell_meas(),
        &QirEmitOptions::for_profile(QirProfile::Base),
    )
    .unwrap();
    assert!(bell_ir.contains("\"qcc_global_phase_rad\"=\"0.5\""));
    assert!(bell_ir.contains("__quantum__qis__cnot__body(ptr null, ptr inttoptr (i64 1 to ptr))"));
    assert!(bell_ir.contains("__quantum__rt__tuple_record_output(i64 2, ptr null)"));
}

#[test]
fn base_profile_fails_closed_on_adaptive_features() {
    let base = QirEmitOptions::for_profile(QirProfile::Base);

    // 1. Mid-circuit reset
    let mut c_rst = Circuit::new("rst");
    c_rst.add_quantum_register("q", 1).unwrap();
    c_rst
        .add_operation(Operation::Reset { qubit: QubitId(0) })
        .unwrap();
    assert!(matches!(
        emit_qir(&c_rst, &base),
        Err(QirError::BaseProfileViolation(_))
    ));

    // 2. Reversible gate after measurement on measured qubit
    let mut c_post_same = Circuit::new("post_same");
    c_post_same.add_quantum_register("q", 1).unwrap();
    c_post_same.add_classical_register("c", 1).unwrap();
    c_post_same
        .add_operation(Operation::Measure {
            qubit: QubitId(0),
            destination: ClassicalBitId(0),
        })
        .unwrap();
    c_post_same
        .add_operation(Operation::custom_gate("x", vec![QubitId(0)], vec![]))
        .unwrap();
    assert!(matches!(
        emit_qir(&c_post_same, &base),
        Err(QirError::BaseProfileViolation(_))
    ));

    // 3. Reversible gate after measurement on another qubit
    let mut c_post_other = Circuit::new("post_other");
    c_post_other.add_quantum_register("q", 2).unwrap();
    c_post_other.add_classical_register("c", 1).unwrap();
    c_post_other
        .add_operation(Operation::Measure {
            qubit: QubitId(0),
            destination: ClassicalBitId(0),
        })
        .unwrap();
    c_post_other
        .add_operation(Operation::custom_gate("h", vec![QubitId(1)], vec![]))
        .unwrap();
    assert!(matches!(
        emit_qir(&c_post_other, &base),
        Err(QirError::BaseProfileViolation(_))
    ));

    // 4. Double measurement on same qubit
    let mut c_dbl_mz = Circuit::new("dbl_mz");
    c_dbl_mz.add_quantum_register("q", 1).unwrap();
    c_dbl_mz.add_classical_register("c", 2).unwrap();
    c_dbl_mz
        .add_operation(Operation::Measure {
            qubit: QubitId(0),
            destination: ClassicalBitId(0),
        })
        .unwrap();
    c_dbl_mz
        .add_operation(Operation::Measure {
            qubit: QubitId(0),
            destination: ClassicalBitId(1),
        })
        .unwrap();
    assert!(matches!(
        emit_qir(&c_dbl_mz, &base),
        Err(QirError::BaseProfileViolation(_))
    ));

    // 5–7. Control flow rejected in Base Profile
    assert!(matches!(
        emit_qir(&build_teleport(), &base),
        Err(QirError::BaseProfileViolation(_))
    ));
    assert!(matches!(
        emit_qir(&build_rus_while(), &base),
        Err(QirError::BaseProfileViolation(_))
    ));
    assert!(matches!(
        emit_qir(&build_switch_3arm(), &base),
        Err(QirError::BaseProfileViolation(_))
    ));

    // 8. Non-finite, symbolic, and unknown gate rejected
    let mut c_nan = Circuit::new("nan");
    c_nan.add_quantum_register("q", 1).unwrap();
    c_nan
        .add_operation(Operation::custom_gate(
            "rz",
            vec![QubitId(0)],
            vec![ParameterExpr::constant(f64::INFINITY)],
        ))
        .unwrap();
    assert!(matches!(
        emit_qir(&c_nan, &base),
        Err(QirError::NonFiniteParameter { .. })
    ));
    let mut c_sym = Circuit::new("sym");
    c_sym.add_quantum_register("q", 1).unwrap();
    c_sym
        .add_operation(Operation::custom_gate(
            "rz",
            vec![QubitId(0)],
            vec![ParameterExpr::symbol("theta")],
        ))
        .unwrap();
    assert!(matches!(
        emit_qir(&c_sym, &base),
        Err(QirError::SymbolicParameter { .. })
    ));
    let mut c_unk = Circuit::new("unk");
    c_unk.add_quantum_register("q", 1).unwrap();
    c_unk
        .add_operation(Operation::custom_gate("unicorn", vec![QubitId(0)], vec![]))
        .unwrap();
    assert!(matches!(
        emit_qir(&c_unk, &base),
        Err(QirError::UnsupportedGate { .. })
    ));
    println!("[QIR BASE FAIL-CLOSED] 10/10 rejected cleanly");
}

#[test]
fn adaptive_profile_positive_suite_and_determinism() {
    let cases = vec![
        ("teleport_if", build_teleport()),
        ("rus_while", build_rus_while()),
        ("switch_3arm", build_switch_3arm()),
        ("nested_if_while", build_nested_if_in_while()),
        ("mcmr_bv_5q_2q", build_mcmr_bv_5q_to_2q()),
    ];

    for (label, circuit) in cases {
        let opts = QirEmitOptions::for_profile(QirProfile::Adaptive);
        let ir1 = emit_qir(&circuit, &opts).unwrap_or_else(|e| {
            panic!("emit_qir(Adaptive) failed for {label}: {e}");
        });
        let ir2 = emit_qir(&circuit, &opts).expect("second emit");
        assert_eq!(sha256_hex(ir1.as_bytes()), sha256_hex(ir2.as_bytes()));

        let rep = verify_qir_module(&ir1).unwrap_or_else(|e| {
            panic!("verify_qir_module failed for {label}: {e}\n{ir1}");
        });
        assert_eq!(rep.profile, QirProfile::Adaptive);
        assert!(!ir1.contains("%Qubit*"));
        assert!(!ir1.contains("%Result*"));
        println!(
            "[QIR ADAPT OK] {label:<16} q={} r={} decls={} calls={} blocks={}",
            rep.required_num_qubits,
            rep.required_num_results,
            rep.num_declarations,
            rep.num_calls,
            rep.num_basic_blocks
        );
    }

    // auto_select_profile promotes teleport to Adaptive automatically
    let auto_opts = QirEmitOptions {
        auto_select_profile: true,
        ..QirEmitOptions::for_profile(QirProfile::Base)
    };
    let auto_ir = emit_qir(&build_teleport(), &auto_opts).expect("auto profile");
    assert_eq!(
        verify_qir_module(&auto_ir).unwrap().profile,
        QirProfile::Adaptive
    );
    assert!(auto_ir.contains("__quantum__rt__read_result"));
    assert!(auto_ir.contains("br i1"));

    let sw_ir = emit_qir(
        &build_switch_3arm(),
        &QirEmitOptions::for_profile(QirProfile::Adaptive),
    )
    .unwrap();
    assert!(sw_ir.contains("switch i64"));
}

#[test]
fn adversarial_qir_verifier_catches_all_faults() {
    let bell = emit_qir(
        &build_bell_meas(),
        &QirEmitOptions::for_profile(QirProfile::Base),
    )
    .unwrap();
    verify_qir_module(&bell).expect("valid bell base");

    // 1. Legacy typed pointer %Qubit*
    let typed_q = bell.replace("ptr null", "%Qubit* null");
    assert!(matches!(
        verify_qir_module(&typed_q),
        Err(QirVerifyError::TypedPointerForbidden {
            token: "%Qubit*",
            ..
        })
    ));

    // 2. Legacy typed pointer %Result*
    let typed_r = bell.replace("inttoptr (i64 1 to ptr)", "%Result* null");
    assert!(matches!(
        verify_qir_module(&typed_r),
        Err(QirVerifyError::TypedPointerForbidden {
            token: "%Result*",
            ..
        })
    ));

    // 3. Missing qir_major_version module flag
    let no_major: String = bell
        .lines()
        .filter(|l| !l.contains("qir_major_version"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(matches!(
        verify_qir_module(&no_major),
        Err(QirVerifyError::MissingMetadata(_))
    ));

    // 4. Undeclared @__quantum__qis__* intrinsic call
    let undecl = bell.replace(
        "call void @__quantum__qis__h__body(ptr null)",
        "call void @__quantum__qis__magic__body(ptr null)",
    );
    assert!(matches!(
        verify_qir_module(&undecl),
        Err(QirVerifyError::DeclarationMismatch { .. })
    ));

    // 5. Dangling branch target in Adaptive Profile
    let tp = emit_qir(
        &build_teleport(),
        &QirEmitOptions::for_profile(QirProfile::Adaptive),
    )
    .unwrap();
    let dangling = tp.replace("label %then_0", "label %missing_block");
    assert!(matches!(
        verify_qir_module(&dangling),
        Err(QirVerifyError::InvalidLabel(_))
    ));

    // 6. Duplicate SSA assignment
    let dup_ssa = tp.replace("  %r1 = call i1", "  %r0 = call i1");
    assert_ne!(dup_ssa, tp);
    assert!(matches!(
        verify_qir_module(&dup_ssa),
        Err(QirVerifyError::DuplicateSsaDef { .. })
    ));

    // 7. Base Profile violation: reversible gate after mz
    let gate_after_mz = bell.replace(
        "call void @__quantum__rt__tuple_record_output(i64 2, ptr null)",
        "call void @__quantum__qis__h__body(ptr null)\n  call void @__quantum__rt__tuple_record_output(i64 2, ptr null)",
    );
    assert!(matches!(
        verify_qir_module(&gate_after_mz),
        Err(QirVerifyError::BaseProfileViolation { .. })
    ));

    // 8. Unterminated basic block
    let unterminated: String = bell
        .lines()
        .filter(|l| !l.trim().starts_with("ret void"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(matches!(
        verify_qir_module(&unterminated),
        Err(QirVerifyError::MalformedBlock { .. })
    ));

    println!("[QIR FAULTS] Caught 8/8 adversarial QIR 2.0 verifier mutations");
}

#[test]
fn cli_emit_qir_base_adaptive_and_rejects_invalid() {
    let opts_b = parse_compile_args(&[
        "--emit-qir".to_string(),
        "base".to_string(),
        "examples/routing.qasm".to_string(),
    ])
    .unwrap();
    assert_eq!(opts_b.emit_qir, Some(QirProfile::Base));

    let opts_a = parse_compile_args(&[
        "--emit-qir".to_string(),
        "adaptive".to_string(),
        "examples/routing.qasm".to_string(),
    ])
    .unwrap();
    assert_eq!(opts_a.emit_qir, Some(QirProfile::Adaptive));

    assert!(parse_compile_args(&[
        "--emit-qir".to_string(),
        "legacy_v1".to_string(),
        "examples/routing.qasm".to_string(),
    ])
    .is_err());

    let out_b = std::env::temp_dir().join("qcc_p124_cli_base.ll");
    let out_a = std::env::temp_dir().join("qcc_p124_cli_adapt.ll");
    let rc_b = execute_compile(
        &parse_compile_args(&[
            "--emit-qir".to_string(),
            "base".to_string(),
            "--output".to_string(),
            out_b.to_string_lossy().to_string(),
            "examples/routing.qasm".to_string(),
        ])
        .unwrap(),
    );
    let rc_a = execute_compile(
        &parse_compile_args(&[
            "--emit-qir".to_string(),
            "adaptive".to_string(),
            "--output".to_string(),
            out_a.to_string_lossy().to_string(),
            "examples/routing.qasm".to_string(),
        ])
        .unwrap(),
    );
    assert_eq!(rc_b as i32, 0);
    assert_eq!(rc_a as i32, 0);
    let txt_b = std::fs::read_to_string(&out_b).unwrap();
    let txt_a = std::fs::read_to_string(&out_a).unwrap();
    assert_eq!(verify_qir_module(&txt_b).unwrap().profile, QirProfile::Base);
    assert_eq!(
        verify_qir_module(&txt_a).unwrap().profile,
        QirProfile::Adaptive
    );
    let _ = std::fs::remove_file(out_b);
    let _ = std::fs::remove_file(out_a);
}
