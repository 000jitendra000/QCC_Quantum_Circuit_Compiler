# QCC Roadmap v4.0 — Stage `V4-S08` Atomic Execution Backlog (`v0.9.5`, Phases `128–133`)

- **Parent Roadmap**: [`docs/roadmap/roadmap-v4.0.md`](../roadmap-v4.0.md)
- **Architecture Decision**: [`docs/decisions/ADR-0015-ftqc-lattice-surgery-qldpc.md`](../../decisions/ADR-0015-ftqc-lattice-surgery-qldpc.md)
- **Baseline**: `main` at `d42705a` (`tag: v0.9.0`, Stage `V4-S07` complete) → **`v0.9.5` Completed (`P128–P133` complete; commits `5d1ee03`, `1a32835`, `e13192e`, `fb9b123`, `236b6f1`, `v0.9.5` release commit & tag)**
- **Structure**: `6` phases × `6` atomic tasks = **`36` tasks** × `4` verifiable checks = **`144` checks**
- **Two-Tier Verification Policy**: Phases `128–132` passed **Tier 1 Fast Iteration Gate**; Phase `133` executes the full **4-Crate Tier 2 Release Gate** + `cargo tree` root isolation verification prior to tagging `v0.9.5`.

---

## Phase 128 — `ADR-0015`, Isolated `crates/qcc-ftqc/` & Exact `T`-Count/`T`-Depth/Error-Budget Estimation (`V4-S08.P128`)

### `V4-S08.P128.T01` — Author `ADR-0015` & Expand Stage `V4-S08` Backlog
- **Prerequisites**: `V4-S07` complete (`v0.9.0` / `d42705a`).
- **Target Files / Crates**: `docs/decisions/ADR-0015-ftqc-lattice-surgery-qldpc.md`, `docs/roadmap/v4/S08_tasks.md`.
- **API / Invariant Contract**: Freeze strict one-way crate isolation (`crates/qcc-ftqc/` → `qcc`, never reverse), exact `Clifford+T` resource accounting (`T`-count, DAG `T`-depth, `CCX`/`CCZ` Amy et al. `T=7`/`d=3`, explicit non-`Clifford+T` angle tracking), `MagicStateDemand`, `LogicalErrorBudget` Explicit Unknown rules (`None` != `0.0`), and Phase 129–132 contracts (`SolovayKitaev`, `kg24` MCX, 2D Lattice Surgery VDP, quarantined `experimental-qldpc`).
- **Tier 1 Command**: `test -f docs/decisions/ADR-0015-ftqc-lattice-surgery-qldpc.md && test -f docs/roadmap/v4/S08_tasks.md`
- **Rollback / Fallback**: Resolve contract ambiguities in `ADR-0015` before creating `crates/qcc-ftqc/`.
- **Verifiable Checks**:
  - `V4-S08.P128.T01.C01`: `ADR-0015` specifies exact one-way isolation and zero root `qcc` modifications.
  - `V4-S08.P128.T01.C02`: `ADR-0015` freezes `T`-count/`T`-depth, Solovay-Kitaev, `kg24` MCX, Lattice Surgery VDP, and `experimental-qldpc` contracts.
  - `V4-S08.P128.T01.C03`: `S08_tasks.md` contains exactly 36 atomic tasks and 144 verifiable checks.
  - `V4-S08.P128.T01.C04`: Zero invented scope outside `V4-S08` Phases 128–133.

### `V4-S08.P128.T02` — Scaffold Isolated `crates/qcc-ftqc/` Workspace & Error Types
- **Prerequisites**: `V4-S08.P128.T01`.
- **Target Files / Crates**: `crates/qcc-ftqc/Cargo.toml`, `crates/qcc-ftqc/Cargo.lock`, `crates/qcc-ftqc/.gitignore`, `crates/qcc-ftqc/src/lib.rs`, `crates/qcc-ftqc/src/error.rs`.
- **API / Invariant Contract**: Create standalone `[workspace]` crate `qcc-ftqc` (`version = "0.9.0"`, `edition = "2021"`, `experimental-qldpc = []` feature flag, zero `unsafe`) depending on `qcc = { path = "../.." }`, `serde`, `serde_json`, `thiserror` (zero new external crates beyond the existing offline Cargo cache). Define `FtqcError` covering invalid parameters, non-finite/symbolic angles, invalid factory/code models, and unsupported ops.
- **Tier 1 Command**: `cargo check --offline --manifest-path crates/qcc-ftqc/Cargo.toml`
- **Rollback / Fallback**: Fix any workspace isolation or feature-flag issue before implementing estimators.
- **Verifiable Checks**:
  - `V4-S08.P128.T02.C01`: Root `Cargo.toml` has zero dependency on `qcc-ftqc` (strict one-way dependency).
  - `V4-S08.P128.T02.C02`: `crates/qcc-ftqc/` builds strictly offline with zero new crates.
  - `V4-S08.P128.T02.C03`: `0` `unsafe` across `crates/qcc-ftqc/src/`.
  - `V4-S08.P128.T02.C04`: `experimental-qldpc` feature is OFF by default.

### `V4-S08.P128.T03` — Implement Exact `T`-Count, DAG `T`-Depth & `Clifford+T` Resource Estimator
- **Prerequisites**: `V4-S08.P128.T02`.
- **Target Files / Crates**: `crates/qcc-ftqc/src/resources.rs`, `crates/qcc-ftqc/src/lib.rs`.
- **API / Invariant Contract**: Implement `estimate_ftqc_resources(circuit) -> Result<CircuitFtqcResources, FtqcError>` using `deterministic_topological_order` (zero `HashMap`/`HashSet`). Exact classification: Clifford gates (`id/x/y/z/h/s/sdg/cx/cz/cy/swap/ecr`, `k*pi/2` rotations) → `0` `T`; `t/tdg` and odd-`pi/4` rotations → `1` `T` / `T`-depth `+1`; `ccx/ccz` → `7` `T` / `T`-depth `+3` (Amy et al. 2013); arbitrary non-`pi/4` angles explicitly recorded in `non_clifford_t_angles` (with `is_exact_clifford_t = false`, never silently counted as `0` `T`!). Multi-qubit Clifford gates synchronize causal `T`-depth across all participating qubits. Dynamic `ControlFlow` recurses conservatively (`WhileLoop` uses `max_iterations` if bounded, else flags `has_unbounded_loop = true`).
- **Tier 1 Command**: `cargo test --offline --manifest-path crates/qcc-ftqc/Cargo.toml resources`
- **Rollback / Fallback**: Fail closed on non-finite/symbolic parameters or out-of-bounds wires.
- **Verifiable Checks**:
  - `V4-S08.P128.T03.C01`: Parallel `T` gates give `T`-depth `1`, sequential `T` gates across `CX` give exact causal `T`-depth.
  - `V4-S08.P128.T03.C02`: `CCX`/`CCZ` yield exact `T`-count `7` and `T`-depth `3`.
  - `V4-S08.P128.T03.C03`: Arbitrary `rz(0.37)` flags `is_exact_clifford_t == false` and records `non_clifford_t_angles`.
  - `V4-S08.P128.T03.C04`: Deterministic `serde_json` round-trip identical across runs.

