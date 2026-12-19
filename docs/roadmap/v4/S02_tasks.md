# Stage `V4-S02` Atomic Backlog (`Phases 92–97` → `v0.6.5`)

**Stage Goal**: Extend QCC's pure-Rust KAK synthesis, target legality validator, 1Q native lowering, and independent Qiskit oracle to support IBM Heron-class hardware-native fractional gates — **`CZ`**, **bounded `RZZ(θ)` for `θ ∈ (0, π/2]`**, and **compact `RX(θ)`** (`SingleQubitBasis::RzSxRx`) — on exact `133q` (`heavy_hex_133`) and `156q` (`heavy_hex_156`) Heavy-Hex presets without breaking existing `GateCatalog::lookup("rzz").is_none()`, `{rz, sx, cx}` defaults, or explicit `None` calibration/timing invariants.

**Stage Status**: **Completed (`v0.6.5`, Tier 2 Release Gate Verified Locally)**
- **Phase 92 (`V4-S02.P092`)**: `c634f68` — `ADR-0009`, `ParameterDomain::Interval` legality (`T0008`), `matrix_rzz`/dispatch, and Heron `133q`/`156q` presets.
- **Phase 93 (`V4-S02.P093`)**: `507a5e0` — Pure-Rust `CZ`-native KAK lowering (`0/1/2/3-CZ`) and direct `CZ`-only SWAP routing.
- **Phase 94 (`V4-S02.P094`)**: `d01b0da` — Fractional `RZZ(θ)` Weyl-chamber synthesis and strict `(0, π/2]` domain folding.
- **Phase 95 (`V4-S02.P095`)**: `1b1a56c` — Native `SingleQubitBasis::RzSxRx` 1Q lowering, pulse-aware Stage 4.5 fusion, and automatic `rzz` QASM3 preamble.
- **Phase 96 (`V4-S02.P096`)**: `a6ce408` — Heron `CZ`/`RZZ`/`RX` PyO3 FFI bridge and independent Qiskit `2.6.2` fractional oracle (`test_fractional_oracle.py`).
- **Phase 97 (`V4-S02.P097`)**: Release commit & local annotated tag `v0.6.5` — Version bump (`0.6.5`), matched-basis Heron benchmarks (`target/v4_s02_v065_bench/heron_v065_results.json`), docs, and Tier 2 Release Gate.

**Audited Baseline Paths (`v0.6.0`, Commit `df3ebd6`)**:
- Gate signatures & catalog: `src/gate_signature.rs` (`ParameterDomain`, `GateId`), `src/gate_catalog.rs` (intentionally keeps `rzz` excluded as target-native; verified by `tests/target.rs:948`, `tests/gate_catalog.rs:924`).
- Matrices & simulator: `src/quantum/gate_matrix.rs` (`Matrix2x2`, `Matrix4x4`, `matrix_cz`, `kron_2x2`), `src/simulator/operation_dispatch.rs` (`dispatch_gate`), `src/simulator/statevector.rs` (`apply_matrix4x4`).
- Target model & legality: `src/target/{operation.rs,query.rs,legality.rs,synthesis_basis.rs,topologies.rs,model.rs,mod.rs}`, `src/translation/rules.rs`, `src/diagnostics/target.rs`.
- Optimizer exhaustive `ParameterDomain` consumers: `src/optimizer/passes/identity.rs`, `src/optimizer/algebra/inverses.rs`.
- Synthesis & post-routing resynthesis: `src/synthesis/{kak.rs,single_qubit.rs,mod.rs}`, `src/optimizer/passes/{kak_resynthesis.rs,one_qubit_fusion.rs}`, `src/compiler/pipeline.rs`.
- CLI & Python/Oracle: `src/cli/compile.rs`, `crates/qcc-python/src/{lib.rs,ffi_buffer.rs}`, `crates/qcc-python/python/qcc_py/qiskit_plugin.py`, `tools/independent_oracle/`.

**Counts**: `6` Phases · `36` Atomic Tasks (`T01–T06` per phase) · `144` Verifiable Checks (`C01–C04` per task).

---

## Phase 92 — `ADR-0009`, Bounded Parameter Domains & Heron `133q`/`156q` Topologies (`V4-S02.P092`)

### `V4-S02.P092.T01` — Author `ADR-0009` Fractional Native KAK Specification
- **Prerequisites**: Local `v0.6.0` (`df3ebd6`), `docs/decisions/ADR-0007-kak-two-qubit-resynthesis.md`.
- **Target Files / Crates**: `docs/decisions/ADR-0009-fractional-native-kak.md`.
- **API / Invariant Contract**: Freeze $R_{ZZ}(\theta) = \exp(-i\frac{\theta}{2} Z\otimes Z) = \mathrm{diag}(e^{-i\theta/2}, e^{i\theta/2}, e^{i\theta/2}, e^{-i\theta/2})$ matching OpenQASM 3 `stdgates.inc` and Qiskit `RZZGate(theta)`, Heron domain `rzz ∈ (0, π/2]`, optional `rx` domain configurability, angle-folding identities $(X\otimes I)R_{ZZ}(\theta)(X\otimes I) = R_{ZZ}(-\theta)$ and $R_{ZZ}(\pi/2) = e^{-i\pi/4}(S\otimes S)\mathrm{CZ}$, zero-angle snapping threshold, and fail-closed `ParameterDomain::Interval` legality semantics.
- **Tier 1 Command**: `test -f docs/decisions/ADR-0009-fractional-native-kak.md && rg -q "exp\(-i" docs/decisions/ADR-0009-fractional-native-kak.md`
- **Rollback / Fallback**: Remove `docs/decisions/ADR-0009-fractional-native-kak.md`.
- **Verifiable Checks**:
  - `V4-S02.P092.T01.C01`: Matrix formula and factor-of-2 match Qiskit `RZZGate(theta)` and OpenQASM 3 `stdgates.inc`.
  - `V4-S02.P092.T01.C02`: Exact global phase $e^{-i\pi/4}$ recorded for `RZZ(π/2)` ↔ `CZ` identity.
  - `V4-S02.P092.T01.C03`: Heron `rzz ∈ (0, π/2]` and configurable `rx` domain rules explicitly documented.
  - `V4-S02.P092.T01.C04`: Explicitly preserves `GateCatalog::lookup("rzz").is_none()` contract.

