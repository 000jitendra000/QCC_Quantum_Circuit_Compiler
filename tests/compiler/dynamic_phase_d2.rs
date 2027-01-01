//! Track D Phase D2 integration tests:
//! - QIR 2.0 Adaptive Profile emission + upgraded CFG-dominance verifier across 5 canonical
//!   dynamic patterns (teleportation, active reset + re-measurement on same clbit, RUS while,
//!   2-bit switch w/ default, nested if-in-while + unrolled for).
//! - 4 adversarial QIR verifier rejection cases (dominance violation, unreachable block,
//!   required_num_results undercount, missing declaration).
//! - `compile_dynamic()` small-circuit (`<= 6q`) exact verification passing AND large-circuit
//!   (`> 6q`) skipping cleanly.

use qcc::backend::qir::{emit_qir, verify_qir_module, QirEmitOptions, QirProfile, QirVerifyError};
use qcc::compiler::{CompilerConfig, CompilerPipeline, VerificationStatus};
use qcc::frontend::lower_qasm_str;
use qcc::optimizer::OptimizationLevel;
use qcc::target::model::{DynamicCapabilities, Target};
use qcc::target::operation::{TargetOpId, TargetOperationBuilder};
use qcc::target::topologies::grid_target;
use qcc::target::OperationConnectivity;

fn dyn_target(rows: usize, cols: usize) -> Target {
    let mut t = grid_target(rows, cols).unwrap();
    if !t.is_operation_supported("reset") {
        let n = t.num_qubits();
        t.operations.insert(
            TargetOpId::new("reset"),
            TargetOperationBuilder::new("reset", 1)
                .connectivity(OperationConnectivity::all_single_qubits(n))
                .build(),
        );
    }
    t.dynamic_capabilities = Some(DynamicCapabilities::all_enabled());
    t.validate().unwrap();
    t
}

#[test]
fn test_qir2_adaptive_5_canonical_patterns_and_metadata() {
    let opts = QirEmitOptions {
        profile: QirProfile::Adaptive,
        auto_select_profile: false,
        ..Default::default()
    };

    // 1. Teleportation (single-bit feedback)
    let tele = r#"
OPENQASM 3.0;
include "stdgates.inc";
qubit[3] q;
bit[3] c;
x q[0];
h q[1];
cx q[1], q[2];
cx q[0], q[1];
h q[0];
measure q[0] -> c[0];
measure q[1] -> c[1];
if (c[1] == 1) { x q[2]; }
if (c[0] == 1) { z q[2]; }
measure q[2] -> c[2];
"#;
    let c_tele = lower_qasm_str(tele, Some("teleportation"), None)
        .output
        .unwrap();
    let ll_tele = emit_qir(&c_tele, &opts).unwrap();
    assert!(ll_tele.contains("\"qir_profiles\"=\"adaptive_profile\""));
    assert!(ll_tele.contains("attributes #1 = { \"irreversible\" }"));
    assert!(ll_tele.contains("!\"qubit_resetting\", i1 false"));
    assert!(ll_tele.contains("!\"backwards_branching\", i1 false"));
    assert!(ll_tele.contains("!\"irreversible_result_interpretation\", i1 true"));
    verify_qir_module(&ll_tele).unwrap();

    // 2. Active reset + re-measurement on SAME clbit -> distinct static result slots!
    let remeas = r#"
OPENQASM 3.0;
include "stdgates.inc";
qubit[1] q;
bit[1] c;
x q[0];
measure q[0] -> c[0];
reset q[0];
x q[0];
measure q[0] -> c[0];
"#;
    let c_remeas = lower_qasm_str(remeas, Some("active_reset_remeasure"), None)
        .output
        .unwrap();
    let ll_remeas = emit_qir(&c_remeas, &opts).unwrap();
    assert!(ll_remeas.contains("!\"qubit_resetting\", i1 true"));
    // QIR 2.0 encodes static slot 0 as `ptr null` and slot 1 as `inttoptr (i64 1 to ptr)`.
    assert!(ll_remeas.contains("call void @__quantum__qis__mz__body(ptr null, ptr null)"));
    assert!(ll_remeas
        .contains("call void @__quantum__qis__mz__body(ptr null, ptr inttoptr (i64 1 to ptr))"));
    assert!(ll_remeas.contains("\"required_num_results\"=\"2\""));
    let rep_remeas = verify_qir_module(&ll_remeas).unwrap();
    assert_eq!(rep_remeas.required_num_results, 2);

    // 3. Repeat-Until-Success `while` loop
    let rus = r#"
OPENQASM 3.0;
include "stdgates.inc";
qubit[1] q;
bit[1] c;
x q[0];
measure q[0] -> c[0];
while (c[0] == 1) {
    reset q[0];
    h q[0];
    measure q[0] -> c[0];
}
"#;
    let c_rus = lower_qasm_str(rus, Some("rus_while"), None).output.unwrap();
    let ll_rus = emit_qir(&c_rus, &opts).unwrap();
    assert!(ll_rus.contains("!\"backwards_branching\", i1 true"));
    assert!(ll_rus.contains("!\"qubit_resetting\", i1 true"));
    let rep_rus = verify_qir_module(&ll_rus).unwrap();
    assert_eq!(rep_rus.required_num_results, 1);

    // 4. 2-bit `switch` statement with `default`
    let sw = r#"
OPENQASM 3.0;
include "stdgates.inc";
qubit[2] q;
bit[2] c;
x q[0];
measure q[0] -> c[0];
measure q[1] -> c[1];
switch (c) {
    case 0 { x q[0]; }
    case 1 { x q[1]; }
    default { z q[1]; }
}
measure q[1] -> c[1];
"#;
    let c_sw = lower_qasm_str(sw, Some("switch_2bit"), None)
        .output
        .unwrap();
    let ll_sw = emit_qir(&c_sw, &opts).unwrap();
    verify_qir_module(&ll_sw).unwrap();

    // 5. Nested `if` inside `while` + unrolled `for` loop
    let nested = r#"
OPENQASM 3.0;
include "stdgates.inc";
qubit[3] q;
bit[2] c;
for int i in [0:1] {
    h q[i];
    measure q[i] -> c[i];
}
while (c[0] == 1) {
    reset q[0];
    if (c[1] == 1) {
        x q[2];
    }
    measure q[0] -> c[0];
}
"#;
    let c_nested = lower_qasm_str(nested, Some("nested_if_while_for"), None)
        .output
        .unwrap();
    let ll_nested = emit_qir(&c_nested, &opts).unwrap();
    verify_qir_module(&ll_nested).unwrap();

    // Sample printed once with --nocapture for visual inspection.
    println!(
        "\n=== Sample QIR 2.0 Adaptive Profile (.ll) — active_reset_remeasure ===\n{ll_remeas}"
    );
}

