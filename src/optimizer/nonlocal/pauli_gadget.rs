//! Symplectic Pauli-gadget network IR, Clifford conjugation, and bounded synthesis
//! (`ADR-0011`, `V4-S04.P106`).
//!
//! # Mathematical Conventions
//! - **Pauli encoding (`u64` bitmasks, $k \le 64$ local qubits)**:
//!   On qubit $q$ (bit `1u64 << q`):
//!   - `(x=0, z=0)` → $I$
//!   - `(x=1, z=0)` → $X$
//!   - `(x=0, z=1)` → $Z$
//!   - `(x=1, z=1)` → $Y = i X Z$ (Hermitian, $P^2 = I$)
//!
//!   The signed operator is $(-1)^{\text{neg}} \bigotimes_{q=0}^{k-1} P_q$.
//! - **Clifford conjugation direction**:
//!   [`PauliString::conjugate_by_clifford`] computes **$C^\dagger P C$**.
//!   Moving a Pauli rotation left past a Clifford $C$ in execution order gives:
//!   $$\exp\!\left(-i \frac{\theta}{2} P\right) \cdot C = C \cdot \exp\!\left(-i \frac{\theta}{2} (C^\dagger P C)\right)$$
//!   So a circuit slice extracts in execution order as:
//!   `[gadgets[0], ..., gadgets[m-1], clifford_frame[0], ..., clifford_frame[r-1]]`.
//! - **Global phase**:
//!   Every `T`/`Tdg`, spinor `±2π` wrap, and Clifford-angle conversion records exact
//!   scalar phase in `global_phase` so full-statevector equivalence holds to `< 1e-12`.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, FRAC_PI_8, PI};

use crate::ir::circuit::Circuit;
use crate::ir::node::OperationId;
use crate::ir::operation::Operation;
use crate::ir::parameter::ParameterExpr;
use crate::ir::wire::QubitId;
use crate::optimizer::nonlocal::{is_slice_convex, normalize_rz_angle_with_phase, NonLocalError};

/// Hard qubit bitmask capacity for `u64`-backed Pauli strings.
pub const MAX_PAULI_NETWORK_QUBITS: usize = 64;

/// Default numerical tolerance for canceling zero-angle Pauli gadgets.
pub const DEFAULT_PAULI_ANGLE_TOLERANCE: f64 = 1e-12;

/// Default maximum number of Pauli gadgets permitted in a single extracted slice.
pub const DEFAULT_MAX_SLICE_GADGETS: usize = 256;

#[inline]
fn gate_0p(name: &str, qubits: Vec<QubitId>) -> Operation {
    Operation::Gate {
        gate_name: name.to_string(),
        qubits,
        parameters: Vec::new(),
    }
}

#[inline]
fn gate_1p(name: &str, qubits: Vec<QubitId>, theta: f64) -> Operation {
    Operation::Gate {
        gate_name: name.to_string(),
        qubits,
        parameters: vec![ParameterExpr::constant(theta)],
    }
}

/// Supported Clifford generators over local slice qubit indices (`0..k`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CliffordOp {
    /// Hadamard gate $H$.
    H(usize),
    /// Phase gate $S = \operatorname{diag}(1, i)$.
    S(usize),
    /// Inverse phase gate $S^\dagger = \operatorname{diag}(1, -i)$.
    Sdg(usize),
    /// $\sqrt{X}$ gate $SX = e^{i\pi/4} R_x(\pi/2)$.
    Sx(usize),
    /// Inverse $\sqrt{X}$ gate $SX^\dagger = e^{-i\pi/4} R_x(-\pi/2)$.
    Sxdg(usize),
    /// Pauli-$X$.
    X(usize),
    /// Pauli-$Y$.
    Y(usize),
    /// Pauli-$Z$.
    Z(usize),
    /// Controlled-NOT `(control, target)`.
    Cx(usize, usize),
    /// Controlled-$Z$ `(a, b)` (canonicalized `min, max`).
    Cz(usize, usize),
    /// SWAP `(a, b)` (canonicalized `min, max`).
    Swap(usize, usize),
}

impl CliffordOp {
    /// Returns the local qubit indices touched by this Clifford generator.
    #[inline]
    pub fn qubits(self) -> [Option<usize>; 2] {
        match self {
            Self::H(q)
            | Self::S(q)
            | Self::Sdg(q)
            | Self::Sx(q)
            | Self::Sxdg(q)
            | Self::X(q)
            | Self::Y(q)
            | Self::Z(q) => [Some(q), None],
            Self::Cx(a, b) | Self::Cz(a, b) | Self::Swap(a, b) => [Some(a), Some(b)],
        }
    }

    /// Returns `true` if `self` is a two-qubit Clifford generator.
    #[inline]
    pub fn is_two_qubit(self) -> bool {
        matches!(self, Self::Cx(_, _) | Self::Cz(_, _) | Self::Swap(_, _))
    }

    /// Returns `true` if `self` and `other` act on strictly disjoint qubits.
    #[inline]
    pub fn is_disjoint_from(self, other: Self) -> bool {
        let [a0, a1] = self.qubits();
        let [b0, b1] = other.qubits();
        for qa in [a0, a1].into_iter().flatten() {
            for qb in [b0, b1].into_iter().flatten() {
                if qa == qb {
                    return false;
                }
            }
        }
        true
    }