### `V4-S02.P092.T02` — Add `matrix_rzz(theta)` & Simulator Dispatch Kernel
- **Prerequisites**: `V4-S02.P092.T01`.
- **Target Files / Crates**: `src/quantum/gate_matrix.rs`, `src/quantum/mod.rs`, `src/simulator/operation_dispatch.rs`.
- **API / Invariant Contract**: Add pure-Rust `pub fn matrix_rzz(theta: f64) -> Matrix4x4` matching `ADR-0009` and re-export from `qcc::quantum`; wire `"rzz"` in `dispatch_gate` via `StateVector::apply_matrix4x4` with arity/parameter-count error checks while keeping `GateCatalog::lookup("rzz").is_none()`.
- **Tier 1 Command**: `cargo test --offline --test quantum_semantics`
- **Rollback / Fallback**: Revert `matrix_rzz` export and `"rzz"` match arm in `dispatch_gate`.
- **Verifiable Checks**:
  - `V4-S02.P092.T02.C01`: `matrix_rzz(theta)` is unitary to `< 1e-12` for arbitrary real `theta`.
  - `V4-S02.P092.T02.C02`: `RZZ(π/2) == exp(-iπ/4) * (S ⊗ S) * CZ` to `< 1e-12`.
  - `V4-S02.P092.T02.C03`: `dispatch_gate` simulates `"rzz"` and rejects wrong operand/parameter counts cleanly.
  - `V4-S02.P092.T02.C04`: `GateCatalog::lookup("rzz").is_none()` remains satisfied.

### `V4-S02.P092.T03` — Add `ParameterDomain::Interval` with Canonical `Eq`/`Hash`
- **Prerequisites**: `V4-S02.P092.T01`, `src/gate_signature.rs`.
- **Target Files / Crates**: `src/gate_signature.rs`.
- **API / Invariant Contract**: Add `ParameterDomain::Interval { min: f64, max: f64, min_inclusive: bool, max_inclusive: bool, tolerance: f64 }` with `pub const fn` Heron helper `heron_rzz()` (or `pub fn heron_rzz()`) and `pub fn contains(&self, value: f64) -> bool` rejecting `NaN`/`Inf`, enforcing strict `>` vs `>= min - tolerance` and `<` vs `<= max + tolerance`, implementing `Display`, `Eq`, and `Hash` via canonicalized `-0.0 -> +0.0` `f64::to_bits()`.
- **Tier 1 Command**: `cargo check --offline --no-default-features`
- **Rollback / Fallback**: Revert `ParameterDomain::Interval` variant and manual `Eq`/`Hash` impls.
- **Verifiable Checks**:
  - `V4-S02.P092.T03.C01`: `contains` accepts `1e-6`, `π/4`, `π/2` and rejects `0.0`, `-0.0`, `-0.5`, `π/2 + 1e-4`, `NaN`, `±Inf` for `(0, π/2]`.
  - `V4-S02.P092.T03.C02`: Manual `Eq`/`Hash` canonicalizes `-0.0` and `+0.0` consistently.
  - `V4-S02.P092.T03.C03`: `Display` renders human-readable interval notation `(min, max]` / `[min, max]`.
  - `V4-S02.P092.T03.C04`: `cargo check --offline --no-default-features` succeeds with zero warnings.

### `V4-S02.P092.T04` — Fail-Closed `Interval` Legality & Exhaustive Consumers
- **Prerequisites**: `V4-S02.P092.T03`.
- **Target Files / Crates**: `src/target/query.rs`, `src/target/legality.rs`, `src/translation/rules.rs`, `src/diagnostics/target.rs`, `src/optimizer/passes/identity.rs`, `src/optimizer/algebra/inverses.rs`.
- **API / Invariant Contract**: Enforce `domain.contains(param)` in `Target::check_parameter_legality` and `TargetLegalityValidator::validate_node` returning `LegalityError::ParameterDomainViolation` (`T0008`); fail closed when a symbolic parameter targets an `Interval`-bounded operation (`check_operation_legality_with_exprs` and `TargetLegalityValidator::validate_node`); handle `ParameterDomain::Interval` conservatively in `identity.rs` and `inverses.rs` (preserve unless exact constant negation is verified).
- **Tier 1 Command**: `cargo test --offline --test target`
- **Rollback / Fallback**: Revert `Interval` match arms alongside `V4-S02.P092.T03`.
- **Verifiable Checks**:
  - `V4-S02.P092.T04.C01`: Out-of-domain constant `rzz(0.0)` and `rzz(π)` return `T0008` / `ParameterDomainViolation`.
  - `V4-S02.P092.T04.C02`: Unresolved symbolic `rzz(theta)` fails closed on `Interval`-bounded target ops.
  - `V4-S02.P092.T04.C03`: Existing `Angle4Pi`, `Angle2Pi`, and `UnconstrainedReal` legality tests remain 100% passing.
  - `V4-S02.P092.T04.C04`: Optimizer passes never erroneously eliminate bounded-interval gates.

### `V4-S02.P092.T05` — Add Heron `133q`/`156q` & `heron_line_5_fractional` Topologies
- **Prerequisites**: `V4-S02.P092.T04`, `src/target/topologies.rs`.
- **Target Files / Crates**: `src/target/topologies.rs`, `src/target/mod.rs`, `src/lib.rs`, `src/cli/compile.rs`.
- **API / Invariant Contract**: Add deterministic heavy-hex presets `heavy_hex_133_coupling`/`heavy_hex_133`/`heavy_hex_133_fractional` (`133q`, `150` edges, connected, max degree `3`, bipartite), `heavy_hex_156_coupling`/`heavy_hex_156`/`heavy_hex_156_fractional` (`156q`, `176` edges, connected, max degree `3`, bipartite), and `heron_line_5_fractional` (`5q` linear fixture). Fractional presets declare `{rz, sx, x, rx, cz, rzz}` with `rzz` bounded to `(0, π/2]` (`tolerance: 1e-12`), symmetric edges, and all calibration/timing fields strictly `None`. Wire CLI `--target` names in `src/cli/compile.rs`.
- **Tier 1 Command**: `cargo test --offline --test target_topologies`
- **Rollback / Fallback**: Revert Heron topology builders and CLI arms.
- **Verifiable Checks**:
  - `V4-S02.P092.T05.C01`: `heavy_hex_133` has `133` qubits, `150` undirected edges, connected, max degree `3`, bipartite.
  - `V4-S02.P092.T05.C02`: `heavy_hex_156` has `156` qubits, `176` undirected edges, connected, max degree `3`, bipartite.
  - `V4-S02.P092.T05.C03`: All Heron calibration and timing metadata fields are explicitly `None`.
  - `V4-S02.P092.T05.C04`: All four CLI `--target` names resolve cleanly in `resolve_cli_target`.