### `V4-S08.P128.T04` — Implement `MagicStateDemand` & `DistillationFactorySpec` Estimator
- **Prerequisites**: `V4-S08.P128.T03`.
- **Target Files / Crates**: `crates/qcc-ftqc/src/magic_state.rs`, `crates/qcc-ftqc/src/lib.rs`.
- **API / Invariant Contract**: Implement `DistillationFactorySpec` and `estimate_magic_state_demand(resources, factory) -> Result<MagicStateDemand, FtqcError>` computing exact `t_states_required`, `distillation_rounds = ceil(t_states_required / t_states_per_round)`, optional `estimated_time_ns` (`None` if `cycle_time_ns` is `None`), optional `estimated_footprint_qubits` (`None` if `footprint_qubits` is `None`), and `target_error_margin` checks. Fail closed on `t_states_per_round == 0`, non-finite/negative cycle times, or invalid error rates.
- **Tier 1 Command**: `cargo test --offline --manifest-path crates/qcc-ftqc/Cargo.toml magic_state`
- **Rollback / Fallback**: Reject invalid factory specs cleanly with `FtqcError::InvalidFactorySpec`.
- **Verifiable Checks**:
  - `V4-S08.P128.T04.C01`: Exact ceiling arithmetic for `distillation_rounds` including `0` `T` gates.
  - `V4-S08.P128.T04.C02`: Missing `cycle_time_ns` / `footprint_qubits` stay `None` (Explicit Unknown).
  - `V4-S08.P128.T04.C03`: Rejects `t_states_per_round == 0`, negative duration, or `NaN`/`Inf` fail-closed.
  - `V4-S08.P128.T04.C04`: Deterministic `serde` serialization verified.

### `V4-S08.P128.T05` — Implement `SurfaceCodeModel`, `LogicalErrorBudget` & Targeted Tests
- **Prerequisites**: `V4-S08.P128.T04`.
- **Target Files / Crates**: `crates/qcc-ftqc/src/error_budget.rs`, `crates/qcc-ftqc/src/lib.rs`, `crates/qcc-ftqc/tests/ftqc_resources.rs`.
- **API / Invariant Contract**: Implement `estimate_logical_error_budget(resources, model: Option<&SurfaceCodeModel>, total_cycles: Option<usize>, target_failure_prob: Option<f64>) -> Result<Option<LogicalErrorBudget>, FtqcError>` using $\epsilon_L(d) = A \cdot (p / p_{\text{th}})^{(d+1)/2}$ and $P_{\text{fail}} = 1 - (1 - \epsilon_L)^{V}$ where $V = n_{\text{log}} \cdot C_{\text{cycles}}$ (computed stably via `expm1`/`ln_1p`!). Return `Ok(None)` when `model` or `total_cycles` is `None`. Fail closed on invalid `p`/`p_th` (`<= 0` or `>= 1`), even or `< 3` distance `d`, `p >= p_th` (above threshold warning/error), or non-finite inputs. Write comprehensive `tests/ftqc_resources.rs`.
- **Tier 1 Command**: `cargo test --offline --manifest-path crates/qcc-ftqc/Cargo.toml`
- **Rollback / Fallback**: Never fabricate default physical error rates or code distances.
- **Verifiable Checks**:
  - `V4-S08.P128.T05.C01`: Matches closed-form exponential suppression formula across `d = 3, 5, 7, 11, 17`.
  - `V4-S08.P128.T05.C02`: `recommended_min_distance` returns smallest odd `d >= 3` meeting `target_failure_prob`.
  - `V4-S08.P128.T05.C03`: `None` model or `None` cycles cleanly yields `Ok(None)` (Explicit Unknown).
  - `V4-S08.P128.T05.C04`: Comprehensive positive, edge-case, serde, and fail-closed tests pass.

### `V4-S08.P128.T06` — Phase 128 Tier 1 Verification Gate
- **Prerequisites**: `V4-S08.P128.T01`–`T05`.
- **Target Files / Crates**: `crates/qcc-ftqc/`, `docs/decisions/ADR-0015-ftqc-lattice-surgery-qldpc.md`, `docs/roadmap/v4/S08_tasks.md`.
- **API / Invariant Contract**: Pass `fmt` and `clippy -D warnings -W clippy::needless-late-init` across root, `qcc-python`, `qcc-capi`, and `qcc-ftqc`, `--no-default-features` on root, `qcc-ftqc` tests, `0` `unsafe`, and `ROOT_PURE_RUST`.
- **Tier 1 Command**: `cargo fmt --check --manifest-path crates/qcc-ftqc/Cargo.toml && cargo clippy --offline --manifest-path crates/qcc-ftqc/Cargo.toml --all-targets -- -D warnings -W clippy::needless-late-init && cargo test --offline --manifest-path crates/qcc-ftqc/Cargo.toml`
- **Rollback / Fallback**: Fix all warnings or failures before Phase 129.
- **Verifiable Checks**:
  - `V4-S08.P128.T06.C01`: `fmt` and `clippy` clean across all 4 workspaces.
  - `V4-S08.P128.T06.C02`: Root `--no-default-features` compiles cleanly.
  - `V4-S08.P128.T06.C03`: `crates/qcc-ftqc` test suite passes cleanly.
  - `V4-S08.P128.T06.C04`: `0` `unsafe` in `src/`, `crates/qcc-python/src/`, and `crates/qcc-ftqc/src/`.

---

## Phase 129 — Pure-Rust `SolovayKitaevDecomposition` & Exact `Clifford+T` Fast Paths (`V4-S08.P129`)

