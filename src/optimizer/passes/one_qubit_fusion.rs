//! Single-qubit gate fusion compiler pass.
//!
//! # Semantics & Invariants
//!
//! 1. **Column-Vector & Execution Order**:
//!    - Operations act on statevectors by left multiplication.
//!    - For a sequential sequence of operations $N_1, N_2, \dots, N_k$ on a wire, the composite
//!      operator is:
//!      $$M = U_k \cdot U_{k-1} \cdot \dots \cdot U_2 \cdot U_1$$
//!    - Evaluated as $M \leftarrow U_i \cdot M$ for each node $N_i$ from $i = 1$ to $k$.
//!
//! 2. **Wire Adjacency & DAG Boundaries**:
//!    - Fusion windows are strictly formed along direct dependency edges on `WireId::Quantum(q)`.
//!    - Never reorder operations or commute operations across other gates to construct windows.
//!    - Multi-qubit gates ($CX, CZ, SWAP$), measurements, resets, barriers, classical hazards,
//!      and unresolved symbolic parameters strictly terminate fusion windows.
//!
//! 3. **Convexity & Provenance**:
//!    - Any consecutive subsegment of pure single-qubit gates on a single wire is strictly convex
//!      in the DAG because every node in the window accesses only that single wire.
//!    - Resynthesized operations record the complete set of original operation IDs as provenance.
//!
//! 4. **Phase Preservation via Euler Decomposition**:
//!    - Factorizes $M = e^{i\alpha} V$ with $V \in SU(2)$.
//!    - Circuit global phase is explicitly updated with $\alpha$.
//!    - Identity rotations are simplified ($R(0) = I$, $R(2\pi) = -I = e^{i\pi} I$).

use std::collections::{HashMap, HashSet};
use std::f64::consts::PI;

use crate::decomposition::euler::{decompose_euler, EulerBasis, EulerDecomposition};
use crate::gate_catalog::GateCatalog;
use crate::ir::circuit::Circuit;
use crate::ir::node::OperationId;
use crate::ir::operation::Operation;
use crate::ir::parameter::ParameterExpr;
use crate::ir::rewrite::CircuitTransaction;
use crate::ir::wire::QubitId;
use crate::opt::context::PassContext;
use crate::opt::errors::PassError;
use crate::opt::pass::{CompilerPass, PassId, PassMutation, PassResult, SemanticDomain};
use crate::quantum::gate_matrix::{matrix_sx, matrix_u3, Matrix2x2};
use crate::quantum::parameter::Angle;
use crate::synthesis::single_qubit::synthesize_basis_operations;
use crate::target::model::Target;
use crate::target::operation::PhysicalQubitId;
use crate::target::synthesis_basis::SingleQubitBasis;
use crate::translation::rules::check_operation_legality_with_exprs;

/// Default angular and residual tolerance for one-qubit gate fusion.
pub const DEFAULT_FUSION_TOLERANCE: f64 = 1e-12;

/// Default maximum number of fixed-point iterations.
pub const DEFAULT_MAX_ITERATIONS: usize = 1000;

/// Configuration options for the one-qubit gate fusion compiler pass.
#[derive(Clone, Debug, PartialEq)]
pub struct OneQubitFusionConfig {
    /// Numerical comparison tolerance for matrix residual and angles.
    pub tolerance: f64,
    /// Maximum number of fixed-point iterations.
    pub max_iterations: usize,
    /// Target Euler decomposition basis (default $Z\text{-}Y\text{-}Z$).
    pub basis: EulerBasis,
    /// Minimum consecutive gates on a wire to form a fusion window (default 2).
    pub min_window_size: usize,
    /// Maximum consecutive gates on a wire to fuse in a single window (None for maximal).
    pub max_window_size: Option<usize>,
    /// Whether to eliminate identity rotations from resynthesized Euler sequences.
    pub eliminate_identities: bool,
    /// Whether to allow gate count increase when canonicalizing short sequences.
    pub allow_gate_count_increase: bool,
    /// Optional target-native single-qubit synthesis basis (e.g. [`SingleQubitBasis::RzSx`]).
    ///
    /// When set, fused windows are synthesized directly into the native basis and accepted
    /// only when they strictly reduce total gate count (or preserve gate count with strictly
    /// fewer `sx` gates).
    pub native_basis: Option<SingleQubitBasis>,
    /// Runtime symbol evaluation environment.
    pub symbol_env: HashMap<String, f64>,
}