### `V4-S02.P092.T06` — Add `tests/target/fractional_domains.rs` & Run Phase 92 Tier 1 Gate
- **Prerequisites**: `V4-S02.P092.T02`–`T05`.
- **Target Files / Crates**: `tests/target/fractional_domains.rs`, `tests/target_fractional_domains.rs`.
- **API / Invariant Contract**: Verify `ParameterDomain::Interval` boundary/NaN/Inf behavior, `TargetLegalityValidator` rejections (out-of-domain & symbolic `rzz`), `matrix_rzz` unitarity & `RZZ(π/2)`-to-`CZ` phase identity, `dispatch_gate("rzz", ...)`, and structural invariants of `heavy_hex_133`/`heavy_hex_156`/`heron_line_5_fractional`.
- **Tier 1 Command**: `cargo fmt --check && cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init && cargo test --offline --test target_fractional_domains`
- **Rollback / Fallback**: Revert failing test fixture edits and re-verify invariants.
- **Verifiable Checks**:
  - `V4-S02.P092.T06.C01`: `cargo fmt --check` passes.
  - `V4-S02.P092.T06.C02`: `cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init` passes.
  - `V4-S02.P092.T06.C03`: `cargo test --offline --test target`, `--test target_fractional_domains`, and `--test quantum_semantics` all pass.
  - `V4-S02.P092.T06.C04`: Zero `unsafe` occurrences in `src/`.

---

## Phase 93 — Pure-Rust `CZ`-Native KAK Lowering (`0/1/2/3-CZ` in `{rz, sx, cz}`) (`V4-S02.P093`)

### `V4-S02.P093.T01` — Define `KakEntanglerBasis::Cz` API in `src/synthesis/kak.rs`
- **Prerequisites**: `V4-S02.P092` complete (`ADR-0009` accepted).
- **Target Files / Crates**: `src/synthesis/kak.rs`, `src/synthesis/mod.rs`.
- **API / Invariant Contract**: Add `KakEntanglerBasis { Cx(KakCxDirection), Cz }` preserving existing `KakSynthesizer::synthesize` (`Cx`) behavior unchanged; add `synthesize_with_entangler(...)` returning exact `global_phase` and `entangler_count` (`0..=3`).
- **Tier 1 Command**: `cargo test --offline --test synthesis`
- **Rollback / Fallback**: Default back to `KakEntanglerBasis::Cx` if API breaks callers.
- **Verifiable Checks**:
  - `V4-S02.P093.T01.C01`: Existing `KakSynthesizer` callers compile without modification.
  - `V4-S02.P093.T01.C02`: `KakEntanglerBasis::Cz` exported cleanly from `qcc::synthesis`.
  - `V4-S02.P093.T01.C03`: `cz_count` equals `0..=3` matching Weyl class.
  - `V4-S02.P093.T01.C04`: `cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init` passes.

### `V4-S02.P093.T02` — Lower `0/1/2/3-CX` Canonical KAK Templates to `CZ`
- **Prerequisites**: `V4-S02.P093.T01`.
- **Target Files / Crates**: `src/synthesis/kak.rs`.
- **API / Invariant Contract**: Replace each `CX(c, t)` via exact identity `CX(c, t) = (I ⊗ H) · CZ(c, t) · (I ⊗ H)` (with zero extra global phase), absorb adjacent `H` gates directly into flanking `Matrix2x2` single-qubit factors before `RzSx` Euler lowering so no redundant `H-H` or verbose gates leak out.
- **Tier 1 Command**: `cargo test --offline --test synthesis`
- **Rollback / Fallback**: Retain unabsorbed `H` lowering only behind debug assert if absorption mismatches `< 1e-12`.
- **Verifiable Checks**:
  - `V4-S02.P093.T02.C01`: `CZ`, `CNOT`, `ISWAP`, `SWAP` produce exact `1, 1, 2, 3` `cz` gates respectively.
  - `V4-S02.P093.T02.C02`: Unitary reconstruction error `<= 1e-12` up to common `global_phase`.
  - `V4-S02.P093.T02.C03`: Zero `cx` or `h` gates emitted in `CZ` native output.
  - `V4-S02.P093.T02.C04`: Operand symmetry respected on undirected `cz` edges.

### `V4-S02.P093.T03` — Wire `CZ`-Native Target Detection in `KakResynthesisPass`
- **Prerequisites**: `V4-S02.P093.T02`, `src/optimizer/passes/kak_resynthesis.rs`.
- **Target Files / Crates**: `src/optimizer/passes/kak_resynthesis.rs`.
- **API / Invariant Contract**: Inspect `Target` for native `cx` vs `cz` capability on each physical edge `{p_a, p_b}`; emit `cz` blocks when `cz` is legal (and strictly reduces 2Q entangler count or switches from non-native `cx`), preserving `CircuitTransaction` rollback and exact global phase.
- **Tier 1 Command**: `cargo test --offline --test optimizer`
- **Rollback / Fallback**: Fail closed (skip block) if neither `cx` nor `cz` is legal on `{p_a, p_b}`.
- **Verifiable Checks**:
  - `V4-S02.P093.T03.C01`: `heavy_hex_133` (`{rz, sx, cz}`) resynthesizes multi-`cz` blocks with `0` `cx` gates.
  - `V4-S02.P093.T03.C02`: Existing `{rz, sx, cx}` targets produce byte-identical output to `v0.6.0`.
  - `V4-S02.P093.T03.C03`: Illegal physical pairs skip cleanly without partial DAG mutation.
  - `V4-S02.P093.T03.C04`: Non-unitary boundaries (`Measure`, `Reset`, `Barrier`) terminate blocks strictly.

### `V4-S02.P093.T04` — Integrate `CZ`-Native Basis Translation & Direction Symmetry
- **Prerequisites**: `V4-S02.P093.T03`, `src/translation/rules.rs`, `src/compiler/pipeline.rs`.
- **Target Files / Crates**: `src/translation/rules.rs`, `src/compiler/pipeline.rs`.
- **API / Invariant Contract**: Ensure `CompilerPipeline` compiles generic `cx`/`swap`/`h` QASM circuits cleanly onto `heavy_hex_133` / `heavy_hex_156` (`{rz, sx, cz}`), invoking Stage 4.5 `CZ` KAK resynthesis and passing Stage 5 `TargetLegalityValidator`.
- **Tier 1 Command**: `cargo test --offline --test compiler_end_to_end`
- **Rollback / Fallback**: Fall back to template `CxToCzTemplate` without KAK when `kak_resynthesis = false`.
- **Verifiable Checks**:
  - `V4-S02.P093.T04.C01`: QFT-4 compiles cleanly onto `{rz, sx, cz}` target with `is_legal == true`.
  - `V4-S02.P093.T04.C02`: `swap` expands via `3 cx` -> `3 cz` or direct `CZ`-native KAK lowering.
  - `V4-S02.P093.T04.C03`: Global phase preserved identically with `kak_resynthesis` on and off.
  - `V4-S02.P093.T04.C04`: `Stage 5` validator reports `0` violations.

