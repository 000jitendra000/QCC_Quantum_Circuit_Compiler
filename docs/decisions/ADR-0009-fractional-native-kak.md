# ADR-0009: Hardware-Native Fractional Gates (`CZ`, Bounded `RZZ(θ)`, `RX(θ)`) & `ParameterDomain::Interval`

- **Status**: Accepted (Stage `V4-S02`, Phase 92)
- **Date**: 2026-12-19
- **Deciders**: QCC Core Engineering
- **Supersedes / Extends**: Extends `ADR-0007` (Pure-Rust $U(4)$ KAK resynthesis) without altering existing `{rz, sx, cx}` defaults or `GateCatalog::lookup("rzz").is_none()`.

---

## 1. Context

In `v0.6.0`, QCC's default hardware presets target `{rz, sx, cx}` with pure-Rust $U(4)$ KAK resynthesis (`ADR-0007`), compact `{rz, sx}` 1Q lowering, and Eagle-class Heavy-Hex presets up to `127q`. Modern IBM Heron-class processors (`133q` Heron r1/r2, `156q` Heron r2/r3) expose a different native instruction set:

- **Fixed entangler**: `cz` (symmetric, undirected coupling).
- **Fractional entangler**: `rzz(θ)` restricted to the bounded domain **$\theta \in (0, \pi/2]$**.
- **Single-qubit native basis**: `{rz, sx, x, rx}` (allowing direct `rx(θ)` rotations instead of 3-to-5 gate `rz; sx; rz; sx; rz` decompositions).

On QAOA, Ising Trotterization, and variational workloads, compiling an arbitrary $R_{ZZ}(\theta)$ interaction to `{rz, sx, cx}` or `{rz, sx, cz}` requires **2** fixed entanglers instead of **1** fractional `rzz(θ)`. However, admitting fractional gates without strict mathematical and legality contracts risks silent factor-of-2 errors, missing global phases, out-of-domain angles slipping past legality checks, or symbolic parameters bypassing hardware domain bounds.

### Live Codebase Audit Findings (`v0.6.0`)

1. **`GateCatalog` Isolation**: `rzz` is intentionally excluded from `GateId` / `GateCatalog` as a target-native instruction (`src/gate_catalog.rs:245`; asserted by `tests/target.rs:948` and `tests/gate_catalog.rs:924`).
2. **Parameter Domains**: `ParameterDomain` currently has only `Angle4Pi`, `Angle2Pi`, and `UnconstrainedReal`. Neither `Target::check_parameter_legality` nor `TargetLegalityValidator::validate_node` enforces interval bounds, and symbolic parameters silently bypass domain checks.
3. **Simulator Support**: `StateVector::apply_matrix4x4` already provides an in-place $\mathcal{O}(2^n)$ 2Q quartet kernel, while `src/simulator/operation_dispatch.rs` lacks an `"rzz"` dispatch branch.

---

## 2. Decisions

### 2.1 Canonical $R_{ZZ}(\theta)$ Matrix Convention (Factor-of-2 Frozen)

QCC freezes the exact OpenQASM 3 `stdgates.inc` and Qiskit `RZZGate(theta)` convention:

$$R_{ZZ}(\theta) = \exp\!\left(-i \frac{\theta}{2} Z \otimes Z\right) = \operatorname{diag}\!\left(e^{-i\theta/2},\; e^{+i\theta/2},\; e^{+i\theta/2},\; e^{-i\theta/2}\right)$$

- In little-endian basis ordering ($|q_1 q_0\rangle$, $q_0$ = LSB):
  - $|00\rangle \mapsto e^{-i\theta/2} |00\rangle$
  - $|01\rangle \mapsto e^{+i\theta/2} |01\rangle$
  - $|10\rangle \mapsto e^{+i\theta/2} |10\rangle$
  - $|11\rangle \mapsto e^{-i\theta/2} |11\rangle$
- Symmetric under operand interchange: $R_{ZZ}(\theta)(q_0, q_1) = R_{ZZ}(\theta)(q_1, q_0)$.
- Implemented as `qcc::quantum::gate_matrix::matrix_rzz(theta: f64) -> Matrix4x4` and wired in `dispatch_gate("rzz", ...)`.
- **`GateCatalog::lookup("rzz").is_none()` is preserved.** `rzz` remains strictly target-native and is NOT added to the logical `GateId` catalog.

### 2.2 Bounded Parameter Domains & Heron Native Bounds

`ParameterDomain` is extended additively with:

```rust
ParameterDomain::Interval {
    min: f64,
    max: f64,
    min_inclusive: bool,
    max_inclusive: bool,
    tolerance: f64,
}
```

- **Heron `rzz` domain (`ParameterDomain::heron_rzz()`)**: `Interval { min: 0.0, max: FRAC_PI_2, min_inclusive: false, max_inclusive: true, tolerance: 1e-12 }`, representing **$(0, \pi/2]$**.
  - Rejects `0.0`, `-0.0`, negative angles, `> π/2 + 1e-12`, `NaN`, and `±Inf`.
  - Accepts `1e-6`, `π/4`, `π/2`, and values within floating-point rounding tolerance `1e-12` of the inclusive upper bound `π/2`.
- **Configurable `rx` domain**:
  - Default Heron presets declare `rx` with `ParameterDomain::Angle4Pi` (full continuous range), matching general Qiskit `rx(θ)` targets.
  - When a target explicitly configures `rx` with `ParameterDomain::Interval { min: 0.0, max: PI, min_inclusive: true, max_inclusive: true, tolerance: 1e-12 }` (i.e., $[0, \pi]$), Phase 95 `RzSxRx` lowering folds negative angles into $[0, \pi]$ via $Z\,R_X(\theta)\,Z = R_X(-\theta)$ and enforces legality against that declared interval.
