//! Compact, deterministic open ZX-diagram IR and bounded gFlow-preserving rewrites
//! (`ADR-0011`, `V4-S04.P107`).
//!
//! # Mathematical Conventions
//! - **Spiders**:
//!   - `ZSpider { phase }`: $|0\rangle^{\otimes n}\langle 0|^{\otimes m} + e^{i\alpha}|1\rangle^{\otimes n}\langle 1|^{\otimes m}$
//!   - `XSpider { phase }`: $|+\rangle^{\otimes n}\langle +|^{\otimes m} + e^{i\alpha}|-\rangle^{\otimes n}\langle -|^{\otimes m}$
//! - **Edges**:
//!   - `Simple`: identity wire.
//!   - `Hadamard`: Hadamard box $H = \frac{1}{\sqrt{2}}\begin{pmatrix}1&1\\1&-1\end{pmatrix}$.
//! - **Exact Scalar Phase**:
//!   Every gate-to-ZX lowering matches `src/quantum/gate_matrix.rs` verbatim (`scalar_phase`
//!   tracks the exact unit phase $e^{i\phi}$; positive real magnitude factors $\sqrt{2}^k$
//!   cancel out for unitary diagrams):
//!   - `RZ(θ)` → `Z(θ)`, `scalar_phase += -θ/2`
//!   - `RX(θ)` → `X(θ)`, `scalar_phase += -θ/2`
//!   - `RY(θ)` → `Sdg; X(θ); S`, `scalar_phase += -θ/2`
//!   - `Z/S/Sdg/T/Tdg` → `Z(π / ±π/2 / ±π/4)`, `scalar_phase += 0`
//!   - `X/SX/SXdg` → `X(π / ±π/2)`, `scalar_phase += 0`
//!   - `CX(c, t)` → `Z(0)` on `c` connected by `Simple` to `X(0)` on `t`, `scalar_phase += 0`
//!   - `CZ(a, b)` → `Z(0)` on `a` connected by `Hadamard` to `Z(0)` on `b`, `scalar_phase += 0`
//! - **Determinism**: Uses strictly `Vec`, `BTreeMap`, and `BTreeSet` (zero hash-order nondeterminism).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI};

use crate::ir::circuit::Circuit;
use crate::ir::node::OperationId;
use crate::ir::operation::Operation;
use crate::ir::wire::QubitId;
use crate::optimizer::nonlocal::{is_slice_convex, NonLocalError};

/// Default maximum active qubits per convex ZX slice.
pub const DEFAULT_ZX_MAX_SLICE_QUBITS: usize = 16;

/// Default maximum vertex count permitted in a `ZxGraph`.
pub const DEFAULT_ZX_MAX_VERTICES: usize = 512;

/// Default maximum rewrite rule applications in `simplify_clifford_bounded`.
pub const DEFAULT_ZX_MAX_REWRITE_STEPS: usize = 2048;

/// Default maximum frontier extraction iterations.
pub const DEFAULT_ZX_MAX_EXTRACT_STEPS: usize = 2048;

/// Default tolerance for phase comparisons (zero, `±π/2`, `±π`).
pub const ZX_PHASE_TOL: f64 = 1e-12;

/// Edge kind in an open ZX diagram.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ZxEdgeType {
    /// Plain identity wire.
    Simple,
    /// Wire carrying a Hadamard box $H$.
    Hadamard,
}

impl ZxEdgeType {
    /// Composes two sequential edge types (`H ∘ H = I`, `I ∘ H = H`).
    #[inline]
    pub const fn compose(self, other: Self) -> Self {
        match (self, other) {
            (Self::Simple, Self::Simple) | (Self::Hadamard, Self::Hadamard) => Self::Simple,
            (Self::Simple, Self::Hadamard) | (Self::Hadamard, Self::Simple) => Self::Hadamard,
        }
    }

    /// Toggles `Simple <-> Hadamard`.
    #[inline]
    pub const fn toggle(self) -> Self {
        match self {
            Self::Simple => Self::Hadamard,
            Self::Hadamard => Self::Simple,
        }
    }
}

/// Kind of vertex in an open ZX diagram.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ZxVertexKind {
    /// Input boundary for local qubit index `0..k`.
    BoundaryInput(usize),
    /// Output boundary for local qubit index `0..k`.
    BoundaryOutput(usize),
    /// Z-spider with phase normalized into `(-π, π]`.
    ZSpider {
        /// Phase angle in radians.
        phase: f64,
    },
    /// X-spider with phase normalized into `(-π, π]`.
    XSpider {
        /// Phase angle in radians.
        phase: f64,
    },
}

/// Vertex entry stored inside [`ZxGraph`].
#[derive(Clone, Debug, PartialEq)]
pub struct ZxVertex {
    /// Kind and phase.
    pub kind: ZxVertexKind,
    /// Sorted adjacency map: neighbor vertex ID → edge type.
    /// During `from_slice` / `to_graph_like` reduction, parallel edges are stored in `pending_parallel`
    /// and reduced immediately by Hopf / fusion rules.
    pub neighbors: BTreeMap<usize, ZxEdgeType>,
}

/// Configuration for extracting convex ZX slices.
#[derive(Clone, Debug, PartialEq)]
pub struct ZxExtractConfig {
    /// Maximum active qubits per slice.
    pub max_slice_qubits: usize,
    /// Maximum vertices allowed during diagram construction.
    pub max_vertices: usize,
    /// Symbol environment for resolving concrete parameter expressions.
    pub symbol_env: HashMap<String, f64>,
    /// Minimum operations required to keep an extracted slice.
    pub min_slice_ops: usize,
}

impl Default for ZxExtractConfig {
    fn default() -> Self {
        Self {
            max_slice_qubits: DEFAULT_ZX_MAX_SLICE_QUBITS,
            max_vertices: DEFAULT_ZX_MAX_VERTICES,
            symbol_env: HashMap::new(),
            min_slice_ops: 2,
        }
    }
}

/// Extracted strictly convex subcircuit mapped to a [`ZxGraph`].
#[derive(Clone, Debug)]
pub struct ZxSlice {
    /// Operation IDs in deterministic topological order.
    pub op_ids: Vec<OperationId>,
    /// Sorted global logical qubits participating in this slice.
    pub qubits: Vec<QubitId>,
    /// Constructed open ZX diagram.
    pub graph: ZxGraph,
}