### `V4-S02.P093.T05` — Randomized $U(4)$ Exhaustive Test Suite for `CZ` KAK
- **Prerequisites**: `V4-S02.P093.T02`.
- **Target Files / Crates**: `tests/synthesis/kak.rs`.
- **API / Invariant Contract**: Add deterministic seeded tests covering identity, 1-`CZ`, 2-`CZ`, 3-`CZ`, degenerate Weyl coordinates, and 200+ Haar-like random $U(4)$ matrices verifying `max_err <= 1e-12` and optimal `cz_count`.
- **Tier 1 Command**: `cargo test --offline --test synthesis`
- **Rollback / Fallback**: Adjust tolerance check only if root cause is proven floating-point conditioning; otherwise fix synthesis branch.
- **Verifiable Checks**:
  - `V4-S02.P093.T05.C01`: All 200+ random $U(4)$ matrices reconstruct to `<= 1e-12`.
  - `V4-S02.P093.T05.C02`: `0/1/2/3-CZ` counts match theoretical Weyl optimality on canonical fixtures.
  - `V4-S02.P093.T05.C03`: Global phase reconstructed identically with single common scalar.
  - `V4-S02.P093.T05.C04`: `cargo test --offline --test synthesis` passes quickly.

### `V4-S02.P093.T06` — Phase 93 Tier 1 Verification & Stage Diagnostics Check
- **Prerequisites**: `V4-S02.P093.T03`–`T05`.
- **Target Files / Crates**: `tests/optimizer/kak_resynthesis.rs`.
- **API / Invariant Contract**: Confirm `heavy_hex_133` and `heavy_hex_156` end-to-end compilation produces legal `{rz, sx, cz}` circuits with strict `cz` reduction on multi-entangler blocks and clean Tier 1 gates.
- **Tier 1 Command**: `cargo fmt --check && cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init && cargo test --offline --test optimizer`
- **Rollback / Fallback**: Revert failing Stage 4.5 `CZ` changes while keeping Phase 92 intact.
- **Verifiable Checks**:
  - `V4-S02.P093.T06.C01`: `cargo fmt --check` passes.
  - `V4-S02.P093.T06.C02`: `cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init` passes.
  - `V4-S02.P093.T06.C03`: `tests/optimizer` and `tests/synthesis` pass.
  - `V4-S02.P093.T06.C04`: Zero `unsafe` in `src/`.

---

## Phase 94 — Fractional `RZZ(θ)` Weyl-Chamber Synthesis & Domain Folding (`V4-S02.P094`)

### `V4-S02.P094.T01` — Implement `fold_rzz_angle(theta)` Normalizer
- **Prerequisites**: `V4-S02.P092`, `V4-S02.P093`.
- **Target Files / Crates**: `src/synthesis/fractional.rs`, `src/synthesis/mod.rs`.
- **API / Invariant Contract**: Implement deterministic angle folding mapping any finite `theta` into one of: `Identity { global_phase }`, `Fractional { theta ∈ (0, π/2], flip_x: bool, shift_z: bool, global_phase }`, or `FullEntanglerCz { shift_z: bool, global_phase }` using exact identities from `ADR-0009` (`(X⊗I)RZZ(θ)(X⊗I) = RZZ(-θ)`, `RZZ(θ+π) = -i (Z⊗Z) RZZ(θ)`, `RZZ(π/2) = e^{-iπ/4}(S⊗S)CZ`).
- **Tier 1 Command**: `cargo test --offline --test synthesis`
- **Rollback / Fallback**: Fall back to 2-`CZ` decomposition when folding encounters non-finite or near-singular inputs.
- **Verifiable Checks**:
  - `V4-S02.P094.T01.C01`: `theta = 0`, `±2π`, `±4π`, `±1e-13` snap to zero entanglers with exact global phase.
  - `V4-S02.P094.T01.C02`: `theta = -0.3` folds to `rzz(0.3)` conjugated by `X ⊗ I`.
  - `V4-S02.P094.T01.C03`: `theta = 0.7π` folds into `(0, π/2]` using exact `π` shift identity.
  - `V4-S02.P094.T01.C04`: `theta = π/2` lowers cleanly to `1 CZ` with global phase `e^{-iπ/4}`.

### `V4-S02.P094.T02` — Weyl-Chamber Fractional `RZZ(θ)` Synthesis (`1-RZZ` & Mixed)
- **Prerequisites**: `V4-S02.P094.T01`.
- **Target Files / Crates**: `src/synthesis/fractional.rs`, `src/synthesis/kak.rs`.
- **API / Invariant Contract**: Synthesize arbitrary $U(4)$ onto `{rz, sx, cz, rzz}` with `rzz` strictly in `(0, π/2]`: recognize pure-ZZ Weyl points `(c_x = c_y = 0, c_z ≠ 0)` as **`1` `rzz(θ)`** (instead of `2 CZ`), and general Weyl points `(c_x, c_y, c_z)` using at most 3 fractional `rzz` / `cz` entanglers strictly choosing lowest weighted 2Q cost (`rzz(θ)` vs `cz`).
- **Tier 1 Command**: `cargo test --offline --test synthesis`
- **Rollback / Fallback**: Always retain `0/1/2/3-CZ` synthesis as verified fallback if fractional synthesis fails `<= 1e-12` check.
- **Verifiable Checks**:
  - `V4-S02.P094.T02.C01`: Arbitrary `RZZ(0.37)` synthesizes to exactly `1` `rzz(0.37)` (not `2 CZ`).
  - `V4-S02.P094.T02.C02`: `RXX(0.4)` and `RYY(0.4)` each synthesize to exactly `1` `rzz(0.4)` with local 1Q gates.
  - `V4-S02.P094.T02.C03`: Every emitted `rzz(θ)` strictly satisfies `ParameterDomain::heron_rzz().contains(θ)`.
  - `V4-S02.P094.T02.C04`: Fail-closed matrix verification passes `<= 1e-12` on all synthesized results.

### `V4-S02.P094.T03` — Support `KakEntanglerBasis::CzRzz` in `KakResynthesisPass`
- **Prerequisites**: `V4-S02.P094.T02`.
- **Target Files / Crates**: `src/optimizer/passes/kak_resynthesis.rs`.
- **API / Invariant Contract**: Detect `rzz` `ParameterDomain::Interval` from `Target` on each physical edge, invoke fractional `CzRzz` KAK synthesis, preserve exact global phase via `CircuitTransaction::add_global_phase`, and replace only when entangler cost strictly improves (or turns `2 CZ` → `1 RZZ(θ)`).
- **Tier 1 Command**: `cargo test --offline --test optimizer`
- **Rollback / Fallback**: Restrict target edge to `KakEntanglerBasis::Cz` if `rzz` domain is unrecognized.
- **Verifiable Checks**:
  - `V4-S02.P094.T03.C01`: Two-`cx`/`cz` Ising-like blocks collapse to `1` legal `rzz(θ)`.
  - `V4-S02.P094.T03.C02`: All emitted `rzz` angles pass `TargetLegalityValidator` with `0` violations.
  - `V4-S02.P094.T03.C03`: Existing `CX` and `CZ`-only targets remain unaffected.
  - `V4-S02.P094.T03.C04`: Non-unitary gates terminate block collection cleanly.