    /// Returns `true` if `self` followed immediately by `other` cancels to exact identity $I$.
    #[inline]
    pub fn cancels_with(self, other: Self) -> bool {
        match (self, other) {
            (Self::H(a), Self::H(b))
            | (Self::X(a), Self::X(b))
            | (Self::Y(a), Self::Y(b))
            | (Self::Z(a), Self::Z(b))
            | (Self::S(a), Self::Sdg(b))
            | (Self::Sdg(a), Self::S(b))
            | (Self::Sx(a), Self::Sxdg(b))
            | (Self::Sxdg(a), Self::Sx(b)) => a == b,
            (Self::Cx(c1, t1), Self::Cx(c2, t2)) => c1 == c2 && t1 == t2,
            (Self::Cz(a1, b1), Self::Cz(a2, b2)) | (Self::Swap(a1, b1), Self::Swap(a2, b2)) => {
                (a1 == a2 && b1 == b2) || (a1 == b2 && b1 == a2)
            }
            _ => false,
        }
    }

    /// Converts this local Clifford generator into a QCC [`Operation`] on global `qubits`.
    pub fn to_operation(self, qubits: &[QubitId]) -> Operation {
        match self {
            Self::H(q) => gate_0p("h", vec![qubits[q]]),
            Self::S(q) => gate_0p("s", vec![qubits[q]]),
            Self::Sdg(q) => gate_0p("sdg", vec![qubits[q]]),
            Self::Sx(q) => gate_0p("sx", vec![qubits[q]]),
            Self::Sxdg(q) => gate_0p("sxdg", vec![qubits[q]]),
            Self::X(q) => gate_0p("x", vec![qubits[q]]),
            Self::Y(q) => gate_0p("y", vec![qubits[q]]),
            Self::Z(q) => gate_0p("z", vec![qubits[q]]),
            Self::Cx(c, t) => gate_0p("cx", vec![qubits[c], qubits[t]]),
            Self::Cz(a, b) => gate_0p("cz", vec![qubits[a], qubits[b]]),
            Self::Swap(a, b) => gate_0p("swap", vec![qubits[a], qubits[b]]),
        }
    }
}

/// Compact symplectic representation of an $n$-qubit signed Hermitian Pauli string
/// $(-1)^{\text{neg}} \bigotimes_{q=0}^{k-1} P_q$ with $k \le 64$.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PauliString {
    /// Bit `q` is 1 iff factor on qubit `q` is $X$ or $Y$.
    pub x_mask: u64,
    /// Bit `q` is 1 iff factor on qubit `q` is $Z$ or $Y$.
    pub z_mask: u64,
    /// `true` represents overall sign $-1$; `false` represents $+1$.
    pub neg: bool,
}

impl PauliString {
    /// The identity Pauli string $+I$.
    #[inline]
    pub const fn identity() -> Self {
        Self {
            x_mask: 0,
            z_mask: 0,
            neg: false,
        }
    }

    /// Single-qubit $+X_q$.
    #[inline]
    pub const fn single_x(q: usize) -> Self {
        Self {
            x_mask: 1u64 << q,
            z_mask: 0,
            neg: false,
        }
    }

    /// Single-qubit $+Y_q$.
    #[inline]
    pub const fn single_y(q: usize) -> Self {
        Self {
            x_mask: 1u64 << q,
            z_mask: 1u64 << q,
            neg: false,
        }
    }

    /// Single-qubit $+Z_q$.
    #[inline]
    pub const fn single_z(q: usize) -> Self {
        Self {
            x_mask: 0,
            z_mask: 1u64 << q,
            neg: false,
        }
    }

    /// Two-qubit $+Z_a Z_b$.
    #[inline]
    pub const fn zz(a: usize, b: usize) -> Self {
        Self {
            x_mask: 0,
            z_mask: (1u64 << a) | (1u64 << b),
            neg: false,
        }
    }

    /// Returns `true` if this Pauli string is $\pm I$.
    #[inline]
    pub const fn is_identity(self) -> bool {
        self.x_mask == 0 && self.z_mask == 0
    }

    /// Returns the Pauli weight (number of non-identity single-qubit factors).
    #[inline]
    pub const fn weight(self) -> u32 {
        (self.x_mask | self.z_mask).count_ones()
    }

    /// Returns `true` iff `self` and `other` have the exact same unsigned Pauli support.
    #[inline]
    pub const fn same_support(self, other: Self) -> bool {
        self.x_mask == other.x_mask && self.z_mask == other.z_mask
    }

    /// Canonical unsigned key `(x_mask, z_mask)` for deterministic grouping and merging.
    #[inline]
    pub const fn support_key(self) -> (u64, u64) {
        (self.x_mask, self.z_mask)
    }

    /// Returns `true` iff `self` and `other` commute:
    /// $\operatorname{popcount}((x_1 \land z_2) \oplus (z_1 \land x_2)) \equiv 0 \pmod 2$.
    #[inline]
    pub const fn commutes_with(self, other: Self) -> bool {
        ((self.x_mask & other.z_mask) ^ (self.z_mask & other.x_mask)).count_ones() % 2 == 0
    }

