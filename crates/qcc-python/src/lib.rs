//! Standalone PyO3 FFI bridge for the Quantum Circuit Compiler (`qcc`).
//!
//! Strictly isolated from root `qcc` (`Cargo.toml`): this crate constructs `CircuitBuilder`
//! and hardware `Target` objects directly in memory with zero CLI subprocesses, zero temp
//! files, and fail-closed validation on unsupported operations or illegal inputs.

mod calibration_bridge;
mod dynamic_bridge;
mod ffi_buffer;

use std::collections::{BTreeMap, HashMap};
use std::time::Instant;

use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

use crate::calibration_bridge::attach_optional_calibration;
use crate::ffi_buffer::{
    decode_batched_ops, name_to_opcode, opcode_to_name, BatchedCompileResult, DecodedOp, NO_QUBIT,
    OP_BARRIER, OP_CCX, OP_CP, OP_CRZ, OP_CS, OP_CSDG, OP_CSX, OP_CUSTOM, OP_CX, OP_CY, OP_CZ,
    OP_DCX, OP_ECR, OP_H, OP_ID, OP_ISWAP, OP_MEASURE, OP_P, OP_RESET, OP_RX, OP_RXX, OP_RY,
    OP_RYY, OP_RZ, OP_RZZ, OP_S, OP_SDG, OP_SWAP, OP_SX, OP_SXDG, OP_T, OP_TDG, OP_U, OP_U1, OP_U3,
    OP_X, OP_Y, OP_Z,
};

use qcc::gate_signature::ParameterDomain;
use qcc::ir::operation::Operation;
use qcc::ir::parameter::ParameterExpr;
use qcc::opt::{CompilerPass, PassContext};
use qcc::optimizer::passes::{
    KakResynthesisConfig, KakResynthesisPass, OneQubitFusionPass, RotationMergePass,
};
use qcc::optimizer::{CircuitMetrics, OptimizationLevel, OptimizerConfig, OptimizerPipeline};
use qcc::routing::fidelity::AnalyticalFidelityEstimator;
use qcc::routing::layout_map::LayoutMap;
use qcc::routing::search::{
    MultiCandidateRoutingConfig, ObjectiveMetric, RoutingObjective, SeedStrategy,
};
use qcc::scheduler::asap::AsapScheduler;
use qcc::scheduler::dynamical_decoupling::{DdSequence, DynamicalDecouplingConfig};
use qcc::target::{
    google_grid_cz, google_grid_iswap, grid_target, heavy_hex_127, heavy_hex_127_ecr,
    heavy_hex_133, heavy_hex_133_fractional, heavy_hex_156, heavy_hex_156_fractional, heavy_hex_27,
    heavy_hex_27_ecr, heavy_hex_65, heron_line_5_fractional, neutral_atom_kings_grid,
    trapped_ion_rxx, trapped_ion_rzz, OperationConnectivity, PhysicalQubitId, ResourceModel,
    Target, TargetBuilder, TargetLegalityValidator, TargetOperationBuilder,
};
use qcc::translation::{BasisTranslationEngine, TwoQubitDirectionCorrector};
use qcc::{
    emit_openqasm, lower_qasm_str, Circuit, CircuitBuilder, CompilationResult, CompilerConfig,
    CompilerPipeline, QubitHandle, RouterChoice, VerificationStatus,
};

type PyOpTuple = (String, Vec<usize>, Vec<f64>);

/// Structured compilation result returned across the PyO3 boundary.
#[pyclass(name = "CompiledCircuitResult", from_py_object)]
#[derive(Clone, Debug)]
pub struct CompiledCircuitResult {
    /// Chronological physical operations: `(name, qubits, params)`.
    /// For `"measure"`, `qubits` is `[phys_qubit, clbit]`.
    #[pyo3(get)]
    pub physical_ops: Vec<PyOpTuple>,
    /// Ordered physical measurements `(phys_qubit, clbit)`.
    #[pyo3(get)]
    pub physical_measures: Vec<(usize, usize)>,
    /// Number of logical qubits in the input circuit.
    #[pyo3(get)]
    pub num_logical_qubits: usize,
    /// Number of physical qubits on the target device.
    #[pyo3(get)]
    pub num_physical_qubits: usize,
    /// Initial layout mapping `initial_layout[logical_q] = physical_p`.
    #[pyo3(get)]
    pub initial_layout: Vec<usize>,
    /// Final layout mapping `final_layout[logical_q] = physical_p`.
    #[pyo3(get)]
    pub final_layout: Vec<usize>,
    /// Final circuit-level global phase in radians.
    #[pyo3(get)]
    pub global_phase: f64,
    /// Unitary gate count in the final physical circuit.
    #[pyo3(get)]
    pub gate_count: usize,
    /// Physical `cx` gate count in the final physical circuit.
    #[pyo3(get)]
    pub cx_count: usize,
    /// Physical `cz` gate count in the final physical circuit.
    #[pyo3(get)]
    pub cz_count: usize,
    /// Physical fractional `rzz` gate count in the final physical circuit.
    #[pyo3(get)]
    pub rzz_count: usize,
    /// Number of physical routing SWAPs inserted by SABRE before decomposition.
    #[pyo3(get)]
    pub router_swaps_inserted: usize,
    /// Critical-path DAG depth of the final physical circuit.
    #[pyo3(get)]
    pub depth: usize,
    /// Whether the final physical circuit passed `TargetLegalityValidator`.
    #[pyo3(get)]
    pub is_legal: bool,
    /// Analytical circuit fidelity proxy $F_{\text{est}} \in [0, 1]$ (ADR-0010), or `None` if uncalibrated/incomplete.
    #[pyo3(get)]
    pub estimated_fidelity: Option<f64>,
    /// Number of physical microwave DD pulse gates (`x` or `sx`) inserted in Stage 6.5.
    #[pyo3(get)]
    pub dd_pulses_inserted: usize,
    /// Total idle duration (ns) covered by inserted DD sequences, or `None` when DD was skipped/disabled.
    #[pyo3(get)]
    pub dd_suppressed_idle_ns: Option<f64>,
    /// Optional causal-cone MCMR reuse stats `(qubits_before, qubits_after, resets_inserted, merges_rejected_cycle)`.
    #[pyo3(get)]
    pub mcmr_reuse_stats: Option<(usize, usize, usize, usize)>,
    /// Truthful Stage 7 internal verification status label.
    #[pyo3(get)]
    pub verification_status: String,
    /// `True` only when Stage 7 statevector equivalence ran and passed.
    #[pyo3(get)]
    pub is_equivalent: bool,
    /// In-Rust `CompilerPipeline::compile` wall-clock elapsed time in milliseconds.
    #[pyo3(get)]
    pub compile_time_ms: f64,
}

#[pymethods]
impl CompiledCircuitResult {
    /// Total native two-qubit entangling gates (`cx + cz + rzz`).
    #[getter]
    fn two_qubit_gate_count(&self) -> usize {
        self.cx_count + self.cz_count + self.rzz_count
    }

    fn __repr__(&self) -> String {
        format!(
            "CompiledCircuitResult(logical={}, physical={}, gates={}, cx={}, cz={}, rzz={}, swaps={}, depth={}, legal={}, ver='{}', time_ms={:.3})",
            self.num_logical_qubits,
            self.num_physical_qubits,
            self.gate_count,
            self.cx_count,
            self.cz_count,
            self.rzz_count,
            self.router_swaps_inserted,
            self.depth,
            self.is_legal,
            self.verification_status,
            self.compile_time_ms,
        )
    }
}

fn verification_status_label(status: &VerificationStatus) -> &'static str {
    match status {
        VerificationStatus::VerifiedEquivalent => "verified_equivalent",
        VerificationStatus::VerifiedNotEquivalent { .. } => "verified_not_equivalent",
        VerificationStatus::SkippedNonUnitary => "skipped_non_unitary",
        VerificationStatus::SkippedExceedsQubitLimit { .. } => "skipped_exceeds_qubit_limit",
        VerificationStatus::Disabled => "disabled",
    }
}

fn parse_opt_level(opt_level: u8) -> PyResult<OptimizationLevel> {
    match opt_level {
        0 => Ok(OptimizationLevel::O0),
        1 => Ok(OptimizationLevel::O1),
        2 => Ok(OptimizationLevel::O2),
        3 => Ok(OptimizationLevel::O3),
        other => Err(PyValueError::new_err(format!(
            "unsupported opt_level {other}; expected integer in 0..=3"
        ))),
    }
}

fn parse_routing_objective(objective: &str) -> PyResult<RoutingObjective> {
    match objective.trim().to_ascii_lowercase().as_str() {
        "min-swaps" | "swaps" => Ok(RoutingObjective::minimize_swaps()),
        "min-depth" | "depth" => Ok(RoutingObjective::minimize_depth()),
        "min-cx" | "cx" => Ok(RoutingObjective::single(ObjectiveMetric::CxCount)),
        "min-gates" | "gates" => Ok(RoutingObjective::single(ObjectiveMetric::TotalGateCount)),
        "max-fidelity" | "fidelity" => Ok(RoutingObjective::maximize_fidelity()),
        other => Err(PyValueError::new_err(format!(
            "unsupported routing_objective '{other}'; expected 'min-swaps', 'min-depth', 'min-cx', 'min-gates', or 'max-fidelity'"
        ))),
    }
}

fn parse_dd_sequence(seq: Option<&str>) -> PyResult<DdSequence> {
    match seq {
        None => Ok(DdSequence::None),
        Some(s) => DdSequence::parse_str(s).ok_or_else(|| {
            PyValueError::new_err(format!(
                "unsupported dd_sequence '{s}'; expected 'none', 'xx', or 'xy4'"
            ))
        }),
    }
}

fn configure_dd_on_target_and_cfg(
    cfg: &mut CompilerConfig,
    target: &mut Target,
    dd_seq: DdSequence,
) {
    if dd_seq == DdSequence::None {
        return;
    }
    cfg.dd_config = Some(DynamicalDecouplingConfig::new(dd_seq));
    if target.timing.is_some() {
        if target.resources.is_none() {
            // Single-occupancy scheduling view for DD timing; qubit occupancy is strictly enforced.
            let mut rm = ResourceModel::new();
            for op_id in target.operations.keys() {
                rm.set_default_requirements(op_id.clone(), vec![]);
            }
            target.resources = Some(rm);
        }
        *cfg = cfg.clone().with_asap_scheduling();
    }
}

fn extract_dd_metrics(res: &CompilationResult) -> (usize, Option<f64>) {
    match res.dd_report() {
        Some(rep) if rep.applied => (rep.dd_pulses_inserted, Some(rep.suppressed_idle_ns)),
        _ => (0, None),
    }
}

fn compute_estimated_fidelity(res: &CompilationResult) -> Option<f64> {
    if let Some(f) = res.estimated_fidelity {
        return Some(f);
    }
    res.target().calibration.as_ref()?;
    let sched = res.target().timing.as_ref().and_then(|_| {
        let owned_target;
        let sched_target = if res.target().resources.is_some() {
            res.target()
        } else {
            // Local ASAP timing view for the analytical F_est proxy only;
            // qubit single-occupancy is still enforced by AsapScheduler.
            let mut t = res.target().clone();
            let mut rm = ResourceModel::new();
            for op_id in t.operations.keys() {
                rm.set_default_requirements(op_id.clone(), vec![]);
            }
            t.resources = Some(rm);
            owned_target = t;
            &owned_target
        };
        AsapScheduler::new()
            .schedule(res.circuit(), sched_target)
            .ok()
    });
    AnalyticalFidelityEstimator::estimate(res.circuit(), res.target(), sched.as_ref()).total
}

fn build_uncalibrated_edge_target_with_basis(
    name: &str,
    num_physical_qubits: usize,
    coupling_edges: &[(usize, usize)],
    directed_coupling: bool,
    basis_mode: Option<&str>,
) -> PyResult<Target> {
    if num_physical_qubits == 0 {
        return Err(PyValueError::new_err(
            "num_physical_qubits must be at least 1",
        ));
    }

    let mode = basis_mode
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_else(|| "cx".to_string());
    if !matches!(
        mode.as_str(),
        "cx" | "cz"
            | "heron_fractional"
            | "cz_rzz"
            | "fractional"
            | "ecr"
            | "iswap"
            | "rxx"
            | "rzz"
    ) {
        return Err(PyValueError::new_err(format!(
            "unsupported basis_mode '{mode}'; expected 'cx', 'cz', 'heron_fractional', 'ecr', 'iswap', 'rxx', or 'rzz'"
        )));
    }
    let is_heron_frac = matches!(mode.as_str(), "heron_fractional" | "cz_rzz" | "fractional");
    let is_cz = mode == "cz";
    let is_ecr = mode == "ecr";
    let is_iswap = mode == "iswap";
    let is_rxx = mode == "rxx";
    let is_rzz = mode == "rzz";

    let mut validated_edges = Vec::with_capacity(coupling_edges.len());
    for &(u, v) in coupling_edges {
        if u >= num_physical_qubits || v >= num_physical_qubits {
            return Err(PyValueError::new_err(format!(
                "coupling edge ({u}, {v}) out of bounds for {num_physical_qubits} physical qubits"
            )));
        }
        if u == v {
            return Err(PyValueError::new_err(format!(
                "coupling edge ({u}, {v}) cannot be a self-loop"
            )));
        }
        validated_edges.push((
            PhysicalQubitId::new(u as u32),
            PhysicalQubitId::new(v as u32),
        ));
    }

    let mut builder = TargetBuilder::new(name, num_physical_qubits);
    let sx_desc = TargetOperationBuilder::new("sx", 1)
        .connectivity(OperationConnectivity::all_single_qubits(
            num_physical_qubits,
        ))
        .build();
    let rz_desc = TargetOperationBuilder::new("rz", 1)
        .add_parameter_domain(ParameterDomain::Angle4Pi)
        .connectivity(OperationConnectivity::all_single_qubits(
            num_physical_qubits,
        ))
        .build();
    let meas_desc = TargetOperationBuilder::new("measure", 1)
        .connectivity(OperationConnectivity::all_single_qubits(
            num_physical_qubits,
        ))
        .build();
    let reset_desc = TargetOperationBuilder::new("reset", 1)
        .connectivity(OperationConnectivity::all_single_qubits(
            num_physical_qubits,
        ))
        .build();

    builder = builder
        .add_operation(sx_desc)
        .add_operation(rz_desc)
        .add_operation(meas_desc)
        .add_operation(reset_desc);

    if is_heron_frac || is_ecr || is_iswap || is_rxx || is_rzz {
        let x_desc = TargetOperationBuilder::new("x", 1)
            .connectivity(OperationConnectivity::all_single_qubits(
                num_physical_qubits,
            ))
            .build();
        builder = builder.add_operation(x_desc);
    }
    if is_heron_frac || is_iswap || is_rxx || is_rzz {
        let rx_desc = TargetOperationBuilder::new("rx", 1)
            .add_parameter_domain(ParameterDomain::Angle4Pi)
            .connectivity(OperationConnectivity::all_single_qubits(
                num_physical_qubits,
            ))
            .build();
        builder = builder.add_operation(rx_desc);
    }

    if !validated_edges.is_empty() {
        let conn = if directed_coupling {
            OperationConnectivity::directed_two_qubit(validated_edges)
        } else {
            OperationConnectivity::undirected_two_qubit(validated_edges)
        };
        if is_heron_frac {
            let cz_desc = TargetOperationBuilder::new("cz", 2)
                .connectivity(conn.clone())
                .build();
            let rzz_desc = TargetOperationBuilder::new("rzz", 2)
                .add_parameter_domain(ParameterDomain::heron_rzz())
                .connectivity(conn)
                .build();
            builder = builder.add_operation(cz_desc).add_operation(rzz_desc);
        } else if is_cz {
            let cz_desc = TargetOperationBuilder::new("cz", 2)
                .connectivity(conn)
                .build();
            builder = builder.add_operation(cz_desc);
        } else if is_ecr {
            let ecr_desc = TargetOperationBuilder::new("ecr", 2)
                .connectivity(conn)
                .build();
            builder = builder.add_operation(ecr_desc);
        } else if is_iswap {
            let iswap_desc = TargetOperationBuilder::new("iswap", 2)
                .connectivity(conn)
                .build();
            builder = builder.add_operation(iswap_desc);
        } else if is_rxx {
            let rxx_desc = TargetOperationBuilder::new("rxx", 2)
                .add_parameter_domain(ParameterDomain::Angle4Pi)
                .connectivity(conn)
                .build();
            builder = builder.add_operation(rxx_desc);
        } else if is_rzz {
            let rzz_desc = TargetOperationBuilder::new("rzz", 2)
                .add_parameter_domain(ParameterDomain::Angle4Pi)
                .connectivity(conn)
                .build();
            builder = builder.add_operation(rzz_desc);
        } else {
            let cx_desc = TargetOperationBuilder::new("cx", 2)
                .connectivity(conn)
                .build();
            builder = builder.add_operation(cx_desc);
        }
    }

    builder
        .build()
        .map_err(|e| PyValueError::new_err(format!("invalid target specification: {e}")))
}

fn build_standard_linear_or_ring_target(
    name: &str,
    num_qubits: usize,
    is_ring: bool,
) -> PyResult<Target> {
    let n = num_qubits.max(2);
    let mut edges = Vec::with_capacity(if is_ring && n > 2 { n } else { n - 1 });
    for i in 0..(n - 1) {
        edges.push((i, i + 1));
    }
    if is_ring && n > 2 {
        edges.push((n - 1, 0));
    }
    build_uncalibrated_edge_target_with_basis(name, n, &edges, false, None)
}