impl Default for OneQubitFusionConfig {
    fn default() -> Self {
        Self {
            tolerance: DEFAULT_FUSION_TOLERANCE,
            max_iterations: DEFAULT_MAX_ITERATIONS,
            basis: EulerBasis::Zyz,
            min_window_size: 2,
            max_window_size: None,
            eliminate_identities: true,
            allow_gate_count_increase: true,
            native_basis: None,
            symbol_env: HashMap::new(),
        }
    }
}

/// Telemetry metrics recorded during one-qubit gate fusion execution.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OneQubitFusionStats {
    /// Candidate fusion windows examined.
    pub windows_examined: usize,
    /// Windows successfully fused and replaced.
    pub windows_fused: usize,
    /// Total operations removed across all fused windows.
    pub operations_removed: usize,
    /// Total replacement operations inserted across all fused windows.
    pub operations_added: usize,
    /// Circuit global phase adjustments applied.
    pub global_phase_adjustments: usize,
    /// Windows rejected (e.g. non-unitary, already canonical, or disallowing increase).
    pub windows_rejected: usize,
    /// Fixed-point iterations executed.
    pub iterations: usize,
}

impl OneQubitFusionStats {
    /// Returns the net reduction in operation count (`operations_removed - operations_added`).
    #[inline]
    pub fn net_operation_reduction(&self) -> isize {
        self.operations_removed as isize - self.operations_added as isize
    }
}

/// A compiler pass that fuses adjacent one-qubit operations on the same wire into
/// canonical Euler rotation sequences.
#[derive(Clone, Debug)]
pub struct OneQubitFusionPass {
    config: OneQubitFusionConfig,
    target: Option<Target>,
    domain: SemanticDomain,
    last_stats: Option<OneQubitFusionStats>,
}

impl Default for OneQubitFusionPass {
    fn default() -> Self {
        Self::new()
    }
}

impl OneQubitFusionPass {
    /// Creates a new one-qubit gate fusion pass with default settings.
    pub fn new() -> Self {
        Self {
            config: OneQubitFusionConfig::default(),
            target: None,
            domain: SemanticDomain::GeneralStructural,
            last_stats: None,
        }
    }

    /// Creates a fusion pass with custom configuration options.
    pub fn with_config(config: OneQubitFusionConfig) -> Self {
        Self {
            config,
            target: None,
            domain: SemanticDomain::GeneralStructural,
            last_stats: None,
        }
    }

    /// Configures a target-native single-qubit synthesis basis (e.g. [`SingleQubitBasis::RzSx`]).
    pub fn with_native_basis(mut self, native_basis: Option<SingleQubitBasis>) -> Self {
        self.config.native_basis = native_basis;
        self
    }

    /// Attaches a physical hardware [`Target`] so each qubit selects its preferred native
    /// 1Q basis and replacement operations are legality-checked against `target`.
    pub fn with_target(mut self, target: Target) -> Self {
        self.target = Some(target);
        self
    }

    /// Sets the semantic domain for this pass.
    pub fn with_domain(mut self, domain: SemanticDomain) -> Self {
        self.domain = domain;
        self
    }

    /// Sets the comparison tolerance.
    pub fn with_tolerance(mut self, tolerance: f64) -> Self {
        self.config.tolerance = tolerance;
        self
    }

    /// Sets the maximum number of fixed-point iterations.
    pub fn with_max_iterations(mut self, max_iterations: usize) -> Self {
        self.config.max_iterations = max_iterations;
        self
    }

    /// Sets the Euler decomposition basis ($Z\text{-}Y\text{-}Z$ or $Z\text{-}X\text{-}Z$).
    pub fn with_basis(mut self, basis: EulerBasis) -> Self {
        self.config.basis = basis;
        self
    }