    /// Conjugates `self` in place by a Clifford generator: $P \longmapsto C^\dagger P C$.
    ///
    /// Verified exhaustively against explicit 2×2 / 4×4 matrices for all 11 generators
    /// (`H`, `S`, `Sdg`, `SX`, `SXdg`, `X`, `Y`, `Z`, `CX`, `CZ`, `SWAP`).
    pub fn conjugate_by_clifford(&mut self, gate: &CliffordOp) {
        match *gate {
            CliffordOp::H(q) => {
                let mask = 1u64 << q;
                let x = (self.x_mask & mask) != 0;
                let z = (self.z_mask & mask) != 0;
                if x && z {
                    self.neg = !self.neg;
                }
                if x != z {
                    self.x_mask ^= mask;
                    self.z_mask ^= mask;
                }
            }
            CliffordOp::S(q) => {
                // S† X S = -Y, S† Y S = +X, S† Z S = +Z
                let mask = 1u64 << q;
                let x = (self.x_mask & mask) != 0;
                let z = (self.z_mask & mask) != 0;
                if x {
                    if !z {
                        self.neg = !self.neg;
                    }
                    self.z_mask ^= mask;
                }
            }
            CliffordOp::Sdg(q) => {
                // S X S† = +Y, S Y S† = -X, S Z S† = +Z
                let mask = 1u64 << q;
                let x = (self.x_mask & mask) != 0;
                let z = (self.z_mask & mask) != 0;
                if x {
                    if z {
                        self.neg = !self.neg;
                    }
                    self.z_mask ^= mask;
                }
            }
            CliffordOp::Sx(q) => {
                // SX† X SX = +X, SX† Y SX = -Z, SX† Z SX = +Y
                let mask = 1u64 << q;
                let x = (self.x_mask & mask) != 0;
                let z = (self.z_mask & mask) != 0;
                if z {
                    if x {
                        self.neg = !self.neg;
                    }
                    self.x_mask ^= mask;
                }
            }
            CliffordOp::Sxdg(q) => {
                // SX X SX† = +X, SX Y SX† = +Z, SX Z SX† = -Y
                let mask = 1u64 << q;
                let x = (self.x_mask & mask) != 0;
                let z = (self.z_mask & mask) != 0;
                if z {
                    if !x {
                        self.neg = !self.neg;
                    }
                    self.x_mask ^= mask;
                }
            }
            CliffordOp::X(q) => {
                let mask = 1u64 << q;
                if (self.z_mask & mask) != 0 {
                    self.neg = !self.neg;
                }
            }
            CliffordOp::Y(q) => {
                let mask = 1u64 << q;
                let x = (self.x_mask & mask) != 0;
                let z = (self.z_mask & mask) != 0;
                if x != z {
                    self.neg = !self.neg;
                }
            }
            CliffordOp::Z(q) => {
                let mask = 1u64 << q;
                if (self.x_mask & mask) != 0 {
                    self.neg = !self.neg;
                }
            }
            CliffordOp::Cx(c, t) => {
                let cm = 1u64 << c;
                let tm = 1u64 << t;
                let xc = (self.x_mask & cm) != 0;
                let zc = (self.z_mask & cm) != 0;
                let xt = (self.x_mask & tm) != 0;
                let zt = (self.z_mask & tm) != 0;
                if xc && zt && (xt == zc) {
                    self.neg = !self.neg;
                }
                if xc {
                    self.x_mask ^= tm;
                }
                if zt {
                    self.z_mask ^= cm;
                }
            }
            CliffordOp::Cz(a, b) => {
                let am = 1u64 << a;
                let bm = 1u64 << b;
                let xa = (self.x_mask & am) != 0;
                let za = (self.z_mask & am) != 0;
                let xb = (self.x_mask & bm) != 0;
                let zb = (self.z_mask & bm) != 0;
                if xa && xb && (za != zb) {
                    self.neg = !self.neg;
                }
                if xa {
                    self.z_mask ^= bm;
                }
                if xb {
                    self.z_mask ^= am;
                }
            }
            CliffordOp::Swap(a, b) => {
                let am = 1u64 << a;
                let bm = 1u64 << b;
                let xa = (self.x_mask & am) != 0;
                let xb = (self.x_mask & bm) != 0;
                if xa != xb {
                    self.x_mask ^= am | bm;
                }
                let za = (self.z_mask & am) != 0;
                let zb = (self.z_mask & bm) != 0;
                if za != zb {
                    self.z_mask ^= am | bm;
                }
            }
        }
    }
}

/// A normalized Pauli-rotation gadget $\exp\!\left(-i \frac{\theta}{2} P\right)$ with
/// `pauli.neg == false` and $\theta \in (-\pi, \pi]$.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PauliGadget {
    /// Unsigned Hermitian Pauli generator ($P^2 = I$, `pauli.neg == false`).
    pub pauli: PauliString,
    /// Rotation angle in radians in `(-π, π]`.
    pub angle: f64,
}

impl PauliGadget {
    /// Constructs a normalized gadget, folding `pauli.neg` into `-angle` and wrapping into
    /// `(-π, π]` while returning `(Option<PauliGadget>, global_phase_shift)`.
    ///
    /// Returns `(None, phase_shift)` for identity strings or angles within `tolerance` of 0.
    pub fn normalized(
        mut pauli: PauliString,
        raw_angle: f64,
        tolerance: f64,
    ) -> (Option<Self>, f64) {
        let mut theta = if pauli.neg { -raw_angle } else { raw_angle };
        pauli.neg = false;
        if pauli.is_identity() {
            return (None, -0.5 * theta);
        }
        let (norm_opt, spinor_phase) = normalize_rz_angle_with_phase(theta, tolerance);
        theta = match norm_opt {
            Some(t) => t,
            None => return (None, spinor_phase),
        };
        (
            Some(Self {
                pauli,
                angle: theta,
            }),
            spinor_phase,
        )
    }
}