fn resolve_target_preset(
    target_spec: &str,
    circuit_qubits: usize,
    coupling_edges: Option<&[(usize, usize)]>,
    num_physical_qubits: Option<usize>,
    directed_coupling: bool,
    basis_mode: Option<&str>,
) -> PyResult<Target> {
    if let Some(edges) = coupling_edges {
        let n_phys = num_physical_qubits.unwrap_or_else(|| circuit_qubits.max(1));
        return build_uncalibrated_edge_target_with_basis(
            "custom_target",
            n_phys,
            edges,
            directed_coupling,
            basis_mode,
        );
    }

    let normalized = target_spec.trim().to_ascii_lowercase();
    match normalized.as_str() {
        "linear" | "line" => build_standard_linear_or_ring_target(
            "linear_target",
            num_physical_qubits.unwrap_or(circuit_qubits),
            false,
        ),
        "ring" => build_standard_linear_or_ring_target(
            "ring_target",
            num_physical_qubits.unwrap_or(circuit_qubits),
            true,
        ),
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
        spec if spec.starts_with("google_grid_cz:")
            || spec.starts_with("google_grid_iswap:")
            || spec.starts_with("neutral_atom_kings:") =>
        {
            let (prefix, dims) = spec.split_once(':').expect("prefix matched");
            let Some((r_str, c_str)) = dims.split_once('x') else {
                return Err(PyValueError::new_err(format!(
                    "invalid target specification '{target_spec}'; expected '{prefix}:<rows>x<cols>'"
                )));
            };
            let rows: usize = r_str
                .parse()
                .map_err(|_| PyValueError::new_err(format!("invalid row count '{r_str}'")))?;
            let cols: usize = c_str
                .parse()
                .map_err(|_| PyValueError::new_err(format!("invalid column count '{c_str}'")))?;
            match prefix {
                "google_grid_cz" => google_grid_cz(rows, cols),
                "google_grid_iswap" => google_grid_iswap(rows, cols),
                _ => neutral_atom_kings_grid(rows, cols),
            }
            .map_err(|e| PyValueError::new_err(format!("invalid target '{target_spec}': {e}")))
        }
        spec if spec.starts_with("ion_rxx:") || spec.starts_with("ion_rzz:") => {
            let (prefix, n_str) = spec.split_once(':').expect("prefix matched");
            let n: usize = n_str
                .parse()
                .map_err(|_| PyValueError::new_err(format!("invalid qubit count '{n_str}'")))?;
            match prefix {
                "ion_rxx" => trapped_ion_rxx(n),
                _ => trapped_ion_rzz(n),
            }
            .map_err(|e| PyValueError::new_err(format!("invalid target '{target_spec}': {e}")))
        }
        spec if spec.starts_with("grid:") => {
            let dims = &spec["grid:".len()..];
            let Some((r_str, c_str)) = dims.split_once('x') else {
                return Err(PyValueError::new_err(format!(
                    "invalid grid target specification '{target_spec}'; expected 'grid:<rows>x<cols>'"
                )));
            };
            let rows: usize = r_str.parse().map_err(|_| {
                PyValueError::new_err(format!("invalid grid row count '{r_str}'"))
            })?;
            let cols: usize = c_str.parse().map_err(|_| {
                PyValueError::new_err(format!("invalid grid column count '{c_str}'"))
            })?;
            grid_target(rows, cols)
                .map_err(|e| PyValueError::new_err(format!("invalid grid target: {e}")))
        }
        other => Err(PyValueError::new_err(format!(
            "unsupported target preset '{other}'; expected 'linear', 'ring', 'grid:<R>x<C>', 'heavy_hex_27', 'heavy_hex_65', 'heavy_hex_127', 'heavy_hex_133', 'heavy_hex_133_fractional', 'heavy_hex_156', 'heavy_hex_156_fractional', or 'heron_line_5_fractional'"
        ))),
    }
}