- **Canonical `Eq` / `Hash`**: `ParameterDomain` implements `Eq` and `Hash` via `f64::to_bits()` with `-0.0` canonicalized to `+0.0`, keeping all existing `Eq`/`Hash` trait bounds intact across the crate.

### 2.3 Fail-Closed Legality Validation

- `Target::check_parameter_legality` checks `domain.contains(param)` for every `Interval`-bounded parameter and returns `LegalityError::ParameterDomainViolation` (`TargetDiagnosticCode::ParameterDomainViolation`, `"T0008"`) on violation.
- `TargetLegalityValidator::validate_node` and `check_operation_legality_with_exprs` **fail closed** on unresolved symbolic parameters targeting any `Interval`-bounded operation (they never silently skip bound verification).
- Existing optimizer passes (`identity.rs`, `inverses.rs`) conservatively preserve `ParameterDomain::Interval` operations until exact verified algebraic rules apply in Phases 94–95.

### 2.4 Exact Angle-Folding & Entangler Identities (For Phases 93–94)

1. **Sign flip (reflection into positive half)**:
   $$(X \otimes I)\,R_{ZZ}(\theta)\,(X \otimes I) = R_{ZZ}(-\theta) \quad \text{(exact, } \Delta\phi = 0\text{)}$$
2. **Shift by $\pi$**:
   $$R_{ZZ}(\theta + \pi) = -i\,(Z \otimes Z)\,R_{ZZ}(\theta) \quad \text{(global phase } e^{-i\pi/2}\text{)}$$
3. **Shift by $2\pi$ (spinor sign)**:
   $$R_{ZZ}(\theta + 2\pi) = -R_{ZZ}(\theta) \quad \text{(global phase } e^{i\pi}\text{)}$$
4. **Full entangler equivalence at $\theta = \pi/2$**:
   $$R_{ZZ}\!\left(\frac{\pi}{2}\right) = e^{-i\pi/4}\,(S \otimes S)\,\mathrm{CZ}$$
   Proof:
   - $R_{ZZ}(\pi/2) = \operatorname{diag}(e^{-i\pi/4}, e^{+i\pi/4}, e^{+i\pi/4}, e^{-i\pi/4}) = e^{-i\pi/4}\operatorname{diag}(1, i, i, 1)$.
   - $(S \otimes S)\,\mathrm{CZ} = \operatorname{diag}(1, i, i, i \cdot i \cdot (-1)) = \operatorname{diag}(1, i, i, 1)$.
   - Symmetrically, for $\theta = -\pi/2$: $R_{ZZ}(-\pi/2) = e^{+i\pi/4}\,(S^\dagger \otimes S^\dagger)\,\mathrm{CZ}$.
5. **Zero-angle snapping threshold**:
   - Angles satisfying $|\theta \bmod 4\pi| \le 10^{-12}$ snap to `Identity` ($\Delta\phi = 0$).
   - Angles satisfying $|\theta \bmod 4\pi - 2\pi| \le 10^{-12}$ snap to `Identity` with global phase $\Delta\phi = \pi$.
   - Never emit `rzz(0)` or `rzz(θ)` with $|\theta| \le 10^{-12}$ on a Heron target.

### 2.5 Heron `133q` & `156q` Topology Presets (Explicit Unknown Principle)

- `heavy_hex_133_coupling()` / `heavy_hex_133()` / `heavy_hex_133_fractional()`:
  - **133 qubits**, **150 undirected edges**, single connected component, max degree **3**, bipartite.
  - Geometry: 7 horizontal rails of 15 qubits (`105` qubits, `98` horizontal edges) + 6 staggered internal bridge layers of 4 qubits (`24` qubits, `48` edges) + 4 trailing degree-1 stub qubits at the bottom rail (`4` qubits, `4` edges), matching the IBM Heron r1 (`ibm_torino`) lattice counts.
- `heavy_hex_156_coupling()` / `heavy_hex_156()` / `heavy_hex_156_fractional()`:
  - **156 qubits**, **176 undirected edges**, single connected component, max degree **3**, bipartite.
  - Geometry: 8 horizontal rails of 16 qubits (`128` qubits, `120` horizontal edges) + 7 staggered bridge layers of 4 qubits (`28` qubits, `56` edges; even layers at columns `{3, 7, 11, 15}`, odd layers at columns `{1, 5, 9, 13}`), matching the IBM Heron r2 (`ibm_fez`) lattice counts.
- `heron_line_5_fractional()`: compact 5-qubit linear fixture with `{rz, sx, x, rx, cz, rzz}` for fast unit and oracle testing.
- **Explicit Unknown Principle**: All uncalibrated Heron presets leave duration, timing, and calibration/error fields strictly `None` — never defaulted to `0`.

---

## 3. Consequences

### Positive
- Eliminates ambiguous `RZZ` factor-of-2 and global-phase bugs across synthesis, simulation, and the Qiskit oracle.
- Fails closed on out-of-domain fractional angles and unresolved symbolic parameters before scheduling or export.
- Preserves 100% compatibility with `v0.6.0` `{rz, sx, cx}` defaults and `GateCatalog::lookup("rzz").is_none()`.

### Trade-offs
- Adding `Interval` introduces floating-point fields inside `ParameterDomain`, requiring manual canonical `Eq`/`Hash` implementations (`-0.0` normalized to `+0.0`).
- Unresolved symbolic parameters on `Interval`-bounded operations are rejected by `TargetLegalityValidator` until bound, trading symbolic pass-through for strict hardware legality guarantees.