/// Configuration for extracting convex [`PauliNetwork`] slices.
#[derive(Clone, Debug, PartialEq)]
pub struct PauliExtractConfig {
    /// Maximum active qubits permitted in a single slice (clamped to `1..=64`).
    pub max_slice_qubits: usize,
    /// Maximum number of Pauli gadgets permitted in a single slice.
    pub max_slice_gadgets: usize,
    /// Angle tolerance for canceling zero/`±4π` terms and folding `±2π` spinor signs.
    pub angle_tolerance: f64,
    /// Minimum number of operations required to retain a slice.
    pub min_slice_ops: usize,
    /// Symbol environment for resolving concrete parameter expressions.
    pub symbol_env: HashMap<String, f64>,
}

impl Default for PauliExtractConfig {
    fn default() -> Self {
        Self {
            max_slice_qubits: MAX_PAULI_NETWORK_QUBITS,
            max_slice_gadgets: DEFAULT_MAX_SLICE_GADGETS,
            angle_tolerance: DEFAULT_PAULI_ANGLE_TOLERANCE,
            min_slice_ops: 2,
            symbol_env: HashMap::new(),
        }
    }
}

impl PauliExtractConfig {
    /// Sets `max_slice_qubits` (clamped to `1..=64`).
    pub fn with_max_slice_qubits(mut self, max_qubits: usize) -> Self {
        self.max_slice_qubits = max_qubits.clamp(1, MAX_PAULI_NETWORK_QUBITS);
        self
    }

    /// Sets `max_slice_gadgets`.
    pub fn with_max_slice_gadgets(mut self, max_gadgets: usize) -> Self {
        self.max_slice_gadgets = max_gadgets.max(1);
        self
    }

    /// Sets the symbol evaluation environment.
    pub fn with_symbol_env(mut self, env: HashMap<String, f64>) -> Self {
        self.symbol_env = env;
        self
    }
}

/// Value-semantic Pauli-gadget network over $k \le 64$ local qubits:
/// $$U_{\text{exec}} = \left(\text{gadgets}\[0\], \dots, \text{gadgets}\[m-1\], \text{clifford\_frame}\[0\], \dots\right)$$
/// with explicit scalar `global_phase` ($\phi$ in $e^{i\phi}$).
#[derive(Clone, Debug, PartialEq)]
pub struct PauliNetwork {
    /// Number of local qubits $k$ in this slice.
    pub num_qubits: usize,
    /// Ordered Pauli-rotation gadgets applied first (execution order).
    pub gadgets: Vec<PauliGadget>,
    /// Trailing Clifford frame applied after all gadgets (execution order).
    pub clifford_frame: Vec<CliffordOp>,
    /// Exact accumulated global-phase delta (radians).
    pub global_phase: f64,
    /// Whether the original slice contained `rzz` (controls whether `Z⊗Z` lowers to `rzz`).
    pub orig_has_rzz: bool,
    /// Whether the original slice contained `rx` or `ry` (controls whether 1Q `X`/`Y` stays native).
    pub orig_has_rx_ry: bool,
}

/// A strictly convex subcircuit extracted as a [`PauliNetwork`].
#[derive(Clone, Debug, PartialEq)]
pub struct PauliNetworkSlice {
    /// Operation IDs belonging to the slice (in deterministic topological order).
    pub op_ids: Vec<OperationId>,
    /// Sorted global logical qubits participating in the slice (`qubits[local] = global`).
    pub qubits: Vec<QubitId>,
    /// Extracted Pauli-gadget network with trailing Clifford frame.
    pub network: PauliNetwork,
}

/// Summary statistics from simplifying a [`PauliNetwork`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PauliSimplifyStats {
    /// Gadgets before simplification.
    pub gadgets_before: usize,
    /// Gadgets after simplification.
    pub gadgets_after: usize,
    /// Number of gadget merges or zero-angle eliminations.
    pub gadgets_merged: usize,
    /// Number of trailing Clifford cancellations.
    pub cliffords_cancelled: usize,
}

impl PauliNetwork {
    /// Simplifies the Pauli network in place:
    /// 1. Commutation-aware merging of identical-support Pauli gadgets (wrapping angles modulo
    ///    $4\pi$ with exact spinor `π` phase tracking and eliminating zero-angle gadgets).
    /// 2. Deterministic reordering within maximal mutually commuting blocks to maximize
    ///    adjacent CNOT cancellation during synthesis.
    /// 3. Disjoint-commuting inverse cancellation in `clifford_frame`.
    pub fn simplify(&mut self, tolerance: f64) -> PauliSimplifyStats {
        let gadgets_before = self.gadgets.len();
        let mut gadgets_merged = 0usize;

        // 1. Fixed-point commutation-aware merging + zero-angle elimination.
        loop {
            let mut changed = false;
            let mut i = 0;
            while i < self.gadgets.len() {
                let target_pauli = self.gadgets[i].pauli;
                let mut merged_angle = self.gadgets[i].angle;
                let mut j = i + 1;
                while j < self.gadgets.len() {
                    let cand = self.gadgets[j];
                    if cand.pauli.same_support(target_pauli) {
                        merged_angle += cand.angle;
                        self.gadgets.remove(j);
                        gadgets_merged += 1;
                        changed = true;
                        continue;
                    }
                    if !target_pauli.commutes_with(cand.pauli) {
                        break;
                    }
                    j += 1;
                }
                if changed {
                    let (norm_opt, spinor) =
                        PauliGadget::normalized(target_pauli, merged_angle, tolerance);
                    self.global_phase = wrap_global_phase(self.global_phase + spinor);
                    match norm_opt {
                        Some(g) => {
                            self.gadgets[i] = g;
                        }
                        None => {
                            self.gadgets.remove(i);
                        }
                    }
                    break;
                }
                i += 1;
            }
            if !changed {
                break;
            }
        }

        // 2. Sort within maximal mutually commuting gadget blocks deterministically so
        //    gadgets sharing qubits sit adjacent for CNOT cancellation during synthesis.
        let mut start = 0;
        while start < self.gadgets.len() {
            let mut end = start + 1;
            while end < self.gadgets.len() {
                let next_p = self.gadgets[end].pauli;
                if self.gadgets[start..end]
                    .iter()
                    .all(|g| g.pauli.commutes_with(next_p))
                {
                    end += 1;
                } else {
                    break;
                }
            }
            if end - start > 1 {
                self.gadgets[start..end].sort_by_key(|g| {
                    let supp = g.pauli.x_mask | g.pauli.z_mask;
                    (g.pauli.weight(), supp, g.pauli.x_mask, g.pauli.z_mask)
                });
            }
            start = end;
        }

        // 3. Cancel adjacent (up to disjoint commutation) inverse pairs in `clifford_frame`.
        let cliffords_cancelled = cancel_clifford_frame(&mut self.clifford_frame);

        PauliSimplifyStats {
            gadgets_before,
            gadgets_after: self.gadgets.len(),
            gadgets_merged,
            cliffords_cancelled,
        }
    }