    /// Sets the minimum window size for fusion.
    pub fn with_min_window_size(mut self, min_window_size: usize) -> Self {
        self.config.min_window_size = min_window_size;
        self
    }

    /// Sets the maximum window size for fusion.
    pub fn with_max_window_size(mut self, max_window_size: Option<usize>) -> Self {
        self.config.max_window_size = max_window_size;
        self
    }

    /// Configures whether to eliminate identity rotations from resynthesized sequences.
    pub fn with_eliminate_identities(mut self, eliminate: bool) -> Self {
        self.config.eliminate_identities = eliminate;
        self
    }

    /// Configures whether to allow gate count increase when canonicalizing short sequences.
    pub fn with_allow_gate_count_increase(mut self, allow: bool) -> Self {
        self.config.allow_gate_count_increase = allow;
        self
    }

    /// Sets the runtime symbol evaluation environment.
    pub fn with_symbol_env(mut self, symbol_env: HashMap<String, f64>) -> Self {
        self.config.symbol_env = symbol_env;
        self
    }

    /// Returns a reference to the active configuration.
    #[inline]
    pub fn config(&self) -> &OneQubitFusionConfig {
        &self.config
    }

    /// Returns telemetry metrics from the most recent pass execution, if any.
    #[inline]
    pub fn last_stats(&self) -> Option<OneQubitFusionStats> {
        self.last_stats
    }
}

impl CompilerPass for OneQubitFusionPass {
    fn id(&self) -> PassId {
        PassId::new("one_qubit_fusion")
    }

