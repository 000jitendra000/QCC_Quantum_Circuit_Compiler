//! Isolated pure-safe-Rust WebAssembly/JSON facade for the Quantum Circuit Compiler (`QCC`).
//!
//! Depends strictly one-way on `qcc` with `default-features = false` (zero `rayon`,
//! zero `unsafe`, zero Python/C/FTQC dependencies). Every public entrypoint returns
//! deterministic JSON with fail-closed `{"ok": false, "error": "..."}` envelopes and
//! never panics on malformed inputs.
//!
//! ## Quick Start
//!
//! ```
//! use qcc_wasm::{compile_qasm_json, emit_mlir_json, emit_qir_json, qcc_wasm_version};
//!
//! assert!(!qcc_wasm_version().is_empty());
//! let qasm = "OPENQASM 3.0;\ninclude \"stdgates.inc\";\nqubit[2] q;\nh q[0];\ncx q[0], q[1];\n";
//! let compiled = compile_qasm_json(qasm, "linear:5", 2);
//! assert!(compiled.contains("\"legal\":true"));
//! assert!(emit_mlir_json(qasm, "ref").contains("!qcc.qubit"));
//! assert!(emit_qir_json(qasm, "base").contains("ptr"));
//! ```

use qcc::backend::mlir::{emit_mlir, MlirDialect, MlirEmitOptions};
use qcc::backend::openqasm::emit_openqasm;
use qcc::backend::qir::{emit_qir, QirEmitOptions, QirProfile};
use qcc::compiler::{CompilerConfig, CompilerPipeline};
use qcc::frontend::lowering::lower_qasm_str;
use qcc::gate_signature::ParameterDomain;
use qcc::ir::wire::QubitId;
use qcc::optimizer::{CircuitMetrics, OptimizationLevel};
use qcc::target::{
    google_grid_cz, google_grid_iswap, grid_target, heavy_hex_127, heavy_hex_127_ecr,
    heavy_hex_133, heavy_hex_133_fractional, heavy_hex_156, heavy_hex_156_fractional, heavy_hex_27,
    heavy_hex_27_ecr, heavy_hex_65, heron_line_5_fractional, neutral_atom_kings_grid,
    trapped_ion_rxx, trapped_ion_rzz, DynamicCapabilities, OperationConnectivity, PhysicalQubitId,
    Target, TargetBuilder, TargetOperationBuilder,
};
use serde::Serialize;

const PRESET_NAMES: &[&str] = &[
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
];

#[derive(Serialize)]
struct ErrorResponse {
    ok: bool,
    error: String,
}

#[derive(Serialize)]
struct PresetsResponse<'a> {
    ok: bool,
    version: &'a str,
    presets: &'a [&'a str],
}

#[derive(Serialize)]
struct CompileResponse {
    ok: bool,
    target: String,
    opt_level: u8,
    num_logical_qubits: usize,
    num_physical_qubits: usize,
    initial_layout: Vec<usize>,
    final_layout: Vec<usize>,
    gate_count: usize,
    two_q_count: usize,
    cx_count: usize,
    cz_count: usize,
    rzz_count: usize,
    iswap_count: usize,
    rxx_count: usize,
    ecr_count: usize,
    depth: usize,
    swaps: usize,
    legal: bool,
    qasm: String,
}

#[derive(Serialize)]
struct MlirResponse {
    ok: bool,
    dialect: String,
    mlir: String,
}

#[derive(Serialize)]
struct QirResponse {
    ok: bool,
    profile: String,
    qir: String,
}