### `V4-S02.P094.T04` — Fuse Adjacent Same-Edge `rzz(θ1)` + `rzz(θ2)` Blocks
- **Prerequisites**: `V4-S02.P094.T03`.
- **Target Files / Crates**: `src/optimizer/passes/kak_resynthesis.rs`.
- **API / Invariant Contract**: Ensure `KakResynthesisPass` treats `"rzz"` operations on `{p_a, p_b}` as valid 2Q unitary block members using `matrix_rzz(theta)` (without adding `"rzz"` to `GateCatalog`), so consecutive `rzz` gates fold cleanly into one legal `rzz` or `cz` or identity.
- **Tier 1 Command**: `cargo test --offline --test optimizer`
- **Rollback / Fallback**: Guard `"rzz"` matrix evaluation strictly on constant finite angles; fail closed on symbolic `"rzz"`.
- **Verifiable Checks**:
  - `V4-S02.P094.T04.C01`: `rzz(0.2) · rzz(0.3)` merges to `rzz(0.5)`.
  - `V4-S02.P094.T04.C02`: `rzz(0.4) · rzz(0.4)` on `theta = pi/4` merges to `1 cz` with phase `e^{-iπ/4}`.
  - `V4-S02.P094.T04.C03`: `rzz(0.3)` + `(X⊗I)` + `rzz(0.3)` cancels to `0` entanglers.
  - `V4-S02.P094.T04.C04`: `GateCatalog::lookup("rzz").is_none()` remains intact.

### `V4-S02.P094.T05` — Fractional QAOA/Trotter Cost Verification Tests
- **Prerequisites**: `V4-S02.P094.T03`, `V4-S02.P094.T04`.
- **Target Files / Crates**: `tests/synthesis/fractional_rzz.rs`, `tests/synthesis.rs`.
- **API / Invariant Contract**: Verify exact unitary reconstruction (`<= 1e-12`), domain compliance, and `2 CZ -> 1 RZZ` reductions across random QAOA layers, Ising ZZ/XX/YY Trotter steps, and boundary angles (`1e-11`, `π/2 - 1e-12`, `π/2 + 1e-12`, `-π/2`, `π`, `3π`).
- **Tier 1 Command**: `cargo test --offline --test synthesis`
- **Rollback / Fallback**: Report failing boundary angle and tighten folding tolerance before proceeding.
- **Verifiable Checks**:
  - `V4-S02.P094.T05.C01`: Boundary sweep across all edge angles satisfies `(0, π/2]`.
  - `V4-S02.P094.T05.C02`: 100 random Ising/QAOA 2Q unitaries reconstruct within `1e-12`.
  - `V4-S02.P094.T05.C03`: `rzz` count strictly beats `CZ`-only baseline on fractional ZZ/XX/YY inputs.
  - `V4-S02.P094.T05.C04`: Global phase delta verified exact on every case.

### `V4-S02.P094.T06` — Phase 94 Tier 1 Gate
- **Prerequisites**: `V4-S02.P094.T01`–`T05`.
- **Target Files / Crates**: `src/synthesis/fractional.rs`, `src/optimizer/passes/kak_resynthesis.rs`.
- **API / Invariant Contract**: All touched modules pass formatting, strict clippy (`-W clippy::needless-late-init`), `--no-default-features`, synthesis/optimizer tests, and zero `unsafe` in `src/`.
- **Tier 1 Command**: `cargo fmt --check && cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init && cargo check --offline --no-default-features`
- **Rollback / Fallback**: Revert breaking edit before moving to Phase 95.
- **Verifiable Checks**:
  - `V4-S02.P094.T06.C01`: `cargo fmt --check` passes.
  - `V4-S02.P094.T06.C02`: `cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init` passes.
  - `V4-S02.P094.T06.C03`: `--no-default-features` compiles cleanly.
  - `V4-S02.P094.T06.C04`: `tests/synthesis` and `tests/optimizer` pass.

---

## Phase 95 — Native `RX(θ)` Compact 1Q Lowering (`SingleQubitBasis::RzSxRx`) & Stage 4.5 Fusion (`V4-S02.P095`)

### `V4-S02.P095.T01` — Add `SingleQubitBasis::RzSxRx` Variant
- **Prerequisites**: `V4-S02.P092` (`ADR-0009`), `src/target/synthesis_basis.rs`.
- **Target Files / Crates**: `src/target/synthesis_basis.rs`, `src/target/model.rs`.
- **API / Invariant Contract**: Extend `SingleQubitBasis` with `RzSxRx` and auto-detect it on targets declaring `{rz, sx, rx}` (with optional `x`) while keeping `{rz, sx}` targets mapped to `RzSx`.
- **Tier 1 Command**: `cargo test --offline --test target`
- **Rollback / Fallback**: Revert variant and keep `RzSx` default.
- **Verifiable Checks**:
  - `V4-S02.P095.T01.C01`: `heron_line_5_fractional` and `heavy_hex_133_fractional` resolve to `SingleQubitBasis::RzSxRx`.
  - `V4-S02.P095.T01.C02`: Existing `heavy_hex_127` still resolves to `SingleQubitBasis::RzSx`.
  - `V4-S02.P095.T01.C03`: Bounded `rx` domains respected when detected on target.
  - `V4-S02.P095.T01.C04`: Zero regression on existing target basis tests.

### `V4-S02.P095.T02` — Implement Minimal `{rz, sx, rx}` 1Q Synthesis
- **Prerequisites**: `V4-S02.P095.T01`, `src/synthesis/single_qubit.rs`.
- **Target Files / Crates**: `src/synthesis/single_qubit.rs`.
- **API / Invariant Contract**: Synthesize any `Matrix2x2` into at most **3 gates** `[rz(a), rx(θ), rz(b)]` (with exact global-phase tracking, `0`-gate identity, `1`-gate `rz`/`rx`/`sx`, `2`-gate reductions, and `rx(±π/2)` canonicalized to `sx` where cheaper; if `rx` has bounded `[0, π]` domain, fold negative angles using `Z·RX(θ)·Z = RX(-θ)`).
- **Tier 1 Command**: `cargo test --offline --test synthesis`
- **Rollback / Fallback**: Fall back to existing compact `RzSx` lowering when `verify_equivalence` exceeds `1e-12`.
- **Verifiable Checks**:
  - `V4-S02.P095.T02.C01`: Every arbitrary $U(2)$ synthesizes in `<= 3` gates (`<= 1` `rx` or `sx`).
  - `V4-S02.P095.T02.C02`: Pure `RX(θ)` emits `[rx(θ)]` (`1` gate instead of `5`).
  - `V4-S02.P095.T02.C03`: Bounded `rx ∈ [0, π]` emits strictly legal angles.
  - `V4-S02.P095.T02.C04`: Reconstruction error `<= 1e-12` up to global phase.