### `V4-S08.P129.T01` — Build Deterministic Single-Qubit `SU(2)` Clifford Group & Basic Approximation Table
- **Prerequisites**: `V4-S08.P128` complete.
- **Target Files / Crates**: `crates/qcc-ftqc/src/solovay_kitaev/mod.rs`, `crates/qcc-ftqc/src/solovay_kitaev/base_set.rs`.
- **API / Invariant Contract**: Generate the exact 24-element single-qubit Clifford group in `{H, S}` and a deterministic breadth-first `Clifford+T` base approximation net up to configured depth/size (`BTreeMap`/canonicalized deduplication modulo global phase) using `qcc::quantum::gate_matrix::Matrix2x2`.
- **Tier 1 Command**: `cargo test --offline --manifest-path crates/qcc-ftqc/Cargo.toml solovay_kitaev`
- **Rollback / Fallback**: Cap BFS table size cleanly to avoid memory blowup.
- **Verifiable Checks**:
  - `V4-S08.P129.T01.C01`: Exactly 24 distinct single-qubit Cliffords generated modulo global phase.
  - `V4-S08.P129.T01.C02`: Base net contains zero duplicate unitaries modulo global phase.
  - `V4-S08.P129.T01.C03`: Deterministic net ordering across repeated runs.
  - `V4-S08.P129.T01.C04`: Zero new external crates and zero `unsafe`.

### `V4-S08.P129.T02` — Implement Exact Dihedral / `k*pi/4` Fast Path
- **Prerequisites**: `V4-S08.P129.T01`.
- **Target Files / Crates**: `crates/qcc-ftqc/src/solovay_kitaev/exact.rs`.
- **API / Invariant Contract**: Detect exact `Z`-rotations `rz(k*pi/4)` (and `rx`/`ry` conjugated by `H`/`S`) within `1e-12` tolerance and lower directly to minimal `{H, S, T}` sequences with zero approximation error (`< 1e-14` up to global phase) and exact `T`-count `0` or `1`.
- **Tier 1 Command**: `cargo test --offline --manifest-path crates/qcc-ftqc/Cargo.toml exact_fast_path`
- **Rollback / Fallback**: Fall through to recursive Solovay-Kitaev when angle is not a multiple of `pi/4`.
- **Verifiable Checks**:
  - `V4-S08.P129.T02.C01`: All `8` `k*pi/4` angles match exact `Matrix2x2` `< 1e-14` up to global phase.
  - `V4-S08.P129.T02.C02`: Even multiples produce `T`-count `0`; odd multiples produce `T`-count `1`.
  - `V4-S08.P129.T02.C03`: `rx(k*pi/4)` and `ry(k*pi/4)` exact fast paths verified.
  - `V4-S08.P129.T02.C04`: Zero unnecessary recursion triggered for exact gates.

### `V4-S08.P129.T03` — Implement Group-Commutator `SU(2)` Factorization
- **Prerequisites**: `V4-S08.P129.T01`.
- **Target Files / Crates**: `crates/qcc-ftqc/src/solovay_kitaev/commutator.rs`.
- **API / Invariant Contract**: Implement Dawson–Nielsen balanced group-commutator decomposition $U = V W V^\dagger W^\dagger$ for $U \in SU(2)$ close to identity with exact axis/angle recovery (`||V - I||, ||W - I|| = O(\sqrt{\theta})`), handling gimbal/identity edge cases cleanly.
- **Tier 1 Command**: `cargo test --offline --manifest-path crates/qcc-ftqc/Cargo.toml group_commutator`
- **Rollback / Fallback**: Return exact identity pair `(I, I)` when angle `< 1e-14`.
- **Verifiable Checks**:
  - `V4-S08.P129.T03.C01`: Reconstructed `V W V† W†` matches target `U` to `< 1e-13` operator norm.
  - `V4-S08.P129.T03.C02`: `||V - I||` and `||W - I||` strictly shrink below `O(sqrt(||U - I||))`.
  - `V4-S08.P129.T03.C03`: Handles identity and near-zero angles without `NaN`.
  - `V4-S08.P129.T03.C04`: Output matrices maintain unitarity `< 1e-13`.

### `V4-S08.P129.T04` — Implement Recursive `SolovayKitaevDecomposition` & Peephole Simplifier
- **Prerequisites**: `V4-S08.P129.T02`, `V4-S08.P129.T03`.
- **Target Files / Crates**: `crates/qcc-ftqc/src/solovay_kitaev/mod.rs`.
- **API / Invariant Contract**: Implement recursive Dawson–Nielsen `SolovayKitaevDecomposition` (`recursion_depth`, `epsilon`, exact global-phase tracking) plus adjacent `{H, S, T}` inverse/merge peephole reduction (`H H = I`, `S^4 = I`, `T^2 = S`, `T^8 = I`).
- **Tier 1 Command**: `cargo test --offline --manifest-path crates/qcc-ftqc/Cargo.toml sk_convergence`
- **Rollback / Fallback**: Fail closed with `FtqcError::ApproximationNotConverged` if requested `epsilon` cannot be met within `max_depth`.
- **Verifiable Checks**:
  - `V4-S08.P129.T04.C01`: Monotonic error reduction with increasing recursion depth (`d = 0, 1, 2, 3`).
  - `V4-S08.P129.T04.C02`: Arbitrary `rz(0.3)`, `ry(0.7)`, `rx(1.1)` converge within operator-norm `epsilon`.
  - `V4-S08.P129.T04.C03`: Peephole pass preserves unitary `< 1e-13` and strictly reduces gate count.
  - `V4-S08.P129.T04.C04`: Output emits exclusively `{h, s, sdg, t, tdg}`.

### `V4-S08.P129.T05` — Add Circuit-Level `compile_to_clifford_t` Pass & Tests
- **Prerequisites**: `V4-S08.P129.T04`.
- **Target Files / Crates**: `crates/qcc-ftqc/src/solovay_kitaev/mod.rs`, `crates/qcc-ftqc/tests/solovay_kitaev.rs`.
- **API / Invariant Contract**: Lower arbitrary static single-qubit rotations in a `qcc::Circuit` into `{h, s, sdg, t, tdg}` preserving 2Q gates, measurements, and circuit structure, returning `(Circuit, SolovayKitaevReport)` with worst-case operator-norm error and resulting `CircuitFtqcResources`.
- **Tier 1 Command**: `cargo test --offline --manifest-path crates/qcc-ftqc/Cargo.toml --test solovay_kitaev`
- **Rollback / Fallback**: Fail closed on non-finite/symbolic parameters.
- **Verifiable Checks**:
  - `V4-S08.P129.T05.C01`: Compiled QFT-4 passes `is_exact_clifford_t == true`.
  - `V4-S08.P129.T05.C02`: End-to-end statevector error bounded by accumulated `epsilon`.
  - `V4-S08.P129.T05.C03`: Deterministic output across repeated runs.
  - `V4-S08.P129.T05.C04`: Comprehensive `tests/solovay_kitaev.rs` passes.