fn err_json(msg: impl Into<String>) -> String {
    serde_json::to_string(&ErrorResponse {
        ok: false,
        error: msg.into(),
    })
    .unwrap_or_else(|_| r#"{"ok":false,"error":"serialization failure"}"#.to_string())
}

/// Returns the `qcc-wasm` crate version string.
pub fn qcc_wasm_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Returns a deterministic JSON listing of built-in target preset names.
pub fn list_target_presets_json() -> String {
    serde_json::to_string(&PresetsResponse {
        ok: true,
        version: qcc_wasm_version(),
        presets: PRESET_NAMES,
    })
    .unwrap_or_else(|e| err_json(format!("failed to serialize presets: {e}")))
}

fn build_linear_or_ring(name: &str, num_qubits: usize, is_ring: bool) -> Result<Target, String> {
    if num_qubits < 2 {
        return Err(format!(
            "'{name}' requires at least 2 qubits (got {num_qubits})"
        ));
    }
    let mut edges = Vec::with_capacity(if is_ring && num_qubits > 2 {
        num_qubits
    } else {
        num_qubits - 1
    });
    for i in 0..(num_qubits - 1) {
        edges.push((i, i + 1));
    }
    if is_ring && num_qubits > 2 {
        edges.push((num_qubits - 1, 0));
    }

    let mut builder = TargetBuilder::new(name, num_qubits);
    for op_name in ["rz", "sx", "measure", "reset"] {
        let mut op = TargetOperationBuilder::new(op_name, 1)
            .connectivity(OperationConnectivity::all_single_qubits(num_qubits));
        if op_name == "rz" {
            op = op.add_parameter_domain(ParameterDomain::Angle4Pi);
        }
        builder = builder.add_operation(op.build());
    }

    let edge_ids: Vec<(PhysicalQubitId, PhysicalQubitId)> = edges
        .into_iter()
        .map(|(u, v)| {
            (
                PhysicalQubitId::new(u as u32),
                PhysicalQubitId::new(v as u32),
            )
        })
        .collect();
    builder = builder.add_operation(
        TargetOperationBuilder::new("cx", 2)
            .connectivity(OperationConnectivity::undirected_two_qubit(edge_ids))
            .build(),
    );

    builder
        .build()
        .map_err(|e| format!("invalid target '{name}': {e}"))
}

fn resolve_target(spec: &str) -> Result<Target, String> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return Err("empty target preset specification".to_string());
    }
    let norm = trimmed.to_ascii_lowercase();
    match norm.as_str() {
        "heavy_hex_27" | "heavy-hex-27" => Ok(heavy_hex_27()),
        "heavy_hex_65" | "heavy-hex-65" => Ok(heavy_hex_65()),
        "heavy_hex_127" | "heavy-hex-127" => Ok(heavy_hex_127()),
        "heavy_hex_133" | "heavy-hex-133" => Ok(heavy_hex_133()),
        "heavy_hex_133_fractional" | "heavy-hex-133-fractional" => Ok(heavy_hex_133_fractional()),
        "heavy_hex_156" | "heavy-hex-156" => Ok(heavy_hex_156()),
        "heavy_hex_156_fractional" | "heavy-hex-156-fractional" => Ok(heavy_hex_156_fractional()),
        "heron_line_5_fractional" | "heron-line-5-fractional" => Ok(heron_line_5_fractional()),
        "heavy_hex_27_ecr" | "heavy-hex-27-ecr" => Ok(heavy_hex_27_ecr()),
        "heavy_hex_127_ecr" | "heavy-hex-127-ecr" => Ok(heavy_hex_127_ecr()),
        s if s.starts_with("google_grid_cz:")
            || s.starts_with("google_grid_iswap:")
            || s.starts_with("neutral_atom_kings:") =>
        {
            let (prefix, dims) = s.split_once(':').expect("prefix matched");
            let mut parts = dims.split('x');
            let rows: usize = parts
                .next()
                .and_then(|v| v.parse().ok())
                .ok_or_else(|| format!("invalid rows in '{spec}'"))?;
            let cols: usize = parts
                .next()
                .and_then(|v| v.parse().ok())
                .ok_or_else(|| format!("invalid cols in '{spec}'"))?;
            if parts.next().is_some() {
                return Err(format!(
                    "invalid preset '{spec}'; expected {prefix}:<R>x<C>"
                ));
            }
            match prefix {
                "google_grid_cz" => google_grid_cz(rows, cols),
                "google_grid_iswap" => google_grid_iswap(rows, cols),
                _ => neutral_atom_kings_grid(rows, cols),
            }
            .map_err(|e| format!("invalid target '{spec}': {e}"))
        }
        s if s.starts_with("ion_rxx:") || s.starts_with("ion_rzz:") => {
            let (prefix, n_str) = s.split_once(':').expect("prefix matched");
            let n: usize = n_str
                .parse()
                .map_err(|_| format!("invalid qubit count in '{spec}'"))?;
            match prefix {
                "ion_rxx" => trapped_ion_rxx(n),
                _ => trapped_ion_rzz(n),
            }
            .map_err(|e| format!("invalid target '{spec}': {e}"))
        }
        s if s.starts_with("linear:") => {
            let n: usize = s["linear:".len()..]
                .parse()
                .map_err(|_| format!("invalid linear qubit count in '{spec}'"))?;
            build_linear_or_ring(&format!("linear_{n}"), n, false)
        }
        s if s.starts_with("ring:") => {
            let n: usize = s["ring:".len()..]
                .parse()
                .map_err(|_| format!("invalid ring qubit count in '{spec}'"))?;
            build_linear_or_ring(&format!("ring_{n}"), n, true)
        }
        s if s.starts_with("grid:") => {
            let dims = &s["grid:".len()..];
            let mut parts = dims.split('x');
            let rows: usize = parts
                .next()
                .and_then(|v| v.parse().ok())
                .ok_or_else(|| format!("invalid grid rows in '{spec}'"))?;
            let cols: usize = parts
                .next()
                .and_then(|v| v.parse().ok())
                .ok_or_else(|| format!("invalid grid cols in '{spec}'"))?;
            if parts.next().is_some() {
                return Err(format!(
                    "invalid grid preset '{spec}'; expected grid:<R>x<C>"
                ));
            }
            grid_target(rows, cols).map_err(|e| format!("invalid grid target '{spec}': {e}"))
        }
        _ => Err(format!(
            "unsupported target preset '{spec}'; call list_target_presets_json() for valid presets"
        )),
    }
}