fn apply_non_unitary_routing_policy(cfg: &mut CompilerConfig, has_non_unitary: bool) {
    if !has_non_unitary {
        return;
    }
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

#[allow(clippy::too_many_arguments)]
fn build_compiler_config(
    opt_level: u8,
    elide_swaps: bool,
    kak_resynthesis: Option<bool>,
    routing_candidates: usize,
    routing_objective: &str,
    verification_enabled: bool,
    threads: Option<usize>,
    use_vf2_layout: Option<bool>,
    vf2_post_layout: bool,
    score_after_kak: bool,
    post_kak_top_k: usize,
    enable_phase_polynomial: Option<bool>,
    enable_pauli_network: Option<bool>,
    enable_zx_opt: Option<bool>,
    mcmr_reuse: bool,
) -> PyResult<CompilerConfig> {
    let level = parse_opt_level(opt_level)?;
    if routing_candidates == 0 {
        return Err(PyValueError::new_err(
            "routing_candidates must be at least 1",
        ));
    }
    if threads == Some(0) {
        return Err(PyValueError::new_err(
            "threads must be at least 1 (or None for auto)",
        ));
    }
    if post_kak_top_k == 0 {
        return Err(PyValueError::new_err("post_kak_top_k must be at least 1"));
    }

    let mut cfg = CompilerConfig::for_level(level);
    cfg.elide_swaps = elide_swaps;
    cfg.optimization.elide_swaps = elide_swaps;
    if let Some(v) = kak_resynthesis {
        cfg.kak_resynthesis = v;
    }
    cfg.verification.enabled = verification_enabled;
    // Stage 7 performs the single authoritative end-to-end equivalence check when
    // `verification_enabled` is true; disabling duplicate Stage 3 SABRE verification avoids
    // redundant 2^16 statevector simulations on 12q–16q targets (and respects `false`).
    match &mut cfg.router {
        RouterChoice::Sabre(sabre) => {
            sabre.verify_equivalence = false;
        }
        RouterChoice::MultiCandidate(mc) => {
            mc.sabre_base_config.verify_equivalence = false;
        }
        RouterChoice::Baseline(base) => {
            base.verify_equivalence = false;
        }
    }
    cfg.threads = threads;
    if let Some(v) = use_vf2_layout {
        cfg.use_vf2_layout = v;
    }
    cfg.vf2_post_layout = vf2_post_layout;
    cfg.score_after_kak = score_after_kak;
    cfg.post_kak_top_k = post_kak_top_k;
    if let Some(v) = enable_phase_polynomial {
        cfg.optimization.enable_phase_polynomial = v;
    }
    if let Some(v) = enable_pauli_network {
        cfg.optimization.enable_pauli_network = v;
    }
    if let Some(v) = enable_zx_opt {
        cfg.optimization.enable_zx_opt = v;
    }
    cfg.mcmr_reuse = mcmr_reuse;

    let obj_lower = routing_objective.trim().to_ascii_lowercase();
    let is_fidelity_obj = matches!(obj_lower.as_str(), "max-fidelity" | "fidelity");
    cfg.auto_calibration_aware = is_fidelity_obj;

    if routing_candidates > 1 {
        let objective = parse_routing_objective(routing_objective)?;
        let search_cfg = MultiCandidateRoutingConfig::builder()
            .candidate_count(routing_candidates)
            .threads(threads)
            .score_after_kak(score_after_kak)
            .post_kak_top_k(post_kak_top_k)
            .seed_strategy(SeedStrategy::Derived {
                base_seed: 42,
                count: routing_candidates,
            })
            .objective(objective)
            .build()
            .map_err(|e| {
                PyValueError::new_err(format!(
                    "invalid multi-candidate routing configuration: {e}"
                ))
            })?;
        cfg.router = RouterChoice::MultiCandidate(Box::new(search_cfg));
    } else if is_fidelity_obj {
        if let RouterChoice::Sabre(ref mut sabre) = cfg.router {
            sabre.fidelity_aware = true;
        }
    }

    Ok(cfg)
}

fn expect_arity(
    name: &str,
    qubits: &[usize],
    expected_q: usize,
    params: &[f64],
    expected_p: usize,
) -> PyResult<()> {
    if qubits.len() != expected_q {
        return Err(PyValueError::new_err(format!(
            "operation '{name}' expects {expected_q} qubit(s), got {}",
            qubits.len()
        )));
    }
    if params.len() != expected_p {
        return Err(PyValueError::new_err(format!(
            "operation '{name}' expects {expected_p} parameter(s), got {}",
            params.len()
        )));
    }
    for (idx, &val) in params.iter().enumerate() {
        if !val.is_finite() {
            return Err(PyValueError::new_err(format!(
                "operation '{name}' parameter at index {idx} is non-finite: {val}"
            )));
        }
    }
    Ok(())
}

fn resolve_q_handles(
    reg: &[QubitHandle],
    qubits: &[usize],
    op_name: &str,
) -> PyResult<Vec<QubitHandle>> {
    let mut handles = Vec::with_capacity(qubits.len());
    for &idx in qubits {
        let h = reg.get(idx).copied().ok_or_else(|| {
            PyValueError::new_err(format!(
                "operation '{op_name}' references qubit index {idx} out of bounds for {} qubit(s)",
                reg.len()
            ))
        })?;
        handles.push(h);
    }
    Ok(handles)
}

fn append_structured_op(
    builder: &mut CircuitBuilder,
    q_handles: &[QubitHandle],
    c_handles: &[qcc::ClassicalBitHandle],
    raw_name: &str,
    qubits: &[usize],
    params: &[f64],
) -> PyResult<()> {
    let name = raw_name.trim().to_ascii_lowercase();
    let map_err = |e: qcc::BuilderError| PyValueError::new_err(e.to_string());

    match name.as_str() {
        "id" | "i" => {
            expect_arity(&name, qubits, 1, params, 0)?;
            let qs = resolve_q_handles(q_handles, qubits, &name)?;
            builder.id_gate(qs[0]).map_err(map_err)?;
        }
        "x" => {
            expect_arity(&name, qubits, 1, params, 0)?;
            let qs = resolve_q_handles(q_handles, qubits, &name)?;
            builder.x(qs[0]).map_err(map_err)?;
        }
        "y" => {
            expect_arity(&name, qubits, 1, params, 0)?;
            let qs = resolve_q_handles(q_handles, qubits, &name)?;
            builder.y(qs[0]).map_err(map_err)?;
        }
        "z" => {
            expect_arity(&name, qubits, 1, params, 0)?;
            let qs = resolve_q_handles(q_handles, qubits, &name)?;
            builder.z(qs[0]).map_err(map_err)?;
        }
        "h" => {
            expect_arity(&name, qubits, 1, params, 0)?;
            let qs = resolve_q_handles(q_handles, qubits, &name)?;
            builder.h(qs[0]).map_err(map_err)?;
        }
        "s" => {
            expect_arity(&name, qubits, 1, params, 0)?;
            let qs = resolve_q_handles(q_handles, qubits, &name)?;
            builder.s(qs[0]).map_err(map_err)?;
        }
        "sdg" => {
            expect_arity(&name, qubits, 1, params, 0)?;
            let qs = resolve_q_handles(q_handles, qubits, &name)?;
            builder.sdg(qs[0]).map_err(map_err)?;
        }
        "t" => {
            expect_arity(&name, qubits, 1, params, 0)?;
            let qs = resolve_q_handles(q_handles, qubits, &name)?;
            builder.t(qs[0]).map_err(map_err)?;
        }
        "tdg" => {
            expect_arity(&name, qubits, 1, params, 0)?;
            let qs = resolve_q_handles(q_handles, qubits, &name)?;
            builder.tdg(qs[0]).map_err(map_err)?;
        }
        "sx" => {
            expect_arity(&name, qubits, 1, params, 0)?;
            let qs = resolve_q_handles(q_handles, qubits, &name)?;
            builder.custom_gate("sx", &qs, vec![]).map_err(map_err)?;
        }
        "sxdg" => {
            // Exact matrix equality: SX^3 == SX^\dagger (including global phase)
            expect_arity(&name, qubits, 1, params, 0)?;
            let qs = resolve_q_handles(q_handles, qubits, &name)?;
            for _ in 0..3 {
                builder.custom_gate("sx", &qs, vec![]).map_err(map_err)?;
            }
        }
        "rx" => {
            expect_arity(&name, qubits, 1, params, 1)?;
            let qs = resolve_q_handles(q_handles, qubits, &name)?;
            builder
                .rx(qs[0], ParameterExpr::constant(params[0]))
                .map_err(map_err)?;
        }
        "ry" => {
            expect_arity(&name, qubits, 1, params, 1)?;
            let qs = resolve_q_handles(q_handles, qubits, &name)?;
            builder
                .ry(qs[0], ParameterExpr::constant(params[0]))
                .map_err(map_err)?;
        }
        "rz" => {
            expect_arity(&name, qubits, 1, params, 1)?;
            let qs = resolve_q_handles(q_handles, qubits, &name)?;
            builder
                .rz(qs[0], ParameterExpr::constant(params[0]))
                .map_err(map_err)?;
        }
        "p" | "u1" => {
            // Exact matrix equality: P(lam) = diag(1, exp(i*lam)) = U3(0, 0, lam)
            expect_arity(&name, qubits, 1, params, 1)?;
            let qs = resolve_q_handles(q_handles, qubits, &name)?;
            builder
                .custom_gate(
                    "u3",
                    &qs,
                    vec![
                        ParameterExpr::constant(0.0),
                        ParameterExpr::constant(0.0),
                        ParameterExpr::constant(params[0]),
                    ],
                )
                .map_err(map_err)?;
        }
        "u" | "u3" => {
            expect_arity(&name, qubits, 1, params, 3)?;
            let qs = resolve_q_handles(q_handles, qubits, &name)?;
            builder
                .custom_gate(
                    "u3",
                    &qs,
                    vec![
                        ParameterExpr::constant(params[0]),
                        ParameterExpr::constant(params[1]),
                        ParameterExpr::constant(params[2]),
                    ],
                )
                .map_err(map_err)?;
        }
        "cx" => {
            expect_arity(&name, qubits, 2, params, 0)?;
            let qs = resolve_q_handles(q_handles, qubits, &name)?;
            builder.cx(qs[0], qs[1]).map_err(map_err)?;
        }
        "cz" => {
            expect_arity(&name, qubits, 2, params, 0)?;
            let qs = resolve_q_handles(q_handles, qubits, &name)?;
            builder.cz(qs[0], qs[1]).map_err(map_err)?;
        }
        "cy" => {
            expect_arity(&name, qubits, 2, params, 0)?;
            let qs = resolve_q_handles(q_handles, qubits, &name)?;
            if qs[0] == qs[1] {
                return Err(PyValueError::new_err("duplicate operand qubit in 'cy'"));
            }
            // Exact: S(t) · CX(c,t) · S†(t) == CY(c,t) (zero global phase)
            builder.sdg(qs[1]).map_err(map_err)?;
            builder.cx(qs[0], qs[1]).map_err(map_err)?;
            builder.s(qs[1]).map_err(map_err)?;
        }
        "cs" => {
            expect_arity(&name, qubits, 2, params, 0)?;
            let qs = resolve_q_handles(q_handles, qubits, &name)?;
            if qs[0] == qs[1] {
                return Err(PyValueError::new_err("duplicate operand qubit in 'cs'"));
            }
            let qtr = std::f64::consts::FRAC_PI_4;
            builder
                .rz(qs[0], ParameterExpr::constant(qtr))
                .map_err(map_err)?;
            builder.cx(qs[0], qs[1]).map_err(map_err)?;
            builder
                .rz(qs[1], ParameterExpr::constant(-qtr))
                .map_err(map_err)?;
            builder.cx(qs[0], qs[1]).map_err(map_err)?;
            builder
                .rz(qs[1], ParameterExpr::constant(qtr))
                .map_err(map_err)?;
        }
        "csdg" => {
            expect_arity(&name, qubits, 2, params, 0)?;
            let qs = resolve_q_handles(q_handles, qubits, &name)?;
            if qs[0] == qs[1] {
                return Err(PyValueError::new_err("duplicate operand qubit in 'csdg'"));
            }
            let qtr = std::f64::consts::FRAC_PI_4;
            builder
                .rz(qs[0], ParameterExpr::constant(-qtr))
                .map_err(map_err)?;
            builder.cx(qs[0], qs[1]).map_err(map_err)?;
            builder
                .rz(qs[1], ParameterExpr::constant(qtr))
                .map_err(map_err)?;
            builder.cx(qs[0], qs[1]).map_err(map_err)?;
            builder
                .rz(qs[1], ParameterExpr::constant(-qtr))
                .map_err(map_err)?;
        }
        "csx" => {
            expect_arity(&name, qubits, 2, params, 0)?;
            let qs = resolve_q_handles(q_handles, qubits, &name)?;
            if qs[0] == qs[1] {
                return Err(PyValueError::new_err("duplicate operand qubit in 'csx'"));
            }
            let qtr = std::f64::consts::FRAC_PI_4;
            builder.h(qs[1]).map_err(map_err)?;
            builder
                .rz(qs[0], ParameterExpr::constant(qtr))
                .map_err(map_err)?;
            builder.cx(qs[0], qs[1]).map_err(map_err)?;
            builder
                .rz(qs[1], ParameterExpr::constant(-qtr))
                .map_err(map_err)?;
            builder.cx(qs[0], qs[1]).map_err(map_err)?;
            builder
                .rz(qs[1], ParameterExpr::constant(qtr))
                .map_err(map_err)?;
            builder.h(qs[1]).map_err(map_err)?;
        }
        "dcx" => {
            expect_arity(&name, qubits, 2, params, 0)?;
            let qs = resolve_q_handles(q_handles, qubits, &name)?;
            if qs[0] == qs[1] {
                return Err(PyValueError::new_err("duplicate operand qubit in 'dcx'"));
            }
            builder.cx(qs[0], qs[1]).map_err(map_err)?;
            builder.cx(qs[1], qs[0]).map_err(map_err)?;
        }
        "iswap" => {
            expect_arity(&name, qubits, 2, params, 0)?;
            let qs = resolve_q_handles(q_handles, qubits, &name)?;
            if qs[0] == qs[1] {
                return Err(PyValueError::new_err("duplicate operand qubit in 'iswap'"));
            }
            builder.custom_gate("iswap", &qs, vec![]).map_err(map_err)?;
        }
        "rxx" => {
            expect_arity(&name, qubits, 2, params, 1)?;
            let qs = resolve_q_handles(q_handles, qubits, &name)?;
            if qs[0] == qs[1] {
                return Err(PyValueError::new_err("duplicate operand qubit in 'rxx'"));
            }
            builder
                .custom_gate("rxx", &qs, vec![ParameterExpr::constant(params[0])])
                .map_err(map_err)?;
        }
        "ecr" => {
            expect_arity(&name, qubits, 2, params, 0)?;
            let qs = resolve_q_handles(q_handles, qubits, &name)?;
            if qs[0] == qs[1] {
                return Err(PyValueError::new_err("duplicate operand qubit in 'ecr'"));
            }
            builder.custom_gate("ecr", &qs, vec![]).map_err(map_err)?;
        }
        "ryy" => {
            expect_arity(&name, qubits, 2, params, 1)?;
            let qs = resolve_q_handles(q_handles, qubits, &name)?;
            if qs[0] == qs[1] {
                return Err(PyValueError::new_err("duplicate operand qubit in 'ryy'"));
            }
            let hp = std::f64::consts::FRAC_PI_2;
            builder
                .rx(qs[0], ParameterExpr::constant(hp))
                .map_err(map_err)?;
            builder
                .rx(qs[1], ParameterExpr::constant(hp))
                .map_err(map_err)?;
            builder.cx(qs[0], qs[1]).map_err(map_err)?;
            builder
                .rz(qs[1], ParameterExpr::constant(params[0]))
                .map_err(map_err)?;
            builder.cx(qs[0], qs[1]).map_err(map_err)?;
            builder
                .rx(qs[0], ParameterExpr::constant(-hp))
                .map_err(map_err)?;
            builder
                .rx(qs[1], ParameterExpr::constant(-hp))
                .map_err(map_err)?;
        }
        "swap" => {
            expect_arity(&name, qubits, 2, params, 0)?;
            let qs = resolve_q_handles(q_handles, qubits, &name)?;
            builder.swap(qs[0], qs[1]).map_err(map_err)?;
        }
        "rzz" => {
            expect_arity(&name, qubits, 2, params, 1)?;
            let qs = resolve_q_handles(q_handles, qubits, &name)?;
            if qs[0] == qs[1] {
                return Err(PyValueError::new_err("duplicate operand qubit in 'rzz'"));
            }
            builder
                .custom_gate("rzz", &qs, vec![ParameterExpr::constant(params[0])])
                .map_err(map_err)?;
        }
        "cp" => {
            // Preserve atomic `cp` through SABRE routing (CommuteAxis::Z); Stage 4 lowers to
            // native target basis with exact global phase.
            expect_arity(&name, qubits, 2, params, 1)?;
            let qs = resolve_q_handles(q_handles, qubits, &name)?;
            if qs[0] == qs[1] {
                return Err(PyValueError::new_err("duplicate operand qubit in 'cp'"));
            }
            builder
                .custom_gate("cp", &qs, vec![ParameterExpr::constant(params[0])])
                .map_err(map_err)?;
        }
        "crz" => {
            // Preserve atomic `crz` through SABRE routing (CommuteAxis::Z); Stage 4 lowers to
            // native target basis.
            expect_arity(&name, qubits, 2, params, 1)?;
            let qs = resolve_q_handles(q_handles, qubits, &name)?;
            if qs[0] == qs[1] {
                return Err(PyValueError::new_err("duplicate operand qubit in 'crz'"));
            }
            builder
                .custom_gate("crz", &qs, vec![ParameterExpr::constant(params[0])])
                .map_err(map_err)?;
        }
        "ccx" | "toffoli" => {
            expect_arity(&name, qubits, 3, params, 0)?;
            let qs = resolve_q_handles(q_handles, qubits, &name)?;
            builder.custom_gate("ccx", &qs, vec![]).map_err(map_err)?;
        }
        "measure" => {
            // Encoding: qubits = [qubit_index, clbit_index], params = []
            if qubits.len() != 2 || !params.is_empty() {
                return Err(PyValueError::new_err(format!(
                    "operation 'measure' expects qubits=[qubit_idx, clbit_idx] and 0 params, got qubits={qubits:?}, params={params:?}"
                )));
            }
            let q = q_handles.get(qubits[0]).copied().ok_or_else(|| {
                PyValueError::new_err(format!(
                    "operation 'measure' qubit index {} out of bounds for {} qubit(s)",
                    qubits[0],
                    q_handles.len()
                ))
            })?;
            let c = c_handles.get(qubits[1]).copied().ok_or_else(|| {
                PyValueError::new_err(format!(
                    "operation 'measure' clbit index {} out of bounds for {} classical bit(s)",
                    qubits[1],
                    c_handles.len()
                ))
            })?;
            builder.measure(q, c).map_err(map_err)?;
        }
        "reset" => {
            expect_arity(&name, qubits, 1, params, 0)?;
            let qs = resolve_q_handles(q_handles, qubits, &name)?;
            builder.reset(qs[0]).map_err(map_err)?;
        }
        "barrier" => {
            if !params.is_empty() {
                return Err(PyValueError::new_err(
                    "operation 'barrier' does not take parameters",
                ));
            }
            let qs = if qubits.is_empty() {
                q_handles.to_vec()
            } else {
                resolve_q_handles(q_handles, qubits, &name)?
            };
            builder.barrier(&qs).map_err(map_err)?;
        }
        other => {
            return Err(PyValueError::new_err(format!(
                "unsupported QCC gate or instruction '{other}'"
            )));
        }
    }

    Ok(())
}

fn extract_compiled_result(
    res: &CompilationResult,
    compile_time_ms: f64,
) -> PyResult<CompiledCircuitResult> {
    let phys_circuit = res.circuit();
    let ordered = phys_circuit
        .graph
        .ordered_nodes()
        .map_err(|e| PyValueError::new_err(format!("failed to traverse physical DAG: {e}")))?;

    let empty_env = HashMap::new();
    let mut physical_ops = Vec::with_capacity(ordered.len());
    let mut physical_measures = Vec::new();

    for node in ordered {
        match &node.operation {
            Operation::Gate {
                gate_name,
                qubits,
                parameters,
            } => {
                let q_indices: Vec<usize> = qubits.iter().map(|q| q.0).collect();
                let mut eval_params = Vec::with_capacity(parameters.len());
                for p in parameters {
                    let val = p.eval(&empty_env).map_err(|e| {
                        PyValueError::new_err(format!(
                            "unbound parameter in physical gate '{gate_name}': {e}"
                        ))
                    })?;
                    eval_params.push(val);
                }
                physical_ops.push((gate_name.clone(), q_indices, eval_params));
            }
            Operation::Measure { qubit, destination } => {
                physical_ops.push((
                    "measure".to_string(),
                    vec![qubit.0, destination.0],
                    Vec::new(),
                ));
                physical_measures.push((qubit.0, destination.0));
            }
            Operation::Reset { qubit } => {
                physical_ops.push(("reset".to_string(), vec![qubit.0], Vec::new()));
            }
            Operation::Barrier { qubits } => {
                let q_indices: Vec<usize> = qubits.iter().map(|q| q.0).collect();
                physical_ops.push(("barrier".to_string(), q_indices, Vec::new()));
            }
            Operation::Classical { name, .. } => {
                return Err(PyValueError::new_err(format!(
                    "unexpected classical operation '{name}' in compiled physical circuit"
                )));
            }
            Operation::BoxBoundary { annotation, .. } => {
                return Err(PyValueError::new_err(format!(
                    "timing-region box boundary '{annotation}' cannot be silently dropped in Python FFI output"
                )));
            }
            Operation::ControlFlow { op, .. } => {
                return Err(PyValueError::new_err(format!(
                    "dynamic control_flow operation '{op}' is unsupported in static Python FFI output until Phase 114"
                )));
            }
        }
    }

    let num_logical = res.report.logical_qubits;
    let initial_layout_map = res.layout.initial();
    let final_layout_map = res.layout.final_layout();

    let mut initial_layout = Vec::with_capacity(num_logical);
    let mut final_layout = Vec::with_capacity(num_logical);
    for q_idx in 0..num_logical {
        let q = qcc::QubitId(q_idx);
        let init_p = initial_layout_map.get_physical(q).ok_or_else(|| {
            PyValueError::new_err(format!("missing initial layout mapping for q[{q_idx}]"))
        })?;
        let final_p = final_layout_map.get_physical(q).ok_or_else(|| {
            PyValueError::new_err(format!("missing final layout mapping for q[{q_idx}]"))
        })?;
        initial_layout.push(init_p.index());
        final_layout.push(final_p.index());
    }

    let global_phase = phys_circuit
        .global_phase()
        .eval(&empty_env)
        .map_err(|e| PyValueError::new_err(format!("unbound global phase: {e}")))?;

    let circuit_metrics = CircuitMetrics::compute(phys_circuit);
    let cx_count = circuit_metrics
        .gate_histogram
        .get("cx")
        .copied()
        .unwrap_or(0);
    let cz_count = circuit_metrics
        .gate_histogram
        .get("cz")
        .copied()
        .unwrap_or(0);
    let rzz_count = circuit_metrics
        .gate_histogram
        .get("rzz")
        .copied()
        .unwrap_or(0);
    let ver_status = verification_status_label(&res.report.verification.status).to_string();
    let is_equivalent = matches!(
        res.report.verification.status,
        VerificationStatus::VerifiedEquivalent
    );
    let estimated_fidelity = compute_estimated_fidelity(res);
    let (dd_pulses_inserted, dd_suppressed_idle_ns) = extract_dd_metrics(res);
    let mcmr_reuse_stats = res.mcmr_reuse_stats().map(|s| {
        (
            s.qubits_before,
            s.qubits_after,
            s.resets_inserted,
            s.merges_rejected_cycle,
        )
    });

    Ok(CompiledCircuitResult {
        physical_ops,
        physical_measures,
        num_logical_qubits: num_logical,
        num_physical_qubits: res.report.physical_qubits,
        initial_layout,
        final_layout,
        global_phase,
        gate_count: circuit_metrics.gate_count,
        cx_count,
        cz_count,
        rzz_count,
        router_swaps_inserted: res.report.metrics.router_swaps_inserted,
        depth: res.report.metrics.final_depth,
        is_legal: res.report.legality.is_legal,
        estimated_fidelity,
        dd_pulses_inserted,
        dd_suppressed_idle_ns,
        mcmr_reuse_stats,
        verification_status: ver_status,
        is_equivalent,
        compile_time_ms,
    })
}

/// Compiles a structured logical circuit cleanly in memory without subprocesses or OpenQASM serialization.
#[pyfunction]
#[pyo3(signature = (
    num_qubits,
    ops,
    coupling_edges,
    num_physical_qubits,
    *,
    opt_level = 2,
    elide_swaps = true,
    kak_resynthesis = None,
    routing_candidates = 1,
    routing_objective = "min-swaps",
    global_phase = 0.0,
    num_clbits = 0,
    directed_coupling = false,
    verification_enabled = true,
    threads = None,
    use_vf2_layout = None,
    vf2_post_layout = false,
    score_after_kak = false,
    post_kak_top_k = 4,
    basis_mode = None,
    target_preset = None,
    calibration = None,
    dd_sequence = None,
    enable_phase_polynomial = None,
    enable_pauli_network = None,
    enable_zx_opt = None,
    mcmr_reuse = false,
))]
#[allow(clippy::too_many_arguments)]
fn compile_circuit(
    py: Python<'_>,
    num_qubits: usize,
    ops: Vec<PyOpTuple>,
    coupling_edges: Vec<(usize, usize)>,
    num_physical_qubits: usize,
    opt_level: u8,
    elide_swaps: bool,
    kak_resynthesis: Option<bool>,
    routing_candidates: usize,
    routing_objective: &str,
    global_phase: f64,
    num_clbits: usize,
    directed_coupling: bool,
    verification_enabled: bool,
    threads: Option<usize>,
    use_vf2_layout: Option<bool>,
    vf2_post_layout: bool,
    score_after_kak: bool,
    post_kak_top_k: usize,
    basis_mode: Option<&str>,
    target_preset: Option<&str>,
    calibration: Option<&Bound<'_, PyAny>>,
    dd_sequence: Option<&str>,
    enable_phase_polynomial: Option<bool>,
    enable_pauli_network: Option<bool>,
    enable_zx_opt: Option<bool>,
    mcmr_reuse: bool,
) -> PyResult<CompiledCircuitResult> {
    if num_qubits == 0 {
        return Err(PyValueError::new_err("num_qubits must be at least 1"));
    }
    if num_physical_qubits < num_qubits {
        return Err(PyValueError::new_err(format!(
            "num_physical_qubits ({num_physical_qubits}) < num_qubits ({num_qubits})"
        )));
    }
    if !global_phase.is_finite() {
        return Err(PyValueError::new_err(format!(
            "global_phase must be finite, got {global_phase}"
        )));
    }
    let dd_seq = parse_dd_sequence(dd_sequence)?;

    let mut target = if let Some(preset) = target_preset {
        resolve_target_preset(
            preset,
            num_qubits,
            None,
            Some(num_physical_qubits),
            directed_coupling,
            basis_mode,
        )?
    } else {
        build_uncalibrated_edge_target_with_basis(
            "ffi_target",
            num_physical_qubits,
            &coupling_edges,
            directed_coupling,
            basis_mode,
        )?
    };
    attach_optional_calibration(&mut target, calibration)?;
    let effective_num_physical = target.num_qubits();
    let mut cfg = build_compiler_config(
        opt_level,
        elide_swaps,
        kak_resynthesis,
        routing_candidates,
        routing_objective,
        verification_enabled,
        threads,
        use_vf2_layout,
        vf2_post_layout,
        score_after_kak,
        post_kak_top_k,
        enable_phase_polynomial,
        enable_pauli_network,
        enable_zx_opt,
        mcmr_reuse,
    )?;
    configure_dd_on_target_and_cfg(&mut cfg, &mut target, dd_seq);

    let has_non_unitary_any = ops.iter().any(|(name, _, _)| {
        matches!(
            name.trim().to_ascii_lowercase().as_str(),
            "measure" | "reset"
        )
    });
    let has_barrier = ops
        .iter()
        .any(|(name, _, _)| name.trim().eq_ignore_ascii_case("barrier"));

    if !has_barrier {
        let mut single_cfg = cfg;
        apply_non_unitary_routing_policy(&mut single_cfg, has_non_unitary_any);
        let mut builder = CircuitBuilder::new("ffi_circuit");
        let q_reg = builder
            .add_quantum_register("q", num_qubits)
            .map_err(|e| PyValueError::new_err(e.to_string()))?;
        let q_handles: Vec<QubitHandle> = (0..num_qubits)
            .map(|i| q_reg.q(i))
            .collect::<Result<_, _>>()
            .map_err(|e| PyValueError::new_err(e.to_string()))?;

        let c_handles: Vec<qcc::ClassicalBitHandle> = if num_clbits > 0 {
            let c_reg = builder
                .add_classical_register("c", num_clbits)
                .map_err(|e| PyValueError::new_err(e.to_string()))?;
            (0..num_clbits)
                .map(|i| c_reg.c(i))
                .collect::<Result<_, _>>()
                .map_err(|e| PyValueError::new_err(e.to_string()))?
        } else {
            Vec::new()
        };

        if global_phase != 0.0 {
            builder.set_global_phase(ParameterExpr::constant(global_phase));
        }

        for (name, qubits, params) in &ops {
            append_structured_op(&mut builder, &q_handles, &c_handles, name, qubits, params)?;
        }

        let circuit: Circuit = builder
            .finish()
            .map_err(|e| PyValueError::new_err(format!("circuit validation failed: {e}")))?;

        let (result, compile_time_ms) = py
            .detach(|| {
                let t0 = Instant::now();
                let res = CompilerPipeline::new(single_cfg).compile(&circuit, &target);
                let elapsed = t0.elapsed().as_secs_f64() * 1000.0;
                res.map(|r| (r, elapsed))
            })
            .map_err(|e| PyValueError::new_err(format!("QCC compilation failed: {e}")))?;

        return extract_compiled_result(&result, compile_time_ms);
    }

    // Segment chronologically across barrier fences while chaining explicit layouts
    // (preserving `L_final(seg_k) == L_initial(seg_{k+1})` and exact barrier ordering).
    let mut segments: Vec<Vec<&PyOpTuple>> = vec![Vec::new()];
    let mut barriers: Vec<Vec<usize>> = Vec::new();
    let mut has_non_unitary = false;

    for op in &ops {
        let lname = op.0.trim().to_ascii_lowercase();
        if lname == "barrier" {
            if !op.2.is_empty() {
                return Err(PyValueError::new_err(
                    "operation 'barrier' does not take parameters",
                ));
            }
            let b_qs = if op.1.is_empty() {
                (0..num_qubits).collect()
            } else {
                let mut seen = Vec::with_capacity(op.1.len());
                for &q in &op.1 {
                    if q >= num_qubits {
                        return Err(PyValueError::new_err(format!(
                            "operation 'barrier' qubit index {q} out of bounds for {num_qubits} qubit(s)"
                        )));
                    }
                    if seen.contains(&q) {
                        return Err(PyValueError::new_err(format!(
                            "duplicate operand qubit {q} in 'barrier'"
                        )));
                    }
                    seen.push(q);
                }
                seen
            };
            barriers.push(b_qs);
            segments.push(Vec::new());
        } else {
            if matches!(lname.as_str(), "measure" | "reset") {
                has_non_unitary = true;
            }
            segments
                .last_mut()
                .expect("at least one segment exists")
                .push(op);
        }
    }

    let t0 = Instant::now();
    let mut physical_ops: Vec<PyOpTuple> = Vec::new();
    let mut physical_measures: Vec<(usize, usize)> = Vec::new();
    let mut initial_layout: Option<Vec<usize>> = None;
    let mut current_layout: Option<Vec<usize>> = None;
    let mut total_phase = global_phase;
    let mut phase_applied = false;
    let mut gate_count = 0usize;
    let mut cx_count = 0usize;
    let mut cz_count = 0usize;
    let mut rzz_count = 0usize;
    let mut router_swaps_inserted = 0usize;
    let mut depth = 0usize;
    let mut all_legal = true;
    let mut seg_fidelity: Option<f64> = if target.calibration.is_some() {
        Some(1.0)
    } else {
        None
    };
    let mut total_dd_pulses = 0usize;
    let mut total_dd_suppressed_ns: Option<f64> = None;
    let mut all_segments_equiv =
        verification_enabled && !has_non_unitary && effective_num_physical <= 16;

    for (seg_idx, seg_ops) in segments.iter().enumerate() {
        if !seg_ops.is_empty() {
            let mut builder = CircuitBuilder::new(format!("ffi_seg_{seg_idx}"));
            let q_reg = builder
                .add_quantum_register("q", num_qubits)
                .map_err(|e| PyValueError::new_err(e.to_string()))?;
            let q_handles: Vec<QubitHandle> = (0..num_qubits)
                .map(|i| q_reg.q(i))
                .collect::<Result<_, _>>()
                .map_err(|e| PyValueError::new_err(e.to_string()))?;
            let c_handles: Vec<qcc::ClassicalBitHandle> = if num_clbits > 0 {
                let c_reg = builder
                    .add_classical_register("c", num_clbits)
                    .map_err(|e| PyValueError::new_err(e.to_string()))?;
                (0..num_clbits)
                    .map(|i| c_reg.c(i))
                    .collect::<Result<_, _>>()
                    .map_err(|e| PyValueError::new_err(e.to_string()))?
            } else {
                Vec::new()
            };
            if !phase_applied && global_phase != 0.0 {
                builder.set_global_phase(ParameterExpr::constant(global_phase));
            }
            let mut seg_has_non_unitary = false;
            for &(name, ref qubits, ref params) in seg_ops {
                if matches!(
                    name.trim().to_ascii_lowercase().as_str(),
                    "measure" | "reset"
                ) {
                    seg_has_non_unitary = true;
                }
                append_structured_op(&mut builder, &q_handles, &c_handles, name, qubits, params)?;
            }
            let seg_circuit = builder
                .finish()
                .map_err(|e| PyValueError::new_err(format!("circuit validation failed: {e}")))?;

            let mut seg_cfg = cfg.clone();
            apply_non_unitary_routing_policy(&mut seg_cfg, seg_has_non_unitary);
            if let Some(prev) = &current_layout {
                let phys_ids: Vec<PhysicalQubitId> = prev
                    .iter()
                    .map(|&p| PhysicalQubitId::new(p as u32))
                    .collect();
                let lmap = LayoutMap::from_slice(effective_num_physical, &phys_ids)
                    .map_err(|e| PyValueError::new_err(format!("layout chaining failed: {e}")))?;
                seg_cfg = seg_cfg.with_initial_layout(lmap);
                // Keep exact initial layout on downstream barrier-separated segments.
                if let RouterChoice::MultiCandidate(_) = seg_cfg.router {
                    seg_cfg.router = RouterChoice::default();
                }
            }

            let res = py
                .detach(|| CompilerPipeline::new(seg_cfg).compile(&seg_circuit, &target))
                .map_err(|e| PyValueError::new_err(format!("QCC compilation failed: {e}")))?;
            let ext = extract_compiled_result(&res, 0.0)?;
            if initial_layout.is_none() {
                initial_layout = Some(ext.initial_layout.clone());
            }
            current_layout = Some(ext.final_layout);
            physical_ops.extend(ext.physical_ops);
            physical_measures.extend(ext.physical_measures);
            gate_count += ext.gate_count;
            cx_count += ext.cx_count;
            cz_count += ext.cz_count;
            rzz_count += ext.rzz_count;
            router_swaps_inserted += ext.router_swaps_inserted;
            depth += ext.depth;
            all_legal &= ext.is_legal;
            seg_fidelity = match (seg_fidelity, ext.estimated_fidelity) {
                (Some(acc), Some(f)) => Some((acc * f).clamp(0.0, 1.0)),
                _ => None,
            };
            total_dd_pulses += ext.dd_pulses_inserted;
            if let Some(ns) = ext.dd_suppressed_idle_ns {
                total_dd_suppressed_ns = Some(total_dd_suppressed_ns.unwrap_or(0.0) + ns);
            }
            all_segments_equiv &= ext.is_equivalent;
            if !phase_applied {
                total_phase = ext.global_phase;
                phase_applied = true;
            } else {
                total_phase += ext.global_phase;
            }
        }

        if seg_idx < barriers.len() {
            let layout_ref = current_layout.get_or_insert_with(|| (0..num_qubits).collect());
            if initial_layout.is_none() {
                initial_layout = Some(layout_ref.clone());
            }
            let mapped_barrier: Vec<usize> =
                barriers[seg_idx].iter().map(|&q| layout_ref[q]).collect();
            physical_ops.push(("barrier".to_string(), mapped_barrier, Vec::new()));
        }
    }

    let compile_time_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let init_l = initial_layout.unwrap_or_else(|| (0..num_qubits).collect());
    let final_l = current_layout.unwrap_or_else(|| init_l.clone());
    let (verification_status, is_equivalent) = if !verification_enabled {
        ("disabled".to_string(), false)
    } else if has_non_unitary {
        ("skipped_non_unitary".to_string(), false)
    } else if effective_num_physical > 16 {
        ("skipped_exceeds_qubit_limit".to_string(), false)
    } else if all_segments_equiv {
        ("verified_equivalent".to_string(), true)
    } else {
        ("verified_not_equivalent".to_string(), false)
    };

    Ok(CompiledCircuitResult {
        physical_ops,
        physical_measures,
        num_logical_qubits: num_qubits,
        num_physical_qubits: effective_num_physical,
        initial_layout: init_l,
        final_layout: final_l,
        global_phase: total_phase,
        gate_count,
        cx_count,
        cz_count,
        rzz_count,
        router_swaps_inserted,
        depth,
        is_legal: all_legal,
        estimated_fidelity: seg_fidelity,
        dd_pulses_inserted: total_dd_pulses,
        dd_suppressed_idle_ns: total_dd_suppressed_ns,
        mcmr_reuse_stats: None,
        verification_status,
        is_equivalent,
        compile_time_ms,
    })
}