### `V4-S08.P129.T06` — Phase 129 Tier 1 Verification Gate
- **Prerequisites**: `V4-S08.P129.T01`–`T05`.
- **Target Files / Crates**: `crates/qcc-ftqc/`.
- **API / Invariant Contract**: Pass `fmt`, `clippy`, `crates/qcc-ftqc` tests, and `0` `unsafe`.
- **Tier 1 Command**: `cargo fmt --check --manifest-path crates/qcc-ftqc/Cargo.toml && cargo clippy --offline --manifest-path crates/qcc-ftqc/Cargo.toml --all-targets -- -D warnings -W clippy::needless-late-init && cargo test --offline --manifest-path crates/qcc-ftqc/Cargo.toml`
- **Rollback / Fallback**: Fix all issues before Phase 130.
- **Verifiable Checks**:
  - `V4-S08.P129.T06.C01`: `fmt` and `clippy` clean.
  - `V4-S08.P129.T06.C02`: `solovay_kitaev` tests pass.
  - `V4-S08.P129.T06.C03`: Exact `ROOT_PURE_RUST` preserved.
  - `V4-S08.P129.T06.C04`: Zero `unsafe` in `crates/qcc-ftqc/src/`.

---

## Phase 130 — `kg24`-Style Clean/Dirty-Ancilla `MCX` Synthesis (`V4-S08.P130`)

### `V4-S08.P130.T01` — Define `McxAncillaMode` & Exact `MCX` Synthesis Interface
- **Prerequisites**: `V4-S08.P129` complete.
- **Target Files / Crates**: `crates/qcc-ftqc/src/mcx/mod.rs`, `crates/qcc-ftqc/src/lib.rs`.
- **API / Invariant Contract**: Define `McxAncillaMode::{NoAncilla, OneClean, OneDirty, TwoClean, TwoDirty, VChainClean}` with strict validation of control counts, target/control/ancilla disjointness, and explicit ancilla count contracts.
- **Tier 1 Command**: `cargo test --offline --manifest-path crates/qcc-ftqc/Cargo.toml mcx`
- **Rollback / Fallback**: Fail closed with `FtqcError::InvalidMcxSpec` on overlapping or insufficient wires.
- **Verifiable Checks**:
  - `V4-S08.P130.T01.C01`: Overlapping control/target/ancilla wires rejected fail-closed.
  - `V4-S08.P130.T01.C02`: `0`/`1`/`2`-control base cases handled cleanly.
  - `V4-S08.P130.T01.C03`: Exact ancilla requirements documented and validated.
  - `V4-S08.P130.T01.C04`: Zero `unsafe` and zero new external crates.

### `V4-S08.P130.T02` — Implement `VChainClean` Linear-T / Linear-Depth `MCX` (Barenco/Jones/Maslov)
- **Prerequisites**: `V4-S08.P130.T01`.
- **Target Files / Crates**: `crates/qcc-ftqc/src/mcx/vchain.rs`.
- **API / Invariant Contract**: Implement `n - 2` clean-ancilla `VChainClean` decomposition using compute-uncompute relative-phase Toffoli / `CCX` ladders achieving `O(n)` `T`-count and `O(n)` depth with exact `|0>` ancilla restoration (`ADR-0001`).
- **Tier 1 Command**: `cargo test --offline --manifest-path crates/qcc-ftqc/Cargo.toml vchain`
- **Rollback / Fallback**: Verify full `2^{n+a}` statevector equivalence `< 1e-12` on every `n <= 8`.
- **Verifiable Checks**:
  - `V4-S08.P130.T02.C01`: Exact `|0>` ancilla restoration on all computational basis inputs (`ADR-0001`).
  - `V4-S08.P130.T02.C02`: Linear `T`-count `<= 4*(n - 1)` (relative-phase ladder) or exact `7*(n - 2) + ...`.
  - `V4-S08.P130.T02.C03`: Full unitary match `< 1e-12` for `n = 3..=6`.
  - `V4-S08.P130.T02.C04`: Zero regressions on `n = 0, 1, 2`.

### `V4-S08.P130.T03` — Implement `OneClean`, `TwoClean` & `kg24`-Style Borrowed/Dirty-Ancilla `MCX`
- **Prerequisites**: `V4-S08.P130.T02`.
- **Target Files / Crates**: `crates/qcc-ftqc/src/mcx/kg24.rs`.
- **API / Invariant Contract**: Implement `OneClean` (splitting into two balanced halves), `TwoClean`, `OneDirty`, and `TwoDirty` borrowed-ancilla toggle-detection decompositions ensuring every dirty ancilla returns to its **exact arbitrary initial state** `|ψ>` (not just `|0>`!) and every clean ancilla returns to `|0>`.
- **Tier 1 Command**: `cargo test --offline --manifest-path crates/qcc-ftqc/Cargo.toml kg24`
- **Rollback / Fallback**: Test dirty ancillas on both `|0>`, `|1>`, `|+>`, and random entangled states.
- **Verifiable Checks**:
  - `V4-S08.P130.T03.C01`: `OneClean`/`TwoClean` restore clean ancillas to `|0>` (`< 1e-12`).
  - `V4-S08.P130.T03.C02`: `OneDirty`/`TwoDirty` restore arbitrary dirty ancilla states `< 1e-12`.
  - `V4-S08.P130.T03.C03`: Matches ideal `MCX` action on every basis column for `n = 3..=7`.
  - `V4-S08.P130.T03.C04`: Linear `T`-count scaling verified up to `n = 20`.

### `V4-S08.P130.T04` — Implement `NoAncilla` `MCX` Synthesis
- **Prerequisites**: `V4-S08.P130.T01`.
- **Target Files / Crates**: `crates/qcc-ftqc/src/mcx/no_ancilla.rs`.
- **API / Invariant Contract**: Implement `0`-ancilla `MCX` using exact `CCX` / controlled-`V`/`V†` recursion (requiring zero extra qubits) verified across all basis states for `n <= 7`.
- **Tier 1 Command**: `cargo test --offline --manifest-path crates/qcc-ftqc/Cargo.toml no_ancilla`
- **Rollback / Fallback**: Cap exact recursion depth / warn on exponential `0`-ancilla scaling.
- **Verifiable Checks**:
  - `V4-S08.P130.T04.C01`: Zero extra qubits allocated.
  - `V4-S08.P130.T04.C02`: Exact unitary match `< 1e-12` on all basis inputs for `n = 3..=6`.
  - `V4-S08.P130.T04.C03`: Deterministic gate emission.
  - `V4-S08.P130.T04.C04`: `T`-count matches theoretical scaling.