fn parse_opt_level(level: u8) -> Result<OptimizationLevel, String> {
    match level {
        0 => Ok(OptimizationLevel::O0),
        1 => Ok(OptimizationLevel::O1),
        2 => Ok(OptimizationLevel::O2),
        3 => Ok(OptimizationLevel::O3),
        other => Err(format!(
            "invalid optimization level {other}; expected 0, 1, 2, or 3"
        )),
    }
}

fn parse_circuit_str(qasm: &str) -> Result<qcc::Circuit, String> {
    let parsed = lower_qasm_str(qasm, Some("wasm_circuit"), None);
    match parsed.output {
        Some(circuit) if !parsed.has_errors() => Ok(circuit),
        _ => {
            let msg = parsed
                .diagnostics
                .iter()
                .map(|d| d.message.as_str())
                .collect::<Vec<_>>()
                .join("; ");
            Err(if msg.is_empty() {
                "failed to parse OpenQASM 3 input".to_string()
            } else {
                msg
            })
        }
    }
}

/// Compiles OpenQASM 3 input against a target preset and returns a deterministic JSON envelope.
pub fn compile_qasm_json(qasm: &str, target_preset: &str, opt_level: u8) -> String {
    let level = match parse_opt_level(opt_level) {
        Ok(l) => l,
        Err(e) => return err_json(e),
    };
    let target = match resolve_target(target_preset) {
        Ok(t) => t,
        Err(e) => return err_json(e),
    };
    let circuit = match parse_circuit_str(qasm) {
        Ok(c) => c,
        Err(e) => return err_json(e),
    };
    let target = if circuit.contains_control_flow() && target.dynamic_capabilities().is_none() {
        target.with_dynamic_capabilities(DynamicCapabilities::all_enabled())
    } else {
        target
    };

    let mut cfg = CompilerConfig::for_level(level);
    cfg.verification.enabled = false;
    let pipeline = CompilerPipeline::new(cfg);
    let result = match pipeline.compile(&circuit, &target) {
        Ok(r) => r,
        Err(e) => return err_json(format!("compilation failed: {e}")),
    };

    let emitted = match emit_openqasm(&result.physical_circuit) {
        Ok(q) => q,
        Err(e) => return err_json(format!("OpenQASM 3 emission failed: {e}")),
    };

    let num_logical = result.report.logical_qubits;
    let num_physical = result.report.physical_qubits;
    let mut initial_layout = Vec::with_capacity(num_logical);
    let mut final_layout = Vec::with_capacity(num_logical);
    for lq in 0..num_logical {
        let id = QubitId(lq);
        if let Some(p) = result.layout.initial().get_physical(id) {
            initial_layout.push(p.index());
        }
        if let Some(p) = result.layout.final_layout().get_physical(id) {
            final_layout.push(p.index());
        }
    }

    let metrics = CircuitMetrics::compute(&result.physical_circuit);
    let cx_count = *metrics.gate_histogram.get("cx").unwrap_or(&0);
    let cz_count = *metrics.gate_histogram.get("cz").unwrap_or(&0);
    let rzz_count = *metrics.gate_histogram.get("rzz").unwrap_or(&0);
    let iswap_count = *metrics.gate_histogram.get("iswap").unwrap_or(&0);
    let rxx_count = *metrics.gate_histogram.get("rxx").unwrap_or(&0);
    let ecr_count = *metrics.gate_histogram.get("ecr").unwrap_or(&0);
    let two_q_count = cx_count + cz_count + rzz_count + iswap_count + rxx_count + ecr_count;

    let resp = CompileResponse {
        ok: true,
        target: target.name().to_string(),
        opt_level,
        num_logical_qubits: num_logical,
        num_physical_qubits: num_physical,
        initial_layout,
        final_layout,
        gate_count: metrics.gate_count,
        two_q_count,
        cx_count,
        cz_count,
        rzz_count,
        iswap_count,
        rxx_count,
        ecr_count,
        depth: metrics.circuit_depth,
        swaps: result.report.metrics.router_swaps_inserted,
        legal: result.report.legality.is_legal,
        qasm: emitted,
    };
    serde_json::to_string(&resp).unwrap_or_else(|e| err_json(format!("serialization error: {e}")))
}

