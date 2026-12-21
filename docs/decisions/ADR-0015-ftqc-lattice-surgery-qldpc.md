# ADR-0015: Isolated FTQC Crate (`crates/qcc-ftqc/`), Lattice Surgery VDP & Quarantined `experimental-qldpc`

- **Status**: Accepted (Stage `V4-S08`, `v0.9.5` — Phase 128 contract frozen; Phases 129–133 scheduled)
- **Date**: 2026-12-21
- **Deciders**: QCC Core Engineering
- **Extends**: Fault-tolerant compilation tooling strictly outside root `qcc` (mirroring `crates/qcc-python/` and `crates/qcc-capi/`). Preserves `ADR-0001` (clean ancillas), `ADR-0008` (root pure-Rust isolation), and Explicit Unknown Principle (`None` != `0.0`).

---

## 1. Context

Through `v0.9.0` (`Stage V4-S07`), QCC ships a pure-Rust NISQ/dynamic/modular compiler core (`qcc`), isolated PyO3 + Qiskit 2.6 plugin (`crates/qcc-python/`), isolated C99 ABI (`crates/qcc-capi/`), dual-dialect MLIR export, and QIR 2.0 lowering with independent verification. Stage `V4-S08` (`v0.9.5`, Phases `128–133`) adds **fault-tolerant quantum computing (FTQC)** compilation and resource estimation without perturbing root `qcc`'s dependencies, compile times, or stability contract:

1. **Exact `Clifford+T` resource, magic-state, and logical error-budget estimation** (Phase 128).
2. **Pure-Rust `SolovayKitaevDecomposition`** with exact dihedral / $k\pi/4$ fast paths (Phase 129).
3. **`kg24`-style linear-depth/T-count multi-controlled $X$ (`MCX`) synthesis** with verified clean and dirty ancilla restoration (Phase 130).
4. **2D Lattice Surgery compiler**: surface/color patch floorplans, Pauli-Based Computation (`PBC`), and Vertex-Disjoint Path (`VDP`) Dijkstra routing per syndrome cycle (Phase 131).
5. **Quarantined `experimental-qldpc` module** behind an opt-in Cargo feature flag, explicitly excluded from `v1.0.0` stability guarantees (Phase 132).

---

## 2. Decisions

### 2.1 Strict One-Way Crate Isolation & Safety

- **`crates/qcc-ftqc/`** is a standalone `[workspace]` crate depending on `qcc = { path = "../.." }` (**never reverse!**).
- Root `Cargo.toml` / `src/` NEVER depend on `qcc-ftqc`, Python, PyO3, Qiskit, or C bindings (`cargo tree --offline` verified in Phase 133).
- **`0` `unsafe`** across `src/`, `crates/qcc-python/src/`, and `crates/qcc-ftqc/src/`.
- **Zero new external crates**: reuses only crates already present in the offline Cargo cache (`serde`, `serde_json`, `thiserror` alongside `qcc`).
- **Deterministic collections only**: `Vec` / `BTreeMap` / `BTreeSet` (zero `HashMap` / `HashSet` iteration nondeterminism).

### 2.2 Frozen Phase 128 Resource, Magic-State & Logical Error-Budget Contracts

1. **Exact `Clifford+T` Accounting (`crates/qcc-ftqc/src/resources.rs`)**:
   - Clifford gates (`id`, `x`, `y`, `z`, `h`, `s`, `sdg`, `cx`/`cnot`, `cz`, `cy`, `swap`, `ecr`, plus rotations whose angle is an integer multiple of $\pi/2$ within `1e-12`): `T`-count `0`, `T`-depth `0`.
   - `t`, `tdg`, and rotations whose angle is an odd integer multiple of $\pi/4$ within `1e-12`: `T`-count `1`, `T`-depth `+1` on the target qubit.
   - `ccx`/`toffoli`, `ccz`: exact **Amy et al. (2013)** `Clifford+T` decomposition cost **`T`-count `7`, `T`-depth `+3`** synchronized across all 3 qubits.
   - Multi-qubit Cliffords synchronize causal `T`-depth `m = max(depth[q] for q in operands)` across all operand qubits so sequential `T` layers separated by `CNOT`s are never collapsed.
   - **No Silent Zeroing of Arbitrary Rotations**: any rotation angle not matching a multiple of $\pi/4$ is explicitly appended to `non_clifford_t_angles` with `is_exact_clifford_t = false` (requiring Phase 129 Solovay–Kitaev lowering before exact `T`-count claims).
   - Dynamic `ControlFlow`: `IfElse`/`SwitchCase` take the conservative `max` across branches; `WhileLoop` multiplies by `max_iterations` when `Some(n)`, else flags `has_unbounded_loop = true`.
   - Non-finite (`NaN`/`Inf`) or unresolved symbolic parameters fail closed (`FtqcError`).