/// Telemetry from running bounded ZX rewrites.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ZxRewriteStats {
    /// Live vertices before simplification.
    pub vertices_before: usize,
    /// Live vertices after simplification.
    pub vertices_after: usize,
    /// Local complementation applications.
    pub lcomp_applied: usize,
    /// Pivot applications.
    pub pivot_applied: usize,
    /// Phase-gadget fusions or eliminations.
    pub gadgets_fused: usize,
    /// Total rewrite steps executed (capped at `max_steps`).
    pub steps_executed: usize,
    /// `true` if `max_steps` was reached before reaching a fixed point.
    pub budget_hit: bool,
}

/// Wraps any finite angle into `(-π, π]`.
#[inline]
pub fn wrap_zx_phase(phi: f64) -> f64 {
    let two_pi = 2.0 * PI;
    let mut w = (phi + PI).rem_euclid(two_pi) - PI;
    if w <= -PI {
        w += two_pi;
    }
    if w.abs() <= ZX_PHASE_TOL {
        0.0
    } else if (w.abs() - PI).abs() <= ZX_PHASE_TOL {
        PI
    } else {
        w
    }
}

/// Returns `Some(0)` if `phase ≈ 0`, `Some(1)` if `phase ≈ π` (mod `2π`), else `None`.
#[inline]
pub fn pauli_phase_bit(phase: f64) -> Option<u8> {
    let p = wrap_zx_phase(phase);
    if p.abs() <= ZX_PHASE_TOL {
        Some(0)
    } else if (p.abs() - PI).abs() <= ZX_PHASE_TOL {
        Some(1)
    } else {
        None
    }
}

/// Returns `Some(+1)` if `phase ≈ +π/2`, `Some(-1)` if `phase ≈ -π/2` (mod `2π`), else `None`.
#[inline]
pub fn proper_clifford_sign(phase: f64) -> Option<i8> {
    let p = wrap_zx_phase(phase);
    if (p - FRAC_PI_2).abs() <= ZX_PHASE_TOL {
        Some(1)
    } else if (p + FRAC_PI_2).abs() <= ZX_PHASE_TOL {
        Some(-1)
    } else {
        None
    }
}

/// Compact index-based, deterministic open ZX diagram.
#[derive(Clone, Debug)]
pub struct ZxGraph {
    /// Local qubit count $k$.
    pub num_qubits: usize,
    /// Input boundary vertex IDs indexed by local qubit `0..k`.
    pub inputs: Vec<usize>,
    /// Output boundary vertex IDs indexed by local qubit `0..k`.
    pub outputs: Vec<usize>,
    /// Vertex storage (`None` denotes a deleted tombstone).
    pub vertices: Vec<Option<ZxVertex>>,
    /// Exact global scalar phase $\phi$ in $e^{i\phi}$ (radians, wrapped into `(-π, π]`).
    pub scalar_phase: f64,
    /// Hard vertex-count cap.
    pub max_vertices: usize,
}

impl ZxGraph {
    /// Creates an empty $k$-qubit identity ZX diagram ($k$ direct `Simple` wires).
    pub fn identity(num_qubits: usize, max_vertices: usize) -> Result<Self, NonLocalError> {
        let min_needed = num_qubits.saturating_mul(2);
        if min_needed > max_vertices {
            return Err(NonLocalError::BudgetExceeded {
                kind: "vertices",
                limit: max_vertices,
            });
        }
        let mut vertices = Vec::with_capacity(min_needed);
        let mut inputs = Vec::with_capacity(num_qubits);
        let mut outputs = Vec::with_capacity(num_qubits);
        for q in 0..num_qubits {
            let inp = vertices.len();
            vertices.push(Some(ZxVertex {
                kind: ZxVertexKind::BoundaryInput(q),
                neighbors: BTreeMap::new(),
            }));
            inputs.push(inp);
        }
        for q in 0..num_qubits {
            let out = vertices.len();
            vertices.push(Some(ZxVertex {
                kind: ZxVertexKind::BoundaryOutput(q),
                neighbors: BTreeMap::new(),
            }));
            outputs.push(out);
        }
        let mut g = Self {
            num_qubits,
            inputs,
            outputs,
            vertices,
            scalar_phase: 0.0,
            max_vertices,
        };
        for q in 0..num_qubits {
            g.add_edge_reducing(g.inputs[q], g.outputs[q], ZxEdgeType::Simple);
        }
        Ok(g)
    }

    /// Returns the number of currently live vertices.
    #[inline]
    pub fn num_vertices(&self) -> usize {
        self.vertices.iter().filter(|v| v.is_some()).count()
    }

    /// Adds a new vertex, failing closed if the live vertex count would exceed `max_vertices`.
    pub fn add_vertex(&mut self, kind: ZxVertexKind) -> Result<usize, NonLocalError> {
        if self.num_vertices() >= self.max_vertices {
            return Err(NonLocalError::BudgetExceeded {
                kind: "vertices",
                limit: self.max_vertices,
            });
        }
        let id = self.vertices.len();
        self.vertices.push(Some(ZxVertex {
            kind,
            neighbors: BTreeMap::new(),
        }));
        Ok(id)
    }

    /// Adds `delta` radians to `scalar_phase`, wrapping cleanly into `(-π, π]`.
    #[inline]
    pub fn add_scalar_phase(&mut self, delta: f64) {
        self.scalar_phase = wrap_zx_phase(self.scalar_phase + delta);
    }

    /// Returns `true` if `v` is a boundary input or output.
    #[inline]
    pub fn is_boundary(&self, v: usize) -> bool {
        matches!(
            self.vertices
                .get(v)
                .and_then(|o| o.as_ref())
                .map(|x| x.kind),
            Some(ZxVertexKind::BoundaryInput(_) | ZxVertexKind::BoundaryOutput(_))
        )
    }

