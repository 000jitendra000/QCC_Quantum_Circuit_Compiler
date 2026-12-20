//! Opaque handle wrappers and conversion helpers for `crates/qcc-capi/` (`ADR-0014`).

use std::collections::BTreeMap;

use qcc::gate_signature::ParameterDomain;
use qcc::ir::operation::Operation;
use qcc::ir::parameter::ParameterExpr;
use qcc::ir::wire::{ClassicalBitId, QubitId};
use qcc::optimizer::{CircuitMetrics, OptimizationLevel};
use qcc::routing::layout_map::LayoutMap;
use qcc::routing::search::{MultiCandidateRoutingConfig, RoutingObjective, SeedStrategy};
use qcc::target::{
    grid_target, heavy_hex_127, heavy_hex_133, heavy_hex_133_fractional, heavy_hex_156,
    heavy_hex_156_fractional, heavy_hex_27, heavy_hex_65, heron_line_5_fractional,
    OperationConnectivity, PhysicalQubitId, Target, TargetBuilder, TargetOperationBuilder,
};
use qcc::{Circuit, CompilationResult, CompilerConfig, RouterChoice};

use crate::error::QccStatus;

/// Opaque handle owning a QCC [`Circuit`].
pub struct QccCircuit {
    pub(crate) inner: Circuit,
}

/// Opaque handle owning a QCC [`Target`].
pub struct QccTarget {
    pub(crate) inner: Target,
}

/// Opaque handle owning a QCC [`LayoutMap`].
pub struct QccLayout {
    pub(crate) inner: LayoutMap,
}

/// Opaque handle owning a QCC [`CompilationResult`] and wall-clock elapsed time.
pub struct QccCompileResult {
    pub(crate) inner: CompilationResult,
    pub(crate) compile_time_ms: f64,
}

/// C-compatible compilation options (`#[repr(C)]`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QccCompileOptions {
    /// Optimization level: `0` (O0), `1` (O1), `2` (O2, default), `3` (O3).
    pub opt_level: u32,
    /// Enable Stage 4.5 pure-Rust KAK two-qubit resynthesis (default: `true` for `opt_level >= 1`).
    pub kak_resynthesis: bool,
    /// Enable Stage 1.5 logical SWAP elision (default: `true`).
    pub elide_swaps: bool,
    /// Re-score top-K multi-candidate routes after Stage 4.5 KAK consolidation (default: `false`).
    pub score_after_kak: bool,
    /// Attempt deterministic `VF2Layout` exact placement before SABRE (default: `false`).
    pub use_vf2_layout: bool,
    /// Attempt deterministic `VF2PostLayout` remapping after routing (default: `false`).
    pub vf2_post_layout: bool,
    /// Number of routing candidates (`>= 1`; `1` = single deterministic SABRE pass).
    pub routing_candidates: u32,
    /// Worker thread count (`0` = automatic Rayon default when `parallel` is enabled; `1` = sequential).
    pub threads: u32,
    /// Deterministic RNG seed for routing candidate generation.
    pub seed: u64,
    /// Enable Stage 7 layout-aware semantic verification (default: `true`).
    pub verify: bool,
    /// Maximum physical qubit count for full statevector verification (default: `16`).
    pub verify_max_qubits: u32,
}

impl Default for QccCompileOptions {
    fn default() -> Self {
        Self {
            opt_level: 2,
            kak_resynthesis: true,
            elide_swaps: true,
            score_after_kak: false,
            use_vf2_layout: false,
            vf2_post_layout: false,
            routing_candidates: 1,
            threads: 0,
            seed: 42,
            verify: true,
            verify_max_qubits: 16,
        }
    }
}