### `V4-S08.P130.T05` — Add Exhaustive `MCX` Uncomputation & Resource Benchmark Tests
- **Prerequisites**: `V4-S08.P130.T02`–`T04`.
- **Target Files / Crates**: `crates/qcc-ftqc/tests/mcx_synthesis.rs`.
- **API / Invariant Contract**: Verify all `6` `McxAncillaMode`s via `qcc::simulator` across `n = 0..=7` (all basis inputs + superposition dirty states) and print comparative `T`-count / `T`-depth / `CX` tables up to `n = 20`.
- **Tier 1 Command**: `cargo test --offline --manifest-path crates/qcc-ftqc/Cargo.toml --test mcx_synthesis`
- **Rollback / Fallback**: Fix any phase or ancilla-restoration defect immediately.
- **Verifiable Checks**:
  - `V4-S08.P130.T05.C01`: All `6` modes pass `< 1e-12` full-statevector equivalence.
  - `V4-S08.P130.T05.C02`: `ADR-0001` clean-ancilla residual `0.0` (up to `1e-12`) verified.
  - `V4-S08.P130.T05.C03`: Dirty-ancilla arbitrary-state restoration verified.
  - `V4-S08.P130.T05.C04`: Comparative `T`-count/depth table emitted cleanly.

### `V4-S08.P130.T06` — Phase 130 Tier 1 Verification Gate
- **Prerequisites**: `V4-S08.P130.T01`–`T05`.
- **Target Files / Crates**: `crates/qcc-ftqc/`.
- **API / Invariant Contract**: Pass `fmt`, `clippy`, `crates/qcc-ftqc` tests, and `0` `unsafe`.
- **Tier 1 Command**: `cargo fmt --check --manifest-path crates/qcc-ftqc/Cargo.toml && cargo clippy --offline --manifest-path crates/qcc-ftqc/Cargo.toml --all-targets -- -D warnings -W clippy::needless-late-init && cargo test --offline --manifest-path crates/qcc-ftqc/Cargo.toml`
- **Rollback / Fallback**: Fix all issues before Phase 131.
- **Verifiable Checks**:
  - `V4-S08.P130.T06.C01`: `fmt` and `clippy` clean.
  - `V4-S08.P130.T06.C02`: `mcx_synthesis` suite passes.
  - `V4-S08.P130.T06.C03`: `ROOT_PURE_RUST` preserved.
  - `V4-S08.P130.T06.C04`: Zero `unsafe` in `crates/qcc-ftqc/src/`.

---

## Phase 131 — 2D Lattice Surgery Compiler: Patch Tiling, PBC & VDP Routing (`V4-S08.P131`)

### `V4-S08.P131.T01` — Define 2D Patch Grid, Surface/Color Patch Roles & Floorplan Layout
- **Prerequisites**: `V4-S08.P130` complete.
- **Target Files / Crates**: `crates/qcc-ftqc/src/lattice_surgery/mod.rs`, `crates/qcc-ftqc/src/lattice_surgery/floorplan.rs`.
- **API / Invariant Contract**: Define `PatchKind::{Data, RoutingAncilla, MagicStateFactory, Idle}`, `CodeFamily::{Surface, Color}`, `GridCoord { row, col }`, and `LatticeFloorplan` builders supporting compact/standard/movable logical patch layouts with deterministic `BTreeMap` indexing and fail-closed capacity validation.
- **Tier 1 Command**: `cargo test --offline --manifest-path crates/qcc-ftqc/Cargo.toml floorplan`
- **Rollback / Fallback**: Fail closed on overlapping patches or insufficient routing corridors.
- **Verifiable Checks**:
  - `V4-S08.P131.T01.C01`: Non-overlapping patch coordinates enforced.
  - `V4-S08.P131.T01.C02`: Supports both `Surface` and `Color` patch metadata.
  - `V4-S08.P131.T01.C03`: Data patches expose explicit `X`/`Z` boundary orientations.
  - `V4-S08.P131.T01.C04`: Deterministic JSON `serde` round-trip.

### `V4-S08.P131.T02` — Implement Pauli-Based Computation (`PBC`) Extraction
- **Prerequisites**: `V4-S08.P131.T01`.
- **Target Files / Crates**: `crates/qcc-ftqc/src/lattice_surgery/pbc.rs`.
- **API / Invariant Contract**: Push Clifford gates (`H`, `S`, `CX`, `CZ`) through `T`/`Tdg` and terminal `Z`-measurements (Litinski 2019 Game of Surface Codes) to yield an ordered sequence of multi-qubit Pauli rotations $P(\pi/4)$ and Pauli measurements $M_P$ with exact commutation signs.
- **Tier 1 Command**: `cargo test --offline --manifest-path crates/qcc-ftqc/Cargo.toml pbc`
- **Rollback / Fallback**: Reject non-`Clifford+T` gates fail-closed unless pre-compiled via Phase 129.
- **Verifiable Checks**:
  - `V4-S08.P131.T02.C01`: Exact Clifford conjugation signs verified across all 6 Pauli/Clifford pairs.
  - `V4-S08.P131.T02.C02`: Preserves measurement/rotation semantics on Bell, GHZ, Toffoli, and QFT-4.
  - `V4-S08.P131.T02.C03`: Eliminates all trailing Clifford gates after measurements.
  - `V4-S08.P131.T02.C04`: Deterministic Pauli instruction stream.

### `V4-S08.P131.T03` — Implement Vertex-Disjoint Path (`VDP`) Dijkstra Router per Syndrome Layer
- **Prerequisites**: `V4-S08.P131.T01`, `V4-S08.P131.T02`.
- **Target Files / Crates**: `crates/qcc-ftqc/src/lattice_surgery/vdp_router.rs`.
- **API / Invariant Contract**: Route concurrent Pauli product operations per syndrome-cycle layer using deterministic Dijkstra on unoccupied `RoutingAncilla` patches (enforcing strict vertex-disjointness of all active ancilla paths in the same cycle layer!) plus optional `allow_patch_moves` movable logical qubit patch relocation when static paths contend.
- **Tier 1 Command**: `cargo test --offline --manifest-path crates/qcc-ftqc/Cargo.toml vdp_router`
- **Rollback / Fallback**: Serialize conflicting operations into the next syndrome cycle rather than ever emitting overlapping paths.
- **Verifiable Checks**:
  - `V4-S08.P131.T03.C01`: Zero ancilla-patch vertex overlap within any scheduled syndrome layer.
  - `V4-S08.P131.T03.C02`: Movable logical patch option preserves valid bijective qubit-to-patch map.
  - `V4-S08.P131.T03.C03`: Contended operations defer cleanly to later syndrome layers.
  - `V4-S08.P131.T03.C04`: Deterministic routing tie-breaking across repeated runs.