    fn description(&self) -> &'static str {
        "Fuses adjacent one-qubit operations on the same wire into equivalent Euler rotations while preserving quantum semantics and global phase."
    }

    fn config_summary(&self) -> std::collections::BTreeMap<String, serde_json::Value> {
        let mut map = std::collections::BTreeMap::new();
        map.insert(
            "tolerance".to_string(),
            serde_json::json!(self.config.tolerance),
        );
        map
    }

    fn semantic_domain(&self) -> SemanticDomain {
        self.domain
    }

    fn mutation_scope(&self) -> PassMutation {
        PassMutation::CircuitTopology
    }

    fn run(
        &mut self,
        circuit: &mut Circuit,
        _context: &mut PassContext,
    ) -> Result<PassResult, PassError> {
        let mut stats = OneQubitFusionStats::default();
        let mut rejected_windows: HashSet<Vec<OperationId>> = HashSet::new();

        if self.config.max_iterations == 0 {
            self.last_stats = Some(stats);
            return Ok(PassResult::unmodified());
        }

        let per_qubit_basis: Option<Vec<Option<SingleQubitBasis>>> =
            self.target.as_ref().map(|t| {
                (0..t.num_qubits())
                    .map(|q| t.preferred_single_qubit_basis(PhysicalQubitId(q as u32)))
                    .collect()
            });
        let u3_name = self
            .target
            .as_ref()
            .map(|t| {
                if t.operation("u3").is_some() {
                    "u3"
                } else {
                    "u"
                }
            })
            .unwrap_or("u3");
        let is_native_mode = self.target.is_some() || self.config.native_basis.is_some();

        type FusionAction = (Vec<OperationId>, Vec<Operation>, f64);
        let collect_actions = |current_graph: &crate::ir::graph::CircuitGraph,
                               stats: &mut OneQubitFusionStats,
                               rejected_windows: &mut HashSet<Vec<OperationId>>|
         -> Result<Vec<FusionAction>, PassError> {
            let order = current_graph
                .deterministic_topological_order()
                .map_err(|source| PassError::Ir {
                    pass_id: self.id(),
                    source,
                })?;

            let mut used_ids: HashSet<OperationId> = HashSet::new();
            let mut iter_actions: Vec<(Vec<OperationId>, Vec<Operation>, f64)> = Vec::new();

            for node_id in order {
                if used_ids.contains(&node_id) {
                    continue;
                }
                if current_graph.has_classical_or_nonquantum_dependency(node_id) {
                    continue;
                }
                let Some(node) = current_graph.get_node(node_id) else {
                    continue;
                };

                let (qubit, first_mat) =
                    match extract_single_qubit_matrix(&node.operation, &self.config.symbol_env) {
                        Some(res) => res,
                        None => continue,
                    };

                // Trace consecutive single-qubit operations along WireId::Quantum(qubit)
                let mut window_ids = vec![node.id];
                let mut window_ops = vec![node.operation.clone()];
                let mut window_mats = vec![first_mat];
                let mut curr_id = node.id;

                loop {
                    if let Some(max_sz) = self.config.max_window_size {
                        if window_ids.len() >= max_sz {
                            break;
                        }
                    }

                    let succ_id = match current_graph.adjacent_quantum_successor(curr_id, qubit) {
                        Some(id) => id,
                        None => break,
                    };

                    if used_ids.contains(&succ_id)
                        || current_graph.has_classical_or_nonquantum_dependency(succ_id)
                    {
                        break;
                    }

                    let succ_node = match current_graph.get_node(succ_id) {
                        Some(n) => n,
                        None => break,
                    };

                    let (succ_q, succ_mat) = match extract_single_qubit_matrix(
                        &succ_node.operation,
                        &self.config.symbol_env,
                    ) {
                        Some(res) => res,
                        None => break,
                    };

                    if succ_q != qubit {
                        break;
                    }

                    window_ids.push(succ_id);
                    window_ops.push(succ_node.operation.clone());
                    window_mats.push(succ_mat);
                    curr_id = succ_id;
                }

                if window_ids.len() < self.config.min_window_size {
                    continue;
                }

                if is_native_mode
                    && window_ops.len() == 1
                    && is_irreducible_single_native_gate(
                        &window_ops[0],
                        &self.config.symbol_env,
                        self.config.tolerance,
                    )
                {
                    continue;
                }

                if rejected_windows.contains(&window_ids) {
                    for &id in &window_ids {
                        used_ids.insert(id);
                    }
                    continue;
                }

                for &id in &window_ids {
                    used_ids.insert(id);
                }

                stats.windows_examined += 1;

                // Multiply local matrices in execution order: M = U_k * ... * U_1
                let mut composite = Matrix2x2::identity();
                for mat in &window_mats {
                    composite = mat.matmul(&composite);
                }

                let (replacement_ops, total_phase) = if is_native_mode {
                    let chosen_basis = if let Some(ref target) = self.target {
                        let phys = PhysicalQubitId(qubit.0 as u32);
                        match self.config.native_basis {
                            Some(explicit) if explicit.is_supported_by(target, phys) => {
                                Some(explicit)
                            }
                            _ => per_qubit_basis
                                .as_ref()
                                .and_then(|map| map.get(qubit.0).copied().flatten()),
                        }
                    } else {
                        self.config.native_basis
                    };

                    let Some(active_basis) = chosen_basis else {
                        stats.windows_rejected += 1;
                        rejected_windows.insert(window_ids);
                        continue;
                    };

                    let has_x = self
                        .target
                        .as_ref()
                        .map(|t| {
                            t.check_operand_legality("x", &[PhysicalQubitId(qubit.0 as u32)])
                                .is_ok()
                        })
                        .unwrap_or(true);
                    let (ops, phase) = match synthesize_basis_operations(
                        &composite,
                        qubit,
                        active_basis,
                        u3_name,
                        has_x,
                        self.config.tolerance,
                    ) {
                        Ok(res) => res,
                        Err(_) => {
                            stats.windows_rejected += 1;
                            rejected_windows.insert(window_ids);
                            continue;
                        }
                    };

                    let orig_len = window_ops.len();
                    let new_len = ops.len();
                    let strictly_better = if active_basis == SingleQubitBasis::RzSx {
                        let orig_sx = window_ops
                            .iter()
                            .filter(|op| op.name().eq_ignore_ascii_case("sx"))
                            .count();
                        let new_sx = ops
                            .iter()
                            .filter(|op| op.name().eq_ignore_ascii_case("sx"))
                            .count();
                        new_len < orig_len || (new_len == orig_len && new_sx < orig_sx)
                    } else if active_basis == SingleQubitBasis::RzSxRx {
                        let orig_pulses = window_ops
                            .iter()
                            .filter(|op| !op.name().eq_ignore_ascii_case("rz"))
                            .count();
                        let new_pulses = ops
                            .iter()
                            .filter(|op| !op.name().eq_ignore_ascii_case("rz"))
                            .count();
                        new_pulses < orig_pulses
                            || (new_pulses == orig_pulses && new_len < orig_len)
                    } else {
                        new_len < orig_len
                    };

                    if !strictly_better {
                        stats.windows_rejected += 1;
                        rejected_windows.insert(window_ids);
                        continue;
                    }

                    if let Some(ref target) = self.target {
                        let phys = PhysicalQubitId(qubit.0 as u32);
                        let all_legal = ops.iter().all(|op| {
                            check_operation_legality_with_exprs(
                                target,
                                op.name(),
                                &[phys],
                                op.parameters(),
                            )
                            .is_ok()
                        });
                        if !all_legal {
                            stats.windows_rejected += 1;
                            rejected_windows.insert(window_ids);
                            continue;
                        }
                    }

                    (ops, phase.angle().radians())
                } else {
                    // Decompose into Euler form
                    let decomp =
                        match decompose_euler(&composite, self.config.basis, self.config.tolerance)
                        {
                            Ok(d) => d,
                            Err(_) => {
                                stats.windows_rejected += 1;
                                rejected_windows.insert(window_ids);
                                continue;
                            }
                        };

                    // Resynthesize Euler operations
                    let (replacement_ops, extra_phase) = resynthesize_euler(
                        &decomp,
                        qubit,
                        self.config.eliminate_identities,
                        self.config.tolerance,
                    );
                    let total_phase = decomp.global_phase.angle().radians() + extra_phase;

                    // Check gate count constraint if increase is disallowed
                    if !self.config.allow_gate_count_increase
                        && replacement_ops.len() > window_ops.len()
                    {
                        stats.windows_rejected += 1;
                        rejected_windows.insert(window_ids);
                        continue;
                    }

                    // Check if already in canonical form to prevent infinite loops
                    if are_equivalent_operation_sequences(
                        &window_ops,
                        &replacement_ops,
                        total_phase,
                        self.config.tolerance,
                        &self.config.symbol_env,
                    ) {
                        stats.windows_rejected += 1;
                        rejected_windows.insert(window_ids);
                        continue;
                    }

                    (replacement_ops, total_phase)
                };

                iter_actions.push((window_ids, replacement_ops, total_phase));
            }

            Ok(iter_actions)
        };

        let mut iteration = 1usize;
        let first_actions = collect_actions(&circuit.graph, &mut stats, &mut rejected_windows)?;
        if first_actions.is_empty() {
            stats.iterations = iteration;
            self.last_stats = Some(stats);
            return Ok(PassResult::unmodified());
        }

        let mut tx = CircuitTransaction::begin(circuit);
        let mut pending = first_actions;

        loop {
            let mut batches: Vec<(Vec<OperationId>, OperationId, Vec<Operation>)> =
                Vec::with_capacity(pending.len());

            for (target_ids, replacement_ops, total_phase) in pending {
                let rem_count = target_ids.len();
                let add_count = replacement_ops.len();
                let anchor_id = target_ids[0];
                batches.push((target_ids, anchor_id, replacement_ops));

                let norm_phase = total_phase.rem_euclid(2.0 * PI);
                let is_zero_phase = norm_phase <= self.config.tolerance
                    || (2.0 * PI - norm_phase) <= self.config.tolerance;
                if !is_zero_phase {
                    tx.add_global_phase(ParameterExpr::constant(norm_phase));
                    stats.global_phase_adjustments += 1;
                }

                stats.windows_fused += 1;
                stats.operations_removed += rem_count;
                stats.operations_added += add_count;
            }

            tx.replace_sequences_batch(batches)
                .map_err(|err| PassError::ExecutionFailed {
                    pass_id: self.id(),
                    reason: format!("batch replace_sequences_batch failed: {err}"),
                })?;

            if iteration >= self.config.max_iterations {
                break;
            }
            iteration += 1;
            pending = collect_actions(&tx.circuit().graph, &mut stats, &mut rejected_windows)?;
            if pending.is_empty() {
                break;
            }
        }

        stats.iterations = iteration;
        self.last_stats = Some(stats);

        tx.commit().map_err(|err| PassError::ExecutionFailed {
            pass_id: self.id(),
            reason: format!("transaction commit failed: {err}"),
        })?;
        let summary = format!(
            "fused {} windows (removed {} ops, added {} ops, {} phase adjustments in {} iterations)",
            stats.windows_fused,
            stats.operations_removed,
            stats.operations_added,
            stats.global_phase_adjustments,
            stats.iterations
        );
        Ok(PassResult::modified(summary))
    }
}