/// Emits deterministic textual MLIR (`"ref"` imperative or `"value"` SSA linear dialect) as JSON.
pub fn emit_mlir_json(qasm: &str, dialect: &str) -> String {
    let mlir_dialect = match dialect.trim().to_ascii_lowercase().as_str() {
        "ref" | "imperative" => MlirDialect::ImperativeRef,
        "value" | "ssa" | "val" => MlirDialect::SsaValue,
        other => {
            return err_json(format!(
                "invalid MLIR dialect '{other}'; expected 'ref' or 'value'"
            ))
        }
    };
    let circuit = match parse_circuit_str(qasm) {
        Ok(c) => c,
        Err(e) => return err_json(e),
    };
    let mlir = match emit_mlir(&circuit, &MlirEmitOptions::for_dialect(mlir_dialect)) {
        Ok(m) => m,
        Err(e) => return err_json(format!("MLIR emission failed: {e}")),
    };
    serde_json::to_string(&MlirResponse {
        ok: true,
        dialect: dialect.trim().to_ascii_lowercase(),
        mlir,
    })
    .unwrap_or_else(|e| err_json(format!("serialization error: {e}")))
}

/// Emits deterministic QIR 2.0 opaque-`ptr` LLVM IR (`"base"` or `"adaptive"`) as JSON.
pub fn emit_qir_json(qasm: &str, profile: &str) -> String {
    let qir_profile = match profile.trim().to_ascii_lowercase().as_str() {
        "base" => QirProfile::Base,
        "adaptive" => QirProfile::Adaptive,
        other => {
            return err_json(format!(
                "invalid QIR profile '{other}'; expected 'base' or 'adaptive'"
            ))
        }
    };
    let circuit = match parse_circuit_str(qasm) {
        Ok(c) => c,
        Err(e) => return err_json(e),
    };
    let qir = match emit_qir(&circuit, &QirEmitOptions::for_profile(qir_profile)) {
        Ok(q) => q,
        Err(e) => return err_json(format!("QIR emission failed: {e}")),
    };
    serde_json::to_string(&QirResponse {
        ok: true,
        profile: profile.trim().to_ascii_lowercase(),
        qir,
    })
    .unwrap_or_else(|e| err_json(format!("serialization error: {e}")))
}

#[cfg(target_arch = "wasm32")]
mod wasm_bindings {
    use wasm_bindgen::prelude::wasm_bindgen;

    #[wasm_bindgen(js_name = "qcc_wasm_version")]
    pub fn qcc_wasm_version_js() -> String {
        crate::qcc_wasm_version().to_string()
    }

    #[wasm_bindgen(js_name = "list_target_presets_json")]
    pub fn list_target_presets_json_js() -> String {
        crate::list_target_presets_json()
    }

    #[wasm_bindgen(js_name = "compile_qasm_json")]
    pub fn compile_qasm_json_js(qasm: &str, target_preset: &str, opt_level: u8) -> String {
        crate::compile_qasm_json(qasm, target_preset, opt_level)
    }

    #[wasm_bindgen(js_name = "emit_mlir_json")]
    pub fn emit_mlir_json_js(qasm: &str, dialect: &str) -> String {
        crate::emit_mlir_json(qasm, dialect)
    }

    #[wasm_bindgen(js_name = "emit_qir_json")]
    pub fn emit_qir_json_js(qasm: &str, profile: &str) -> String {
        crate::emit_qir_json(qasm, profile)
    }
}