### `V4-S08.P131.T04` — Implement Independent Lattice Surgery Schedule Validator
- **Prerequisites**: `V4-S08.P131.T03`.
- **Target Files / Crates**: `crates/qcc-ftqc/src/lattice_surgery/validator.rs`.
- **API / Invariant Contract**: Independently validate emitted `LatticeSurgerySchedule` for: connected 4-neighbor paths, strict vertex-disjointness per layer, legal `X`/`Z` boundary docking on data patches, exact causality order matching PBC, and valid magic-state factory supply endpoints.
- **Tier 1 Command**: `cargo test --offline --manifest-path crates/qcc-ftqc/Cargo.toml lattice_validator`
- **Rollback / Fallback**: Reject any invalid schedule with explicit fault code.
- **Verifiable Checks**:
  - `V4-S08.P131.T04.C01`: All emitted Steane/surface/color schedules validate cleanly.
  - `V4-S08.P131.T04.C02`: Fault-injected crossing ancilla paths caught.
  - `V4-S08.P131.T04.C03`: Fault-injected disconnected hop caught.
  - `V4-S08.P131.T04.C04`: Fault-injected wrong `X`/`Z` boundary docking caught.

### `V4-S08.P131.T05` — Add End-to-End Surface/Color Lattice Surgery Tests
- **Prerequisites**: `V4-S08.P131.T04`.
- **Target Files / Crates**: `crates/qcc-ftqc/tests/lattice_surgery.rs`.
- **API / Invariant Contract**: Compile Bell, GHZ-4, Toffoli, and `4q` QFT (`Clifford+T`) through `PBC` → `VDP` → `validator` on both static and movable-patch floorplans, reporting syndrome-cycle counts, patch footprint, and peak concurrent surgery ops.
- **Tier 1 Command**: `cargo test --offline --manifest-path crates/qcc-ftqc/Cargo.toml --test lattice_surgery`
- **Rollback / Fallback**: Fix any routing or boundary conflict before Phase 132.
- **Verifiable Checks**:
  - `V4-S08.P131.T05.C01`: Surface and color floorplans both pass validation.
  - `V4-S08.P131.T05.C02`: Movable-patch mode preserves bijective patch tracking.
  - `V4-S08.P131.T05.C03`: `3/3` adversarial schedule fault injections caught.
  - `V4-S08.P131.T05.C04`: Deterministic JSON output verified.

### `V4-S08.P131.T06` — Phase 131 Tier 1 Verification Gate
- **Prerequisites**: `V4-S08.P131.T01`–`T05`.
- **Target Files / Crates**: `crates/qcc-ftqc/`.
- **API / Invariant Contract**: Pass `fmt`, `clippy`, `crates/qcc-ftqc` tests, and `0` `unsafe`.
- **Tier 1 Command**: `cargo fmt --check --manifest-path crates/qcc-ftqc/Cargo.toml && cargo clippy --offline --manifest-path crates/qcc-ftqc/Cargo.toml --all-targets -- -D warnings -W clippy::needless-late-init && cargo test --offline --manifest-path crates/qcc-ftqc/Cargo.toml`
- **Rollback / Fallback**: Fix all warnings/errors before Phase 132.
- **Verifiable Checks**:
  - `V4-S08.P131.T06.C01`: `fmt` and `clippy` clean.
  - `V4-S08.P131.T06.C02`: `lattice_surgery` tests pass.
  - `V4-S08.P131.T06.C03`: `ROOT_PURE_RUST` preserved.
  - `V4-S08.P131.T06.C04`: Zero `unsafe` in `crates/qcc-ftqc/src/`.

---

## Phase 132 — Quarantined `experimental-qldpc` Module (`V4-S08.P132`)

### `V4-S08.P132.T01` — Create Feature-Gated `crates/qcc-ftqc/src/experimental_qldpc/` Module
- **Prerequisites**: `V4-S08.P131` complete.
- **Target Files / Crates**: `crates/qcc-ftqc/src/experimental_qldpc/mod.rs`, `crates/qcc-ftqc/src/lib.rs`, `crates/qcc-ftqc/Cargo.toml`.
- **API / Invariant Contract**: Gate entire module strictly behind `#[cfg(feature = "experimental-qldpc")]` (OFF by default), documenting explicitly that it is quarantined from `v1.0.0` stability guarantees.
- **Tier 1 Command**: `cargo check --offline --manifest-path crates/qcc-ftqc/Cargo.toml --features experimental-qldpc`
- **Rollback / Fallback**: Ensure default build compiles cleanly without exposing any `experimental_qldpc` symbol.
- **Verifiable Checks**:
  - `V4-S08.P132.T01.C01`: Default `qcc-ftqc` build exposes zero `experimental_qldpc` APIs.
  - `V4-S08.P132.T01.C02`: `--features experimental-qldpc` compiles cleanly with zero warnings.
  - `V4-S08.P132.T01.C03`: Explicit quarantine rustdoc banner present.
  - `V4-S08.P132.T01.C04`: Zero new external crates and zero `unsafe`.

### `V4-S08.P132.T02` — Implement GF(2) CSS Code Representation & Orthogonality Verifier (`H_X H_Z^T = 0`)
- **Prerequisites**: `V4-S08.P132.T01`.
- **Target Files / Crates**: `crates/qcc-ftqc/src/experimental_qldpc/css.rs`.
- **API / Invariant Contract**: Implement `BinaryMatrix`, `CssCode { hx, hz }`, exact GF(2) orthogonality check `hx * hz^T == 0 (mod 2)`, exact GF(2) Gaussian elimination rank / logical qubit count `k = n - rank(hx) - rank(hz)`, and canonical row/column weight summaries (`LDPC` check).
- **Tier 1 Command**: `cargo test --offline --manifest-path crates/qcc-ftqc/Cargo.toml --features experimental-qldpc css`
- **Rollback / Fallback**: Reject non-orthogonal `(hx, hz)` pairs fail-closed.
- **Verifiable Checks**:
  - `V4-S08.P132.T02.C01`: Steane `[[7, 1, 3]]` and surface `[[9, 1, 3]]` pass `H_X H_Z^T == 0` with exact `k = 1`.
  - `V4-S08.P132.T02.C02`: Corrupted stabilizer entry failing orthogonality rejected fail-closed.
  - `V4-S08.P132.T02.C03`: Exact GF(2) rank matches analytical `k`.
  - `V4-S08.P132.T02.C04`: Deterministic `serde` serialization.