/// Parses an OpenQASM 3 string in memory, compiles against the target preset or custom coupling
/// edges, and returns `(physical_qasm3_str, CompiledCircuitResult)`.
#[pyfunction]
#[pyo3(signature = (
    qasm_source,
    *,
    target = "linear",
    coupling_edges = None,
    num_physical_qubits = None,
    directed_coupling = false,
    opt_level = 2,
    elide_swaps = true,
    kak_resynthesis = None,
    routing_candidates = 1,
    routing_objective = "min-swaps",
    verification_enabled = true,
    threads = None,
    use_vf2_layout = None,
    vf2_post_layout = false,
    score_after_kak = false,
    post_kak_top_k = 4,
    calibration = None,
    dd_sequence = None,
    enable_phase_polynomial = None,
    enable_pauli_network = None,
    enable_zx_opt = None,
    mcmr_reuse = false,
))]
#[allow(clippy::too_many_arguments)]
fn compile_qasm(
    py: Python<'_>,
    qasm_source: &str,
    target: &str,
    coupling_edges: Option<Vec<(usize, usize)>>,
    num_physical_qubits: Option<usize>,
    directed_coupling: bool,
    opt_level: u8,
    elide_swaps: bool,
    kak_resynthesis: Option<bool>,
    routing_candidates: usize,
    routing_objective: &str,
    verification_enabled: bool,
    threads: Option<usize>,
    use_vf2_layout: Option<bool>,
    vf2_post_layout: bool,
    score_after_kak: bool,
    post_kak_top_k: usize,
    calibration: Option<&Bound<'_, PyAny>>,
    dd_sequence: Option<&str>,
    enable_phase_polynomial: Option<bool>,
    enable_pauli_network: Option<bool>,
    enable_zx_opt: Option<bool>,
    mcmr_reuse: bool,
) -> PyResult<(String, CompiledCircuitResult)> {
    let dd_seq = parse_dd_sequence(dd_sequence)?;
    let lower_res = lower_qasm_str(qasm_source, Some("py_qasm"), None);
    if !lower_res.is_ok() {
        let msgs: Vec<String> = lower_res
            .diagnostics
            .iter()
            .map(ToString::to_string)
            .collect();
        return Err(PyValueError::new_err(format!(
            "OpenQASM 3 lowering failed: {}",
            msgs.join("; ")
        )));
    }
    let circuit = lower_res
        .output
        .ok_or_else(|| PyValueError::new_err("OpenQASM 3 lowering produced no circuit"))?;

    let mut target_obj = resolve_target_preset(
        target,
        circuit.num_qubits(),
        coupling_edges.as_deref(),
        num_physical_qubits,
        directed_coupling,
        None,
    )?;
    attach_optional_calibration(&mut target_obj, calibration)?;

    let is_circuit_non_unitary = circuit.graph.nodes().any(|n| {
        matches!(
            n.operation,
            Operation::Measure { .. } | Operation::Reset { .. }
        )
    });
    let mut cfg = build_compiler_config(
        opt_level,
        elide_swaps,
        kak_resynthesis,
        routing_candidates,
        routing_objective,
        verification_enabled,
        threads,
        use_vf2_layout,
        vf2_post_layout,
        score_after_kak,
        post_kak_top_k,
        enable_phase_polynomial,
        enable_pauli_network,
        enable_zx_opt,
        mcmr_reuse,
    )?;
    configure_dd_on_target_and_cfg(&mut cfg, &mut target_obj, dd_seq);
    apply_non_unitary_routing_policy(&mut cfg, is_circuit_non_unitary);

    let (result, emitted_qasm, compile_time_ms) = py
        .detach(|| -> Result<(CompilationResult, String, f64), String> {
            let t0 = Instant::now();
            let res = CompilerPipeline::new(cfg)
                .compile(&circuit, &target_obj)
                .map_err(|e| format!("QCC compilation failed: {e}"))?;
            let elapsed = t0.elapsed().as_secs_f64() * 1000.0;
            let qasm = emit_openqasm(res.circuit())
                .map_err(|e| format!("OpenQASM 3 emission failed: {e}"))?;
            Ok((res, qasm, elapsed))
        })
        .map_err(PyValueError::new_err)?;

    let compiled = extract_compiled_result(&result, compile_time_ms)?;
    Ok((emitted_qasm, compiled))
}