### `V4-S02.P095.T03` — Wire `RzSxRx` into `OneQubitFusionPass` & Stage 4.5
- **Prerequisites**: `V4-S02.P095.T02`, `src/optimizer/passes/one_qubit_fusion.rs`, `src/compiler/pipeline.rs`.
- **Target Files / Crates**: `src/optimizer/passes/one_qubit_fusion.rs`, `src/compiler/pipeline.rs`.
- **API / Invariant Contract**: Allow batched post-KAK `OneQubitFusionPass` to target `SingleQubitBasis::RzSxRx` on Heron fractional targets, replacing chains only when total gate count strictly decreases (or fewer non-virtual gates on tie), preserving barriers, hazards, and exact global phase.
- **Tier 1 Command**: `cargo test --offline --test optimizer`
- **Rollback / Fallback**: Restrict Stage 4.5 fusion to `RzSx` if `RzSxRx` fails legality checks.
- **Verifiable Checks**:
  - `V4-S02.P095.T03.C01`: Adjacent `rz`/`sx`/`rx` chains across KAK blocks collapse to `<= 3` gates.
  - `V4-S02.P095.T03.C02`: `{rz, sx, cx}` targets remain byte-identical to `v0.6.0`.
  - `V4-S02.P095.T03.C03`: `TargetLegalityValidator` reports `0` violations.
  - `V4-S02.P095.T03.C04`: Global phase delta verified exact.

### `V4-S02.P095.T04` — Unit & Property Tests for `RzSxRx` Synthesis
- **Prerequisites**: `V4-S02.P095.T02`, `V4-S02.P095.T03`.
- **Target Files / Crates**: `tests/synthesis/single_qubit.rs`.
- **API / Invariant Contract**: Sweep identity, Pauli `X/Y/Z`, `H`, `S/Sdg/T/Tdg`, `RX(θ)` across `[-4π, 4π]`, `RY(θ)`, `RZ(θ)`, and 500 random $U(2)$ matrices verifying `<= 3` gates and `max_err <= 1e-12` for both unconstrained and `[0, π]` `rx` domains.
- **Tier 1 Command**: `cargo test --offline --test synthesis`
- **Rollback / Fallback**: Tighten singular-angle tolerance before re-running.
- **Verifiable Checks**:
  - `V4-S02.P095.T04.C01`: All 500 random $U(2)$ pass `<= 1e-12` reconstruction.
  - `V4-S02.P095.T04.C02`: Gate count `<= 3` on every $U(2)$ matrix.
  - `V4-S02.P095.T04.C03`: Bounded `rx ∈ [0, π]` domain holds on all emitted `rx` ops.
  - `V4-S02.P095.T04.C04`: `H` emits compact minimal sequence (`<= 3` gates).

### `V4-S02.P095.T05` — Verify Fractional QAOA Depth Reduction vs. `RzSx`
- **Prerequisites**: `V4-S02.P095.T03`.
- **Target Files / Crates**: `tests/optimizer/kak_resynthesis.rs`.
- **API / Invariant Contract**: Compile a multi-layer QAOA circuit (`rzz`/`rx` mixer) onto `heron_line_5_fractional` and compare gate count and depth against `heavy_hex_27` (`{rz, sx, cx}`), confirming strictly lower 1Q mixer cost and valid `is_legal == true`.
- **Tier 1 Command**: `cargo test --offline --test optimizer`
- **Rollback / Fallback**: Diagnose extra gate expansion in `OneQubitFusionPass` or `RzSxRx` lowering.
- **Verifiable Checks**:
  - `V4-S02.P095.T05.C01`: Mixer `rx(2β)` remains 1 physical `rx` gate instead of `rz;sx;rz;sx;rz`.
  - `V4-S02.P095.T05.C02`: Total gate count and depth strictly lower than `{rz, sx, cz}` baseline.
  - `V4-S02.P095.T05.C03`: Zero `TargetLegalityValidator` errors.
  - `V4-S02.P095.T05.C04`: Exact `global_phase` preserved.

### `V4-S02.P095.T06` — Phase 95 Tier 1 Gate
- **Prerequisites**: `V4-S02.P095.T01`–`T05`.
- **Target Files / Crates**: `src/synthesis/single_qubit.rs`, `src/optimizer/passes/one_qubit_fusion.rs`, `src/compiler/pipeline.rs`.
- **API / Invariant Contract**: Formatting, strict clippy, `--no-default-features`, synthesis/optimizer/target tests, and zero `unsafe` in `src/`.
- **Tier 1 Command**: `cargo fmt --check && cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init && cargo test --offline --test synthesis`
- **Rollback / Fallback**: Revert failing edit before Phase 96.
- **Verifiable Checks**:
  - `V4-S02.P095.T06.C01`: `cargo fmt --check` passes.
  - `V4-S02.P095.T06.C02`: `cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init` passes.
  - `V4-S02.P095.T06.C03`: `tests/synthesis` and `tests/optimizer` pass.
  - `V4-S02.P095.T06.C04`: Zero `unsafe` in `src/`.

---

## Phase 96 — Independent Qiskit `2.6.2` Oracle & `crates/qcc-python/` Fractional Support (`V4-S02.P096`)

### `V4-S02.P096.T01` — Extend `crates/qcc-python/` Target Basis & `rzz`/`cz`/`rx` FFI
- **Prerequisites**: `V4-S02.P095` complete.
- **Target Files / Crates**: `crates/qcc-python/src/{lib.rs,ffi_buffer.rs}`, `crates/qcc-python/python/qcc_py/qiskit_plugin.py`.
- **API / Invariant Contract**: Support `basis_gates` / `target_preset` options (`"cx"`, `"cz"`, `"heron_fractional"`) in `compile_circuit`, `compile_circuit_batched`, `compile_with_qcc`, and `QccTranspilePass`, preserving `100%` backward compatibility for default `{rz, sx, cx}` callers and existing opcode table IDs.
- **Tier 1 Command**: `CARGO_NET_OFFLINE=true VIRTUAL_ENV="$(pwd)/.venv" /home/ronanki_jitendra/.local/bin/maturin develop --release --manifest-path crates/qcc-python/Cargo.toml`
- **Rollback / Fallback**: Gate fractional target selection behind explicit `basis_mode` kwarg.
- **Verifiable Checks**:
  - `V4-S02.P096.T01.C01`: Existing `compile_circuit`/`compile_with_qcc` signatures remain 100% compatible.
  - `V4-S02.P096.T01.C02`: Batched opcode table round-trips `cz`, `rzz(θ)`, `rx(θ)` identically.
  - `V4-S02.P096.T01.C03`: Root `Cargo.toml` remains 100% pure Rust (zero Python/PyO3 deps).
  - `V4-S02.P096.T01.C04`: Offline release wheel builds cleanly.