### `V4-S08.P132.T03` — Implement Hypergraph / Bivariate-Bicycle Code Constructors
- **Prerequisites**: `V4-S08.P132.T02`.
- **Target Files / Crates**: `crates/qcc-ftqc/src/experimental_qldpc/constructions.rs`.
- **API / Invariant Contract**: Implement deterministic `hypergraph_product(h1, h2)` and cyclic-shift `bivariate_bicycle_code(l, m, a_terms, b_terms)` constructors (including an IBM `[[72, 12, 6]]` gross-family-style check or small `[[18, 4]]` fixture verified orthogonal via `CssCode::validate()`!).
- **Tier 1 Command**: `cargo test --offline --manifest-path crates/qcc-ftqc/Cargo.toml --features experimental-qldpc constructions`
- **Rollback / Fallback**: Fail closed on malformed cyclic terms or dimension mismatches.
- **Verifiable Checks**:
  - `V4-S08.P132.T03.C01`: Hypergraph product of repetition codes yields valid orthogonal CSS code.
  - `V4-S08.P132.T03.C02`: Bivariate-bicycle construction passes `H_X H_Z^T == 0` and reports exact `[[n, k]]`.
  - `V4-S08.P132.T03.C03`: Bounded check-node and qubit-node weights verified.
  - `V4-S08.P132.T03.C04`: Zero non-deterministic iteration.

### `V4-S08.P132.T04` — Implement PCS & Lifted Surgery Resource Accounting
- **Prerequisites**: `V4-S08.P132.T02`, `V4-S08.P132.T03`.
- **Target Files / Crates**: `crates/qcc-ftqc/src/experimental_qldpc/surgery.rs`.
- **API / Invariant Contract**: Implement experimental Pauli-Check Sandwiching (`PCS`) / lifted-surgery ancilla & cycle-overhead accounting (reporting explicit `Option` fields when physical cycle/error parameters are absent — Explicit Unknown!).
- **Tier 1 Command**: `cargo test --offline --manifest-path crates/qcc-ftqc/Cargo.toml --features experimental-qldpc surgery`
- **Rollback / Fallback**: Never claim unverified distance bounds (leave `estimated_distance: Option<usize>` = `None` unless analytically supplied).
- **Verifiable Checks**:
  - `V4-S08.P132.T04.C01`: Computes exact check-ancilla count and max stabilizer weight.
  - `V4-S08.P132.T04.C02`: Optional timing/distance fields stay `None` when omitted.
  - `V4-S08.P132.T04.C03`: Rejects invalid/non-orthogonal code inputs fail-closed.
  - `V4-S08.P132.T04.C04`: Deterministic JSON report.

### `V4-S08.P132.T05` — Add Quarantined `experimental_qldpc` Tests
- **Prerequisites**: `V4-S08.P132.T02`–`T04`.
- **Target Files / Crates**: `crates/qcc-ftqc/tests/experimental_qldpc.rs`.
- **API / Invariant Contract**: Gate integration test file with `#![cfg(feature = "experimental-qldpc")]` testing Steane, surface, hypergraph product, bivariate-bicycle, fault-injected non-orthogonal CSS codes, and PCS/lifted surgery accounting.
- **Tier 1 Command**: `cargo test --offline --manifest-path crates/qcc-ftqc/Cargo.toml --features experimental-qldpc --test experimental_qldpc`
- **Rollback / Fallback**: Fix any GF(2) or accounting defect before Phase 133.
- **Verifiable Checks**:
  - `V4-S08.P132.T05.C01`: Passes cleanly with `--features experimental-qldpc`.
  - `V4-S08.P132.T05.C02`: Default test run skips cleanly without failing.
  - `V4-S08.P132.T05.C03`: Non-orthogonal CSS fault rejected fail-closed.
  - `V4-S08.P132.T05.C04`: Zero impact on root `qcc` or non-experimental `qcc-ftqc` APIs.

### `V4-S08.P132.T06` — Phase 132 Tier 1 Verification Gate
- **Prerequisites**: `V4-S08.P132.T01`–`T05`.
- **Target Files / Crates**: `crates/qcc-ftqc/`.
- **API / Invariant Contract**: Pass `fmt`, `clippy` (both default AND `--features experimental-qldpc`), tests (both default AND `--features experimental-qldpc`), and `0` `unsafe`.
- **Tier 1 Command**: `cargo fmt --check --manifest-path crates/qcc-ftqc/Cargo.toml && cargo clippy --offline --manifest-path crates/qcc-ftqc/Cargo.toml --all-targets --features experimental-qldpc -- -D warnings -W clippy::needless-late-init && cargo test --offline --manifest-path crates/qcc-ftqc/Cargo.toml --features experimental-qldpc`
- **Rollback / Fallback**: Resolve all warnings/errors before Phase 133.
- **Verifiable Checks**:
  - `V4-S08.P132.T06.C01`: Default and `--features experimental-qldpc` both clean under `fmt` & `clippy`.
  - `V4-S08.P132.T06.C02`: Both test matrices pass.
  - `V4-S08.P132.T06.C03`: Zero `qcc-ftqc` symbols in root `qcc`.
  - `V4-S08.P132.T06.C04`: Zero `unsafe` in `crates/qcc-ftqc/src/`.

---

## Phase 133 — `v0.9.5` Multi-Crate FTQC Tier 2 Release Gate, `cargo tree` Isolation & Local Tag (`V4-S08.P133`)

### `V4-S08.P133.T01` — Bump All 4 Workspaces to `0.9.5` & Rebuild Release Artifacts Offline
- **Prerequisites**: `V4-S08.P132` complete.
- **Target Files / Crates**: `Cargo.toml`, `Cargo.lock`, `crates/qcc-python/`, `crates/qcc-capi/`, `crates/qcc-ftqc/`.
- **API / Invariant Contract**: Bump `0.9.0` → `0.9.5` across root `qcc`, `qcc-python`, `qcc-capi`, and `qcc-ftqc`; rebuild all release artifacts offline.
- **Tier 1 Command**: `cargo build --release --offline && cargo build --release --offline --manifest-path crates/qcc-ftqc/Cargo.toml && ./target/release/qcc --version`
- **Rollback / Fallback**: Revert bump if any lockfile fails to sync.
- **Verifiable Checks**:
  - `V4-S08.P133.T01.C01`: `./target/release/qcc --version` prints `qcc 0.9.5`.
  - `V4-S08.P133.T01.C02`: `qcc-py` and `qcc_version()` report `0.9.5`.
  - `V4-S08.P133.T01.C03`: `qcc-ftqc` builds release cleanly offline.
  - `V4-S08.P133.T01.C04`: All lockfiles synchronized.