fn append_batched_op(
    builder: &mut CircuitBuilder,
    q_handles: &[QubitHandle],
    c_handles: &[qcc::ClassicalBitHandle],
    op: &DecodedOp<'_>,
) -> PyResult<()> {
    let map_err = |e: qcc::BuilderError| PyValueError::new_err(e.to_string());
    let qs_usize: Vec<usize> = op.qubits.iter().map(|&q| q as usize).collect();
    let get_q = |idx: usize, name: &str| -> PyResult<QubitHandle> {
        q_handles.get(idx).copied().ok_or_else(|| {
            PyValueError::new_err(format!(
                "operation '{name}' references qubit index {idx} out of bounds for {} qubit(s)",
                q_handles.len()
            ))
        })
    };

    let code = if op.op_code == OP_CUSTOM {
        let raw = op.custom_name.unwrap_or("");
        name_to_opcode(&raw.trim().to_ascii_lowercase())
    } else {
        op.op_code
    };

    match code {
        OP_RZ => {
            expect_arity("rz", &qs_usize, 1, op.params, 1)?;
            builder
                .rz(
                    get_q(qs_usize[0], "rz")?,
                    ParameterExpr::constant(op.params[0]),
                )
                .map_err(map_err)?;
        }
        OP_SX => {
            expect_arity("sx", &qs_usize, 1, op.params, 0)?;
            builder
                .custom_gate("sx", &[get_q(qs_usize[0], "sx")?], vec![])
                .map_err(map_err)?;
        }
        OP_SXDG => {
            expect_arity("sxdg", &qs_usize, 1, op.params, 0)?;
            let q = get_q(qs_usize[0], "sxdg")?;
            for _ in 0..3 {
                builder.custom_gate("sx", &[q], vec![]).map_err(map_err)?;
            }
        }
        OP_RX => {
            expect_arity("rx", &qs_usize, 1, op.params, 1)?;
            builder
                .rx(
                    get_q(qs_usize[0], "rx")?,
                    ParameterExpr::constant(op.params[0]),
                )
                .map_err(map_err)?;
        }
        OP_RY => {
            expect_arity("ry", &qs_usize, 1, op.params, 1)?;
            builder
                .ry(
                    get_q(qs_usize[0], "ry")?,
                    ParameterExpr::constant(op.params[0]),
                )
                .map_err(map_err)?;
        }
        OP_X => {
            expect_arity("x", &qs_usize, 1, op.params, 0)?;
            builder.x(get_q(qs_usize[0], "x")?).map_err(map_err)?;
        }
        OP_Y => {
            expect_arity("y", &qs_usize, 1, op.params, 0)?;
            builder.y(get_q(qs_usize[0], "y")?).map_err(map_err)?;
        }
        OP_Z => {
            expect_arity("z", &qs_usize, 1, op.params, 0)?;
            builder.z(get_q(qs_usize[0], "z")?).map_err(map_err)?;
        }
        OP_H => {
            expect_arity("h", &qs_usize, 1, op.params, 0)?;
            builder.h(get_q(qs_usize[0], "h")?).map_err(map_err)?;
        }
        OP_S => {
            expect_arity("s", &qs_usize, 1, op.params, 0)?;
            builder.s(get_q(qs_usize[0], "s")?).map_err(map_err)?;
        }
        OP_SDG => {
            expect_arity("sdg", &qs_usize, 1, op.params, 0)?;
            builder.sdg(get_q(qs_usize[0], "sdg")?).map_err(map_err)?;
        }
        OP_T => {
            expect_arity("t", &qs_usize, 1, op.params, 0)?;
            builder.t(get_q(qs_usize[0], "t")?).map_err(map_err)?;
        }
        OP_TDG => {
            expect_arity("tdg", &qs_usize, 1, op.params, 0)?;
            builder.tdg(get_q(qs_usize[0], "tdg")?).map_err(map_err)?;
        }
        OP_ID => {
            expect_arity("id", &qs_usize, 1, op.params, 0)?;
            builder
                .id_gate(get_q(qs_usize[0], "id")?)
                .map_err(map_err)?;
        }
        OP_P | OP_U1 => {
            expect_arity("p", &qs_usize, 1, op.params, 1)?;
            builder
                .custom_gate(
                    "u3",
                    &[get_q(qs_usize[0], "p")?],
                    vec![
                        ParameterExpr::constant(0.0),
                        ParameterExpr::constant(0.0),
                        ParameterExpr::constant(op.params[0]),
                    ],
                )
                .map_err(map_err)?;
        }
        OP_U | OP_U3 => {
            expect_arity("u3", &qs_usize, 1, op.params, 3)?;
            builder
                .custom_gate(
                    "u3",
                    &[get_q(qs_usize[0], "u3")?],
                    vec![
                        ParameterExpr::constant(op.params[0]),
                        ParameterExpr::constant(op.params[1]),
                        ParameterExpr::constant(op.params[2]),
                    ],
                )
                .map_err(map_err)?;
        }
        OP_CX => {
            expect_arity("cx", &qs_usize, 2, op.params, 0)?;
            builder
                .cx(get_q(qs_usize[0], "cx")?, get_q(qs_usize[1], "cx")?)
                .map_err(map_err)?;
        }
        OP_CZ => {
            expect_arity("cz", &qs_usize, 2, op.params, 0)?;
            builder
                .cz(get_q(qs_usize[0], "cz")?, get_q(qs_usize[1], "cz")?)
                .map_err(map_err)?;
        }
        OP_CY => {
            expect_arity("cy", &qs_usize, 2, op.params, 0)?;
            let q0 = get_q(qs_usize[0], "cy")?;
            let q1 = get_q(qs_usize[1], "cy")?;
            if q0 == q1 {
                return Err(PyValueError::new_err("duplicate operand qubit in 'cy'"));
            }
            builder.sdg(q1).map_err(map_err)?;
            builder.cx(q0, q1).map_err(map_err)?;
            builder.s(q1).map_err(map_err)?;
        }
        OP_CS => {
            expect_arity("cs", &qs_usize, 2, op.params, 0)?;
            let q0 = get_q(qs_usize[0], "cs")?;
            let q1 = get_q(qs_usize[1], "cs")?;
            if q0 == q1 {
                return Err(PyValueError::new_err("duplicate operand qubit in 'cs'"));
            }
            let qtr = std::f64::consts::FRAC_PI_4;
            builder
                .rz(q0, ParameterExpr::constant(qtr))
                .map_err(map_err)?;
            builder.cx(q0, q1).map_err(map_err)?;
            builder
                .rz(q1, ParameterExpr::constant(-qtr))
                .map_err(map_err)?;
            builder.cx(q0, q1).map_err(map_err)?;
            builder
                .rz(q1, ParameterExpr::constant(qtr))
                .map_err(map_err)?;
        }
        OP_CSDG => {
            expect_arity("csdg", &qs_usize, 2, op.params, 0)?;
            let q0 = get_q(qs_usize[0], "csdg")?;
            let q1 = get_q(qs_usize[1], "csdg")?;
            if q0 == q1 {
                return Err(PyValueError::new_err("duplicate operand qubit in 'csdg'"));
            }
            let qtr = std::f64::consts::FRAC_PI_4;
            builder
                .rz(q0, ParameterExpr::constant(-qtr))
                .map_err(map_err)?;
            builder.cx(q0, q1).map_err(map_err)?;
            builder
                .rz(q1, ParameterExpr::constant(qtr))
                .map_err(map_err)?;
            builder.cx(q0, q1).map_err(map_err)?;
            builder
                .rz(q1, ParameterExpr::constant(-qtr))
                .map_err(map_err)?;
        }
        OP_CSX => {
            expect_arity("csx", &qs_usize, 2, op.params, 0)?;
            let q0 = get_q(qs_usize[0], "csx")?;
            let q1 = get_q(qs_usize[1], "csx")?;
            if q0 == q1 {
                return Err(PyValueError::new_err("duplicate operand qubit in 'csx'"));
            }
            let qtr = std::f64::consts::FRAC_PI_4;
            builder.h(q1).map_err(map_err)?;
            builder
                .rz(q0, ParameterExpr::constant(qtr))
                .map_err(map_err)?;
            builder.cx(q0, q1).map_err(map_err)?;
            builder
                .rz(q1, ParameterExpr::constant(-qtr))
                .map_err(map_err)?;
            builder.cx(q0, q1).map_err(map_err)?;
            builder
                .rz(q1, ParameterExpr::constant(qtr))
                .map_err(map_err)?;
            builder.h(q1).map_err(map_err)?;
        }
        OP_DCX => {
            expect_arity("dcx", &qs_usize, 2, op.params, 0)?;
            let q0 = get_q(qs_usize[0], "dcx")?;
            let q1 = get_q(qs_usize[1], "dcx")?;
            if q0 == q1 {
                return Err(PyValueError::new_err("duplicate operand qubit in 'dcx'"));
            }
            builder.cx(q0, q1).map_err(map_err)?;
            builder.cx(q1, q0).map_err(map_err)?;
        }
        OP_ISWAP => {
            expect_arity("iswap", &qs_usize, 2, op.params, 0)?;
            let q0 = get_q(qs_usize[0], "iswap")?;
            let q1 = get_q(qs_usize[1], "iswap")?;
            if q0 == q1 {
                return Err(PyValueError::new_err("duplicate operand qubit in 'iswap'"));
            }
            builder
                .custom_gate("iswap", &[q0, q1], vec![])
                .map_err(map_err)?;
        }
        OP_RXX => {
            expect_arity("rxx", &qs_usize, 2, op.params, 1)?;
            let q0 = get_q(qs_usize[0], "rxx")?;
            let q1 = get_q(qs_usize[1], "rxx")?;
            if q0 == q1 {
                return Err(PyValueError::new_err("duplicate operand qubit in 'rxx'"));
            }
            builder
                .custom_gate(
                    "rxx",
                    &[q0, q1],
                    vec![ParameterExpr::constant(op.params[0])],
                )
                .map_err(map_err)?;
        }
        OP_ECR => {
            expect_arity("ecr", &qs_usize, 2, op.params, 0)?;
            let q0 = get_q(qs_usize[0], "ecr")?;
            let q1 = get_q(qs_usize[1], "ecr")?;
            if q0 == q1 {
                return Err(PyValueError::new_err("duplicate operand qubit in 'ecr'"));
            }
            builder
                .custom_gate("ecr", &[q0, q1], vec![])
                .map_err(map_err)?;
        }
        OP_RYY => {
            expect_arity("ryy", &qs_usize, 2, op.params, 1)?;
            let q0 = get_q(qs_usize[0], "ryy")?;
            let q1 = get_q(qs_usize[1], "ryy")?;
            if q0 == q1 {
                return Err(PyValueError::new_err("duplicate operand qubit in 'ryy'"));
            }
            let hp = std::f64::consts::FRAC_PI_2;
            builder
                .rx(q0, ParameterExpr::constant(hp))
                .map_err(map_err)?;
            builder
                .rx(q1, ParameterExpr::constant(hp))
                .map_err(map_err)?;
            builder.cx(q0, q1).map_err(map_err)?;
            builder
                .rz(q1, ParameterExpr::constant(op.params[0]))
                .map_err(map_err)?;
            builder.cx(q0, q1).map_err(map_err)?;
            builder
                .rx(q0, ParameterExpr::constant(-hp))
                .map_err(map_err)?;
            builder
                .rx(q1, ParameterExpr::constant(-hp))
                .map_err(map_err)?;
        }
        OP_SWAP => {
            expect_arity("swap", &qs_usize, 2, op.params, 0)?;
            builder
                .swap(get_q(qs_usize[0], "swap")?, get_q(qs_usize[1], "swap")?)
                .map_err(map_err)?;
        }
        OP_CP => {
            expect_arity("cp", &qs_usize, 2, op.params, 1)?;
            let q0 = get_q(qs_usize[0], "cp")?;
            let q1 = get_q(qs_usize[1], "cp")?;
            if q0 == q1 {
                return Err(PyValueError::new_err("duplicate operand qubit in 'cp'"));
            }
            builder
                .custom_gate("cp", &[q0, q1], vec![ParameterExpr::constant(op.params[0])])
                .map_err(map_err)?;
        }
        OP_CRZ => {
            expect_arity("crz", &qs_usize, 2, op.params, 1)?;
            let q0 = get_q(qs_usize[0], "crz")?;
            let q1 = get_q(qs_usize[1], "crz")?;
            if q0 == q1 {
                return Err(PyValueError::new_err("duplicate operand qubit in 'crz'"));
            }
            builder
                .custom_gate(
                    "crz",
                    &[q0, q1],
                    vec![ParameterExpr::constant(op.params[0])],
                )
                .map_err(map_err)?;
        }
        OP_CCX => {
            expect_arity("ccx", &qs_usize, 3, op.params, 0)?;
            let qs = resolve_q_handles(q_handles, &qs_usize, "ccx")?;
            builder.custom_gate("ccx", &qs, vec![]).map_err(map_err)?;
        }
        OP_MEASURE => {
            if qs_usize.len() != 1 || op.clbit < 0 || !op.params.is_empty() {
                return Err(PyValueError::new_err(format!(
                    "operation 'measure' expects 1 qubit, clbit >= 0, and 0 params (got qubits={qs_usize:?}, clbit={}, params={:?})",
                    op.clbit, op.params
                )));
            }
            let q = get_q(qs_usize[0], "measure")?;
            let c_idx = op.clbit as usize;
            let c = c_handles.get(c_idx).copied().ok_or_else(|| {
                PyValueError::new_err(format!(
                    "operation 'measure' clbit index {c_idx} out of bounds for {} classical bit(s)",
                    c_handles.len()
                ))
            })?;
            builder.measure(q, c).map_err(map_err)?;
        }
        OP_RESET => {
            expect_arity("reset", &qs_usize, 1, op.params, 0)?;
            builder
                .reset(get_q(qs_usize[0], "reset")?)
                .map_err(map_err)?;
        }
        OP_BARRIER => {
            if !op.params.is_empty() {
                return Err(PyValueError::new_err(
                    "operation 'barrier' does not take parameters",
                ));
            }
            let qs = if qs_usize.is_empty() {
                q_handles.to_vec()
            } else {
                resolve_q_handles(q_handles, &qs_usize, "barrier")?
            };
            builder.barrier(&qs).map_err(map_err)?;
        }
        OP_RZZ => {
            expect_arity("rzz", &qs_usize, 2, op.params, 1)?;
            let q0 = get_q(qs_usize[0], "rzz")?;
            let q1 = get_q(qs_usize[1], "rzz")?;
            if q0 == q1 {
                return Err(PyValueError::new_err("duplicate operand qubit in 'rzz'"));
            }
            builder
                .custom_gate(
                    "rzz",
                    &[q0, q1],
                    vec![ParameterExpr::constant(op.params[0])],
                )
                .map_err(map_err)?;
        }
        other => {
            let label = op
                .custom_name
                .or_else(|| opcode_to_name(other))
                .unwrap_or("<unknown>");
            return Err(PyValueError::new_err(format!(
                "unsupported QCC gate or instruction '{label}' (opcode {other})"
            )));
        }
    }
    Ok(())
}

fn extract_batched_result(
    res: &CompilationResult,
    rust_compile_ms: f64,
) -> PyResult<BatchedCompileResult> {
    let phys_circuit = res.circuit();
    let ordered = phys_circuit
        .graph
        .ordered_nodes()
        .map_err(|e| PyValueError::new_err(format!("failed to traverse physical DAG: {e}")))?;

    let empty_env = HashMap::new();
    let cap = ordered.len();
    let mut op_codes = Vec::with_capacity(cap);
    let mut q0 = Vec::with_capacity(cap);
    let mut q1 = Vec::with_capacity(cap);
    let mut qubits_extra = Vec::new();
    let mut extra_offsets = Vec::new();
    let mut param_offsets = Vec::with_capacity(cap + 1);
    param_offsets.push(0u32);
    let mut params = Vec::with_capacity(cap);
    let mut custom_names = Vec::new();
    let mut physical_measures = Vec::new();
    let mut has_extra = false;

    for node in ordered {
        match &node.operation {
            Operation::Gate {
                gate_name,
                qubits,
                parameters,
            } => {
                let code = name_to_opcode(gate_name);
                if code == OP_CUSTOM {
                    custom_names.push(gate_name.clone());
                }
                op_codes.push(code);
                match qubits.len() {
                    0 => {
                        q0.push(NO_QUBIT);
                        q1.push(NO_QUBIT);
                    }
                    1 => {
                        q0.push(qubits[0].0 as u32);
                        q1.push(NO_QUBIT);
                    }
                    2 => {
                        q0.push(qubits[0].0 as u32);
                        q1.push(qubits[1].0 as u32);
                    }
                    _ => {
                        if !has_extra {
                            extra_offsets.resize(op_codes.len(), 0u32);
                            has_extra = true;
                        }
                        q0.push(NO_QUBIT);
                        q1.push(NO_QUBIT);
                        for q in qubits {
                            qubits_extra.push(q.0 as u32);
                        }
                    }
                }
                if has_extra && extra_offsets.len() < op_codes.len() + 1 {
                    extra_offsets.push(qubits_extra.len() as u32);
                }
                for p in parameters {
                    let val = p.eval(&empty_env).map_err(|e| {
                        PyValueError::new_err(format!(
                            "unbound parameter in physical gate '{gate_name}': {e}"
                        ))
                    })?;
                    params.push(val);
                }
                param_offsets.push(params.len() as u32);
            }
            Operation::Measure { qubit, destination } => {
                op_codes.push(OP_MEASURE);
                q0.push(qubit.0 as u32);
                q1.push(destination.0 as u32);
                if has_extra {
                    extra_offsets.push(qubits_extra.len() as u32);
                }
                param_offsets.push(params.len() as u32);
                physical_measures.push((qubit.0, destination.0));
            }
            Operation::Reset { qubit } => {
                op_codes.push(OP_RESET);
                q0.push(qubit.0 as u32);
                q1.push(NO_QUBIT);
                if has_extra {
                    extra_offsets.push(qubits_extra.len() as u32);
                }
                param_offsets.push(params.len() as u32);
            }
            Operation::Barrier { qubits } => {
                if !has_extra {
                    extra_offsets.resize(op_codes.len() + 1, 0u32);
                    has_extra = true;
                }
                op_codes.push(OP_BARRIER);
                q0.push(NO_QUBIT);
                q1.push(NO_QUBIT);
                for q in qubits {
                    qubits_extra.push(q.0 as u32);
                }
                extra_offsets.push(qubits_extra.len() as u32);
                param_offsets.push(params.len() as u32);
            }
            Operation::Classical { name, .. } => {
                return Err(PyValueError::new_err(format!(
                    "unexpected classical operation '{name}' in compiled physical circuit"
                )));
            }
            Operation::BoxBoundary { annotation, .. } => {
                return Err(PyValueError::new_err(format!(
                    "timing-region box boundary '{annotation}' cannot be silently dropped in Python FFI output"
                )));
            }
            Operation::ControlFlow { op, .. } => {
                return Err(PyValueError::new_err(format!(
                    "dynamic control_flow operation '{op}' is unsupported in static Python FFI output until Phase 114"
                )));
            }
        }
    }

    let num_logical = res.report.logical_qubits;
    let initial_layout_map = res.layout.initial();
    let final_layout_map = res.layout.final_layout();

    let mut initial_layout = Vec::with_capacity(num_logical);
    let mut final_layout = Vec::with_capacity(num_logical);
    for q_idx in 0..num_logical {
        let q = qcc::QubitId(q_idx);
        let init_p = initial_layout_map.get_physical(q).ok_or_else(|| {
            PyValueError::new_err(format!("missing initial layout mapping for q[{q_idx}]"))
        })?;
        let final_p = final_layout_map.get_physical(q).ok_or_else(|| {
            PyValueError::new_err(format!("missing final layout mapping for q[{q_idx}]"))
        })?;
        initial_layout.push(init_p.index());
        final_layout.push(final_p.index());
    }

    let global_phase = phys_circuit
        .global_phase()
        .eval(&empty_env)
        .map_err(|e| PyValueError::new_err(format!("unbound global phase: {e}")))?;

    let circuit_metrics = CircuitMetrics::compute(phys_circuit);
    let cx_count = circuit_metrics
        .gate_histogram
        .get("cx")
        .copied()
        .unwrap_or(0);
    let cz_count = circuit_metrics
        .gate_histogram
        .get("cz")
        .copied()
        .unwrap_or(0);
    let rzz_count = circuit_metrics
        .gate_histogram
        .get("rzz")
        .copied()
        .unwrap_or(0);
    let ver_status = verification_status_label(&res.report.verification.status).to_string();
    let is_equivalent = matches!(
        res.report.verification.status,
        VerificationStatus::VerifiedEquivalent
    );
    let estimated_fidelity = compute_estimated_fidelity(res);
    let (dd_pulses_inserted, dd_suppressed_idle_ns) = extract_dd_metrics(res);

    Ok(BatchedCompileResult {
        op_codes,
        q0,
        q1,
        qubits_extra,
        extra_offsets,
        param_offsets,
        params,
        custom_names,
        physical_measures,
        num_logical_qubits: num_logical,
        num_physical_qubits: res.report.physical_qubits,
        initial_layout,
        final_layout,
        global_phase,
        gate_count: circuit_metrics.gate_count,
        cx_count,
        cz_count,
        rzz_count,
        router_swaps_inserted: res.report.metrics.router_swaps_inserted,
        depth: res.report.metrics.final_depth,
        is_legal: res.report.legality.is_legal,
        estimated_fidelity,
        dd_pulses_inserted,
        dd_suppressed_idle_ns,
        verification_status: ver_status,
        is_equivalent,
        rust_compile_ms,
    })
}