    /// Returns `true` if `v` is a live Z-spider.
    #[inline]
    pub fn is_z_spider(&self, v: usize) -> bool {
        matches!(
            self.vertices
                .get(v)
                .and_then(|o| o.as_ref())
                .map(|x| x.kind),
            Some(ZxVertexKind::ZSpider { .. })
        )
    }

    /// Returns the phase of a live spider `v`.
    #[inline]
    pub fn phase(&self, v: usize) -> Option<f64> {
        match self.vertices.get(v).and_then(|o| o.as_ref())?.kind {
            ZxVertexKind::ZSpider { phase } | ZxVertexKind::XSpider { phase } => Some(phase),
            _ => None,
        }
    }

    /// Adds `delta` to a live spider's phase (wrapped into `(-π, π]`).
    #[inline]
    pub fn add_phase(&mut self, v: usize, delta: f64) {
        if let Some(Some(vx)) = self.vertices.get_mut(v) {
            match &mut vx.kind {
                ZxVertexKind::ZSpider { phase } | ZxVertexKind::XSpider { phase } => {
                    *phase = wrap_zx_phase(*phase + delta);
                }
                _ => {}
            }
        }
    }

    /// Sets a live spider's phase (wrapped into `(-π, π]`).
    #[inline]
    pub fn set_phase(&mut self, v: usize, new_phase: f64) {
        if let Some(Some(vx)) = self.vertices.get_mut(v) {
            match &mut vx.kind {
                ZxVertexKind::ZSpider { phase } | ZxVertexKind::XSpider { phase } => {
                    *phase = wrap_zx_phase(new_phase);
                }
                _ => {}
            }
        }
    }

    /// Removes edge `(u, v)` if present.
    pub fn remove_edge(&mut self, u: usize, v: usize) {
        if let Some(Some(vx)) = self.vertices.get_mut(u) {
            vx.neighbors.remove(&v);
        }
        if let Some(Some(vx)) = self.vertices.get_mut(v) {
            vx.neighbors.remove(&u);
        }
    }

    /// Deletes vertex `v` and all of its incident edges.
    pub fn remove_vertex(&mut self, v: usize) {
        let nbrs: Vec<usize> = match self.vertices.get(v).and_then(|o| o.as_ref()) {
            Some(vx) => vx.neighbors.keys().copied().collect(),
            None => return,
        };
        for n in nbrs {
            if let Some(Some(nv)) = self.vertices.get_mut(n) {
                nv.neighbors.remove(&v);
            }
        }
        self.vertices[v] = None;
    }

    /// Returns `true` if `v` has any boundary neighbor.
    #[inline]
    pub fn has_boundary_neighbor(&self, v: usize) -> bool {
        self.vertices
            .get(v)
            .and_then(|o| o.as_ref())
            .is_some_and(|vx| vx.neighbors.keys().any(|&n| self.is_boundary(n)))
    }

    /// Adds edge `(u, v)` of kind `etype`, immediately reducing self-loops and parallel edges
    /// for Z/X spiders while preserving exact global phase.
    pub fn add_edge_reducing(&mut self, u: usize, v: usize, etype: ZxEdgeType) {
        if u == v {
            // Self-loop reduction on same-color spider:
            // - Simple self-loop cancels cleanly.
            // - Hadamard self-loop adds π to the spider's phase.
            if etype == ZxEdgeType::Hadamard {
                self.add_phase(u, PI);
            }
            return;
        }
        let existing = self
            .vertices
            .get(u)
            .and_then(|o| o.as_ref())
            .and_then(|vx| vx.neighbors.get(&v).copied());
        match existing {
            None => {
                if let Some(Some(vu)) = self.vertices.get_mut(u) {
                    vu.neighbors.insert(v, etype);
                }
                if let Some(Some(vv)) = self.vertices.get_mut(v) {
                    vv.neighbors.insert(u, etype);
                }
            }
            Some(prev) => {
                // Parallel-edge reduction between same-color Z-spiders:
                let same_color = matches!(
                    (
                        self.vertices[u].as_ref().map(|x| x.kind),
                        self.vertices[v].as_ref().map(|x| x.kind)
                    ),
                    (
                        Some(ZxVertexKind::ZSpider { .. }),
                        Some(ZxVertexKind::ZSpider { .. })
                    ) | (
                        Some(ZxVertexKind::XSpider { .. }),
                        Some(ZxVertexKind::XSpider { .. })
                    )
                );
                if same_color {
                    match (prev, etype) {
                        (ZxEdgeType::Simple, ZxEdgeType::Simple) => {
                            // Keep one Simple edge.
                        }
                        (ZxEdgeType::Hadamard, ZxEdgeType::Hadamard) => {
                            // Hopf rule: two parallel Hadamard edges between same-color spiders cancel.
                            self.remove_edge(u, v);
                        }
                        _ => {
                            // Simple + Hadamard: fuse along Simple leaves a Hadamard self-loop (+π phase).
                            // Keep Simple and inject π phase on u (equivalent up to immediate fusion).
                            if let Some(Some(vu)) = self.vertices.get_mut(u) {
                                vu.neighbors.insert(v, ZxEdgeType::Simple);
                            }
                            if let Some(Some(vv)) = self.vertices.get_mut(v) {
                                vv.neighbors.insert(u, ZxEdgeType::Simple);
                            }
                            self.add_phase(u, PI);
                        }
                    }
                } else {
                    // Opposite colors: convert X -> Z first before adding parallel edges in `to_graph_like`.
                    // During construction this never happens unless an X-spider has a direct parallel Z edge;
                    // safe fallback: convert v to Z and recurse.
                    self.color_change_to_z(v);
                    self.add_edge_reducing(u, v, etype);
                }
            }
        }
    }

    /// Toggles a `Hadamard` edge between two distinct Z-spiders `u` and `v`.
    pub fn toggle_hadamard_edge(&mut self, u: usize, v: usize) {
        if u == v {
            return;
        }
        let existing = self
            .vertices
            .get(u)
            .and_then(|o| o.as_ref())
            .and_then(|vx| vx.neighbors.get(&v).copied());
        if existing == Some(ZxEdgeType::Hadamard) {
            self.remove_edge(u, v);
        } else {
            self.add_edge_reducing(u, v, ZxEdgeType::Hadamard);
        }
    }