// Replaced per-window `graph.successors` Vec allocation with `CircuitGraph::adjacent_quantum_successor`.

/// Returns `true` if a 1-gate window is already an irreducible `RzSx` primitive (`sx` or non-zero `rz`).
fn is_irreducible_single_native_gate(
    op: &Operation,
    env: &HashMap<String, f64>,
    tolerance: f64,
) -> bool {
    let Operation::Gate {
        gate_name,
        parameters,
        ..
    } = op
    else {
        return false;
    };
    if (gate_name.eq_ignore_ascii_case("sx") || gate_name.eq_ignore_ascii_case("x"))
        && parameters.is_empty()
    {
        return true;
    }
    if (gate_name.eq_ignore_ascii_case("rz") || gate_name.eq_ignore_ascii_case("rx"))
        && parameters.len() == 1
    {
        if let Ok(rad) = parameters[0].eval(env) {
            let rem = rad.rem_euclid(2.0 * PI);
            return rem > tolerance && (2.0 * PI - rem) > tolerance;
        }
    }
    false
}

/// Extracts the single-qubit unitary matrix and target qubit for an operation.
fn extract_single_qubit_matrix(
    op: &Operation,
    env: &HashMap<String, f64>,
) -> Option<(QubitId, Matrix2x2)> {
    match op {
        Operation::Gate {
            gate_name,
            qubits,
            parameters,
        } => {
            if qubits.len() != 1 {
                return None;
            }
            let q = qubits[0];

            let mut param_buf = [0.0f64; 4];
            let mut heap_params = Vec::new();
            let eval_params: &[f64] = if parameters.len() <= 4 {
                for (i, p) in parameters.iter().enumerate() {
                    let val = p.eval(env).ok()?;
                    if !val.is_finite() {
                        return None;
                    }
                    param_buf[i] = val;
                }
                &param_buf[..parameters.len()]
            } else {
                heap_params.reserve(parameters.len());
                for p in parameters {
                    let val = p.eval(env).ok()?;
                    if !val.is_finite() {
                        return None;
                    }
                    heap_params.push(val);
                }
                &heap_params
            };

            if gate_name.eq_ignore_ascii_case("sx") && eval_params.is_empty() {
                return Some((q, matrix_sx()));
            }
            if gate_name.eq_ignore_ascii_case("sxdg") && eval_params.is_empty() {
                return Some((q, matrix_sx().adjoint()));
            }
            if (gate_name.eq_ignore_ascii_case("u3") || gate_name.eq_ignore_ascii_case("u"))
                && eval_params.len() == 3
            {
                return Some((
                    q,
                    matrix_u3(
                        Angle::from_radians(eval_params[0]),
                        Angle::from_radians(eval_params[1]),
                        Angle::from_radians(eval_params[2]),
                    ),
                ));
            }

            let sig = GateCatalog::lookup(gate_name)?;
            if !sig.is_single_qubit() || sig.parameter_count != parameters.len() {
                return None;
            }
            let mat = GateCatalog::matrix_for_gate_1q(sig.id, eval_params)?;
            Some((q, mat))
        }
        _ => None,
    }
}