/// Compiles a flat-buffer batched logical circuit in memory with the Python GIL released during Rust compilation.
#[pyfunction]
#[pyo3(signature = (
    num_qubits,
    op_codes,
    qubit_offsets,
    qubits,
    param_offsets,
    params,
    clbit_targets,
    custom_names,
    coupling_edges,
    num_physical_qubits,
    *,
    opt_level = 2,
    elide_swaps = true,
    kak_resynthesis = None,
    routing_candidates = 1,
    routing_objective = "min-swaps",
    global_phase = 0.0,
    num_clbits = 0,
    directed_coupling = false,
    verification_enabled = true,
    threads = None,
    use_vf2_layout = None,
    vf2_post_layout = false,
    score_after_kak = false,
    post_kak_top_k = 4,
    basis_mode = None,
    target_preset = None,
    calibration = None,
    dd_sequence = None,
    enable_phase_polynomial = None,
    enable_pauli_network = None,
    enable_zx_opt = None,
    mcmr_reuse = false,
    initial_layout = None,
))]
#[allow(clippy::too_many_arguments)]
fn compile_circuit_batched(
    py: Python<'_>,
    num_qubits: usize,
    op_codes: Vec<u16>,
    qubit_offsets: Vec<u32>,
    qubits: Vec<u32>,
    param_offsets: Vec<u32>,
    params: Vec<f64>,
    clbit_targets: Vec<i32>,
    custom_names: Vec<String>,
    coupling_edges: Vec<(usize, usize)>,
    num_physical_qubits: usize,
    opt_level: u8,
    elide_swaps: bool,
    kak_resynthesis: Option<bool>,
    routing_candidates: usize,
    routing_objective: &str,
    global_phase: f64,
    num_clbits: usize,
    directed_coupling: bool,
    verification_enabled: bool,
    threads: Option<usize>,
    use_vf2_layout: Option<bool>,
    vf2_post_layout: bool,
    score_after_kak: bool,
    post_kak_top_k: usize,
    basis_mode: Option<&str>,
    target_preset: Option<&str>,
    calibration: Option<&Bound<'_, PyAny>>,
    dd_sequence: Option<&str>,
    enable_phase_polynomial: Option<bool>,
    enable_pauli_network: Option<bool>,
    enable_zx_opt: Option<bool>,
    mcmr_reuse: bool,
    initial_layout: Option<Vec<usize>>,
) -> PyResult<BatchedCompileResult> {
    if num_qubits == 0 {
        return Err(PyValueError::new_err("num_qubits must be at least 1"));
    }
    if num_physical_qubits < num_qubits {
        return Err(PyValueError::new_err(format!(
            "num_physical_qubits ({num_physical_qubits}) < num_qubits ({num_qubits})"
        )));
    }
    if !global_phase.is_finite() {
        return Err(PyValueError::new_err(format!(
            "global_phase must be finite, got {global_phase}"
        )));
    }
    let dd_seq = parse_dd_sequence(dd_sequence)?;

    let decoded = decode_batched_ops(
        &op_codes,
        &qubit_offsets,
        &qubits,
        &param_offsets,
        &params,
        &clbit_targets,
        &custom_names,
    )?;

    let mut target = if let Some(preset) = target_preset {
        resolve_target_preset(
            preset,
            num_qubits,
            None,
            Some(num_physical_qubits),
            directed_coupling,
            basis_mode,
        )?
    } else {
        build_uncalibrated_edge_target_with_basis(
            "ffi_target",
            num_physical_qubits,
            &coupling_edges,
            directed_coupling,
            basis_mode,
        )?
    };
    attach_optional_calibration(&mut target, calibration)?;
    let effective_num_physical = target.num_qubits();
    let mut cfg = build_compiler_config(
        opt_level,
        elide_swaps,
        kak_resynthesis,
        routing_candidates,
        routing_objective,
        verification_enabled,
        threads,
        use_vf2_layout,
        vf2_post_layout,
        score_after_kak,
        post_kak_top_k,
        enable_phase_polynomial,
        enable_pauli_network,
        enable_zx_opt,
        mcmr_reuse,
    )?;
    configure_dd_on_target_and_cfg(&mut cfg, &mut target, dd_seq);
    let explicit_init_layout = if let Some(ref raw_layout) = initial_layout {
        if raw_layout.len() != num_qubits {
            return Err(PyValueError::new_err(format!(
                "initial_layout length ({}) must equal num_qubits ({num_qubits})",
                raw_layout.len()
            )));
        }
        let phys_ids: Vec<PhysicalQubitId> = raw_layout
            .iter()
            .map(|&p| PhysicalQubitId::new(p as u32))
            .collect();
        let lmap = LayoutMap::from_slice(effective_num_physical, &phys_ids)
            .map_err(|e| PyValueError::new_err(format!("invalid initial_layout: {e}")))?;
        cfg = cfg.with_initial_layout(lmap);
        cfg.use_vf2_layout = false;
        cfg.elide_swaps = false;
        cfg.optimization.elide_swaps = false;
        match &mut cfg.router {
            RouterChoice::Sabre(sabre) => {
                sabre.refinement_rounds = 1;
                sabre.internal_trials = 1;
            }
            RouterChoice::MultiCandidate(mc) => {
                mc.sabre_base_config.refinement_rounds = 1;
                mc.sabre_base_config.internal_trials = 1;
            }
            RouterChoice::Baseline(_) => {}
        }
        Some(raw_layout.clone())
    } else {
        None
    };

    let has_non_unitary_any = decoded
        .iter()
        .any(|op| matches!(op.op_code, OP_MEASURE | OP_RESET));
    let has_barrier = decoded.iter().any(|op| op.op_code == OP_BARRIER);

    if !has_barrier {
        let mut single_cfg = cfg;
        apply_non_unitary_routing_policy(&mut single_cfg, has_non_unitary_any);
        let mut builder = CircuitBuilder::new("ffi_batched");
        let q_reg = builder
            .add_quantum_register("q", num_qubits)
            .map_err(|e| PyValueError::new_err(e.to_string()))?;
        let q_handles: Vec<QubitHandle> = (0..num_qubits)
            .map(|i| q_reg.q(i))
            .collect::<Result<_, _>>()
            .map_err(|e| PyValueError::new_err(e.to_string()))?;
        let c_handles: Vec<qcc::ClassicalBitHandle> = if num_clbits > 0 {
            let c_reg = builder
                .add_classical_register("c", num_clbits)
                .map_err(|e| PyValueError::new_err(e.to_string()))?;
            (0..num_clbits)
                .map(|i| c_reg.c(i))
                .collect::<Result<_, _>>()
                .map_err(|e| PyValueError::new_err(e.to_string()))?
        } else {
            Vec::new()
        };
        if global_phase != 0.0 {
            builder.set_global_phase(ParameterExpr::constant(global_phase));
        }
        for op in &decoded {
            append_batched_op(&mut builder, &q_handles, &c_handles, op)?;
        }
        let circuit: Circuit = builder
            .finish()
            .map_err(|e| PyValueError::new_err(format!("circuit validation failed: {e}")))?;

        let (result, compile_time_ms) = py
            .detach(|| {
                let t0 = Instant::now();
                let res = CompilerPipeline::new(single_cfg).compile(&circuit, &target);
                let elapsed = t0.elapsed().as_secs_f64() * 1000.0;
                res.map(|r| (r, elapsed))
            })
            .map_err(|e| PyValueError::new_err(format!("QCC compilation failed: {e}")))?;

        return extract_batched_result(&result, compile_time_ms);
    }

    // Barrier-segmented compilation with explicit layout chaining.
    let mut segments: Vec<Vec<&DecodedOp<'_>>> = vec![Vec::new()];
    let mut barriers: Vec<Vec<usize>> = Vec::new();
    let mut has_non_unitary = false;

    for op in &decoded {
        if op.op_code == OP_BARRIER {
            if !op.params.is_empty() {
                return Err(PyValueError::new_err(
                    "operation 'barrier' does not take parameters",
                ));
            }
            let b_qs = if op.qubits.is_empty() {
                (0..num_qubits).collect()
            } else {
                let mut seen = Vec::with_capacity(op.qubits.len());
                for &q_u32 in op.qubits {
                    let q = q_u32 as usize;
                    if q >= num_qubits {
                        return Err(PyValueError::new_err(format!(
                            "operation 'barrier' qubit index {q} out of bounds for {num_qubits} qubit(s)"
                        )));
                    }
                    if seen.contains(&q) {
                        return Err(PyValueError::new_err(format!(
                            "duplicate operand qubit {q} in 'barrier'"
                        )));
                    }
                    seen.push(q);
                }
                seen
            };
            barriers.push(b_qs);
            segments.push(Vec::new());
        } else {
            if matches!(op.op_code, OP_MEASURE | OP_RESET) {
                has_non_unitary = true;
            }
            segments
                .last_mut()
                .expect("at least one segment exists")
                .push(op);
        }
    }

    let t0 = Instant::now();
    let mut out_op_codes = Vec::new();
    let mut out_q0 = Vec::new();
    let mut out_q1 = Vec::new();
    let mut out_qubits_extra = Vec::new();
    let mut out_extra_offsets = vec![0u32];
    let mut out_param_offsets = vec![0u32];
    let mut out_params = Vec::new();
    let mut out_custom_names = Vec::new();
    let mut physical_measures = Vec::new();
    let mut initial_layout: Option<Vec<usize>> = explicit_init_layout.clone();
    let mut current_layout: Option<Vec<usize>> = explicit_init_layout;
    let mut total_phase = global_phase;
    let mut phase_applied = false;
    let mut gate_count = 0usize;
    let mut cx_count = 0usize;
    let mut cz_count = 0usize;
    let mut rzz_count = 0usize;
    let mut router_swaps_inserted = 0usize;
    let mut depth = 0usize;
    let mut all_legal = true;
    let mut seg_fidelity: Option<f64> = if target.calibration.is_some() {
        Some(1.0)
    } else {
        None
    };
    let mut total_dd_pulses = 0usize;
    let mut total_dd_suppressed_ns: Option<f64> = None;
    let mut all_segments_equiv =
        verification_enabled && !has_non_unitary && effective_num_physical <= 16;

    for (seg_idx, seg_ops) in segments.iter().enumerate() {
        if !seg_ops.is_empty() {
            let mut builder = CircuitBuilder::new(format!("ffi_bseg_{seg_idx}"));
            let q_reg = builder
                .add_quantum_register("q", num_qubits)
                .map_err(|e| PyValueError::new_err(e.to_string()))?;
            let q_handles: Vec<QubitHandle> = (0..num_qubits)
                .map(|i| q_reg.q(i))
                .collect::<Result<_, _>>()
                .map_err(|e| PyValueError::new_err(e.to_string()))?;
            let c_handles: Vec<qcc::ClassicalBitHandle> = if num_clbits > 0 {
                let c_reg = builder
                    .add_classical_register("c", num_clbits)
                    .map_err(|e| PyValueError::new_err(e.to_string()))?;
                (0..num_clbits)
                    .map(|i| c_reg.c(i))
                    .collect::<Result<_, _>>()
                    .map_err(|e| PyValueError::new_err(e.to_string()))?
            } else {
                Vec::new()
            };
            if !phase_applied && global_phase != 0.0 {
                builder.set_global_phase(ParameterExpr::constant(global_phase));
            }
            let mut seg_non_unitary = false;
            for op in seg_ops {
                if matches!(op.op_code, OP_MEASURE | OP_RESET) {
                    seg_non_unitary = true;
                }
                append_batched_op(&mut builder, &q_handles, &c_handles, op)?;
            }
            let seg_circuit = builder
                .finish()
                .map_err(|e| PyValueError::new_err(format!("circuit validation failed: {e}")))?;

            let mut seg_cfg = cfg.clone();
            apply_non_unitary_routing_policy(&mut seg_cfg, seg_non_unitary);
            if let Some(prev) = &current_layout {
                let phys_ids: Vec<PhysicalQubitId> = prev
                    .iter()
                    .map(|&p| PhysicalQubitId::new(p as u32))
                    .collect();
                let lmap = LayoutMap::from_slice(effective_num_physical, &phys_ids)
                    .map_err(|e| PyValueError::new_err(format!("layout chaining failed: {e}")))?;
                seg_cfg = seg_cfg.with_initial_layout(lmap);
                if let RouterChoice::MultiCandidate(_) = seg_cfg.router {
                    seg_cfg.router = RouterChoice::default();
                }
            }

            let res = py
                .detach(|| CompilerPipeline::new(seg_cfg).compile(&seg_circuit, &target))
                .map_err(|e| PyValueError::new_err(format!("QCC compilation failed: {e}")))?;
            let ext = extract_batched_result(&res, 0.0)?;
            if initial_layout.is_none() {
                initial_layout = Some(ext.initial_layout.clone());
            }
            current_layout = Some(ext.final_layout);

            let p_base = out_params.len() as u32;
            let e_base = out_qubits_extra.len() as u32;
            out_op_codes.extend(ext.op_codes.iter().copied());
            out_q0.extend(ext.q0);
            out_q1.extend(ext.q1);
            out_qubits_extra.extend(ext.qubits_extra);
            if ext.extra_offsets.is_empty() {
                for _ in 0..ext.op_codes.len() {
                    out_extra_offsets.push(e_base);
                }
            } else {
                for &off in &ext.extra_offsets[1..] {
                    out_extra_offsets.push(e_base + off);
                }
            }
            out_params.extend(ext.params);
            for &off in &ext.param_offsets[1..] {
                out_param_offsets.push(p_base + off);
            }
            out_custom_names.extend(ext.custom_names);
            physical_measures.extend(ext.physical_measures);
            gate_count += ext.gate_count;
            cx_count += ext.cx_count;
            cz_count += ext.cz_count;
            rzz_count += ext.rzz_count;
            router_swaps_inserted += ext.router_swaps_inserted;
            depth += ext.depth;
            all_legal &= ext.is_legal;
            seg_fidelity = match (seg_fidelity, ext.estimated_fidelity) {
                (Some(acc), Some(f)) => Some((acc * f).clamp(0.0, 1.0)),
                _ => None,
            };
            total_dd_pulses += ext.dd_pulses_inserted;
            if let Some(ns) = ext.dd_suppressed_idle_ns {
                total_dd_suppressed_ns = Some(total_dd_suppressed_ns.unwrap_or(0.0) + ns);
            }
            all_segments_equiv &= ext.is_equivalent;
            if !phase_applied {
                total_phase = ext.global_phase;
                phase_applied = true;
            } else {
                total_phase += ext.global_phase;
            }
        }

        if seg_idx < barriers.len() {
            let layout_ref = current_layout.get_or_insert_with(|| (0..num_qubits).collect());
            if initial_layout.is_none() {
                initial_layout = Some(layout_ref.clone());
            }
            out_op_codes.push(OP_BARRIER);
            out_q0.push(NO_QUBIT);
            out_q1.push(NO_QUBIT);
            for &q in &barriers[seg_idx] {
                out_qubits_extra.push(layout_ref[q] as u32);
            }
            out_extra_offsets.push(out_qubits_extra.len() as u32);
            out_param_offsets.push(out_params.len() as u32);
        }
    }

    let rust_compile_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let init_l = initial_layout.unwrap_or_else(|| (0..num_qubits).collect());
    let final_l = current_layout.unwrap_or_else(|| init_l.clone());
    let (verification_status, is_equivalent) = if !verification_enabled {
        ("disabled".to_string(), false)
    } else if has_non_unitary {
        ("skipped_non_unitary".to_string(), false)
    } else if effective_num_physical > 16 {
        ("skipped_exceeds_qubit_limit".to_string(), false)
    } else if all_segments_equiv {
        ("verified_equivalent".to_string(), true)
    } else {
        ("verified_not_equivalent".to_string(), false)
    };

    Ok(BatchedCompileResult {
        op_codes: out_op_codes,
        q0: out_q0,
        q1: out_q1,
        qubits_extra: out_qubits_extra,
        extra_offsets: out_extra_offsets,
        param_offsets: out_param_offsets,
        params: out_params,
        custom_names: out_custom_names,
        physical_measures,
        num_logical_qubits: num_qubits,
        num_physical_qubits: effective_num_physical,
        initial_layout: init_l,
        final_layout: final_l,
        global_phase: total_phase,
        gate_count,
        cx_count,
        cz_count,
        rzz_count,
        router_swaps_inserted,
        depth,
        is_legal: all_legal,
        estimated_fidelity: seg_fidelity,
        dd_pulses_inserted: total_dd_pulses,
        dd_suppressed_idle_ns: total_dd_suppressed_ns,
        verification_status,
        is_equivalent,
        rust_compile_ms,
    })
}

/// Relaxes connectivity on `target` to all-1Q / `AllToAll` 2Q while keeping the exact native
/// gate set and parameter domains, so `BasisTranslationEngine` can lower unrouted/high-level gates
/// before direction correction.
fn make_relaxed_basis_target(target: &Target) -> Target {
    let mut relaxed = target.clone();
    relaxed.name = format!("{}_relaxed_basis", target.name());
    let mut ops = BTreeMap::new();
    for (op_id, desc) in target.operations() {
        let mut d = desc.clone();
        if desc.quantum_arity == 1 {
            d.connectivity = OperationConnectivity::all_single_qubits(target.num_qubits());
        } else if desc.quantum_arity == 2 {
            d.connectivity = OperationConnectivity::AllToAll;
        }
        ops.insert(op_id.clone(), d);
    }
    relaxed.operations = ops;
    relaxed
}

/// Returns `true` when every pair of distinct physical qubits has an undirected coupling edge.
fn is_all_to_all_2q_target(target: &Target) -> bool {
    let n = target.num_qubits();
    if n <= 1 {
        return true;
    }
    let cg = target.combined_coupling_graph();
    for u in 0..n {
        for v in (u + 1)..n {
            let pu = PhysicalQubitId::new(u as u32);
            let pv = PhysicalQubitId::new(v as u32);
            if !cg.has_edge(pu, pv) && !cg.has_edge(pv, pu) {
                return false;
            }
        }
    }
    true
}

/// Returns `true` when every 2-qubit gate in `circuit` acts on qubits that are undirected-adjacent
/// in `target`'s combined coupling graph.
fn all_two_qubit_ops_undirected_adjacent(circuit: &Circuit, target: &Target) -> bool {
    let cg = target.combined_coupling_graph();
    let Ok(nodes) = circuit.graph.ordered_nodes() else {
        return false;
    };
    for node in nodes {
        if let Operation::Gate { qubits, .. } = &node.operation {
            if qubits.len() == 2 {
                let u = PhysicalQubitId::new(qubits[0].0 as u32);
                let v = PhysicalQubitId::new(qubits[1].0 as u32);
                if u == v || (!cg.has_edge(u, v) && !cg.has_edge(v, u)) {
                    return false;
                }
            }
        }
    }
    true
}