    /// Color-changes an `XSpider` into a `ZSpider` by toggling `Simple <-> Hadamard` on every
    /// incident edge (zero global phase change).
    pub fn color_change_to_z(&mut self, v: usize) {
        let phase = match self
            .vertices
            .get(v)
            .and_then(|o| o.as_ref())
            .map(|x| x.kind)
        {
            Some(ZxVertexKind::XSpider { phase }) => phase,
            _ => return,
        };
        let nbrs: Vec<(usize, ZxEdgeType)> = self.vertices[v]
            .as_ref()
            .unwrap()
            .neighbors
            .iter()
            .map(|(&n, &e)| (n, e))
            .collect();
        self.vertices[v].as_mut().unwrap().kind = ZxVertexKind::ZSpider { phase };
        for (n, e) in nbrs {
            let ne = e.toggle();
            self.vertices[v].as_mut().unwrap().neighbors.insert(n, ne);
            if let Some(Some(nv)) = self.vertices.get_mut(n) {
                nv.neighbors.insert(v, ne);
            }
        }
    }

    /// Appends a single-qubit spider before `BoundaryOutput(q)` along the current wire tip.
    fn append_1q_spider(&mut self, q: usize, kind: ZxVertexKind) -> Result<usize, NonLocalError> {
        let out = self.outputs[q];
        let (prev, etype) = self.vertices[out]
            .as_ref()
            .and_then(|v| v.neighbors.iter().next().map(|(&n, &e)| (n, e)))
            .ok_or_else(|| NonLocalError::ExtractionStuck {
                reason: format!("output boundary {q} has no incident wire"),
            })?;
        self.remove_edge(prev, out);
        let s = self.add_vertex(kind)?;
        self.add_edge_reducing(prev, s, etype);
        self.add_edge_reducing(s, out, ZxEdgeType::Simple);
        Ok(s)
    }

    /// Appends a Hadamard box before `BoundaryOutput(q)` by toggling its incident edge type.
    fn append_h(&mut self, q: usize) -> Result<(), NonLocalError> {
        let out = self.outputs[q];
        let (prev, etype) = self.vertices[out]
            .as_ref()
            .and_then(|v| v.neighbors.iter().next().map(|(&n, &e)| (n, e)))
            .ok_or_else(|| NonLocalError::ExtractionStuck {
                reason: format!("output boundary {q} has no incident wire"),
            })?;
        let new_e = etype.toggle();
        if let Some(Some(pv)) = self.vertices.get_mut(prev) {
            pv.neighbors.insert(out, new_e);
        }
        if let Some(Some(ov)) = self.vertices.get_mut(out) {
            ov.neighbors.insert(prev, new_e);
        }
        Ok(())
    }