#[test]
fn test_qir2_verifier_rejects_4_adversarial_faults() {
    // 1. SSA dominance violation: `%r_then` defined in `then_0`, used in `else_0`!
    let bad_dom = r#"
define void @main() #0 {
entry:
  call void @__quantum__rt__initialize(ptr null)
  %c0 = call i1 @__quantum__rt__read_result(ptr inttoptr (i64 0 to ptr))
  br i1 %c0, label %then_0, label %else_0

then_0:
  %r_then = call i1 @__quantum__rt__read_result(ptr inttoptr (i64 0 to ptr))
  br label %merge_0

else_0:
  br i1 %r_then, label %merge_0, label %merge_0

merge_0:
  ret void
}

declare void @__quantum__rt__initialize(ptr)
declare i1 @__quantum__rt__read_result(ptr)

attributes #0 = { "entry_point" "output_labeling_schema" "qir_profiles"="adaptive_profile" "required_num_qubits"="1" "required_num_results"="1" }

!llvm.module.flags = !{!0, !1, !2, !3}
!0 = !{i32 1, !"qir_major_version", i32 2}
!1 = !{i32 7, !"qir_minor_version", i32 0}
!2 = !{i32 1, !"dynamic_qubit_management", i1 false}
!3 = !{i32 1, !"dynamic_result_management", i1 false}
"#;
    assert!(
        matches!(
            verify_qir_module(bad_dom),
            Err(QirVerifyError::DominanceViolation { .. })
        ),
        "expected DominanceViolation, got {:?}",
        verify_qir_module(bad_dom)
    );

    // 2. Unreachable orphan basic block
    let bad_reach = r#"
define void @main() #0 {
entry:
  call void @__quantum__rt__initialize(ptr null)
  ret void

dead_block:
  ret void
}

declare void @__quantum__rt__initialize(ptr)

attributes #0 = { "entry_point" "output_labeling_schema" "qir_profiles"="adaptive_profile" "required_num_qubits"="1" "required_num_results"="0" }