/// Resynthesizes an [`EulerDecomposition`] into circuit operations with optional identity elimination.
fn resynthesize_euler(
    decomp: &EulerDecomposition,
    qubit: QubitId,
    eliminate_identities: bool,
    tolerance: f64,
) -> (Vec<Operation>, f64) {
    if !eliminate_identities {
        return (decomp.to_operations(qubit), 0.0);
    }

    let mut ops = Vec::new();
    let mut extra_phase = 0.0;

    let middle_gate = match decomp.basis {
        EulerBasis::Zyz => "ry",
        EulerBasis::Zxz => "rx",
    };

    let lambda = decomp.lambda.radians();
    let theta = decomp.theta.radians();
    let phi = decomp.phi.radians();

    // 1. First gate in execution order: Rz(lambda)
    if is_near_exact_zero(lambda, tolerance) {
        // Rz(0) = I -> omit
    } else if is_near_phase_zero(lambda, tolerance) {
        // Rz(2pi) = -I -> omit and add +pi phase
        extra_phase += PI;
    } else {
        ops.push(Operation::custom_gate(
            "rz",
            vec![qubit],
            vec![ParameterExpr::constant(lambda)],
        ));
    }

    // 2. Middle gate in execution order: Ry(theta) or Rx(theta)
    // In EulerDecomposition, theta is in [0, pi]
    if is_near_exact_zero(theta, tolerance) {
        // Ry(0) = I -> omit
    } else {
        ops.push(Operation::custom_gate(
            middle_gate,
            vec![qubit],
            vec![ParameterExpr::constant(theta)],
        ));
    }

    // 3. Third gate in execution order: Rz(phi)
    if is_near_exact_zero(phi, tolerance) {
        // Rz(0) = I -> omit
    } else if is_near_phase_zero(phi, tolerance) {
        // Rz(2pi) = -I -> omit and add +pi phase
        extra_phase += PI;
    } else {
        ops.push(Operation::custom_gate(
            "rz",
            vec![qubit],
            vec![ParameterExpr::constant(phi)],
        ));
    }

    (ops, extra_phase)
}