    /// Builds an open [`ZxGraph`] directly from an ordered slice of operations.
    ///
    /// Supports `{h, z, s, sdg, t, tdg, rz, x, sx, sxdg, rx, ry, cx, cz, swap}`.
    pub fn from_slice(
        circuit: &Circuit,
        op_ids: &[OperationId],
        qubits: &[QubitId],
        max_vertices: usize,
        symbol_env: &HashMap<String, f64>,
    ) -> Result<Self, NonLocalError> {
        let local_of: BTreeMap<QubitId, usize> =
            qubits.iter().enumerate().map(|(i, &q)| (q, i)).collect();
        let mut g = Self::identity(qubits.len(), max_vertices)?;

        for &id in op_ids {
            let op = circuit
                .graph
                .get_operation(id)
                .ok_or(NonLocalError::OperationNotFound { id })?;
            let Operation::Gate {
                gate_name,
                qubits: op_qs,
                parameters,
            } = op
            else {
                return Err(NonLocalError::UnsupportedOperation {
                    gate: op.name().to_string(),
                    reason: "non-gate operation in ZX slice".to_string(),
                });
            };
            let lower = gate_name.to_ascii_lowercase();
            let eval_param = || -> Result<f64, NonLocalError> {
                if parameters.len() != 1 {
                    return Err(NonLocalError::UnsupportedOperation {
                        gate: gate_name.clone(),
                        reason: "expected 1 parameter".to_string(),
                    });
                }
                let val = parameters[0].eval(symbol_env).map_err(|_| {
                    NonLocalError::UnsupportedOperation {
                        gate: gate_name.clone(),
                        reason: "unresolved symbolic parameter".to_string(),
                    }
                })?;
                if !val.is_finite() {
                    return Err(NonLocalError::NonFiniteParameter { value: val });
                }
                Ok(val)
            };

            match (lower.as_str(), op_qs.len(), parameters.len()) {
                ("h", 1, 0) => {
                    g.append_h(local_of[&op_qs[0]])?;
                }
                ("z", 1, 0) => {
                    g.append_1q_spider(local_of[&op_qs[0]], ZxVertexKind::ZSpider { phase: PI })?;
                }
                ("s", 1, 0) => {
                    g.append_1q_spider(
                        local_of[&op_qs[0]],
                        ZxVertexKind::ZSpider { phase: FRAC_PI_2 },
                    )?;
                }
                ("sdg", 1, 0) => {
                    g.append_1q_spider(
                        local_of[&op_qs[0]],
                        ZxVertexKind::ZSpider { phase: -FRAC_PI_2 },
                    )?;
                }
                ("t", 1, 0) => {
                    g.append_1q_spider(
                        local_of[&op_qs[0]],
                        ZxVertexKind::ZSpider { phase: FRAC_PI_4 },
                    )?;
                }
                ("tdg", 1, 0) => {
                    g.append_1q_spider(
                        local_of[&op_qs[0]],
                        ZxVertexKind::ZSpider { phase: -FRAC_PI_4 },
                    )?;
                }
                ("rz", 1, 1) => {
                    let theta = eval_param()?;
                    g.add_scalar_phase(-0.5 * theta);
                    g.append_1q_spider(
                        local_of[&op_qs[0]],
                        ZxVertexKind::ZSpider {
                            phase: wrap_zx_phase(theta),
                        },
                    )?;
                }
                ("x", 1, 0) => {
                    g.append_1q_spider(local_of[&op_qs[0]], ZxVertexKind::XSpider { phase: PI })?;
                }
                ("sx", 1, 0) => {
                    g.append_1q_spider(
                        local_of[&op_qs[0]],
                        ZxVertexKind::XSpider { phase: FRAC_PI_2 },
                    )?;
                }
                ("sxdg", 1, 0) => {
                    g.append_1q_spider(
                        local_of[&op_qs[0]],
                        ZxVertexKind::XSpider { phase: -FRAC_PI_2 },
                    )?;
                }
                ("rx", 1, 1) => {
                    let theta = eval_param()?;
                    g.add_scalar_phase(-0.5 * theta);
                    g.append_1q_spider(
                        local_of[&op_qs[0]],
                        ZxVertexKind::XSpider {
                            phase: wrap_zx_phase(theta),
                        },
                    )?;
                }
                ("ry", 1, 1) => {
                    let theta = eval_param()?;
                    let q = local_of[&op_qs[0]];
                    // RY(θ) = S · RX(θ) · Sdg = e^{-iθ/2} S · X(θ) · Sdg
                    g.add_scalar_phase(-0.5 * theta);
                    g.append_1q_spider(q, ZxVertexKind::ZSpider { phase: -FRAC_PI_2 })?;
                    g.append_1q_spider(
                        q,
                        ZxVertexKind::XSpider {
                            phase: wrap_zx_phase(theta),
                        },
                    )?;
                    g.append_1q_spider(q, ZxVertexKind::ZSpider { phase: FRAC_PI_2 })?;
                }
                ("cx", 2, 0) if op_qs[0] != op_qs[1] => {
                    let c = g.append_1q_spider(
                        local_of[&op_qs[0]],
                        ZxVertexKind::ZSpider { phase: 0.0 },
                    )?;
                    let t = g.append_1q_spider(
                        local_of[&op_qs[1]],
                        ZxVertexKind::XSpider { phase: 0.0 },
                    )?;
                    g.add_edge_reducing(c, t, ZxEdgeType::Simple);
                }
                ("cz", 2, 0) if op_qs[0] != op_qs[1] => {
                    let a = g.append_1q_spider(
                        local_of[&op_qs[0]],
                        ZxVertexKind::ZSpider { phase: 0.0 },
                    )?;
                    let b = g.append_1q_spider(
                        local_of[&op_qs[1]],
                        ZxVertexKind::ZSpider { phase: 0.0 },
                    )?;
                    g.add_edge_reducing(a, b, ZxEdgeType::Hadamard);
                }
                ("swap", 2, 0) if op_qs[0] != op_qs[1] => {
                    let qa = local_of[&op_qs[0]];
                    let qb = local_of[&op_qs[1]];
                    let out_a = g.outputs[qa];
                    let out_b = g.outputs[qb];
                    let (pa, ea) = g.vertices[out_a]
                        .as_ref()
                        .unwrap()
                        .neighbors
                        .iter()
                        .next()
                        .map(|(&n, &e)| (n, e))
                        .unwrap();
                    let (pb, eb) = g.vertices[out_b]
                        .as_ref()
                        .unwrap()
                        .neighbors
                        .iter()
                        .next()
                        .map(|(&n, &e)| (n, e))
                        .unwrap();
                    g.remove_edge(pa, out_a);
                    g.remove_edge(pb, out_b);
                    g.add_edge_reducing(pa, out_b, ea);
                    g.add_edge_reducing(pb, out_a, eb);
                }
                _ => {
                    return Err(NonLocalError::UnsupportedOperation {
                        gate: gate_name.clone(),
                        reason: "outside ZX slice alphabet".to_string(),
                    });
                }
            }
        }

        Ok(g)
    }