    /// Lowers this [`PauliNetwork`] into QCC [`Operation`]s over global `qubits`,
    /// returning `(operations, global_phase_delta)`.
    pub fn synthesize(
        &self,
        qubits: &[QubitId],
        tolerance: f64,
    ) -> Result<(Vec<Operation>, f64), NonLocalError> {
        if qubits.len() != self.num_qubits {
            return Err(NonLocalError::QubitWidthMismatch {
                expected: self.num_qubits,
                actual: qubits.len(),
            });
        }

        let mut ops = Vec::new();
        let mut phase_delta = self.global_phase;

        for gadget in &self.gadgets {
            let (g_ops, g_phase) = lower_single_gadget(
                gadget,
                qubits,
                self.orig_has_rzz,
                self.orig_has_rx_ry,
                tolerance,
            );
            ops.extend(g_ops);
            phase_delta = wrap_global_phase(phase_delta + g_phase);
        }

        for &cliff in &self.clifford_frame {
            ops.push(cliff.to_operation(qubits));
        }

        // Local peephole cleanup across gadget-gadget and gadget-Clifford boundaries.
        let peep_phase = peephole_cancel_ops(&mut ops, tolerance);
        phase_delta = wrap_global_phase(phase_delta + peep_phase);

        Ok((ops, phase_delta))
    }
}

/// Cancels inverse pairs inside `frame` that commute past intervening disjoint Cliffords.
fn cancel_clifford_frame(frame: &mut Vec<CliffordOp>) -> usize {
    let mut cancelled = 0usize;
    let mut i = 0;
    while i < frame.len() {
        let mut matched = None;
        for j in (i + 1)..frame.len() {
            if frame[i].cancels_with(frame[j]) {
                matched = Some(j);
                break;
            }
            if !frame[i].is_disjoint_from(frame[j]) {
                break;
            }
        }
        if let Some(j) = matched {
            frame.remove(j);
            frame.remove(i);
            cancelled += 1;
            i = i.saturating_sub(1);
        } else {
            i += 1;
        }
    }
    cancelled
}