### `V4-S08.P133.T02` — Verify `cargo tree` Root Isolation & Zero-`unsafe` Audit
- **Prerequisites**: `V4-S08.P133.T01`.
- **Target Files / Crates**: `Cargo.toml`, `src/`, `crates/qcc-python/src/`, `crates/qcc-ftqc/src/`.
- **API / Invariant Contract**: Prove via `cargo tree --offline` that root `qcc` has ZERO dependency on `qcc-ftqc`, `qcc-capi`, `qcc-python`, `pyo3`, `python`, or `qiskit`, and verify `0` `unsafe` across `src/`, `crates/qcc-python/src/`, and `crates/qcc-ftqc/src/`.
- **Tier 1 Command**: `cargo tree --offline && (grep -rn "unsafe" src/ crates/qcc-python/src/ crates/qcc-ftqc/src/ || echo "ZERO_UNSAFE_MATCHES")`
- **Rollback / Fallback**: Break any reverse dependency before tagging.
- **Verifiable Checks**:
  - `V4-S08.P133.T02.C01`: `cargo tree --offline` shows zero `ftqc`/`capi`/`python`/`pyo3`/`qiskit` in root.
  - `V4-S08.P133.T02.C02`: `0` `unsafe` in `src/`, `crates/qcc-python/src/`, and `crates/qcc-ftqc/src/`.
  - `V4-S08.P133.T02.C03`: `ROOT_PURE_RUST` confirmed.
  - `V4-S08.P133.T02.C04`: `experimental-qldpc` OFF by default in `crates/qcc-ftqc/Cargo.toml`.

### `V4-S08.P133.T03` — Refresh `README.md`, `ADR-0015`, `S08_tasks.md` & `progress.md`
- **Prerequisites**: `V4-S08.P133.T01`–`T02`.
- **Target Files / Crates**: `README.md`, `docs/decisions/ADR-0015-ftqc-lattice-surgery-qldpc.md`, `docs/roadmap/v4/S08_tasks.md`, `docs/project-state/progress.md`.
- **API / Invariant Contract**: Record verified `V4-S08` commit ledger, Solovay-Kitaev convergence, MCX `T`-count comparisons, Lattice Surgery VDP stats, quarantined `experimental-qldpc` CSS checks, and Tier 2 gate metrics.
- **Tier 1 Command**: `git diff --stat`
- **Rollback / Fallback**: Sync docs with final Tier 2 output before committing.
- **Verifiable Checks**:
  - `V4-S08.P133.T03.C01`: `README.md` reflects `v0.9.5` accurately.
  - `V4-S08.P133.T03.C02`: `ADR-0015` marked `Accepted & Implemented (v0.9.5)`.
  - `V4-S08.P133.T03.C03`: `S08_tasks.md` completion ledger lists Phases 128–133.
  - `V4-S08.P133.T03.C04`: `progress.md` updated only with verified evidence.

### `V4-S08.P133.T04` — Run Multi-Crate Rust, Doc & Feature Tier 2 Gates
- **Prerequisites**: `V4-S08.P133.T03`.
- **Target Files / Crates**: All 4 workspaces (`qcc`, `qcc-python`, `qcc-capi`, `qcc-ftqc`).
- **API / Invariant Contract**: Pass `fmt`, `clippy -D warnings -W clippy::needless-late-init` (all 4 workspaces + `qcc-ftqc --features experimental-qldpc`), `--no-default-features`, `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps` (root + `qcc-ftqc`), and full `cargo test --offline` (root, `qcc-capi`, `qcc-ftqc`, `qcc-ftqc --features experimental-qldpc`).
- **Tier 1 Command**: `cargo test --offline --manifest-path crates/qcc-ftqc/Cargo.toml --features experimental-qldpc`
- **Rollback / Fallback**: Hold `v0.9.5` tag on any failure.
- **Verifiable Checks**:
  - `V4-S08.P133.T04.C01`: `fmt` and `clippy` clean across all 4 workspaces.
  - `V4-S08.P133.T04.C02`: `cargo doc --no-deps` zero warnings (root + `qcc-ftqc`).
  - `V4-S08.P133.T04.C03`: Full root + `qcc-capi` + `qcc-ftqc` (default & experimental) tests pass.
  - `V4-S08.P133.T04.C04`: `--no-default-features` clean.

### `V4-S08.P133.T05` — Run C ASan/UBSan, Python, 4 Oracles & CI Campaign Tier 2 Gates
- **Prerequisites**: `V4-S08.P133.T04`.
- **Target Files / Crates**: `crates/qcc-capi/`, `examples/c_api/`, `crates/qcc-python/`, `tools/independent_oracle/`.
- **API / Invariant Contract**: Confirm zero regressions across C99 ASan/UBSan + `examples/c_api` + `ctypes`, full `pytest`, all 4 independent oracles (`fractional`, `o3_nonlocal`, `dynamic`, `qir`), `ci_check.py --stage core`, and `ci_check.py --stage campaign --benchmark-trials 2`.
- **Tier 1 Command**: `.venv/bin/python3 tools/independent_oracle/ci_check.py --stage core --artifact-dir target/v4_s08_oracle_core`
- **Rollback / Fallback**: Hold `v0.9.5` tag on any failure.
- **Verifiable Checks**:
  - `V4-S08.P133.T05.C01`: C99 ASan/UBSan + `examples/c_api` + `ctypes` pass.
  - `V4-S08.P133.T05.C02`: Full `pytest` passes.
  - `V4-S08.P133.T05.C03`: All 4 independent oracles pass.
  - `V4-S08.P133.T05.C04`: `ci_check.py` `core` & `campaign` pass.

### `V4-S08.P133.T06` — Local Release Commit & Annotated Tag `v0.9.5`
- **Prerequisites**: `V4-S08.P133.T05`.
- **Target Files / Crates**: Git metadata (local only; no unrequested push).
- **API / Invariant Contract**: Commit `v0.9.5` locally, create annotated tag `v0.9.5`, verify clean `git status`, and stop for review.
- **Tier 1 Command**: `git status -s && git show v0.9.5 --no-patch`
- **Rollback / Fallback**: Hold tag if any check fails.
- **Verifiable Checks**:
  - `V4-S08.P133.T06.C01`: Working tree clean after commit.
  - `V4-S08.P133.T06.C02`: Annotated tag `v0.9.5` points to release commit.
  - `V4-S08.P133.T06.C03`: Commit/tag messages accurately summarize `V4-S08`.
  - `V4-S08.P133.T06.C04`: No unrequested `git push` executed.