!llvm.module.flags = !{!0, !1, !2, !3}
!0 = !{i32 1, !"qir_major_version", i32 2}
!1 = !{i32 7, !"qir_minor_version", i32 0}
!2 = !{i32 1, !"dynamic_qubit_management", i1 false}
!3 = !{i32 1, !"dynamic_result_management", i1 false}
"#;
    assert!(
        matches!(
            verify_qir_module(bad_reach),
            Err(QirVerifyError::UnreachableBlock { .. })
        ),
        "expected UnreachableBlock, got {:?}",
        verify_qir_module(bad_reach)
    );

    // 3. `required_num_results` undercount (references result slot 2 with limit 2)
    let bad_res = r#"
define void @main() #0 {
entry:
  call void @__quantum__rt__initialize(ptr null)
  call void @__quantum__qis__mz__body(ptr null, ptr inttoptr (i64 2 to ptr))
  ret void
}

declare void @__quantum__rt__initialize(ptr)
declare void @__quantum__qis__mz__body(ptr, ptr)

attributes #0 = { "entry_point" "output_labeling_schema" "qir_profiles"="adaptive_profile" "required_num_qubits"="1" "required_num_results"="2" }

!llvm.module.flags = !{!0, !1, !2, !3}
!0 = !{i32 1, !"qir_major_version", i32 2}
!1 = !{i32 7, !"qir_minor_version", i32 0}
!2 = !{i32 1, !"dynamic_qubit_management", i1 false}
!3 = !{i32 1, !"dynamic_result_management", i1 false}
"#;
    assert!(
        matches!(
            verify_qir_module(bad_res),
            Err(QirVerifyError::StaticResourceOverflow { kind: "result", .. })
        ),
        "expected StaticResourceOverflow, got {:?}",
        verify_qir_module(bad_res)
    );

    // 4. Missing `reset` / `read_result` declaration
    let bad_decl = r#"
define void @main() #0 {
entry:
  call void @__quantum__rt__initialize(ptr null)
  call void @__quantum__qis__reset__body(ptr null)
  ret void
}

declare void @__quantum__rt__initialize(ptr)

attributes #0 = { "entry_point" "output_labeling_schema" "qir_profiles"="adaptive_profile" "required_num_qubits"="1" "required_num_results"="0" }

!llvm.module.flags = !{!0, !1, !2, !3}
!0 = !{i32 1, !"qir_major_version", i32 2}
!1 = !{i32 7, !"qir_minor_version", i32 0}
!2 = !{i32 1, !"dynamic_qubit_management", i1 false}
!3 = !{i32 1, !"dynamic_result_management", i1 false}
"#;
    assert!(
        matches!(
            verify_qir_module(bad_decl),
            Err(QirVerifyError::DeclarationMismatch { .. })
        ),
        "expected DeclarationMismatch, got {:?}",
        verify_qir_module(bad_decl)
    );
}

#[test]
fn test_compile_dynamic_verification_small_passes_and_large_skips() {
    let tele = r#"
OPENQASM 3.0;
include "stdgates.inc";
qubit[3] q;
bit[3] c;
x q[0];
h q[1];
cx q[1], q[2];
cx q[0], q[1];
h q[0];
measure q[0] -> c[0];
measure q[1] -> c[1];
if (c[1] == 1) { x q[2]; }
if (c[0] == 1) { z q[2]; }
measure q[2] -> c[2];
"#;
    let c_tele = lower_qasm_str(tele, Some("tele_ver"), None).output.unwrap();

    // Small target (<= 6q) verifies exact branch distribution!
    let small_t = dyn_target(2, 2);
    let mut cfg = CompilerConfig::for_level(OptimizationLevel::O2);
    cfg.verification.enabled = true;
    let res_small = CompilerPipeline::new(cfg.clone())
        .compile(&c_tele, &small_t)
        .unwrap();
    assert_eq!(
        res_small.report.verification.status,
        VerificationStatus::VerifiedEquivalent
    );
    assert!(res_small.report.verification.is_equivalent);
    assert!(res_small.report.verification.max_amplitude_diff.unwrap() <= 1e-12);

    // Switch circuit on small target also verifies cleanly!
    let sw = r#"
OPENQASM 3.0;
include "stdgates.inc";
qubit[2] q;
bit[2] c;
x q[0];
measure q[0] -> c[0];
measure q[1] -> c[1];
switch (c) {
    case 0 { x q[0]; }
    case 1 { x q[1]; }
    default { z q[1]; }
}
measure q[1] -> c[1];
"#;
    let c_sw = lower_qasm_str(sw, Some("sw_ver"), None).output.unwrap();
    let res_sw = CompilerPipeline::new(cfg.clone())
        .compile(&c_sw, &small_t)
        .unwrap();
    assert_eq!(
        res_sw.report.verification.status,
        VerificationStatus::VerifiedEquivalent
    );

    // Large target (> 6q) skips cleanly without OOM or slowdown.
    let large_t = dyn_target(2, 4); // 8q > 6q
    let res_large = CompilerPipeline::new(cfg)
        .compile(&c_tele, &large_t)
        .unwrap();
    assert!(matches!(
        res_large.report.verification.status,
        VerificationStatus::SkippedExceedsQubitLimit {
            qubit_count: 8,
            max_allowed: 6
        }
    ));
}