### `V4-S02.P096.T02` — Qiskit `2.6.2` `Statevector` Tests for `cz`, `rzz(θ)`, `rx(θ)`
- **Prerequisites**: `V4-S02.P096.T01`.
- **Target Files / Crates**: `crates/qcc-python/tests/test_qiskit_plugin.py`.
- **API / Invariant Contract**: Add end-to-end Python tests compiling Bell, QFT-4, Ising Trotter, and QAOA circuits onto `{rz, sx, cz}` and `{rz, sx, x, rx, cz, rzz}`, verifying `Statevector` equivalence (`< 1e-12`, ADR-0001 clean ancillas) and strict `0 < θ <= π/2` bounds on every emitted `rzz`.
- **Tier 1 Command**: `PYTHONPATH="$(pwd)/crates/qcc-python/python:$(pwd)/.venv/lib/python3.12/site-packages" /home/ronanki_jitendra/.local/bin/pytest crates/qcc-python/tests/test_qiskit_plugin.py`
- **Rollback / Fallback**: Keep failing test artifact and diagnose matrix/phase mismatch against Qiskit `RZZGate`.
- **Verifiable Checks**:
  - `V4-S02.P096.T02.C01`: All emitted `rzz` gates satisfy `0 < theta <= pi/2 + 1e-12`.
  - `V4-S02.P096.T02.C02`: Common global phase matches Qiskit `Statevector` to `< 1e-12`.
  - `V4-S02.P096.T02.C03`: ADR-0001 clean ancillas verified on full $2^{n_{\text{phys}}}$ physical state.
  - `V4-S02.P096.T02.C04`: All prior `v0.6.0` Python tests continue to pass.

### `V4-S02.P096.T03` — OpenQASM 3 `rzz` Emit & Qiskit Import Compatibility Check
- **Prerequisites**: `V4-S02.P096.T01`, `tools/independent_oracle/`.
- **Target Files / Crates**: `tools/independent_oracle/verify_case.py` (and parser/importer fallback if needed per ADR-0004).
- **API / Invariant Contract**: Test whether pinned `qiskit-qasm3-import` imports real QCC-emitted `rz`/`sx`/`rx`/`cz`/`rzz`/`gphase` OpenQASM 3; apply documented semantics-preserving fallback (never dropping phase/ops) if importer rejects any instruction.
- **Tier 1 Command**: `.venv/bin/python3 -m pytest tools/independent_oracle/tests/test_fractional_oracle.py`
- **Rollback / Fallback**: Explicitly classify unsupported importer syntax and use structural fallback with phase preservation.
- **Verifiable Checks**:
  - `V4-S02.P096.T03.C01`: Actual importer behavior recorded for `rzz`, `cz`, `rx`, `gphase`.
  - `V4-S02.P096.T03.C02`: Full physical QASM verifies independently without calling QCC's verifier.
  - `V4-S02.P096.T03.C03`: Zero silently dropped phases or operations.
  - `V4-S02.P096.T03.C04`: Failure artifacts preserved reproducibly on mismatch.

### `V4-S02.P096.T04` — Fractional Oracle Fault-Injection Tests
- **Prerequisites**: `V4-S02.P096.T03`.
- **Target Files / Crates**: `tools/independent_oracle/tests/test_fractional_oracle.py`.
- **API / Invariant Contract**: Inject faults specifically targeting fractional gates: wrong factor-of-2 (`rzz(2θ)`), negated angle (`rzz(-θ)`), out-of-domain angle (`rzz(0)` / `rzz(π)`), missing `e^{-iπ/4}` phase on `RZZ(π/2)→CZ`, and wrong `rx` angle; confirm oracle detects `100%` of injected faults.
- **Tier 1 Command**: `.venv/bin/python3 -m pytest tools/independent_oracle/tests/test_fractional_oracle.py`
- **Rollback / Fallback**: Tighten oracle check if any injected fault slips through.
- **Verifiable Checks**:
  - `V4-S02.P096.T04.C01`: Factor-of-2 `rzz` fault caught.
  - `V4-S02.P096.T04.C02`: Sign-flip `rzz(-θ)` fault caught.
  - `V4-S02.P096.T04.C03`: Out-of-domain `rzz(0)` / `rzz(π)` legality fault caught.
  - `V4-S02.P096.T04.C04`: Global-phase mismatch fault caught.

### `V4-S02.P096.T05` — Verify CLI `--target heavy_hex_133_fractional` Manifest
- **Prerequisites**: `V4-S02.P096.T03`.
- **Target Files / Crates**: `tests/cli.rs` or `tools/independent_oracle/tests/test_fractional_oracle.py`.
- **API / Invariant Contract**: Confirm `qcc compile --target heavy_hex_133_fractional --emit-manifest` emits accurate physical qubit count (`133`), `cz`/`rzz` gate counts, and valid JSON manifest from actual `CompilationResult`.
- **Tier 1 Command**: `cargo test --offline --test cli`
- **Rollback / Fallback**: Add `cz`/`rzz` count fields additively if manifest omits them (preserving schema backward compat).
- **Verifiable Checks**:
  - `V4-S02.P096.T05.C01`: Manifest `num_physical_qubits == 133` on `heavy_hex_133_fractional`.
  - `V4-S02.P096.T05.C02`: Emitted QASM compiles and passes oracle check.
  - `V4-S02.P096.T05.C03`: CLI accepts `heavy_hex_156` and `heavy_hex_156_fractional`.
  - `V4-S02.P096.T05.C04`: Existing manifest schema consumers stay unbroken.

### `V4-S02.P096.T06` — Phase 96 Tier 1 Gate
- **Prerequisites**: `V4-S02.P096.T01`–`T05`.
- **Target Files / Crates**: `crates/qcc-python/`, `tools/independent_oracle/`.
- **API / Invariant Contract**: Wheel rebuilt cleanly, `pytest` green for plugin + fractional oracle tests, root `cargo fmt`/`clippy` clean.
- **Tier 1 Command**: `cargo fmt --check && cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init && PYTHONPATH="$(pwd)/crates/qcc-python/python:$(pwd)/.venv/lib/python3.12/site-packages" /home/ronanki_jitendra/.local/bin/pytest crates/qcc-python/tests/test_qiskit_plugin.py`
- **Rollback / Fallback**: Fix any binding or oracle regression before Phase 97.
- **Verifiable Checks**:
  - `V4-S02.P096.T06.C01`: `crates/qcc-python` pytest `100%` pass.
  - `V4-S02.P096.T06.C02`: `test_fractional_oracle.py` `100%` pass.
  - `V4-S02.P096.T06.C03`: `cargo fmt --check` and strict clippy pass.
  - `V4-S02.P096.T06.C04`: Pure-Rust root isolation preserved.

---

## Phase 97 — Heron QAOA/Ising Benchmarks, Tier 2 Release Gate & Local Tag `v0.6.5` (`V4-S02.P097`)