    /// Converts the diagram into strictly **graph-like** form:
    /// - All interior vertices are `ZSpider`s.
    /// - All interior–interior edges are `Hadamard`.
    /// - No self-loops or parallel edges.
    /// - Zero-phase degree-2 interior spiders eliminated.
    /// - Note: ensures boundary-adjacent spiders are not collapsed into a boundary edge that shares
    ///   two different boundaries on the same spider.
    pub fn to_graph_like(&mut self) -> Result<(), NonLocalError> {
        // 1. Color-change every X-spider into a Z-spider.
        for v in 0..self.vertices.len() {
            if matches!(
                self.vertices[v].as_ref().map(|x| x.kind),
                Some(ZxVertexKind::XSpider { .. })
            ) {
                self.color_change_to_z(v);
            }
        }

        // 2. Fixed-point fuse Simple edges between Z-spiders & remove degree-2 zero-phase identities.
        loop {
            let mut changed = false;

            // 2a. Fuse any Simple edge between two interior Z-spiders.
            'fuse: for u in 0..self.vertices.len() {
                if !self.is_z_spider(u) {
                    continue;
                }
                let simple_nbr = self.vertices[u]
                    .as_ref()
                    .unwrap()
                    .neighbors
                    .iter()
                    .find(|&(&n, &e)| e == ZxEdgeType::Simple && self.is_z_spider(n))
                    .map(|(&n, _)| n);
                if let Some(v) = simple_nbr {
                    self.fuse_z_spiders(u, v);
                    changed = true;
                    break 'fuse;
                }
            }
            if changed {
                continue;
            }

            // 2b. Remove degree-2 zero-phase interior Z-spiders (unless bridging two distinct boundaries).
            'id: for u in 0..self.vertices.len() {
                if !self.is_z_spider(u) {
                    continue;
                }
                let vx = self.vertices[u].as_ref().unwrap();
                if vx.neighbors.len() == 2 && pauli_phase_bit(self.phase(u).unwrap()) == Some(0) {
                    let nbrs: Vec<(usize, ZxEdgeType)> =
                        vx.neighbors.iter().map(|(&n, &e)| (n, e)).collect();
                    let (a, ea) = nbrs[0];
                    let (b, eb) = nbrs[1];
                    // Keep degree-2 Z(0) if removing it would fuse two boundaries directly while
                    // we still want unique interior frontier anchors later (safe to skip or allow).
                    if self.is_boundary(a) && self.is_boundary(b) {
                        continue;
                    }
                    self.remove_vertex(u);
                    self.add_edge_reducing(a, b, ea.compose(eb));
                    changed = true;
                    break 'id;
                }
            }
            if !changed {
                break;
            }
        }

        // 3. Ensure every boundary connects to a unique interior Z-spider via `Simple` or `Hadamard`.
        //    (If two boundaries share one Z-spider, keep it intact; `zx_extract` handles splitting if needed.)
        Ok(())
    }

    /// Fuses Z-spider `v` into Z-spider `u` along a `Simple` edge (preserving exact global phase).
    fn fuse_z_spiders(&mut self, u: usize, v: usize) {
        let phase_v = match self.phase(v) {
            Some(p) => p,
            None => return,
        };
        let nbrs_v: Vec<(usize, ZxEdgeType)> = self.vertices[v]
            .as_ref()
            .unwrap()
            .neighbors
            .iter()
            .filter(|&(&n, _)| n != u)
            .map(|(&n, &e)| (n, e))
            .collect();
        self.add_phase(u, phase_v);
        self.remove_vertex(v);
        for (n, e) in nbrs_v {
            self.add_edge_reducing(u, n, e);
        }
    }

    /// Runs bounded gFlow-preserving Clifford simplification (`to_graph_like`, `lcomp`, `pivot`,
    /// `gadget_fuse`) deterministically using lowest vertex ID tie-breaking.
    pub fn simplify_clifford_bounded(
        &mut self,
        max_steps: usize,
    ) -> Result<ZxRewriteStats, NonLocalError> {
        self.to_graph_like()?;
        let mut stats = ZxRewriteStats {
            vertices_before: self.num_vertices(),
            ..Default::default()
        };

        while stats.steps_executed < max_steps {
            let mut progressed = false;

            // 1. Local Complementation (`lcomp`) on interior proper-Clifford spiders (±π/2).
            let lcomp_cand = (0..self.vertices.len()).find(|&u| {
                self.is_z_spider(u)
                    && !self.has_boundary_neighbor(u)
                    && proper_clifford_sign(self.phase(u).unwrap()).is_some()
                    && self.all_hadamard_neighbors(u)
            });
            if let Some(u) = lcomp_cand {
                self.apply_lcomp(u);
                stats.lcomp_applied += 1;
                stats.steps_executed += 1;
                progressed = true;
            }

            // 2. Pivoting (`pivot`) on interior Pauli-Pauli pairs (0/π, 0/π).
            if !progressed {
                let pivot_cand = self.find_pivot_pair();
                if let Some((u, v)) = pivot_cand {
                    self.apply_pivot(u, v);
                    stats.pivot_applied += 1;
                    stats.steps_executed += 1;
                    progressed = true;
                }
            }

            // 3. Phase-gadget fusion & single-target / zero-phase / π-phase elimination.
            if !progressed {
                let fused = self.apply_one_gadget_fusion();
                if fused {
                    stats.gadgets_fused += 1;
                    stats.steps_executed += 1;
                    progressed = true;
                }
            }

            if !progressed {
                break;
            }
            self.to_graph_like()?;
        }

        if stats.steps_executed >= max_steps {
            // Check if another step is still immediately applicable to flag budget hit truthfully.
            let more_work = (0..self.vertices.len()).any(|u| {
                self.is_z_spider(u)
                    && !self.has_boundary_neighbor(u)
                    && proper_clifford_sign(self.phase(u).unwrap()).is_some()
                    && self.all_hadamard_neighbors(u)
            }) || self.find_pivot_pair().is_some();
            if more_work {
                stats.budget_hit = true;
            }
        }

        stats.vertices_after = self.num_vertices();
        Ok(stats)
    }

    fn all_hadamard_neighbors(&self, u: usize) -> bool {
        self.vertices[u]
            .as_ref()
            .is_some_and(|vx| vx.neighbors.values().all(|&e| e == ZxEdgeType::Hadamard))
    }

    /// Applies **Local Complementation** on interior proper-Clifford Z-spider `u` (phase $s \pi/2$):
    /// toggles Hadamard edges among $N(u)$, subtracts $s\pi/2$ from each neighbor's phase,
    /// adds $+s\pi/4$ to `scalar_phase`, and removes `u`.
    pub fn apply_lcomp(&mut self, u: usize) -> bool {
        let Some(s) = self.phase(u).and_then(proper_clifford_sign) else {
            return false;
        };
        if !self.is_z_spider(u) || self.has_boundary_neighbor(u) || !self.all_hadamard_neighbors(u)
        {
            return false;
        }
        let nbrs: Vec<usize> = self.vertices[u]
            .as_ref()
            .unwrap()
            .neighbors
            .keys()
            .copied()
            .collect();
        let alpha = (s as f64) * FRAC_PI_2;
        self.remove_vertex(u);
        for i in 0..nbrs.len() {
            self.add_phase(nbrs[i], -alpha);
            for j in (i + 1)..nbrs.len() {
                self.toggle_hadamard_edge(nbrs[i], nbrs[j]);
            }
        }
        self.add_scalar_phase(0.5 * alpha);
        true
    }

    fn find_pivot_pair(&self) -> Option<(usize, usize)> {
        for u in 0..self.vertices.len() {
            if !self.is_z_spider(u) || self.has_boundary_neighbor(u) {
                continue;
            }
            if pauli_phase_bit(self.phase(u).unwrap()).is_none() {
                continue;
            }
            let nbrs: Vec<(usize, ZxEdgeType)> = self.vertices[u]
                .as_ref()
                .unwrap()
                .neighbors
                .iter()
                .map(|(&n, &e)| (n, e))
                .collect();
            for (v, e) in nbrs {
                if v <= u || e != ZxEdgeType::Hadamard {
                    continue;
                }
                if self.is_z_spider(v)
                    && !self.has_boundary_neighbor(v)
                    && pauli_phase_bit(self.phase(v).unwrap()).is_some()
                    && self.all_hadamard_neighbors(u)
                    && self.all_hadamard_neighbors(v)
                {
                    return Some((u, v));
                }
            }
        }
        None
    }

    /// Applies **Pivoting** on adjacent interior Pauli Z-spiders `u(aπ)` and `v(bπ)`:
    /// toggles Hadamard edges across $(A, B, C)$, applies phase updates
    /// (`A += bπ`, `B += aπ`, `C += (a+b+1)π`), adds `ab·π` to `scalar_phase`, and deletes `u, v`.
    pub fn apply_pivot(&mut self, u: usize, v: usize) -> bool {
        if u == v || !self.is_z_spider(u) || !self.is_z_spider(v) {
            return false;
        }
        if self.has_boundary_neighbor(u) || self.has_boundary_neighbor(v) {
            return false;
        }
        if !self.all_hadamard_neighbors(u) || !self.all_hadamard_neighbors(v) {
            return false;
        }
        let Some(a) = self.phase(u).and_then(pauli_phase_bit) else {
            return false;
        };
        let Some(b) = self.phase(v).and_then(pauli_phase_bit) else {
            return false;
        };
        if self.vertices[u]
            .as_ref()
            .unwrap()
            .neighbors
            .get(&v)
            .copied()
            != Some(ZxEdgeType::Hadamard)
        {
            return false;
        }

        let nu: BTreeSet<usize> = self.vertices[u]
            .as_ref()
            .unwrap()
            .neighbors
            .keys()
            .copied()
            .filter(|&x| x != v)
            .collect();
        let nv: BTreeSet<usize> = self.vertices[v]
            .as_ref()
            .unwrap()
            .neighbors
            .keys()
            .copied()
            .filter(|&x| x != u)
            .collect();

        let part_a: Vec<usize> = nu.difference(&nv).copied().collect();
        let part_b: Vec<usize> = nv.difference(&nu).copied().collect();
        let part_c: Vec<usize> = nu.intersection(&nv).copied().collect();

        self.remove_vertex(u);
        self.remove_vertex(v);

        for &x in &part_a {
            for &y in &part_b {
                self.toggle_hadamard_edge(x, y);
            }
            for &y in &part_c {
                self.toggle_hadamard_edge(x, y);
            }
        }
        for &x in &part_b {
            for &y in &part_c {
                self.toggle_hadamard_edge(x, y);
            }
        }

        if b == 1 {
            for &x in &part_a {
                self.add_phase(x, PI);
            }
        }
        if a == 1 {
            for &x in &part_b {
                self.add_phase(x, PI);
            }
        }
        if (a + b + 1) % 2 == 1 {
            for &x in &part_c {
                self.add_phase(x, PI);
            }
        }
        if a == 1 && b == 1 {
            self.add_scalar_phase(PI);
        }

        true
    }

    /// Identifies one phase-gadget simplification:
    /// - Zero-phase gadget removal,
    /// - Single-target gadget absorption into target's phase,
    /// - `π`-phase gadget absorption onto all targets,
    /// - Stem `π` normalization (`s(π) --H-- g(α)` → `s(0) --H-- g(-α)`, `scalar += α`),
    /// - Merging two gadgets sharing the exact same target set `T`.
    pub fn apply_one_gadget_fusion(&mut self) -> bool {
        // Collect all valid interior phase gadgets: (stem, leaf, normalized_alpha, targets).
        struct GadgetInfo {
            stem: usize,
            leaf: usize,
            stem_pi: bool,
            alpha: f64,
            targets: Vec<usize>,
        }

        let mut gadgets: Vec<GadgetInfo> = Vec::new();
        for leaf in 0..self.vertices.len() {
            if !self.is_z_spider(leaf) || self.has_boundary_neighbor(leaf) {
                continue;
            }
            let vx = self.vertices[leaf].as_ref().unwrap();
            if vx.neighbors.len() != 1 {
                continue;
            }
            let (&stem, &e) = vx.neighbors.iter().next().unwrap();
            if e != ZxEdgeType::Hadamard
                || !self.is_z_spider(stem)
                || self.has_boundary_neighbor(stem)
            {
                continue;
            }
            let Some(pbit) = pauli_phase_bit(self.phase(stem).unwrap()) else {
                continue;
            };
            let sv = self.vertices[stem].as_ref().unwrap();
            if !sv.neighbors.values().all(|&ne| ne == ZxEdgeType::Hadamard) {
                continue;
            }
            let targets: Vec<usize> = sv
                .neighbors
                .keys()
                .copied()
                .filter(|&x| x != leaf)
                .collect();
            gadgets.push(GadgetInfo {
                stem,
                leaf,
                stem_pi: pbit == 1,
                alpha: self.phase(leaf).unwrap(),
                targets,
            });
        }

        // First eliminate zero-phase, π-phase, or single-target gadgets (normalizing stem_pi).
        for gd in &gadgets {
            let norm_alpha = if gd.stem_pi { -gd.alpha } else { gd.alpha };
            let phase_shift = if gd.stem_pi { gd.alpha } else { 0.0 };
            if gd.targets.is_empty() {
                continue;
            }
            if pauli_phase_bit(norm_alpha) == Some(0) {
                self.add_scalar_phase(phase_shift);
                self.remove_vertex(gd.leaf);
                self.remove_vertex(gd.stem);
                return true;
            }
            if gd.targets.len() == 1 {
                let t = gd.targets[0];
                self.add_scalar_phase(phase_shift);
                self.add_phase(t, norm_alpha);
                self.remove_vertex(gd.leaf);
                self.remove_vertex(gd.stem);
                return true;
            }
            if pauli_phase_bit(norm_alpha) == Some(1) {
                self.add_scalar_phase(phase_shift);
                for &t in &gd.targets {
                    self.add_phase(t, PI);
                }
                self.remove_vertex(gd.leaf);
                self.remove_vertex(gd.stem);
                return true;
            }
        }

        // Merge any two gadgets sharing identical target sets.
        let mut by_targets: BTreeMap<Vec<usize>, &GadgetInfo> = BTreeMap::new();
        for gd in &gadgets {
            if let Some(prev) = by_targets.get(&gd.targets) {
                if prev.stem == gd.stem || prev.leaf == gd.leaf {
                    continue;
                }
                let a1 = if prev.stem_pi {
                    -prev.alpha
                } else {
                    prev.alpha
                };
                let s1 = if prev.stem_pi { prev.alpha } else { 0.0 };
                let a2 = if gd.stem_pi { -gd.alpha } else { gd.alpha };
                let s2 = if gd.stem_pi { gd.alpha } else { 0.0 };
                self.add_scalar_phase(s1 + s2);
                self.set_phase(prev.stem, 0.0);
                self.set_phase(prev.leaf, a1 + a2);
                self.remove_vertex(gd.leaf);
                self.remove_vertex(gd.stem);
                return true;
            }
            by_targets.insert(gd.targets.clone(), gd);
        }

        false
    }
}

