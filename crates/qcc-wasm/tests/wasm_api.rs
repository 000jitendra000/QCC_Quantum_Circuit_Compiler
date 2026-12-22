use qcc_wasm::{
    compile_qasm_json, emit_mlir_json, emit_qir_json, list_target_presets_json, qcc_wasm_version,
};
use serde_json::Value;

const BELL_QASM: &str = r#"OPENQASM 3.0;
include "stdgates.inc";
qubit[2] q;
h q[0];
cx q[0], q[1];
"#;

const QFT4_QASM: &str = r#"OPENQASM 3.0;
include "stdgates.inc";
qubit[4] q;
h q[0];
rz(pi/4) q[0];
cx q[1], q[0];
rz(-pi/4) q[0];
cx q[1], q[0];
rz(pi/8) q[0];
cx q[2], q[0];
rz(-pi/8) q[0];
cx q[2], q[0];
rz(pi/16) q[0];
cx q[3], q[0];
rz(-pi/16) q[0];
cx q[3], q[0];
h q[1];
rz(pi/4) q[1];
cx q[2], q[1];
rz(-pi/4) q[1];
cx q[2], q[1];
rz(pi/8) q[1];
cx q[3], q[1];
rz(-pi/8) q[1];
cx q[3], q[1];
h q[2];
rz(pi/4) q[2];
cx q[3], q[2];
rz(-pi/4) q[2];
cx q[3], q[2];
h q[3];
"#;

#[test]
fn version_and_presets_contract() {
    assert_eq!(qcc_wasm_version(), env!("CARGO_PKG_VERSION"));
    let v: Value = serde_json::from_str(&list_target_presets_json()).expect("valid JSON");
    assert_eq!(v["ok"], true);
    assert_eq!(v["version"], env!("CARGO_PKG_VERSION"));
    let presets = v["presets"].as_array().expect("presets array");
    for required in [
        "linear:5",
        "ring:5",
        "grid:2x2",
        "heavy_hex_27",
        "heron_line_5_fractional",
    ] {
        assert!(
            presets.iter().any(|p| p.as_str() == Some(required)),
            "missing preset {required}"
        );
    }
}

#[test]
fn compile_bell_and_qft4_across_targets_deterministically() {
    for (qasm, target) in [
        (BELL_QASM, "linear:5"),
        (BELL_QASM, "ring:5"),
        (BELL_QASM, "grid:2x2"),
        (QFT4_QASM, "heavy_hex_27"),
        (BELL_QASM, "heron_line_5_fractional"),
    ] {
        let j1 = compile_qasm_json(qasm, target, 2);
        let j2 = compile_qasm_json(qasm, target, 2);
        assert_eq!(j1, j2, "expected deterministic JSON for {target}");
        let v: Value = serde_json::from_str(&j1).expect("valid JSON");
        assert_eq!(v["ok"], true, "failed on {target}: {j1}");
        assert_eq!(v["legal"], true, "illegal on {target}: {j1}");
        assert!(v["qasm"].as_str().unwrap().contains("OPENQASM 3.0"));
        assert!(v["initial_layout"].as_array().unwrap().len() >= 2);
        assert!(v["final_layout"].as_array().unwrap().len() >= 2);
        assert!(v["two_q_count"].as_u64().unwrap() >= 1);
    }
}

#[test]
fn emit_mlir_and_qir_positive_and_fail_closed() {
    let m_ref: Value = serde_json::from_str(&emit_mlir_json(BELL_QASM, "ref")).unwrap();
    assert_eq!(m_ref["ok"], true);
    assert!(m_ref["mlir"].as_str().unwrap().contains("!qcc.qubit"));

    let m_val: Value = serde_json::from_str(&emit_mlir_json(BELL_QASM, "value")).unwrap();
    assert_eq!(m_val["ok"], true);
    assert!(m_val["mlir"].as_str().unwrap().contains("!qcc.val_qubit"));

    let q_base: Value = serde_json::from_str(&emit_qir_json(BELL_QASM, "base")).unwrap();
    assert_eq!(q_base["ok"], true);
    assert!(q_base["qir"].as_str().unwrap().contains("ptr"));

    let q_adapt: Value = serde_json::from_str(&emit_qir_json(BELL_QASM, "adaptive")).unwrap();
    assert_eq!(q_adapt["ok"], true);
    assert!(q_adapt["qir"].as_str().unwrap().contains("define"));

    // Fail-closed malformed inputs (zero panics).
    for bad in [
        compile_qasm_json("NOT VALID QASM", "linear:5", 2),
        compile_qasm_json(BELL_QASM, "no_such_target", 2),
        compile_qasm_json(BELL_QASM, "linear:5", 9),
        emit_mlir_json(BELL_QASM, "unknown"),
        emit_qir_json(BELL_QASM, "unknown"),
        emit_mlir_json("BAD { }", "ref"),
        emit_qir_json("BAD { }", "base"),
    ] {
        let v: Value = serde_json::from_str(&bad).expect("error JSON must parse");
        assert_eq!(v["ok"], false, "expected error envelope: {bad}");
        assert!(!v["error"].as_str().unwrap().is_empty());
    }
}