fn assert_no_cx_recursive(circuit: &qcc::ir::Circuit) {
    for node in circuit.graph.nodes() {
        match &node.operation {
            qcc::ir::Operation::Gate { gate_name, .. } => {
                assert!(
                    !gate_name.eq_ignore_ascii_case("cx"),
                    "unexpected non-native 'cx' gate leaked into compiled dynamic circuit"
                );
            }
            qcc::ir::Operation::ControlFlow { op, .. } => {
                for body in op.immediate_bodies() {
                    assert_no_cx_recursive(body);
                }
            }
            _ => {}
        }
    }
}

#[test]
fn dynamic_non_cx_targets_translate_and_verify_recursively() {
    use qcc::target::{google_grid_cz, heavy_hex_27_ecr, TargetLegalityValidator};

    let qasm = r#"
OPENQASM 3.0;
include "stdgates.inc";
qubit[5] q;
bit[5] c;
h q[0];
measure q[0] -> c[0];
if (c[0] == 1) {
    cx q[0], q[4];
    cx q[1], q[4];
} else {
    x q[2];
}
while (c[0] == 0) {
    reset q[0];
    h q[0];
    cx q[0], q[4];
    measure q[0] -> c[0];
}
cx q[1], q[3];
measure q[0] -> c[0];
measure q[1] -> c[1];
measure q[2] -> c[2];
measure q[3] -> c[3];
measure q[4] -> c[4];
"#;
    let circ = lower_qasm_str(qasm, Some("dyn_non_cx"), None)
        .output
        .unwrap();

    let cz_target = google_grid_cz(3, 3)
        .unwrap()
        .with_dynamic_capabilities(DynamicCapabilities::all_enabled());
    let ecr_target =
        heavy_hex_27_ecr().with_dynamic_capabilities(DynamicCapabilities::all_enabled());

    for (label, target) in [
        ("google_grid_cz_3x3", &cz_target),
        ("heavy_hex_27_ecr", &ecr_target),
    ] {
        for level in [
            OptimizationLevel::O0,
            OptimizationLevel::O1,
            OptimizationLevel::O2,
            OptimizationLevel::O3,
        ] {
            let mut cfg = CompilerConfig::for_level(level);
            cfg.verification.enabled = false;
            let res = CompilerPipeline::new(cfg)
                .compile(&circ, target)
                .unwrap_or_else(|e| panic!("{label} {level:?} failed: {e}"));
            assert!(
                res.legality_report.is_valid(),
                "{label} {level:?} legality failed: {}",
                res.legality_report.summary()
            );
            assert_no_cx_recursive(&res.physical_circuit);
            TargetLegalityValidator::new(target.clone())
                .validate_circuit(&res.physical_circuit)
                .unwrap_or_else(|e| panic!("{label} {level:?} recursive validate failed: {e}"));
        }
    }

    // Fail-closed guard: raw `cx` inside an IfElse body on a CZ-only target MUST be rejected.
    let mut bad_body = qcc::ir::Circuit::new("bad_then");
    bad_body.add_quantum_register("q", 9).unwrap();
    bad_body.add_classical_register("c", 1).unwrap();
    bad_body
        .add_operation(qcc::ir::Operation::custom_gate(
            "cx",
            vec![qcc::ir::QubitId(0), qcc::ir::QubitId(1)],
            vec![],
        ))
        .unwrap();
    let mut bad = qcc::ir::Circuit::new("bad_dyn_cx");
    bad.add_quantum_register("q", 9).unwrap();
    bad.add_classical_register("c", 1).unwrap();
    bad.add_operation(qcc::ir::Operation::control_flow(
        qcc::ir::ControlFlowOp::IfElse {
            condition: qcc::ir::ClassicalCondition::BitEquals {
                bit: qcc::ir::ClassicalBitId(0),
                expected: true,
            },
            then_body: Box::new(bad_body),
            else_body: None,
        },
    ))
    .unwrap();
    let err = TargetLegalityValidator::new(cz_target)
        .validate_circuit(&bad)
        .expect_err("raw cx inside IfElse on cz-only target must fail legality");
    assert!(
        err.to_string().contains("cx"),
        "expected 'cx' violation detail, got: {err}"
    );
}
