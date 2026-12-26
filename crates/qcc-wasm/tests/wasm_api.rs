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

const TELEPORT_QASM: &str = r#"OPENQASM 3.0;
include "stdgates.inc";
qubit[3] q;
bit[2] c;
h q[0];
h q[1];
cx q[1], q[2];
cx q[0], q[1];
h q[0];
c[0] = measure q[0];
c[1] = measure q[1];
if (c[1] == true) { x q[2]; }
if (c[0] == true) { z q[2]; }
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
        "grid:3x3",
        "heavy_hex_27",
        "heavy_hex_65",
        "heavy_hex_127",
        "heavy_hex_133",
        "heavy_hex_133_fractional",
        "heavy_hex_156",
        "heavy_hex_156_fractional",
        "heron_line_5_fractional",
        "heavy_hex_27_ecr",
        "heavy_hex_127_ecr",
        "google_grid_cz:3x3",
        "google_grid_iswap:3x3",
        "ion_rxx:5",
        "ion_rzz:5",
        "neutral_atom_kings:3x3",
    ] {
        assert!(
            presets.iter().any(|p| p.as_str() == Some(required)),
            "missing preset {required}"
        );
    }
}

#[test]
fn compile_multivendor_two_q_counts_exact() {
    for (target, expected_field) in [
        ("google_grid_iswap:3x3", "iswap_count"),
        ("ion_rxx:5", "rxx_count"),
        ("heavy_hex_27_ecr", "ecr_count"),
        ("google_grid_cz:3x3", "cz_count"),
        ("ion_rzz:5", "rzz_count"),
        ("neutral_atom_kings:3x3", "cz_count"),
        ("linear:5", "cx_count"),
    ] {
        let j = compile_qasm_json(QFT4_QASM, target, 2);
        let v: Value = serde_json::from_str(&j).expect("valid JSON");
        assert_eq!(v["ok"], true, "failed on {target}: {j}");
        assert_eq!(v["legal"], true, "illegal on {target}: {j}");

        let cx = v["cx_count"].as_u64().expect("cx_count");
        let cz = v["cz_count"].as_u64().expect("cz_count");
        let rzz = v["rzz_count"].as_u64().expect("rzz_count");
        let iswap = v["iswap_count"].as_u64().expect("iswap_count");
        let rxx = v["rxx_count"].as_u64().expect("rxx_count");
        let ecr = v["ecr_count"].as_u64().expect("ecr_count");
        let two_q = v["two_q_count"].as_u64().expect("two_q_count");

        assert_eq!(
            two_q,
            cx + cz + rzz + iswap + rxx + ecr,
            "two_q_count mismatch on {target}: {j}"
        );
        assert!(
            v[expected_field].as_u64().unwrap() >= 1,
            "expected {expected_field} >= 1 on {target}: {j}"
        );
    }
}

#[test]
fn compile_dynamic_teleportation_succeeds() {
    let j = compile_qasm_json(TELEPORT_QASM, "linear:5", 2);
    let v: Value = serde_json::from_str(&j).expect("valid JSON");
    assert_eq!(v["ok"], true, "teleport compilation failed: {j}");
    assert_eq!(v["legal"], true, "teleport output illegal: {j}");
    let qasm = v["qasm"].as_str().expect("qasm string");
    assert!(qasm.contains("OPENQASM 3.0"), "missing header: {qasm}");
    assert!(qasm.contains("if "), "missing dynamic branch: {qasm}");
    assert!(v["initial_layout"].as_array().unwrap().len() >= 3);
    assert!(v["final_layout"].as_array().unwrap().len() >= 3);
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