/// Lowers one normalized [`PauliGadget`] into exact basis-change Cliffords + balanced-depth
/// CNOT parity tree + `RZ(θ)` + uncompute (preserving `RZZ` / `RX` / `RY` when present).
fn lower_single_gadget(
    gadget: &PauliGadget,
    qubits: &[QubitId],
    emit_rzz: bool,
    emit_rx_ry: bool,
    tolerance: f64,
) -> (Vec<Operation>, f64) {
    let p = gadget.pauli;
    let w = p.weight();
    if w == 0 {
        return (Vec::new(), -0.5 * gadget.angle);
    }

    let support_mask = p.x_mask | p.z_mask;
    let mut support: Vec<usize> = Vec::with_capacity(w as usize);
    let mut bits = support_mask;
    while bits != 0 {
        let q = bits.trailing_zeros() as usize;
        support.push(q);
        bits &= bits - 1;
    }

    // Single-qubit Pauli rotations.
    if support.len() == 1 {
        let q = support[0];
        let gq = qubits[q];
        let x = (p.x_mask & (1u64 << q)) != 0;
        let z = (p.z_mask & (1u64 << q)) != 0;

        // Exact ±π conversions: exp(-i (±π/2) P) = e^{∓iπ/2} P.
        if (gadget.angle.abs() - PI).abs() <= tolerance {
            let phase = if gadget.angle >= 0.0 {
                -FRAC_PI_2
            } else {
                FRAC_PI_2
            };
            let op = match (x, z) {
                (true, false) => gate_0p("x", vec![gq]),
                (true, true) => gate_0p("y", vec![gq]),
                (false, true) => gate_0p("z", vec![gq]),
                _ => unreachable!(),
            };
            return (vec![op], phase);
        }

        let ops = match (x, z) {
            (false, true) => vec![gate_1p("rz", vec![gq], gadget.angle)],
            (true, false) if emit_rx_ry => vec![gate_1p("rx", vec![gq], gadget.angle)],
            (true, true) if emit_rx_ry => vec![gate_1p("ry", vec![gq], gadget.angle)],
            (true, false) => vec![
                gate_0p("h", vec![gq]),
                gate_1p("rz", vec![gq], gadget.angle),
                gate_0p("h", vec![gq]),
            ],
            (true, true) => vec![
                gate_0p("sdg", vec![gq]),
                gate_0p("h", vec![gq]),
                gate_1p("rz", vec![gq], gadget.angle),
                gate_0p("h", vec![gq]),
                gate_0p("s", vec![gq]),
            ],
            _ => unreachable!(),
        };
        return (ops, 0.0);
    }

    // Preserve native RZZ for pure Z⊗Z gadgets when the slice already used `rzz`.
    if emit_rzz && p.x_mask == 0 && support.len() == 2 {
        let a = qubits[support[0]];
        let b = qubits[support[1]];
        return (vec![gate_1p("rzz", vec![a, b], gadget.angle)], 0.0);
    }

    // General multi-qubit Pauli gadget: basis change -> balanced CNOT tree -> RZ -> uncompute.
    let mut pre_basis: Vec<Operation> = Vec::new();
    let mut post_basis: Vec<Operation> = Vec::new();

    for &q in &support {
        let gq = qubits[q];
        let x = (p.x_mask & (1u64 << q)) != 0;
        let z = (p.z_mask & (1u64 << q)) != 0;
        match (x, z) {
            (false, true) => {}
            (true, false) => {
                pre_basis.push(gate_0p("h", vec![gq]));
                post_basis.push(gate_0p("h", vec![gq]));
            }
            (true, true) => {
                // Execution order: Sdg; H; exp(-i θ/2 Z); H; S  ==  exp(-i θ/2 Y)
                pre_basis.push(gate_0p("sdg", vec![gq]));
                pre_basis.push(gate_0p("h", vec![gq]));
                post_basis.push(gate_0p("h", vec![gq]));
                post_basis.push(gate_0p("s", vec![gq]));
            }
            _ => unreachable!(),
        }
    }

    // Balanced-depth CNOT parity tree: O(log w) depth.
    let mut cxs: Vec<(usize, usize)> = Vec::with_capacity(support.len() - 1);
    let mut active = support;
    while active.len() > 1 {
        let mut next = Vec::with_capacity(active.len().div_ceil(2));
        let mut idx = 0;
        while idx + 1 < active.len() {
            let root = active[idx];
            let leaf = active[idx + 1];
            cxs.push((leaf, root));
            next.push(root);
            idx += 2;
        }
        if idx < active.len() {
            next.push(active[idx]);
        }
        active = next;
    }
    let root_qubit = qubits[active[0]];

    let mut ops = Vec::with_capacity(pre_basis.len() + post_basis.len() + 2 * cxs.len() + 1);
    ops.extend(pre_basis);
    for &(c, t) in &cxs {
        ops.push(gate_0p("cx", vec![qubits[c], qubits[t]]));
    }
    ops.push(gate_1p("rz", vec![root_qubit], gadget.angle));
    for &(c, t) in cxs.iter().rev() {
        ops.push(gate_0p("cx", vec![qubits[c], qubits[t]]));
    }
    ops.extend(post_basis);

    (ops, 0.0)
}

/// Cancels adjacent inverse gate pairs and merges adjacent identical-qubit `RZ` rotations
/// in a flat synthesized operation sequence (returning exact spinor phase delta).
fn peephole_cancel_ops(ops: &mut Vec<Operation>, tolerance: f64) -> f64 {
    let mut phase_delta = 0.0_f64;
    let mut i = 0;
    while i < ops.len() {
        let mut merged_or_cancelled = false;
        let q_i: Vec<QubitId> = ops[i].qubits().to_vec();
        for j in (i + 1)..ops.len() {
            if ops_are_exact_inverses(&ops[i], &ops[j]) {
                ops.remove(j);
                ops.remove(i);
                i = i.saturating_sub(1);
                merged_or_cancelled = true;
                break;
            }
            let q_j = ops[j].qubits();
            if q_i.len() == 1 && q_j.len() == 1 && q_i[0] == q_j[0] {
                if let (Some(a1), Some(a2)) = (extract_const_rz(&ops[i]), extract_const_rz(&ops[j]))
                {
                    let (norm_opt, spinor) = normalize_rz_angle_with_phase(a1 + a2, tolerance);
                    phase_delta = wrap_global_phase(phase_delta + spinor);
                    ops.remove(j);
                    match norm_opt {
                        Some(theta) => {
                            ops[i] = gate_1p("rz", vec![q_i[0]], theta);
                        }
                        None => {
                            ops.remove(i);
                            i = i.saturating_sub(1);
                        }
                    }
                    merged_or_cancelled = true;
                    break;
                }
            }
            if !slices_disjoint(&q_i, q_j) {
                break;
            }
        }
        if !merged_or_cancelled {
            i += 1;
        }
    }
    phase_delta
}

#[inline]
fn slices_disjoint(a: &[QubitId], b: &[QubitId]) -> bool {
    a.iter().all(|qa| !b.contains(qa))
}

fn extract_const_rz(op: &Operation) -> Option<f64> {
    if !op.name().eq_ignore_ascii_case("rz") {
        return None;
    }
    let Operation::Gate { parameters, .. } = op else {
        return None;
    };
    if parameters.len() != 1 {
        return None;
    }
    parameters[0].as_constant()
}