### `V4-S02.P097.T01` — Build Uncontended Heron QAOA/Ising Benchmark Suite
- **Prerequisites**: `V4-S02.P096` complete.
- **Target Files / Crates**: `target/v4_s02_v065_bench/run_heron_bench.py` (untracked benchmark runner).
- **API / Invariant Contract**: Compare QCC (`{rz, sx, cz}` vs `{rz, sx, x, rx, cz, rzz}`) against Qiskit `2.6.2` O2/O3 on matched basis & coupling maps for QAOA, 1D/2D Ising Trotter, and Phase 70 workloads across `heron_line_5_fractional`, `heavy_hex_133_fractional`, and `heavy_hex_156_fractional`.
- **Tier 1 Command**: `.venv/bin/python3 target/v4_s02_v065_bench/run_heron_bench.py --smoke`
- **Rollback / Fallback**: Disclose unequal compute budgets and record losses honestly.
- **Verifiable Checks**:
  - `V4-S02.P097.T01.C01`: Same basis, coupling, width, and declared trial counts on both sides.
  - `V4-S02.P097.T01.C02`: Records `cz`, `rzz`, total 2Q, depth, compile time (pure-Rust + full-Python), and legality/equivalence.
  - `V4-S02.P097.T01.C03`: Zero background CPU contention during timed runs.
  - `V4-S02.P097.T01.C04`: Individual seeds recorded for full reproducibility.

### `V4-S02.P097.T02` — Bump Versions to `0.6.5` & Rebuild Release Artifacts
- **Prerequisites**: `V4-S02.P097.T01`.
- **Target Files / Crates**: `Cargo.toml`, `Cargo.lock`, `crates/qcc-python/Cargo.toml`, `crates/qcc-python/Cargo.lock`, `crates/qcc-python/pyproject.toml`.
- **API / Invariant Contract**: Align Cargo & PyPI package versions to `0.6.5` and rebuild both `./target/release/qcc` and `.venv` `qcc_py` release wheel offline.
- **Tier 1 Command**: `cargo build --release --offline && ./target/release/qcc --version`
- **Rollback / Fallback**: Revert version bumps if any offline lockfile sync fails.
- **Verifiable Checks**:
  - `V4-S02.P097.T02.C01`: `./target/release/qcc --version` outputs `qcc 0.6.5`.
  - `V4-S02.P097.T02.C02`: Python `qcc_py` wheel version reports `0.6.5`.
  - `V4-S02.P097.T02.C03`: Offline `maturin develop --release` succeeds.
  - `V4-S02.P097.T02.C04`: Version assertions in `tests/` match `0.6.5` (or `CARGO_PKG_VERSION`).

### `V4-S02.P097.T03` — Run Final Uncontended `v0.6.5` Benchmarks
- **Prerequisites**: `V4-S02.P097.T02`.
- **Target Files / Crates**: `target/v4_s02_v065_bench/`.
- **API / Invariant Contract**: Capture final `v0.6.5` Heron fractional, `heavy_hex_133/156`, and Phase 70 regression numbers (confirming zero regressions on `{rz, sx, cx}` defaults).
- **Tier 1 Command**: `.venv/bin/python3 target/v4_s02_v065_bench/run_heron_bench.py`
- **Rollback / Fallback**: Hold release if any correctness or legality regression occurs.
- **Verifiable Checks**:
  - `V4-S02.P097.T03.C01`: `18/18` Phase 70 `Statevector` equivalence (`< 1e-12`).
  - `V4-S02.P097.T03.C02`: `heavy_hex_133_fractional` and `heavy_hex_156_fractional` compile legally.
  - `V4-S02.P097.T03.C03`: Fractional QAOA/Ising beats `CZ`-only baseline in 2Q entangler count.
  - `V4-S02.P097.T03.C04`: Honest comparison vs. Qiskit `2.6.2` O2/O3 recorded.

### `V4-S02.P097.T04` — Update `README.md`, `S02_tasks.md` & `docs/project-state/progress.md`
- **Prerequisites**: `V4-S02.P097.T03`.
- **Target Files / Crates**: `README.md`, `docs/roadmap/v4/S02_tasks.md`, `docs/project-state/progress.md`.
- **API / Invariant Contract**: Document `v0.6.5` (`Stage V4-S02`) capabilities, exact Heron `133q`/`156q` stats, `v0.6.5` benchmark tables, and empirical verification evidence only after command verification.
- **Tier 1 Command**: `git diff --stat`
- **Rollback / Fallback**: Revise docs if Tier 2 reveals any discrepancy.
- **Verifiable Checks**:
  - `V4-S02.P097.T04.C01`: `README.md` matches measured `v0.6.5` benchmark JSON verbatim.
  - `V4-S02.P097.T04.C02`: `docs/project-state/progress.md` updated with verified Tier 2 evidence.
  - `V4-S02.P097.T04.C03`: `docs/roadmap/v4/S02_tasks.md` records completed phase commits.
  - `V4-S02.P097.T04.C04`: Honest trade-offs and limitations stated explicitly.

### `V4-S02.P097.T05` — Run Full Tier 2 Milestone Release Gate
- **Prerequisites**: `V4-S02.P097.T02`–`T04`.
- **Target Files / Crates**: Entire repository + `crates/qcc-python/` + `tools/independent_oracle/`.
- **API / Invariant Contract**: Pass full `cargo fmt --check`, `cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init`, `cargo check --offline --no-default-features`, full `cargo test --offline`, `cargo doc --no-deps`, `qcc-python` `pytest`, `ci_check.py --stage core`, and `ci_check.py --stage campaign`.
- **Tier 1 Command**: `cargo fmt --check && cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init && cargo test --offline`
- **Rollback / Fallback**: Stop and fix any Tier 2 failure before tagging `v0.6.5`.
- **Verifiable Checks**:
  - `V4-S02.P097.T05.C01`: All Rust test binaries pass (`0` failed).
  - `V4-S02.P097.T05.C02`: `cargo doc --no-deps` builds with zero warnings.
  - `V4-S02.P097.T05.C03`: `qcc-python` `pytest` and both `ci_check.py` stages pass.
  - `V4-S02.P097.T05.C04`: Zero `unsafe` in `src/`.

### `V4-S02.P097.T06` — Commit Stage Closeout & Create Local Annotated Tag `v0.6.5`
- **Prerequisites**: `V4-S02.P097.T05` passed.
- **Target Files / Crates**: Git metadata (local only; no push unless explicitly authorized).
- **API / Invariant Contract**: Commit verified `v0.6.5` changes on `main`, create local annotated tag `v0.6.5`, confirm clean `git status`, and report summary for owner review before any `git push`.
- **Tier 1 Command**: `git status -s && git show v0.6.5 --no-patch`
- **Rollback / Fallback**: Do not tag if working tree is dirty or any Tier 2 check failed.
- **Verifiable Checks**:
  - `V4-S02.P097.T06.C01`: Working tree clean with zero untracked scratch files.
  - `V4-S02.P097.T06.C02`: Annotated tag `v0.6.5` points to verified release commit.
  - `V4-S02.P097.T06.C03`: Commit message and tag annotation summarize `V4-S02`.
  - `V4-S02.P097.T06.C04`: No unrequested `git push` executed.