/// Splits decoded batched ops into barrier-delimited segments with validated barrier qubit lists.
#[allow(clippy::type_complexity)]
fn split_barrier_segments<'a>(
    decoded: &'a [DecodedOp<'a>],
    num_qubits: usize,
) -> PyResult<(Vec<Vec<&'a DecodedOp<'a>>>, Vec<Vec<usize>>, bool)> {
    let mut segments: Vec<Vec<&DecodedOp<'_>>> = vec![Vec::new()];
    let mut barriers: Vec<Vec<usize>> = Vec::new();
    let mut has_non_unitary = false;

    for op in decoded {
        if op.op_code == OP_BARRIER {
            if !op.params.is_empty() {
                return Err(PyValueError::new_err(
                    "operation 'barrier' does not take parameters",
                ));
            }
            let b_qs = if op.qubits.is_empty() {
                (0..num_qubits).collect()
            } else {
                let mut seen = Vec::with_capacity(op.qubits.len());
                for &q_u32 in op.qubits {
                    let q = q_u32 as usize;
                    if q >= num_qubits {
                        return Err(PyValueError::new_err(format!(
                            "operation 'barrier' qubit index {q} out of bounds for {num_qubits} qubit(s)"
                        )));
                    }
                    if seen.contains(&q) {
                        return Err(PyValueError::new_err(format!(
                            "duplicate operand qubit {q} in 'barrier'"
                        )));
                    }
                    seen.push(q);
                }
                seen
            };
            barriers.push(b_qs);
            segments.push(Vec::new());
        } else {
            if matches!(op.op_code, OP_MEASURE | OP_RESET) {
                has_non_unitary = true;
            }
            segments
                .last_mut()
                .expect("at least one segment exists")
                .push(op);
        }
    }

    Ok((segments, barriers, has_non_unitary))
}

fn build_circuit_from_decoded(
    name: &str,
    num_qubits: usize,
    num_clbits: usize,
    global_phase: f64,
    ops: &[&DecodedOp<'_>],
) -> PyResult<Circuit> {
    let mut builder = CircuitBuilder::new(name);
    let q_reg = builder
        .add_quantum_register("q", num_qubits)
        .map_err(|e| PyValueError::new_err(e.to_string()))?;
    let q_handles: Vec<QubitHandle> = (0..num_qubits)
        .map(|i| q_reg.q(i))
        .collect::<Result<_, _>>()
        .map_err(|e| PyValueError::new_err(e.to_string()))?;
    let c_handles: Vec<qcc::ClassicalBitHandle> = if num_clbits > 0 {
        let c_reg = builder
            .add_classical_register("c", num_clbits)
            .map_err(|e| PyValueError::new_err(e.to_string()))?;
        (0..num_clbits)
            .map(|i| c_reg.c(i))
            .collect::<Result<_, _>>()
            .map_err(|e| PyValueError::new_err(e.to_string()))?
    } else {
        Vec::new()
    };
    if global_phase != 0.0 {
        builder.set_global_phase(ParameterExpr::constant(global_phase));
    }
    for op in ops {
        append_batched_op(&mut builder, &q_handles, &c_handles, op)?;
    }
    builder
        .finish()
        .map_err(|e| PyValueError::new_err(format!("circuit validation failed: {e}")))
}

/// Serializes a `Circuit` directly into the flat batched output buffers (used by single-stage
/// `translate_circuit_batched` and `optimize_physical_circuit_batched`).
#[allow(clippy::too_many_arguments)]
fn append_circuit_to_batched_buffers(
    circuit: &Circuit,
    out_op_codes: &mut Vec<u16>,
    out_q0: &mut Vec<u32>,
    out_q1: &mut Vec<u32>,
    out_qubits_extra: &mut Vec<u32>,
    out_extra_offsets: &mut Vec<u32>,
    out_param_offsets: &mut Vec<u32>,
    out_params: &mut Vec<f64>,
    out_custom_names: &mut Vec<String>,
    physical_measures: &mut Vec<(usize, usize)>,
) -> PyResult<f64> {
    let ordered = circuit
        .graph
        .ordered_nodes()
        .map_err(|e| PyValueError::new_err(format!("failed to traverse physical DAG: {e}")))?;
    let empty_env = HashMap::new();
    for node in ordered {
        match &node.operation {
            Operation::Gate {
                gate_name,
                qubits,
                parameters,
            } => {
                let code = name_to_opcode(gate_name);
                if code == OP_CUSTOM {
                    out_custom_names.push(gate_name.clone());
                }
                out_op_codes.push(code);
                match qubits.len() {
                    0 => {
                        out_q0.push(NO_QUBIT);
                        out_q1.push(NO_QUBIT);
                    }
                    1 => {
                        out_q0.push(qubits[0].0 as u32);
                        out_q1.push(NO_QUBIT);
                    }
                    2 => {
                        out_q0.push(qubits[0].0 as u32);
                        out_q1.push(qubits[1].0 as u32);
                    }
                    _ => {
                        out_q0.push(NO_QUBIT);
                        out_q1.push(NO_QUBIT);
                        for q in qubits {
                            out_qubits_extra.push(q.0 as u32);
                        }
                    }
                }
                out_extra_offsets.push(out_qubits_extra.len() as u32);
                for p in parameters {
                    let val = p.eval(&empty_env).map_err(|e| {
                        PyValueError::new_err(format!(
                            "unbound parameter in physical gate '{gate_name}': {e}"
                        ))
                    })?;
                    out_params.push(val);
                }
                out_param_offsets.push(out_params.len() as u32);
            }
            Operation::Measure { qubit, destination } => {
                out_op_codes.push(OP_MEASURE);
                out_q0.push(qubit.0 as u32);
                out_q1.push(destination.0 as u32);
                out_extra_offsets.push(out_qubits_extra.len() as u32);
                out_param_offsets.push(out_params.len() as u32);
                physical_measures.push((qubit.0, destination.0));
            }
            Operation::Reset { qubit } => {
                out_op_codes.push(OP_RESET);
                out_q0.push(qubit.0 as u32);
                out_q1.push(NO_QUBIT);
                out_extra_offsets.push(out_qubits_extra.len() as u32);
                out_param_offsets.push(out_params.len() as u32);
            }
            Operation::Barrier { qubits } => {
                out_op_codes.push(OP_BARRIER);
                out_q0.push(NO_QUBIT);
                out_q1.push(NO_QUBIT);
                for q in qubits {
                    out_qubits_extra.push(q.0 as u32);
                }
                out_extra_offsets.push(out_qubits_extra.len() as u32);
                out_param_offsets.push(out_params.len() as u32);
            }
            Operation::Classical { name, .. } => {
                return Err(PyValueError::new_err(format!(
                    "unexpected classical operation '{name}' in physical circuit"
                )));
            }
            Operation::BoxBoundary { annotation, .. } => {
                return Err(PyValueError::new_err(format!(
                    "timing-region box boundary '{annotation}' cannot be silently dropped in Python FFI output"
                )));
            }
            Operation::ControlFlow { op, .. } => {
                return Err(PyValueError::new_err(format!(
                    "dynamic control_flow operation '{op}' is unsupported in static Python FFI output"
                )));
            }
        }
    }

    circuit
        .global_phase()
        .eval(&empty_env)
        .map_err(|e| PyValueError::new_err(format!("unbound global phase: {e}")))
}

fn translate_segment_in_place(
    circuit: &mut Circuit,
    target: &Target,
    verify_local_equivalence: bool,
) -> PyResult<bool> {
    let relaxed = make_relaxed_basis_target(target);
    let pre_engine =
        BasisTranslationEngine::new(relaxed).with_verify_equivalence(verify_local_equivalence);
    pre_engine
        .translate_circuit_in_place(circuit)
        .map_err(|e| PyValueError::new_err(format!("QCC basis translation failed: {e}")))?;

    if all_two_qubit_ops_undirected_adjacent(circuit, target) {
        let corrector = TwoQubitDirectionCorrector::new(target.clone());
        corrector
            .correct_circuit_in_place(circuit)
            .map_err(|e| PyValueError::new_err(format!("QCC direction correction failed: {e}")))?;
        let phys_engine = BasisTranslationEngine::new(target.clone())
            .with_verify_equivalence(verify_local_equivalence);
        phys_engine
            .translate_circuit_in_place(circuit)
            .map_err(|e| {
                PyValueError::new_err(format!("QCC post-direction translation failed: {e}"))
            })?;
    }

    Ok(TargetLegalityValidator::new(target.clone())
        .check_circuit(circuit)
        .map(|r| r.is_valid())
        .unwrap_or(false))
}

fn cleanup_physical_1q(circuit: &mut Circuit, target: &Target) -> PyResult<()> {
    let mut fusion = OneQubitFusionPass::new()
        .with_target(target.clone())
        .with_min_window_size(1);
    let mut ctx = PassContext::new();
    fusion
        .run(circuit, &mut ctx)
        .map_err(|e| PyValueError::new_err(format!("1Q fusion failed: {e}")))?;
    let mut rot_merge = RotationMergePass::new();
    rot_merge
        .run(circuit, &mut ctx)
        .map_err(|e| PyValueError::new_err(format!("rotation merge failed: {e}")))?;
    Ok(())
}

/// Computes an initial logical-to-physical qubit layout without rewriting gates or inserting SWAPs.
#[pyfunction]
#[pyo3(signature = (
    num_qubits,
    op_codes,
    qubit_offsets,
    qubits,
    param_offsets,
    params,
    clbit_targets,
    custom_names,
    coupling_edges,
    num_physical_qubits,
    *,
    opt_level = 2,
    global_phase = 0.0,
    num_clbits = 0,
    directed_coupling = false,
    use_vf2_layout = None,
    basis_mode = None,
    target_preset = None,
    calibration = None,
    threads = None,
))]
#[allow(clippy::too_many_arguments)]
fn compute_layout_batched(
    py: Python<'_>,
    num_qubits: usize,
    op_codes: Vec<u16>,
    qubit_offsets: Vec<u32>,
    qubits: Vec<u32>,
    param_offsets: Vec<u32>,
    params: Vec<f64>,
    clbit_targets: Vec<i32>,
    custom_names: Vec<String>,
    coupling_edges: Vec<(usize, usize)>,
    num_physical_qubits: usize,
    opt_level: u8,
    global_phase: f64,
    num_clbits: usize,
    directed_coupling: bool,
    use_vf2_layout: Option<bool>,
    basis_mode: Option<&str>,
    target_preset: Option<&str>,
    calibration: Option<&Bound<'_, PyAny>>,
    threads: Option<usize>,
) -> PyResult<Vec<usize>> {
    if num_qubits == 0 {
        return Err(PyValueError::new_err("num_qubits must be at least 1"));
    }
    if num_physical_qubits < num_qubits {
        return Err(PyValueError::new_err(format!(
            "num_physical_qubits ({num_physical_qubits}) < num_qubits ({num_qubits})"
        )));
    }
    if !global_phase.is_finite() {
        return Err(PyValueError::new_err(format!(
            "global_phase must be finite, got {global_phase}"
        )));
    }
    let _level = parse_opt_level(opt_level)?;

    let decoded = decode_batched_ops(
        &op_codes,
        &qubit_offsets,
        &qubits,
        &param_offsets,
        &params,
        &clbit_targets,
        &custom_names,
    )?;

    let mut target = if let Some(preset) = target_preset {
        resolve_target_preset(
            preset,
            num_qubits,
            None,
            Some(num_physical_qubits),
            directed_coupling,
            basis_mode,
        )?
    } else {
        build_uncalibrated_edge_target_with_basis(
            "ffi_layout_target",
            num_physical_qubits,
            &coupling_edges,
            directed_coupling,
            basis_mode,
        )?
    };
    attach_optional_calibration(&mut target, calibration)?;

    // Level 0, single-qubit, or All-to-All targets always take trivial identity layout.
    if opt_level == 0 || num_qubits == 1 || is_all_to_all_2q_target(&target) {
        return Ok((0..num_qubits).collect());
    }

    let has_non_unitary = decoded
        .iter()
        .any(|op| matches!(op.op_code, OP_MEASURE | OP_RESET));
    let non_barrier_ops: Vec<&DecodedOp<'_>> = decoded
        .iter()
        .filter(|op| op.op_code != OP_BARRIER)
        .collect();
    let has_2q = non_barrier_ops.iter().any(|op| op.qubits.len() >= 2);
    if !has_2q {
        return Ok((0..num_qubits).collect());
    }

    let circuit = build_circuit_from_decoded(
        "ffi_layout",
        num_qubits,
        num_clbits,
        global_phase,
        &non_barrier_ops,
    )?;

    let has_cal = target.calibration.is_some();
    let objective = if has_cal { "max-fidelity" } else { "min-swaps" };
    let mut cfg = build_compiler_config(
        opt_level,
        true,
        Some(false),
        1,
        objective,
        false,
        threads,
        use_vf2_layout,
        false,
        false,
        1,
        None,
        None,
        None,
        false,
    )?;
    apply_non_unitary_routing_policy(&mut cfg, has_non_unitary);

    let layout = py
        .detach(|| -> Result<Vec<usize>, String> {
            match CompilerPipeline::new(cfg).compile(&circuit, &target) {
                Ok(res) => {
                    let init = res.layout.initial();
                    let mut out = Vec::with_capacity(num_qubits);
                    for q_idx in 0..num_qubits {
                        let p = init
                            .get_physical(qcc::QubitId(q_idx))
                            .ok_or_else(|| format!("missing layout mapping for q[{q_idx}]"))?;
                        out.push(p.index());
                    }
                    Ok(out)
                }
                Err(_) => {
                    // Fallback to topology-level VF2/weighted placement when unlowered ops prevent full compile.
                    let strat = if use_vf2_layout.unwrap_or(true) {
                        qcc::routing::PlacementStrategy::Vf2 {
                            call_limit: qcc::routing::DEFAULT_VF2_CALL_LIMIT,
                        }
                    } else {
                        qcc::routing::PlacementStrategy::Weighted
                    };
                    let placed = qcc::routing::place_circuit(&circuit, &target, strat)
                        .map_err(|e| format!("QCC layout failed: {e}"))?;
                    let mut out = Vec::with_capacity(num_qubits);
                    for q_idx in 0..num_qubits {
                        let p = placed
                            .layout
                            .get_physical(qcc::QubitId(q_idx))
                            .ok_or_else(|| format!("missing layout mapping for q[{q_idx}]"))?;
                        out.push(p.index());
                    }
                    Ok(out)
                }
            }
        })
        .map_err(PyValueError::new_err)?;

    Ok(layout)
}