fn ops_are_exact_inverses(a: &Operation, b: &Operation) -> bool {
    let qa = a.qubits();
    let qb = b.qubits();
    if qa != qb {
        return false;
    }
    let na = a.name();
    let nb = b.name();
    matches!(
        (na, nb),
        ("h", "h")
            | ("x", "x")
            | ("y", "y")
            | ("z", "z")
            | ("s", "sdg")
            | ("sdg", "s")
            | ("sx", "sxdg")
            | ("sxdg", "sx")
            | ("cx", "cx")
            | ("cz", "cz")
            | ("swap", "swap")
    )
}

#[inline]
fn wrap_global_phase(phi: f64) -> f64 {
    let two_pi = 2.0 * PI;
    let mut w = (phi + PI).rem_euclid(two_pi) - PI;
    if w <= -PI {
        w += two_pi;
    }
    if w == 0.0 {
        0.0
    } else {
        w
    }
}

/// Classified operation belonging to the `PauliNetwork` gate alphabet.
enum PauliAlphaOp {
    Clifford(CliffordOp),
    Rotation {
        pauli: PauliString,
        angle: f64,
        phase_shift: f64,
        is_rzz: bool,
        is_rx_ry: bool,
    },
}

fn classify_op_for_pauli(
    op: &Operation,
    local_of: &HashMap<QubitId, usize>,
    config: &PauliExtractConfig,
) -> Option<PauliAlphaOp> {
    let Operation::Gate {
        gate_name,
        qubits,
        parameters,
    } = op
    else {
        return None;
    };
    let lower = gate_name.to_ascii_lowercase();

    let eval_single_param = || -> Option<f64> {
        if parameters.len() != 1 {
            return None;
        }
        let val = parameters[0].eval(&config.symbol_env).ok()?;
        val.is_finite().then_some(val)
    };

    match (lower.as_str(), qubits.len(), parameters.len()) {
        ("h", 1, 0) => Some(PauliAlphaOp::Clifford(CliffordOp::H(local_of[&qubits[0]]))),
        ("s", 1, 0) => Some(PauliAlphaOp::Clifford(CliffordOp::S(local_of[&qubits[0]]))),
        ("sdg", 1, 0) => Some(PauliAlphaOp::Clifford(CliffordOp::Sdg(
            local_of[&qubits[0]],
        ))),
        ("sx", 1, 0) => Some(PauliAlphaOp::Clifford(CliffordOp::Sx(local_of[&qubits[0]]))),
        ("sxdg", 1, 0) => Some(PauliAlphaOp::Clifford(CliffordOp::Sxdg(
            local_of[&qubits[0]],
        ))),
        ("x", 1, 0) => Some(PauliAlphaOp::Clifford(CliffordOp::X(local_of[&qubits[0]]))),
        ("y", 1, 0) => Some(PauliAlphaOp::Clifford(CliffordOp::Y(local_of[&qubits[0]]))),
        ("z", 1, 0) => Some(PauliAlphaOp::Clifford(CliffordOp::Z(local_of[&qubits[0]]))),
        ("cx", 2, 0) if qubits[0] != qubits[1] => Some(PauliAlphaOp::Clifford(CliffordOp::Cx(
            local_of[&qubits[0]],
            local_of[&qubits[1]],
        ))),
        ("cz", 2, 0) if qubits[0] != qubits[1] => {
            let a = local_of[&qubits[0]];
            let b = local_of[&qubits[1]];
            Some(PauliAlphaOp::Clifford(CliffordOp::Cz(a.min(b), a.max(b))))
        }
        ("swap", 2, 0) if qubits[0] != qubits[1] => {
            let a = local_of[&qubits[0]];
            let b = local_of[&qubits[1]];
            Some(PauliAlphaOp::Clifford(CliffordOp::Swap(a.min(b), a.max(b))))
        }
        ("t", 1, 0) => Some(PauliAlphaOp::Rotation {
            pauli: PauliString::single_z(local_of[&qubits[0]]),
            angle: FRAC_PI_4,
            phase_shift: FRAC_PI_8,
            is_rzz: false,
            is_rx_ry: false,
        }),
        ("tdg", 1, 0) => Some(PauliAlphaOp::Rotation {
            pauli: PauliString::single_z(local_of[&qubits[0]]),
            angle: -FRAC_PI_4,
            phase_shift: -FRAC_PI_8,
            is_rzz: false,
            is_rx_ry: false,
        }),
        ("rz", 1, 1) => Some(PauliAlphaOp::Rotation {
            pauli: PauliString::single_z(local_of[&qubits[0]]),
            angle: eval_single_param()?,
            phase_shift: 0.0,
            is_rzz: false,
            is_rx_ry: false,
        }),
        ("rx", 1, 1) => Some(PauliAlphaOp::Rotation {
            pauli: PauliString::single_x(local_of[&qubits[0]]),
            angle: eval_single_param()?,
            phase_shift: 0.0,
            is_rzz: false,
            is_rx_ry: true,
        }),
        ("ry", 1, 1) => Some(PauliAlphaOp::Rotation {
            pauli: PauliString::single_y(local_of[&qubits[0]]),
            angle: eval_single_param()?,
            phase_shift: 0.0,
            is_rzz: false,
            is_rx_ry: true,
        }),
        ("rzz", 2, 1) if qubits[0] != qubits[1] => Some(PauliAlphaOp::Rotation {
            pauli: PauliString::zz(local_of[&qubits[0]], local_of[&qubits[1]]),
            angle: eval_single_param()?,
            phase_shift: 0.0,
            is_rzz: true,
            is_rx_ry: false,
        }),
        _ => None,
    }
}