/// Checks if an angle is zero modulo 4*pi.
fn is_near_exact_zero(angle: f64, tolerance: f64) -> bool {
    let rem = angle.rem_euclid(4.0 * PI);
    rem <= tolerance || (4.0 * PI - rem) <= tolerance
}

/// Checks if an angle is 2*pi modulo 4*pi.
fn is_near_phase_zero(angle: f64, tolerance: f64) -> bool {
    let rem = angle.rem_euclid(4.0 * PI);
    (rem - 2.0 * PI).abs() <= tolerance
}

/// Determines whether the original sequence of operations is already equivalent to the replacement.
fn are_equivalent_operation_sequences(
    orig: &[Operation],
    replacement: &[Operation],
    extra_phase: f64,
    tolerance: f64,
    symbol_env: &HashMap<String, f64>,
) -> bool {
    let norm_phase = extra_phase.rem_euclid(2.0 * PI);
    let is_zero_phase = norm_phase <= tolerance || (2.0 * PI - norm_phase) <= tolerance;
    if !is_zero_phase {
        return false;
    }

    if orig.len() != replacement.len() {
        return false;
    }

    for (op1, op2) in orig.iter().zip(replacement.iter()) {
        match (op1, op2) {
            (
                Operation::Gate {
                    gate_name: name1,
                    qubits: q1,
                    parameters: p1,
                },
                Operation::Gate {
                    gate_name: name2,
                    qubits: q2,
                    parameters: p2,
                },
            ) => {
                if !name1.eq_ignore_ascii_case(name2) || q1 != q2 || p1.len() != p2.len() {
                    return false;
                }
                for (param1, param2) in p1.iter().zip(p2.iter()) {
                    let v1 = match param1.eval(symbol_env) {
                        Ok(v) => v,
                        Err(_) => return false,
                    };
                    let v2 = match param2.eval(symbol_env) {
                        Ok(v) => v,
                        Err(_) => return false,
                    };
                    let diff = (v1 - v2).rem_euclid(4.0 * PI);
                    let is_zero_diff = diff <= tolerance || (4.0 * PI - diff) <= tolerance;
                    if !is_zero_diff {
                        return false;
                    }
                }
            }
            _ => return false,
        }
    }

    true
}