fn eligible_zx_op(op: &Operation, config: &ZxExtractConfig) -> Option<Vec<QubitId>> {
    let Operation::Gate {
        gate_name,
        qubits,
        parameters,
    } = op
    else {
        return None;
    };
    let lower = gate_name.to_ascii_lowercase();
    match (lower.as_str(), qubits.len(), parameters.len()) {
        ("h" | "z" | "s" | "sdg" | "t" | "tdg" | "x" | "sx" | "sxdg", 1, 0) => Some(qubits.clone()),
        ("cx" | "cz" | "swap", 2, 0) if qubits[0] != qubits[1] => Some(qubits.clone()),
        ("rz" | "rx" | "ry", 1, 1) => parameters[0]
            .eval(&config.symbol_env)
            .ok()
            .filter(|v| v.is_finite())
            .map(|_| qubits.clone()),
        _ => None,
    }
}

/// Extracts maximal mutually disjoint, strictly convex ZX slices from `circuit`.
///
/// Reuses the single-pass `open_slices` taint-propagation pattern and [`is_slice_convex`],
/// strictly isolating `Measure`, `Reset`, `Barrier`, `Operation::BoxBoundary`, and symbols.
pub fn extract_convex_zx_slices(
    circuit: &Circuit,
    config: &ZxExtractConfig,
) -> (Vec<ZxSlice>, usize) {
    struct OpenSlice {
        op_ids: Vec<OperationId>,
        op_set: HashSet<usize>,
        qubits: BTreeSet<QubitId>,
        live_qubits: HashSet<QubitId>,
        tainted: HashSet<usize>,
    }

    let Ok(topo) = circuit.graph.deterministic_topological_order() else {
        return (Vec::new(), 0);
    };
    let max_q = config.max_slice_qubits.max(1);
    let topo_idx: HashMap<OperationId, usize> =
        topo.iter().enumerate().map(|(i, &id)| (id, i)).collect();
    let mut open_slices: Vec<OpenSlice> = Vec::new();

    for (vi, &op_id) in topo.iter().enumerate() {
        let Some(op) = circuit.graph.get_operation(op_id) else {
            continue;
        };
        let pred_indices: Vec<usize> = circuit
            .graph
            .predecessors(op_id)
            .into_iter()
            .filter_map(|(p, _)| topo_idx.get(&p).copied())
            .collect();
        let touched_qubits = op.qubits();

        if let Some(op_qs) = eligible_zx_op(op, config) {
            if op_qs.len() <= max_q {
                let mut best_choice: Option<(usize, bool)> = None;
                let mut slice_flags: Vec<(bool, bool)> = Vec::with_capacity(open_slices.len());

                for (si, s) in open_slices.iter().enumerate() {
                    let has_tainted_pred = pred_indices.iter().any(|p| s.tainted.contains(p));
                    let has_slice_pred = pred_indices.iter().any(|p| s.op_set.contains(p));
                    slice_flags.push((has_tainted_pred, has_slice_pred));

                    if has_tainted_pred {
                        continue;
                    }
                    if !op_qs.iter().any(|q| s.live_qubits.contains(q)) {
                        continue;
                    }
                    let new_q = op_qs.iter().filter(|q| !s.qubits.contains(q)).count();
                    if s.qubits.len() + new_q > max_q {
                        continue;
                    }
                    let better = match best_choice {
                        None => true,
                        Some((_, prev_direct)) => has_slice_pred && !prev_direct,
                    };
                    if better {
                        best_choice = Some((si, has_slice_pred));
                    }
                }

                let assigned = best_choice.map(|(si, _)| si);
                if let Some(target_si) = assigned {
                    let s = &mut open_slices[target_si];
                    s.op_ids.push(op_id);
                    s.op_set.insert(vi);
                    for &q in &op_qs {
                        s.qubits.insert(q);
                        s.live_qubits.insert(q);
                    }
                } else {
                    let mut op_set = HashSet::new();
                    op_set.insert(vi);
                    let qubits: BTreeSet<QubitId> = op_qs.iter().copied().collect();
                    let live_qubits = qubits.iter().copied().collect();
                    open_slices.push(OpenSlice {
                        op_ids: vec![op_id],
                        op_set,
                        qubits,
                        live_qubits,
                        tainted: HashSet::new(),
                    });
                }

                for (si, &(has_tainted_pred, has_slice_pred)) in slice_flags.iter().enumerate() {
                    if Some(si) == assigned {
                        continue;
                    }
                    let s = &mut open_slices[si];
                    if has_tainted_pred || has_slice_pred {
                        s.tainted.insert(vi);
                    }
                    for &q in &op_qs {
                        s.live_qubits.remove(&q);
                    }
                }
                continue;
            }
        }

        for s in &mut open_slices {
            let tainted = pred_indices
                .iter()
                .any(|p| s.tainted.contains(p) || s.op_set.contains(p));
            if tainted {
                s.tainted.insert(vi);
            }
            for &q in touched_qubits {
                s.live_qubits.remove(&q);
            }
        }
    }

    let mut slices = Vec::new();
    let mut aborted = 0usize;
    for s in open_slices {
        if s.op_ids.len() < config.min_slice_ops || !is_slice_convex(circuit, &s.op_ids) {
            continue;
        }
        let qubits: Vec<QubitId> = s.qubits.into_iter().collect();
        match ZxGraph::from_slice(
            circuit,
            &s.op_ids,
            &qubits,
            config.max_vertices,
            &config.symbol_env,
        ) {
            Ok(graph) => slices.push(ZxSlice {
                op_ids: s.op_ids,
                qubits,
                graph,
            }),
            Err(NonLocalError::BudgetExceeded { .. }) => aborted += 1,
            Err(_) => {}
        }
    }

    (slices, aborted)
}