/// C-compatible summary metrics extracted directly from [`CompilationResult`] (`#[repr(C)]`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QccCompileMetrics {
    /// Initial unitary gate count.
    pub initial_gates: usize,
    /// Final physical unitary gate count.
    pub final_gates: usize,
    /// Physical `cx` gate count.
    pub cx_count: usize,
    /// Physical `cz` gate count.
    pub cz_count: usize,
    /// Physical fractional `rzz` gate count.
    pub rzz_count: usize,
    /// Routing SWAPs inserted by the router prior to decomposition.
    pub router_swaps_inserted: usize,
    /// Initial logical DAG depth.
    pub initial_depth: usize,
    /// Final physical DAG depth.
    pub final_depth: usize,
    /// Circuit-level global phase in radians.
    pub global_phase: f64,
    /// In-Rust `CompilerPipeline::compile` wall-clock elapsed time in milliseconds.
    pub compile_time_ms: f64,
    /// Whether the physical circuit passed `TargetLegalityValidator`.
    pub is_legal: bool,
    /// Whether Stage 7 statevector equivalence ran and passed.
    pub is_verified: bool,
}

/// Builds a fresh uncalibrated linear or ring `{rz, sx, cx, measure, reset}` target.
fn build_linear_or_ring_target(
    name: &str,
    num_qubits: usize,
    is_ring: bool,
) -> Result<Target, (QccStatus, String)> {
    if num_qubits < 2 {
        return Err((
            QccStatus::QCC_ERR_TARGET,
            format!("'{name}' requires at least 2 qubits (got {num_qubits})"),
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
        .map_err(|e| (QccStatus::QCC_ERR_TARGET, format!("invalid target: {e}")))
}

/// Resolves a canonical target preset string (`ADR-0014`).
pub(crate) fn resolve_target_preset(spec: &str) -> Result<Target, (QccStatus, String)> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return Err((
            QccStatus::QCC_ERR_TARGET,
            "empty target preset specification".to_string(),
        ));
    }
    let normalized = trimmed.to_ascii_lowercase();
    match normalized.as_str() {
        "heavy_hex_27" | "heavy-hex-27" => Ok(heavy_hex_27()),
        "heavy_hex_65" | "heavy-hex-65" => Ok(heavy_hex_65()),
        "heavy_hex_127" | "heavy-hex-127" => Ok(heavy_hex_127()),
        "heavy_hex_133" | "heavy-hex-133" => Ok(heavy_hex_133()),
        "heavy_hex_133_fractional" | "heavy-hex-133-fractional" => Ok(heavy_hex_133_fractional()),
        "heavy_hex_156" | "heavy-hex-156" => Ok(heavy_hex_156()),
        "heavy_hex_156_fractional" | "heavy-hex-156-fractional" => Ok(heavy_hex_156_fractional()),
        "heron_line_5_fractional" | "heron-line-5-fractional" => Ok(heron_line_5_fractional()),
        s if s.starts_with("linear:") => {
            let n: usize = s["linear:".len()..].parse().map_err(|_| {
                (
                    QccStatus::QCC_ERR_TARGET,
                    format!("invalid linear qubit count in '{spec}'"),
                )
            })?;
            build_linear_or_ring_target(&format!("linear_{n}"), n, false)
        }
        s if s.starts_with("ring:") => {
            let n: usize = s["ring:".len()..].parse().map_err(|_| {
                (
                    QccStatus::QCC_ERR_TARGET,
                    format!("invalid ring qubit count in '{spec}'"),
                )
            })?;
            build_linear_or_ring_target(&format!("ring_{n}"), n, true)
        }
        s if s.starts_with("grid:") => {
            let dims = &s["grid:".len()..];
            let Some((r_str, c_str)) = dims.split_once('x') else {
                return Err((
                    QccStatus::QCC_ERR_TARGET,
                    format!("invalid grid spec '{spec}'; expected 'grid:<rows>x<cols>'"),
                ));
            };
            let rows: usize = r_str.parse().map_err(|_| {
                (
                    QccStatus::QCC_ERR_TARGET,
                    format!("invalid grid row count '{r_str}'"),
                )
            })?;
            let cols: usize = c_str.parse().map_err(|_| {
                (
                    QccStatus::QCC_ERR_TARGET,
                    format!("invalid grid column count '{c_str}'"),
                )
            })?;
            grid_target(rows, cols).map_err(|e| {
                (
                    QccStatus::QCC_ERR_TARGET,
                    format!("invalid grid target '{spec}': {e}"),
                )
            })
        }
        other => Err((
            QccStatus::QCC_ERR_TARGET,
            format!(
                "unsupported target preset '{other}'; expected 'linear:<n>', 'ring:<n>', 'grid:<R>x<C>', 'heavy_hex_27', 'heavy_hex_65', 'heavy_hex_127', 'heavy_hex_133', 'heavy_hex_133_fractional', 'heavy_hex_156', 'heavy_hex_156_fractional', or 'heron_line_5_fractional'"
            ),
        )),
    }
}

/// Validates and converts [`QccCompileOptions`] into a QCC [`CompilerConfig`].
pub(crate) fn build_compile_config(
    opts: &QccCompileOptions,
    has_non_unitary: bool,
) -> Result<CompilerConfig, (QccStatus, String)> {
    let level = match opts.opt_level {
        0 => OptimizationLevel::O0,
        1 => OptimizationLevel::O1,
        2 => OptimizationLevel::O2,
        3 => OptimizationLevel::O3,
        other => {
            return Err((
                QccStatus::QCC_ERR_INVALID_ARG,
                format!("invalid opt_level {other}; expected 0..=3"),
            ));
        }
    };
    if opts.routing_candidates == 0 {
        return Err((
            QccStatus::QCC_ERR_INVALID_ARG,
            "routing_candidates must be >= 1".to_string(),
        ));
    }

    let mut cfg = CompilerConfig::for_level(level);
    cfg.kak_resynthesis = opts.kak_resynthesis;
    cfg.elide_swaps = opts.elide_swaps;
    cfg.score_after_kak = opts.score_after_kak;
    cfg.use_vf2_layout = opts.use_vf2_layout;
    cfg.vf2_post_layout = opts.vf2_post_layout;
    cfg.threads = if opts.threads == 0 {
        None
    } else {
        Some(opts.threads as usize)
    };
    cfg.verification.enabled = opts.verify && !has_non_unitary;
    cfg.verification.max_qubits = opts.verify_max_qubits as usize;

    if opts.routing_candidates > 1 {
        let mut mc = MultiCandidateRoutingConfig::builder()
            .candidate_count(opts.routing_candidates as usize)
            .seed_strategy(SeedStrategy::Derived {
                base_seed: opts.seed,
                count: opts.routing_candidates as usize,
            })
            .objective(RoutingObjective::minimize_swaps())
            .build()
            .map_err(|e| {
                (
                    QccStatus::QCC_ERR_INVALID_ARG,
                    format!("invalid multi-candidate routing options: {e}"),
                )
            })?;
        mc.score_after_kak = opts.score_after_kak;
        mc.threads = cfg.threads;
        cfg.router = RouterChoice::from(mc);
    }

    if has_non_unitary {
        match &mut cfg.router {
            RouterChoice::Sabre(sabre) => {
                sabre.refinement_rounds = 1;
                sabre.verify_equivalence = false;
            }
            RouterChoice::MultiCandidate(mc) => {
                mc.sabre_base_config.refinement_rounds = 1;
                mc.sabre_base_config.verify_equivalence = false;
            }
            RouterChoice::Baseline(base) => {
                base.verify_equivalence = false;
            }
        }
    }

    Ok(cfg)
}

/// Returns `true` if a circuit contains any non-unitary or control-flow operations.
pub(crate) fn circuit_has_non_unitary(circuit: &Circuit) -> bool {
    circuit.graph.nodes().any(|n| {
        matches!(
            n.operation,
            Operation::Measure { .. }
                | Operation::Reset { .. }
                | Operation::Classical { .. }
                | Operation::ControlFlow { .. }
        )
    })
}

/// Appends a validated unitary gate operation to `circuit`.
pub(crate) fn append_gate(
    circuit: &mut Circuit,
    name: &str,
    qubits: &[usize],
    params: &[f64],
) -> Result<(), (QccStatus, String)> {
    for &p in params {
        if !p.is_finite() {
            return Err((
                QccStatus::QCC_ERR_INVALID_ARG,
                format!("non-finite parameter {p} passed to gate '{name}'"),
            ));
        }
    }
    let q_ids = qubits.iter().map(|&q| QubitId(q)).collect();
    let p_exprs = params.iter().map(|&p| ParameterExpr::constant(p)).collect();
    circuit
        .add_operation(Operation::custom_gate(name, q_ids, p_exprs))
        .map(|_| ())
        .map_err(|e| {
            (
                QccStatus::QCC_ERR_INVALID_ARG,
                format!("failed to add gate '{name}': {e}"),
            )
        })
}

/// Appends a validated measurement operation to `circuit`.
pub(crate) fn append_measure(
    circuit: &mut Circuit,
    qubit: usize,
    clbit: usize,
) -> Result<(), (QccStatus, String)> {
    circuit
        .add_operation(Operation::Measure {
            qubit: QubitId(qubit),
            destination: ClassicalBitId(clbit),
        })
        .map(|_| ())
        .map_err(|e| {
            (
                QccStatus::QCC_ERR_INVALID_ARG,
                format!("failed to add measure({qubit} -> {clbit}): {e}"),
            )
        })
}

/// Appends a validated reset operation to `circuit`.
pub(crate) fn append_reset(circuit: &mut Circuit, qubit: usize) -> Result<(), (QccStatus, String)> {
    circuit
        .add_operation(Operation::Reset {
            qubit: QubitId(qubit),
        })
        .map(|_| ())
        .map_err(|e| {
            (
                QccStatus::QCC_ERR_INVALID_ARG,
                format!("failed to add reset({qubit}): {e}"),
            )
        })
}

/// Appends a validated barrier operation to `circuit`.
pub(crate) fn append_barrier(
    circuit: &mut Circuit,
    qubits: &[usize],
) -> Result<(), (QccStatus, String)> {
    let q_ids = qubits.iter().map(|&q| QubitId(q)).collect();
    circuit
        .add_operation(Operation::Barrier { qubits: q_ids })
        .map(|_| ())
        .map_err(|e| {
            (
                QccStatus::QCC_ERR_INVALID_ARG,
                format!("failed to add barrier: {e}"),
            )
        })
}

/// Computes `QccCompileMetrics` directly from a [`CompilationResult`].
pub(crate) fn extract_compile_metrics(
    res: &CompilationResult,
    compile_time_ms: f64,
) -> QccCompileMetrics {
    let metrics = CircuitMetrics::compute(&res.physical_circuit);
    let hist: &BTreeMap<String, usize> = &metrics.gate_histogram;
    let global_phase = res
        .physical_circuit
        .global_phase()
        .as_constant()
        .unwrap_or(0.0);

    QccCompileMetrics {
        initial_gates: res.report.metrics.initial_gate_count,
        final_gates: metrics.gate_count,
        cx_count: *hist.get("cx").unwrap_or(&0),
        cz_count: *hist.get("cz").unwrap_or(&0),
        rzz_count: *hist.get("rzz").unwrap_or(&0),
        router_swaps_inserted: res.report.metrics.router_swaps_inserted,
        initial_depth: res.report.metrics.initial_depth,
        final_depth: metrics.circuit_depth,
        global_phase,
        compile_time_ms,
        is_legal: res.report.legality.is_legal,
        is_verified: res.report.metrics.is_verified,
    }
}