fn eligible_op_info(op: &Operation, config: &PauliExtractConfig) -> Option<(Vec<QubitId>, bool)> {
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
        ("h" | "s" | "sdg" | "sx" | "sxdg" | "x" | "y" | "z", 1, 0) => {
            Some((qubits.clone(), false))
        }
        ("t" | "tdg", 1, 0) => Some((qubits.clone(), true)),
        ("cx" | "cz" | "swap", 2, 0) if qubits[0] != qubits[1] => Some((qubits.clone(), false)),
        ("rz" | "rx" | "ry", 1, 1) => parameters[0]
            .eval(&config.symbol_env)
            .ok()
            .filter(|v| v.is_finite())
            .map(|_| (qubits.clone(), true)),
        ("rzz", 2, 1) if qubits[0] != qubits[1] => parameters[0]
            .eval(&config.symbol_env)
            .ok()
            .filter(|v| v.is_finite())
            .map(|_| (qubits.clone(), true)),
        _ => None,
    }
}

/// Extracts a [`PauliNetwork`] from an ordered slice of operations acting on `qubits`.
pub fn extract_pauli_network(
    ops: &[&Operation],
    qubits: &[QubitId],
    config: &PauliExtractConfig,
) -> Result<PauliNetwork, NonLocalError> {
    if qubits.len() > MAX_PAULI_NETWORK_QUBITS {
        return Err(NonLocalError::SliceTooWide {
            count: qubits.len(),
            max: MAX_PAULI_NETWORK_QUBITS,
        });
    }
    let local_of: HashMap<QubitId, usize> =
        qubits.iter().enumerate().map(|(i, &q)| (q, i)).collect();

    let mut gadgets: Vec<PauliGadget> = Vec::new();
    let mut clifford_frame: Vec<CliffordOp> = Vec::new();
    let mut global_phase = 0.0_f64;
    let mut orig_has_rzz = false;
    let mut orig_has_rx_ry = false;

    for op in ops {
        let Some(alpha) = classify_op_for_pauli(op, &local_of, config) else {
            return Err(NonLocalError::UnsupportedOperation {
                gate: op.name().to_string(),
                reason: "outside PauliNetwork alphabet or unbound symbol".to_string(),
            });
        };
        match alpha {
            PauliAlphaOp::Clifford(c) => clifford_frame.push(c),
            PauliAlphaOp::Rotation {
                mut pauli,
                angle,
                phase_shift,
                is_rzz,
                is_rx_ry,
            } => {
                orig_has_rzz |= is_rzz;
                orig_has_rx_ry |= is_rx_ry;
                global_phase = wrap_global_phase(global_phase + phase_shift);
                for c in clifford_frame.iter().rev() {
                    pauli.conjugate_by_clifford(c);
                }
                let (norm_opt, spinor) =
                    PauliGadget::normalized(pauli, angle, config.angle_tolerance);
                global_phase = wrap_global_phase(global_phase + spinor);
                if let Some(g) = norm_opt {
                    gadgets.push(g);
                }
            }
        }
    }

    Ok(PauliNetwork {
        num_qubits: qubits.len(),
        gadgets,
        clifford_frame,
        global_phase,
        orig_has_rzz,
        orig_has_rx_ry,
    })
}

/// Extracts maximal mutually disjoint, strictly convex [`PauliNetworkSlice`]s from `circuit`.
///
/// Uses the same single-pass `open_slices` topological taint-propagation algorithm as
/// `extract_convex_phase_poly_slices` so slices never cross `Measure`, `Reset`, `Barrier`,
/// `Operation::BoxBoundary`, or unbound symbols.
pub fn extract_convex_pauli_slices(
    circuit: &Circuit,
    config: &PauliExtractConfig,
) -> Vec<PauliNetworkSlice> {
    struct OpenSlice {
        op_ids: Vec<OperationId>,
        op_set: HashSet<usize>,
        qubits: BTreeSet<QubitId>,
        live_qubits: HashSet<QubitId>,
        tainted: HashSet<usize>,
        gadgets: usize,
    }

    let Ok(topo) = circuit.graph.deterministic_topological_order() else {
        return Vec::new();
    };
    let max_q = config.max_slice_qubits.clamp(1, MAX_PAULI_NETWORK_QUBITS);
    let max_g = config.max_slice_gadgets.max(1);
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

        if let Some((op_qs, is_rot)) = eligible_op_info(op, config) {
            let g_inc = usize::from(is_rot);
            if op_qs.len() <= max_q && g_inc <= max_g {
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
                    if s.qubits.len() + new_q > max_q || s.gadgets + g_inc > max_g {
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
                    s.gadgets += g_inc;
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
                        gadgets: g_inc,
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

        // Ineligible / hard-boundary node: taint descendants and retire touched live qubits.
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
    for s in open_slices {
        if s.op_ids.len() < config.min_slice_ops {
            continue;
        }
        if !is_slice_convex(circuit, &s.op_ids) {
            continue;
        }
        let qubits: Vec<QubitId> = s.qubits.into_iter().collect();
        let ops: Vec<&Operation> = s
            .op_ids
            .iter()
            .filter_map(|&id| circuit.graph.get_operation(id))
            .collect();
        if ops.len() != s.op_ids.len() {
            continue;
        }
        if let Ok(network) = extract_pauli_network(&ops, &qubits, config) {
            slices.push(PauliNetworkSlice {
                op_ids: s.op_ids,
                qubits,
                network,
            });
        }
    }

    slices
}