/// Translates a physical circuit in-place into the target's native basis and legal 2Q directions
/// with zero SWAP insertion and zero qubit permutation.
#[pyfunction]
#[pyo3(signature = (
    num_qubits,
    op_codes,
    qubit_offsets,
    qubits,
    param_offsets,
    params,
    clbit_targets,
    custom_names,
    coupling_edges,
    num_physical_qubits,
    *,
    global_phase = 0.0,
    num_clbits = 0,
    directed_coupling = false,
    basis_mode = None,
    target_preset = None,
    calibration = None,
    verify_local_equivalence = true,
))]
#[allow(clippy::too_many_arguments)]
fn translate_circuit_batched(
    py: Python<'_>,
    num_qubits: usize,
    op_codes: Vec<u16>,
    qubit_offsets: Vec<u32>,
    qubits: Vec<u32>,
    param_offsets: Vec<u32>,
    params: Vec<f64>,
    clbit_targets: Vec<i32>,
    custom_names: Vec<String>,
    coupling_edges: Vec<(usize, usize)>,
    num_physical_qubits: usize,
    global_phase: f64,
    num_clbits: usize,
    directed_coupling: bool,
    basis_mode: Option<&str>,
    target_preset: Option<&str>,
    calibration: Option<&Bound<'_, PyAny>>,
    verify_local_equivalence: bool,
) -> PyResult<BatchedCompileResult> {
    if num_qubits == 0 {
        return Err(PyValueError::new_err("num_qubits must be at least 1"));
    }
    if num_physical_qubits < num_qubits {
        return Err(PyValueError::new_err(format!(
            "num_physical_qubits ({num_physical_qubits}) < num_qubits ({num_qubits})"
        )));
    }
    if !global_phase.is_finite() {
        return Err(PyValueError::new_err(format!(
            "global_phase must be finite, got {global_phase}"
        )));
    }

    let decoded = decode_batched_ops(
        &op_codes,
        &qubit_offsets,
        &qubits,
        &param_offsets,
        &params,
        &clbit_targets,
        &custom_names,
    )?;

    let mut target = if let Some(preset) = target_preset {
        resolve_target_preset(
            preset,
            num_qubits,
            None,
            Some(num_physical_qubits),
            directed_coupling,
            basis_mode,
        )?
    } else {
        build_uncalibrated_edge_target_with_basis(
            "ffi_translate_target",
            num_physical_qubits,
            &coupling_edges,
            directed_coupling,
            basis_mode,
        )?
    };
    attach_optional_calibration(&mut target, calibration)?;
    let effective_num_physical = target.num_qubits();
    let (segments, barriers, _) = split_barrier_segments(&decoded, num_qubits)?;

    let t0 = Instant::now();
    let mut out_op_codes = Vec::new();
    let mut out_q0 = Vec::new();
    let mut out_q1 = Vec::new();
    let mut out_qubits_extra = Vec::new();
    let mut out_extra_offsets = vec![0u32];
    let mut out_param_offsets = vec![0u32];
    let mut out_params = Vec::new();
    let mut out_custom_names = Vec::new();
    let mut physical_measures = Vec::new();
    let mut total_phase = global_phase;
    let mut phase_applied = false;
    let mut gate_count = 0usize;
    let mut cx_count = 0usize;
    let mut cz_count = 0usize;
    let mut rzz_count = 0usize;
    let mut depth = 0usize;
    let mut all_legal = true;

    for (seg_idx, seg_ops) in segments.iter().enumerate() {
        if !seg_ops.is_empty() {
            let seg_phase = if !phase_applied { global_phase } else { 0.0 };
            let mut seg_circuit = build_circuit_from_decoded(
                &format!("ffi_tr_{seg_idx}"),
                num_qubits,
                num_clbits,
                seg_phase,
                seg_ops,
            )?;
            let target_ref = &target;
            let seg_legal = py.detach(|| {
                translate_segment_in_place(&mut seg_circuit, target_ref, verify_local_equivalence)
            })?;
            all_legal &= seg_legal;

            let m = CircuitMetrics::compute(&seg_circuit);
            gate_count += m.gate_count;
            cx_count += m.gate_histogram.get("cx").copied().unwrap_or(0);
            cz_count += m.gate_histogram.get("cz").copied().unwrap_or(0);
            rzz_count += m.gate_histogram.get("rzz").copied().unwrap_or(0);
            depth += m.circuit_depth;

            let emitted_phase = append_circuit_to_batched_buffers(
                &seg_circuit,
                &mut out_op_codes,
                &mut out_q0,
                &mut out_q1,
                &mut out_qubits_extra,
                &mut out_extra_offsets,
                &mut out_param_offsets,
                &mut out_params,
                &mut out_custom_names,
                &mut physical_measures,
            )?;
            if !phase_applied {
                total_phase = emitted_phase;
                phase_applied = true;
            } else {
                total_phase += emitted_phase;
            }
        }

        if seg_idx < barriers.len() {
            out_op_codes.push(OP_BARRIER);
            out_q0.push(NO_QUBIT);
            out_q1.push(NO_QUBIT);
            for &q in &barriers[seg_idx] {
                out_qubits_extra.push(q as u32);
            }
            out_extra_offsets.push(out_qubits_extra.len() as u32);
            out_param_offsets.push(out_params.len() as u32);
        }
    }

    let rust_compile_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let id_layout: Vec<usize> = (0..num_qubits).collect();

    Ok(BatchedCompileResult {
        op_codes: out_op_codes,
        q0: out_q0,
        q1: out_q1,
        qubits_extra: out_qubits_extra,
        extra_offsets: out_extra_offsets,
        param_offsets: out_param_offsets,
        params: out_params,
        custom_names: out_custom_names,
        physical_measures,
        num_logical_qubits: num_qubits,
        num_physical_qubits: effective_num_physical,
        initial_layout: id_layout.clone(),
        final_layout: id_layout,
        global_phase: total_phase,
        gate_count,
        cx_count,
        cz_count,
        rzz_count,
        router_swaps_inserted: 0,
        depth,
        is_legal: all_legal,
        estimated_fidelity: None,
        dd_pulses_inserted: 0,
        dd_suppressed_idle_ns: None,
        verification_status: "disabled".to_string(),
        is_equivalent: false,
        rust_compile_ms,
    })
}

/// Runs topology-preserving post-routing optimization on physical qubits with zero SWAP insertion
/// and zero qubit permutation.
#[pyfunction]
#[pyo3(signature = (
    num_qubits,
    op_codes,
    qubit_offsets,
    qubits,
    param_offsets,
    params,
    clbit_targets,
    custom_names,
    coupling_edges,
    num_physical_qubits,
    *,
    opt_level = 2,
    kak_resynthesis = None,
    global_phase = 0.0,
    num_clbits = 0,
    directed_coupling = false,
    basis_mode = None,
    target_preset = None,
    calibration = None,
    enable_phase_polynomial = None,
    enable_pauli_network = None,
    enable_zx_opt = None,
))]
#[allow(clippy::too_many_arguments)]
fn optimize_physical_circuit_batched(
    py: Python<'_>,
    num_qubits: usize,
    op_codes: Vec<u16>,
    qubit_offsets: Vec<u32>,
    qubits: Vec<u32>,
    param_offsets: Vec<u32>,
    params: Vec<f64>,
    clbit_targets: Vec<i32>,
    custom_names: Vec<String>,
    coupling_edges: Vec<(usize, usize)>,
    num_physical_qubits: usize,
    opt_level: u8,
    kak_resynthesis: Option<bool>,
    global_phase: f64,
    num_clbits: usize,
    directed_coupling: bool,
    basis_mode: Option<&str>,
    target_preset: Option<&str>,
    calibration: Option<&Bound<'_, PyAny>>,
    enable_phase_polynomial: Option<bool>,
    enable_pauli_network: Option<bool>,
    enable_zx_opt: Option<bool>,
) -> PyResult<BatchedCompileResult> {
    if num_qubits == 0 {
        return Err(PyValueError::new_err("num_qubits must be at least 1"));
    }
    if num_physical_qubits < num_qubits {
        return Err(PyValueError::new_err(format!(
            "num_physical_qubits ({num_physical_qubits}) < num_qubits ({num_qubits})"
        )));
    }
    if !global_phase.is_finite() {
        return Err(PyValueError::new_err(format!(
            "global_phase must be finite, got {global_phase}"
        )));
    }
    let level = parse_opt_level(opt_level)?;

    let decoded = decode_batched_ops(
        &op_codes,
        &qubit_offsets,
        &qubits,
        &param_offsets,
        &params,
        &clbit_targets,
        &custom_names,
    )?;

    let mut target = if let Some(preset) = target_preset {
        resolve_target_preset(
            preset,
            num_qubits,
            None,
            Some(num_physical_qubits),
            directed_coupling,
            basis_mode,
        )?
    } else {
        build_uncalibrated_edge_target_with_basis(
            "ffi_opt_target",
            num_physical_qubits,
            &coupling_edges,
            directed_coupling,
            basis_mode,
        )?
    };
    attach_optional_calibration(&mut target, calibration)?;
    let effective_num_physical = target.num_qubits();
    let (segments, barriers, _) = split_barrier_segments(&decoded, num_qubits)?;

    let t0 = Instant::now();
    let mut out_op_codes = Vec::new();
    let mut out_q0 = Vec::new();
    let mut out_q1 = Vec::new();
    let mut out_qubits_extra = Vec::new();
    let mut out_extra_offsets = vec![0u32];
    let mut out_param_offsets = vec![0u32];
    let mut out_params = Vec::new();
    let mut out_custom_names = Vec::new();
    let mut physical_measures = Vec::new();
    let mut total_phase = global_phase;
    let mut phase_applied = false;
    let mut gate_count = 0usize;
    let mut cx_count = 0usize;
    let mut cz_count = 0usize;
    let mut rzz_count = 0usize;
    let mut depth = 0usize;
    let mut all_legal = true;

    let run_kak = kak_resynthesis.unwrap_or(opt_level >= 1);

    for (seg_idx, seg_ops) in segments.iter().enumerate() {
        if !seg_ops.is_empty() {
            let seg_phase = if !phase_applied { global_phase } else { 0.0 };
            let mut seg_circuit = build_circuit_from_decoded(
                &format!("ffi_opt_{seg_idx}"),
                num_qubits,
                num_clbits,
                seg_phase,
                seg_ops,
            )?;

            let target_ref = &target;
            let seg_legal = if opt_level == 0 {
                TargetLegalityValidator::new(target_ref.clone())
                    .check_circuit(&seg_circuit)
                    .map(|r| r.is_valid())
                    .unwrap_or(false)
            } else {
                py.detach(|| -> PyResult<bool> {
                    let orig_snapshot = seg_circuit.clone();
                    let orig_legal = TargetLegalityValidator::new(target_ref.clone())
                        .check_circuit(&orig_snapshot)
                        .map(|r| r.is_valid())
                        .unwrap_or(false);
                    let orig_metrics = CircuitMetrics::compute(&orig_snapshot);

                    let wants_nonlocal = enable_phase_polynomial.unwrap_or(opt_level >= 3)
                        || enable_pauli_network.unwrap_or(opt_level >= 3)
                        || enable_zx_opt.unwrap_or(opt_level >= 3);

                    // 1. Optional O3 non-local candidate with strict legality + cost rollback guard.
                    if wants_nonlocal {
                        let mut cand = orig_snapshot.clone();
                        let mut nl_cfg = OptimizerConfig::new(level)
                            .with_elide_swaps(false)
                            .with_equivalence_verification(false);
                        if let Some(v) = enable_phase_polynomial {
                            nl_cfg.enable_phase_polynomial = v;
                        }
                        if let Some(v) = enable_pauli_network {
                            nl_cfg.enable_pauli_network = v;
                        }
                        if let Some(v) = enable_zx_opt {
                            nl_cfg.enable_zx_opt = v;
                        }
                        let ok = OptimizerPipeline::new(nl_cfg).optimize(&mut cand).is_ok()
                            && translate_segment_in_place(&mut cand, target_ref, true)
                                .unwrap_or(false);
                        if ok {
                            if run_kak {
                                let _ = KakResynthesisPass::with_config(
                                    KakResynthesisConfig::default(),
                                )
                                .run(&mut cand, target_ref);
                            }
                            let _ = cleanup_physical_1q(&mut cand, target_ref);
                            let cand_legal = TargetLegalityValidator::new(target_ref.clone())
                                .check_circuit(&cand)
                                .map(|r| r.is_valid())
                                .unwrap_or(false);
                            let cand_m = CircuitMetrics::compute(&cand);
                            let better = cand_m.two_qubit_gates < orig_metrics.two_qubit_gates
                                || (cand_m.two_qubit_gates == orig_metrics.two_qubit_gates
                                    && cand_m.gate_count < orig_metrics.gate_count);
                            if (!orig_legal || cand_legal) && better {
                                seg_circuit = cand;
                                return Ok(cand_legal);
                            }
                        }
                    }

                    // 2. Local topology-preserving passes (never permute qubits or elide SWAPs).
                    let local_cfg = OptimizerConfig::new(level)
                        .with_elide_swaps(false)
                        .with_phase_polynomial(false)
                        .with_pauli_network(false)
                        .with_zx_opt(false)
                        .with_equivalence_verification(false);
                    if OptimizerPipeline::new(local_cfg)
                        .optimize(&mut seg_circuit)
                        .is_ok()
                    {
                        let _ = translate_segment_in_place(&mut seg_circuit, target_ref, true);
                    } else {
                        seg_circuit = orig_snapshot.clone();
                    }

                    if orig_legal {
                        let post_local_legal = TargetLegalityValidator::new(target_ref.clone())
                            .check_circuit(&seg_circuit)
                            .map(|r| r.is_valid())
                            .unwrap_or(false);
                        if !post_local_legal {
                            seg_circuit = orig_snapshot.clone();
                        }
                    }

                    let pre_kak_snapshot = seg_circuit.clone();
                    if run_kak {
                        let _ = KakResynthesisPass::with_config(KakResynthesisConfig::default())
                            .run(&mut seg_circuit, target_ref);
                    }
                    let _ = cleanup_physical_1q(&mut seg_circuit, target_ref);
                    let post_kak_legal = TargetLegalityValidator::new(target_ref.clone())
                        .check_circuit(&seg_circuit)
                        .map(|r| r.is_valid())
                        .unwrap_or(false);
                    if orig_legal && !post_kak_legal {
                        seg_circuit = pre_kak_snapshot;
                        return Ok(TargetLegalityValidator::new(target_ref.clone())
                            .check_circuit(&seg_circuit)
                            .map(|r| r.is_valid())
                            .unwrap_or(false));
                    }
                    Ok(post_kak_legal)
                })?
            };
            all_legal &= seg_legal;

            let m = CircuitMetrics::compute(&seg_circuit);
            gate_count += m.gate_count;
            cx_count += m.gate_histogram.get("cx").copied().unwrap_or(0);
            cz_count += m.gate_histogram.get("cz").copied().unwrap_or(0);
            rzz_count += m.gate_histogram.get("rzz").copied().unwrap_or(0);
            depth += m.circuit_depth;

            let emitted_phase = append_circuit_to_batched_buffers(
                &seg_circuit,
                &mut out_op_codes,
                &mut out_q0,
                &mut out_q1,
                &mut out_qubits_extra,
                &mut out_extra_offsets,
                &mut out_param_offsets,
                &mut out_params,
                &mut out_custom_names,
                &mut physical_measures,
            )?;
            if !phase_applied {
                total_phase = emitted_phase;
                phase_applied = true;
            } else {
                total_phase += emitted_phase;
            }
        }

        if seg_idx < barriers.len() {
            out_op_codes.push(OP_BARRIER);
            out_q0.push(NO_QUBIT);
            out_q1.push(NO_QUBIT);
            for &q in &barriers[seg_idx] {
                out_qubits_extra.push(q as u32);
            }
            out_extra_offsets.push(out_qubits_extra.len() as u32);
            out_param_offsets.push(out_params.len() as u32);
        }
    }

    let rust_compile_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let id_layout: Vec<usize> = (0..num_qubits).collect();

    Ok(BatchedCompileResult {
        op_codes: out_op_codes,
        q0: out_q0,
        q1: out_q1,
        qubits_extra: out_qubits_extra,
        extra_offsets: out_extra_offsets,
        param_offsets: out_param_offsets,
        params: out_params,
        custom_names: out_custom_names,
        physical_measures,
        num_logical_qubits: num_qubits,
        num_physical_qubits: effective_num_physical,
        initial_layout: id_layout.clone(),
        final_layout: id_layout,
        global_phase: total_phase,
        gate_count,
        cx_count,
        cz_count,
        rzz_count,
        router_swaps_inserted: 0,
        depth,
        is_legal: all_legal,
        estimated_fidelity: None,
        dd_pulses_inserted: 0,
        dd_suppressed_idle_ns: None,
        verification_status: "disabled".to_string(),
        is_equivalent: false,
        rust_compile_ms,
    })
}

#[pymodule]
fn _qcc_py(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<CompiledCircuitResult>()?;
    m.add_class::<BatchedCompileResult>()?;
    m.add_function(wrap_pyfunction!(compile_circuit, m)?)?;
    m.add_function(wrap_pyfunction!(compile_circuit_batched, m)?)?;
    m.add_function(wrap_pyfunction!(compile_qasm, m)?)?;
    m.add_function(wrap_pyfunction!(compute_layout_batched, m)?)?;
    m.add_function(wrap_pyfunction!(translate_circuit_batched, m)?)?;
    m.add_function(wrap_pyfunction!(optimize_physical_circuit_batched, m)?)?;
    m.add_function(wrap_pyfunction!(dynamic_bridge::simulate_dynamic_qasm, m)?)?;
    m.add_function(wrap_pyfunction!(dynamic_bridge::enumerate_dynamic_qasm, m)?)?;
    m.add_function(wrap_pyfunction!(
        dynamic_bridge::simulate_dynamic_circuit_spec,
        m
    )?)?;
    m.add_function(wrap_pyfunction!(
        dynamic_bridge::compile_dynamic_circuit,
        m
    )?)?;
    m.add("OP_RZ", OP_RZ)?;
    m.add("OP_SX", OP_SX)?;
    m.add("OP_SXDG", OP_SXDG)?;
    m.add("OP_RX", OP_RX)?;
    m.add("OP_RY", OP_RY)?;
    m.add("OP_X", OP_X)?;
    m.add("OP_Y", OP_Y)?;
    m.add("OP_Z", OP_Z)?;
    m.add("OP_H", OP_H)?;
    m.add("OP_S", OP_S)?;
    m.add("OP_SDG", OP_SDG)?;
    m.add("OP_T", OP_T)?;
    m.add("OP_TDG", OP_TDG)?;
    m.add("OP_U", OP_U)?;
    m.add("OP_U3", OP_U3)?;
    m.add("OP_P", OP_P)?;
    m.add("OP_U1", OP_U1)?;
    m.add("OP_CX", OP_CX)?;
    m.add("OP_CZ", OP_CZ)?;
    m.add("OP_CY", OP_CY)?;
    m.add("OP_CS", OP_CS)?;
    m.add("OP_CSDG", OP_CSDG)?;
    m.add("OP_CSX", OP_CSX)?;
    m.add("OP_DCX", OP_DCX)?;
    m.add("OP_ISWAP", OP_ISWAP)?;
    m.add("OP_RXX", OP_RXX)?;
    m.add("OP_RYY", OP_RYY)?;
    m.add("OP_ECR", OP_ECR)?;
    m.add("OP_SWAP", OP_SWAP)?;
    m.add("OP_RZZ", OP_RZZ)?;
    m.add("OP_CP", OP_CP)?;
    m.add("OP_CRZ", OP_CRZ)?;
    m.add("OP_CCX", OP_CCX)?;
    m.add("OP_ID", OP_ID)?;
    m.add("OP_MEASURE", OP_MEASURE)?;
    m.add("OP_RESET", OP_RESET)?;
    m.add("OP_BARRIER", OP_BARRIER)?;
    m.add("OP_CUSTOM", OP_CUSTOM)?;
    Ok(())
}