2. **Magic-State Demand (`crates/qcc-ftqc/src/magic_state.rs`)**:
   - `DistillationFactorySpec { name, code_distance, output_error_rate, t_states_per_round, cycle_time_ns: Option<f64>, footprint_qubits: Option<usize> }`.
   - Computes exact `distillation_rounds = ceil(t_states_required / t_states_per_round)`.
   - **Explicit Unknown Principle**: `estimated_time_ns` and `estimated_footprint_qubits` remain strictly `None` when the factory omits `cycle_time_ns` or `footprint_qubits` (never defaulted to `0`).
   - Fails closed on `t_states_per_round == 0`, negative/non-finite `cycle_time_ns`, `code_distance < 3 || code_distance % 2 == 0`, or invalid `output_error_rate`.

3. **Surface-Code Logical Error Budget (`crates/qcc-ftqc/src/error_budget.rs`)**:
   - Per-cycle logical error suppression model:
     $$\epsilon_L(d) = A \cdot \left(\frac{p}{p_{\text{th}}}\right)^{(d+1)/2}$$
   - Total circuit failure probability over spacetime volume $V = n_{\text{log}} \cdot C_{\text{cycles}}$:
     $$P_{\text{fail}} = 1 - (1 - \epsilon_L(d))^{V} = -\operatorname{expm1}\!\left(V \cdot \operatorname{ln1p}(-\epsilon_L(d))\right)$$
   - Returns `Ok(None)` cleanly whenever `model: Option<&SurfaceCodeModel>` or `total_cycles: Option<usize>` is `None` (**never** fabricating default physical error rates or code distances).
   - Fails closed on invalid probabilities (`p <= 0 || p >= 1`, `p_th <= 0 || p_th >= 1`), `p >= p_th` (above threshold), non-positive/non-finite `prefactor_a`, or even/`< 3` distance `d`.
   - Optionally computes `recommended_min_distance` (smallest odd `d >= 3` meeting `target_failure_prob`, bounded cleanly).

### 2.3 Downstream Stage `V4-S08` Contracts (Phases 129–132)

- **Phase 129 (`crates/qcc-ftqc/src/solovay_kitaev/`)**: Exact 24-element single-qubit Clifford group, deterministic BFS base net modulo global phase, exact $k\pi/4$ fast path (`< 1e-14`), Dawson–Nielsen group-commutator factorization, and recursive `SolovayKitaevDecomposition` converging within operator-norm `epsilon` emitting exclusively `{h, s, sdg, t, tdg}`.
- **Phase 130 (`crates/qcc-ftqc/src/mcx/`)**: `McxAncillaMode::{NoAncilla, OneClean, OneDirty, TwoClean, TwoDirty, VChainClean}` with strict disjointness validation, verified `< 1e-12` clean ancilla restoration to $|0\rangle$ (`ADR-0001`), and verified dirty ancilla restoration to arbitrary initial state $|\psi\rangle$.
- **Phase 131 (`crates/qcc-ftqc/src/lattice_surgery/`)**: 2D `Surface`/`Color` patch floorplans, Litinski `PBC` extraction, vertex-disjoint Dijkstra routing (`VDP`) per syndrome-cycle layer with optional movable logical patch relocation, and an independent schedule validator catching crossing paths, disconnected hops, and boundary docking mismatches.
- **Phase 132 (`crates/qcc-ftqc/src/experimental_qldpc/`)**: Strictly quarantined behind `#[cfg(feature = "experimental-qldpc")]` (OFF by default), explicitly excluded from `v1.0.0` stability guarantees. Enforces exact GF(2) CSS orthogonality $H_X H_Z^T = 0 \pmod 2$, hypergraph-product / bivariate-bicycle constructors, and PCS / lifted-surgery accounting preserving `Option::None` for unknown distances/timings.

---

## 3. Consequences

### Positive
- Zero impact on root `qcc`, `crates/qcc-python/`, `crates/qcc-capi/`, or any `v0.9.0` compilation path.
- Strict Explicit Unknown Principle guarantees uncalibrated FTQC error budgets never display fabricated numbers.
- Quarantined `experimental-qldpc` feature keeps exploratory qLDPC research cleanly isolated from stable APIs.

### Trade-offs
- Arbitrary non-$k\pi/4$ rotations cannot receive exact `T`-counts until lowered via Phase 129 `SolovayKitaevDecomposition`; Phase 128 reports them explicitly via `non_clifford_t_angles` rather than guessing.
- `WhileLoop` without an explicit `max_iterations` bound cannot bound static `T`-count or distillation rounds and sets `has_unbounded_loop = true`.
