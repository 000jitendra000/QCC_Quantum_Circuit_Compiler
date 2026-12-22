# QCC Engineering Roadmap v4.0 (`v0.6.0` → `v1.0.0`)

**Master Architecture Specification & Multi-Stage Continuation Plan**  
**Starting Baseline**: Local `v0.5.1` (Commit `16033c2`, `qcc 0.5.1` + `qcc-py 0.5.1`)  
**Status**: **COMPLETE (`v1.0.0`, Stages `V4-S01`–`V4-S10`, Phases `86–145`, 2026-12-22)**  
**Scope**: Stages `V4-S01` through `V4-S10` · Phases `86` through `145` (60 Phases)  
**Methodology**: Four-Level Just-In-Time (JIT) Task Expansion (`V4-S{XX}.P{YYY}.T{ZZ}.C{WW}`) & Two-Tier Verification

---

## Executive Thesis & Governance Rules

QCC v4.0 evolves the verified `v0.5.1` static compiler baseline (sub-second 127-qubit Heavy-Hex compilation, pure-Rust $U(4)$ KAK + compact `RzSx` synthesis, isolated PyO3 + Qiskit 2.6 plugin, and 1,080-circuit independent oracle) into a production-hardened quantum compilation stack spanning parallel multi-core compilation, hardware-native fractional gates, calibration/fidelity/crosstalk-aware routing, non-local algebraic optimization, dynamic CFG + causal-cone MCMR qubit reuse, modular multi-core & neutral-atom abstractions, C ABI / MLIR / QIR 2.0 interoperability, isolated fault-tolerant compilation (`FTQC` / `qLDPC`), continuous differential/metamorphic fuzzing, and cross-platform `v1.0.0` packaging (`abi3` wheels + `wasm32`).

### Non-Negotiable Governance & Safety Rules
1. **Preserved `v0.5.1` Baseline**: Phases 1–85 (`Milestones M1–M10`, `M12`; `M11` skipped) and `WP5–WP14` (`v0.3.0` → `v0.5.1`) are complete and locked. Roadmap v4.0 extends them cleanly without greenfield rewrites of `QccIR`, OpenQASM 3, KAK, or SABRE.
2. **Pure Safe Rust Core**: Root `qcc` (`src/`) MUST remain 100% pure safe Rust (`#![forbid(unsafe_code)]`), with zero Python, PyO3, Qiskit, or LLVM/C dependencies. Parallelism (`rayon`) enters root `qcc` strictly behind feature flag `parallel` (default enabled for native builds, disabled cleanly for `wasm32`).
3. **Isolated FFI / Research Crates**: Python bindings live exclusively in [`crates/qcc-python/`](../../crates/qcc-python/), C ABI in future `crates/qcc-capi/`, early-FTQC/qLDPC in `crates/qcc-ftqc/`, WebAssembly playground bindings in `crates/qcc-wasm/`, and verification/fuzzing scripts in [`tools/independent_oracle/`](../../tools/independent_oracle/) & `tests/fuzz/`.
4. **Two-Tier Verification Policy**:
   - **Tier 1 — Fast Iteration Gate** (default for every intermediate phase & atomic task): `cargo fmt --check`, `cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init`, and targeted `cargo test --offline` module suites (~30–60s; plus `pytest` only when `crates/qcc-python/` changes).
   - **Tier 2 — Full Milestone / Release Gate** (once per Stage release `v0.6.0` .. `v1.0.0`): full 42+ binary `cargo test --offline`, `RUSTDOCFLAGS="-D warnings" cargo doc --offline --no-deps`, PyO3 `maturin` + `pytest`, `ci_check.py --stage core`, and `ci_check.py --stage campaign`.
5. **Sequential Execution & Stage Gate Lock**: Execute one atomic unit at a time. Never expand Stage `V4-S{XX+1}` into atomic tasks until Stage `V4-S{XX}` passes its Tier 2 Release Gate.
6. **Honest Semantic Boundaries**: `"Topology-valid"` means target-legal and direction-compatible—never globally optimal. Analytical fidelity ($F_{\text{est}}$) is never represented as density-matrix noise simulation. Behavioral TVD equivalence for dynamic/MCMR/QIR circuits is kept strictly distinct from static $2^n$ unitary equivalence.

---

## Preserved & Live `v0.5.1` Baseline Snapshot

### Verified Metrics (`v0.5.1`, Commit `16033c2`)
- **Test & Oracle Coverage**: `1,647 / 1,647` Rust tests (`42` test summaries), `7 / 7` `crates/qcc-python` pytest tests, `1,080 / 1,080` independent oracle corpus cases (`836` exhaustive, `244` sampled, max error `2.29e-15`), and `40 / 40` fault injections detected.
- **Phase 70 Matched-Basis (`18` workloads × `5` trials, `{rz, sx, cx}`)**:
  - `QCC B=1` (`KAK OFF`): `330 CX`, depth `565`, `2.57 ms` median pure Rust (`3.24 ms` Python), `5.12x` / `4.07x` faster than Qiskit `2.6.2` O2 (`13.16 ms`), `18/18` PASS (`5.01e-16`).
  - `QCC B=1` (`KAK ON`, Default): **`293 CX`**, depth **`601`** (down from `774` in `v0.5.0`), **`2.64 ms`** med Rust / **`3.25 ms`** med Python (`4.98x` / `4.05x` faster), W/T/L `0/10/8`, `18/18` PASS (`9.23e-16`).
  - `QCC B=4` (`KAK ON`, Opt-In): **`278 CX`**, depth **`575`**, `4.92 ms` med Rust / `5.54 ms` Python (`2.68x` / `2.38x` faster), W/T/L `0/12/6`, `18/18` PASS (`6.41e-16`).
- **Heavy-Hex `27q` / `65q` / `127q` In-Process (`3` trials, `KAK ON`, `B=1`)**:
  - `heavy_hex_27` (`200` in CX): `1,451 CX`, depth `592`, `37.7 ms` Rust / `51.0 ms` Python (vs. Qiskit O2 `1,386 CX` / `523` / `52.7 ms`).
  - `heavy_hex_65` (`500` in CX): `6,409 CX`, depth `1,298`, `211.2 ms` Rust / `258.9 ms` Python (vs. Qiskit O2 `6,379 CX` / `1,246` / `160.8 ms`).
  - `heavy_hex_127` (`1,000` in CX): `20,004 CX`, depth `3,237`, `802.9 ms` Rust / `902.3 ms` Python (vs. Qiskit O2 `19,634 CX` / `2,480` / `633.4 ms`).

### Live Codebase Interfaces Audited at `v0.5.1`
- **Routing Architecture**:
  - Candidate orchestration lives in [`src/routing/search/runner.rs`](../../src/routing/search/runner.rs) (`MultiCandidateSearchRunner`, `MultiCandidateExecutionReport`, `CandidateValidationRecord`, `CheckStatus`, `CandidateExecutionStatus`, `CandidateSelection`), paired with [`config.rs`](../../src/routing/search/config.rs) (`MultiCandidateRoutingConfig`), [`objective.rs`](../../src/routing/search/objective.rs) (`ObjectiveMetric`, `RoutingObjective`), and [`ranking.rs`](../../src/routing/search/ranking.rs) (`RankingEngine`).
  - Dense placement lives in [`src/routing/placement/weighted.rs`](../../src/routing/placement/weighted.rs) (`WeightedPlacer::place`, `place_with_anchor_dense`, `PlacementScratch`) and [`src/routing/placement/mod.rs`](../../src/routing/placement/mod.rs) (`place_circuit_with_distances`, `PlacementStrategy`).
  - Flat-array SABRE execution lives in [`src/routing/sabre/fast.rs`](../../src/routing/sabre/fast.rs) (`FastTargetCache`, `FastIndexedCircuit::from_circuit`, `fast_route_single_pass`, `materialize_routed_circuit`) invoked from [`src/routing/sabre/bidirectional.rs`](../../src/routing/sabre/bidirectional.rs) (`SabreBidirectionalRouter::route_circuit`, `SabreRouterConfig`, `SabreRouterReport`).
- **Hardware Target Model & Parameter Domains**:
  - [`src/target/model.rs`](../../src/target/model.rs) (`Target`) already exposes optional `calibration: Option<TargetCalibration>`, `provenance: Option<Provenance>`, `timing: Option<TimingModel>`, and `resources: Option<ResourceModel>`.
  - [`src/target/calibration.rs`](../../src/target/calibration.rs) defines `QubitCalibration` (`t1`, `t2`, `readout_error`, `readout_duration`, `frequency`, `provenance`) and `TupleCalibration` (`duration`, `error_estimate`, `provenance`); Stage `V4-S03` (`ADR-0010`) adds `MetricValue` provenance tagging and edge ZZ-crosstalk maps.
  - [`src/gate_signature.rs`](../../src/gate_signature.rs) currently defines `ParameterDomain::{Angle4Pi, Angle2Pi, UnconstrainedReal}`; Stage `V4-S02` (`ADR-0009`) extends this with bounded interval domains such as `(0, pi/2]` for fractional `RZZ(theta)`.
- **PyO3 Marshaling Hotspots ([`crates/qcc-python/`](../../crates/qcc-python/))**:
  - Currently `compile_circuit` crosses FFI using `ops: Vec<(String, Vec<usize>, Vec<f64>)>` on entry and returns `physical_ops: Vec<(String, Vec<usize>, Vec<f64>)>`, while `qiskit_plugin.py` creates a Python tuple per gate (`_dag_to_qcc_ops`) and calls `_instantiate_qiskit_op` per gate (`_qcc_result_to_dag`), holding the GIL during `CompilerPipeline::compile`. At `127q`, this wrapper adds `~99 ms` (`902.3 ms` Python vs `802.9 ms` Rust). Phase 90 replaces tuple lists with flat numeric buffers + GIL release (`py.detach` / `allow_threads`).
- **Dependency & Offline Cache Audit**:
  - `rayon 1.12.0` (`rayon-core 1.13.0`) is present in the local Cargo registry cache (`~/.cargo/registry/cache`).
  - `criterion` and `dhat` are not yet in `Cargo.toml`, `Cargo.lock`, or local Cargo cache (requiring a one-time online fetch when initiating Phase 86, or fallback custom timing if offline).

---

## Core Invariants & Planned v4.0 ADR Registry

All Sections 1–4 invariants from [`.agents/rules/qcc-project-invariants.md`](../../.agents/rules/qcc-project-invariants.md) remain non-negotiable across v4.0:
1. **Little-Endian & Execution Order**: $q_0$ = LSB; column vectors act via left multiplication ($B \cdot A$); `CX(ctrl, targ)` has operand `0` = control, `1` = target.
2. **Global Phase & Equivalence**: $U_{\text{circuit}} = e^{i\phi} U_{\text{ops}}$ preserved across KAK, fractional synthesis, phase-polynomials, ZX, and 1Q fusion; static equivalence fits one common phase across all test states.
3. **QccIR & Hazards**: Stable QCC-owned `OperationId`; classical RAW/WAR/WAW hazards tracked via `WireAccessState`; transactional rewrites via `CircuitTransaction::replace_sequences_batch`. Never call QccIR "Microsoft QIR".
4. **ADR-0001 Clean Ancillas & Explicit Unknown**: Unused physical qubits start and end in $|0\rangle$ (verified on full $2^n$ state where simulated); missing hardware timing/calibration/crosstalk stays `None` (`Unknown`), never coerced to `0.0`.
5. **Simulator $\mathcal{O}(2^n)$ Kernels**: In-place `Complex64` kernels; memory check (`16 * 2^n` bytes) before allocation.

### ADR Registry (Preserved `0001–0008` + Planned `0009–0015`)
| ADR ID | Title & Scope | Stage | Status |
|---|---|---|---|
| `ADR-0001`–`0006` | Clean ancillas, QASM3 parser boundary, independent oracle/manifest, QASM3 register adapter, optimizer priority, logical SWAP elision | Baseline | **Accepted (`v0.1`–`v0.3`)** |
| `ADR-0007` | Pure-Rust post-routing KAK $U(4)$ resynthesis + compact `RzSx` | `WP6–WP14` | **Accepted (`v0.4.0` / `v0.5.1`)** |
| `ADR-0008` | Isolated PyO3 FFI (`crates/qcc-python/`) & Qiskit 2.6 `PassManagerStagePlugin` | `WP7b` | **Accepted (`v0.4.0`)** |
| `ADR-0009` | Hardware-native fractional KAK synthesis (`CZ` + bounded `RZZ(theta)` in `(0, pi/2]` + `RX(theta)`) | `V4-S02` (P92) | Planned |
| `ADR-0010` | Calibration/fidelity/crosstalk contracts, analytical $F_{\text{est}}$, `BoxOp` regions & idle `DD-4` | `V4-S03` (P98) | Planned |
| `ADR-0011` | Non-local algebraic optimization: Phase Polynomials, Pauli Networks & Cost-Gated Bounded ZX | `V4-S04` (P104) | Planned |
| `ADR-0012` | Dynamic `ProgramCfg` over basic-block DAGs, layout reconciliation & causal-cone MCMR reuse | `V4-S05` (P110) | Planned |
| `ADR-0013` | Modular multi-core routing (`HQA`/`FGP-rOEE` + link timing) & zoned neutral-atom hooks | `V4-S06` (P116) | Planned |
| `ADR-0014` | Isolated C ABI (`crates/qcc-capi/`), MLIR dual-dialect export & QIR 2.0 lowering | `V4-S07` (P122) | Planned |
| `ADR-0015` | Isolated FTQC crate (`crates/qcc-ftqc/`), Lattice Surgery VDP & quarantined `experimental-qldpc` | `V4-S08` (P128) | Planned |

---

## Master 10-Stage, 60-Phase Overview (`Phases 86–145`)

| Stage | Target | Phases | Core Capability & Engineering Focus | Tier 2 Stage Exit Gate |
|---|---|---:|---|---|
| **`V4-S01`** | `v0.6.0` | **86–91** | **Criterion Benchmarks, Parallel Rayon SABRE & `WeightedPlacer`, `VF2Layout`/`VF2PostLayout`, Post-KAK Candidate Scoring (`--score-after-kak`), & Batched GIL-Released PyO3 FFI** | `heavy_hex_127 < 600 ms` Rust / `< 700 ms` Py; deterministic parallel output (`--threads 1 == N`); `0`-SWAP VF2 fast paths; full Tier 2 pass |
| **`V4-S02`** | `v0.6.5` | **92–97** | **Hardware-Native Fractional KAK (`CZ` + Bounded `RZZ(theta)` for `0 < theta <= pi/2` + `RX(theta)`) & IBM Heron `133q`/`156q` Presets** (`ADR-0009`) | 1-entangler QAOA/Ising blocks; strict `(0, pi/2]` validation; `< 1e-12` Qiskit fractional oracle |
| **`V4-S03`** | `v0.7.0` | **98–103** | **Calibration, Log-Infidelity Dijkstra, Crosstalk Routing (`max-fidelity`), Qiskit `BackendV2` Ingestion, `BoxOp` Timing & Idle `DD-4` Decoupling** (`ADR-0010`) | Verified $F_{\text{est}}$ gain on noisy `27q`–`127q`; strict `None` propagation; DD equivalence `< 1e-12` |
| **`V4-S04`** | `v0.7.5` | **104–109** | **Non-Local Optimization (`O3`): Phase Polynomials (`GraySynth`/`PMH`), Pauli Networks & Cost-Gated Bounded ZX-Calculus** (`ADR-0011`) | Closes Phase 70 CX gap ($\le 261$ target) with 0 corpus regressions |
| **`V4-S05`** | `v0.8.0` | **110–115** | **Dynamic Circuits (`ProgramCfg`), OpenQASM 3 `if`/`else`/Loops, Causal-Cone MCMR Active Qubit Reuse & Trajectory/TVD Oracle** (`ADR-0012`) | Dynamic QFT/IQPE/teleportation reconciled & TVD-verified; strict cycle/disjointness guards |
| **`V4-S06`** | `v0.8.5` | **116–121** | **Multi-Core Modular Routing (`HQA`/`FGP-rOEE` + Link Timing) & Zoned Neutral-Atom Architecture Hooks** (`ADR-0013`) | Conflict-free inter-core link schedules & AOD non-crossing shuttling planner |
| **`V4-S07`** | `v0.9.0` | **122–127** | **Isolated C ABI (`crates/qcc-capi/`, `cbindgen`), Dual-Dialect MLIR Bridge & QIR 2.0 Lowering + `qir-runner` Check** (`ADR-0014`) | Clean ASan/UBSan C99 harness; QIR 2.0 Base/Adaptive gate & TVD parity |
| **`V4-S08`** | `v0.9.5` | **128–133** | **Isolated `crates/qcc-ftqc/`: `Clifford+T`, Rust Solovay-Kitaev, Clean/Dirty-Ancilla MCX, 2D Lattice Surgery VDP & Quarantined `experimental-qldpc`** (`ADR-0015`) | Verified Steane/surface VDP schedules; Solovay-Kitaev `< eps`; core 100% isolated |
| **`V4-S09`** | `v0.9.8` | **134–139** | **Continuous Fuzzing (`QDiff`, `MorphQ`, `KQFuzz` + Minimizer), Flamegraph/DHAT/PGO Tuning & `Benchpress`/`MQT Bench` Evaluation** | $\ge 10,000$ fuzz runs with 0 panics/miscompilations; bounded reproducible Benchpress/MQT JSON reports |
| **`V4-S10`** | `v1.0.0` | **140–145** | **Multi-OS `abi3` Wheels, PyPI Trusted Publishing, `wasm32-unknown-unknown` Core + Browser Playground & `v1.0.0` Audit** | Clean-room Linux/macOS/Windows wheel installs; `wasm32` builds cleanly; SemVer `v1.0.0` release gate |

---

## Stage Specifications (`V4-S01` – `V4-S10`)

### Stage `V4-S01` (`v0.6.0`): Parallel SABRE, `VF2Layout`, Post-KAK Candidate Scoring & Zero-Copy FFI
- **Phase 86 — Criterion Microbenchmarks & Allocation Profiling Baseline**: Create Criterion harnesses in `benches/` for `WeightedPlacer` (`27q`/`65q`/`127q`), `FastTargetCache` + `fast_route_single_pass`, `KakResynthesisPass`, `OneQubitFusionPass`, and OpenQASM 3 parsing; record repeatable baseline p50/p95 curves in `docs/benchmarks/v4_s01_baseline.md`. *(Requires `criterion` online fetch/cache before offline execution.)*
- **Phase 87 — Threshold-Gated Rayon Parallelism in `WeightedPlacer` & Multi-Candidate SABRE**: Add `rayon = "1.12"` behind default-on `parallel` feature in `Cargo.toml`; parallelize independent `WeightedPlacer` anchor evaluations (`Place` in `src/routing/placement/weighted.rs`) and multi-candidate SABRE search (`MultiCandidateSearchRunner` in `src/routing/search/runner.rs`) strictly above measured crossover thresholds (e.g. `physical_qubits >= 20` or `candidates >= 2 && ops >= 64`), preserving exact deterministic reduction order (`--threads 1` $\equiv$ `--threads N`).
- **Phase 88 — Deterministic `VF2Layout` & `VF2PostLayout` Subgraph Isomorphism Placement**: Add pure-Rust bounded VF2 solver (`src/routing/placement/vf2.rs`, `vf2_post.rs`) finding 0-SWAP exact embeddings when the 2Q interaction graph embeds into the target coupling graph, plus post-routing `VF2PostLayout` remapping (`call_limit` bounded) integrated into `SabreBidirectionalRouter` / `CompilerPipeline`.
- **Phase 89 — Post-Routing Resynthesis-Aware Candidate Scoring (`--score-after-kak`)**: Add `score_after_kak: bool` option to `MultiCandidateRoutingConfig` & CLI, running batched Stage 4.5 KAK consolidation + compact 1Q fusion on top-$K$ (`<= 4`) candidates before `RankingEngine::evaluate_and_rank` compares `post_kak_2q_count`, `post_kak_depth`, and `total_1q_gates`.
- **Phase 90 — Zero-Copy Batched PyO3 FFI & GIL-Released Execution**: Refactor `crates/qcc-python/` to exchange flat arrays (`op_codes`, `q0`, `q1`, `param_offsets`, `params`) + `py.detach` (releasing GIL during Rust compilation) alongside fast Qiskit singleton gate lookup (`rz`/`sx`/`cx`/`cz`/`rzz`) while keeping existing `compile_circuit` signature backwards-compatible.
- **Phase 91 — Stage `V4-S01` Integration, Uncontended Benchmarks & `v0.6.0` Release Gate**: Bump versions to `0.6.0`, run uncontended Phase 70 + Heavy-Hex benchmarks, pass full Tier 2 Release Gate, update docs, and tag `v0.6.0`.
- **Atomic Backlog Reference**: Expanded into 36 atomic tasks & 144 checks in [`docs/roadmap/v4/S01_tasks.md`](./v4/S01_tasks.md).

### Stage `V4-S02` (`v0.6.5`): Hardware-Native Fractional KAK (`CZ` + Bounded `RZZ(theta)` + `RX(theta)`) & Heron Presets
- **Phase 92**: Author `ADR-0009` defining $RZZ(\theta) = \exp(-i\frac{\theta}{2} Z\otimes Z)$ for $\theta \in (0, \pi/2]$; extend `ParameterDomain` with bounded closed/half-open numeric intervals; add `heavy_hex_133` & `heavy_hex_156` (Heron-class `{rz, sx, x, cz}` + optional fractional `rzz`, `rx`) with explicit `None` calibration fields.
- **Phase 93**: Implement pure-Rust `CZ`-native KAK lowering (`0/1/2/3-CZ`) exploiting `CZ` symmetry without `CX -> H-CZ-H` translation bloat.
- **Phase 94**: Implement fractional `RZZ(theta)` Weyl-chamber synthesis (1-entangler `0 < theta <= pi/2`, $(X\otimes I)RZZ(\theta)(X\otimes I) = RZZ(-\theta)$ folding, and 2-entangler planar Weyl lowering) strictly within domain `(0, pi/2]`.
- **Phase 95**: Add compact `SingleQubitBasis::RzSxRx` (1-gate arbitrary `rx(theta)`, `<= 3` gates arbitrary $U(2)$) and Stage 4.5 native fusion support.
- **Phase 96**: Extend `tools/independent_oracle/` with QAOA MaxCut, 1D/2D Ising Trotter, and out-of-domain fault-injection tests against Qiskit `2.6.2`.
- **Phase 97**: Matched-basis Heron benchmarks vs. Qiskit O2/O3, full Tier 2 Release Gate, and tag `v0.6.5`.

### Stage `V4-S03` (`v0.7.0`): Calibration, Fidelity & Crosstalk Routing + `BoxOp` + Idle `DD-4`
- **Phase 98**: Author `ADR-0010` specifying `MetricValue<f64>` (`Measured`/`Estimated`/`Unknown=None`), `zz_crosstalk_hz` sparse coupling penalties, and structured QccIR `BoxAnnotation` (stretch/fixed duration regions enforced in `PartialEq` & optimizer barriers).
- **Phase 99**: Implement all-pairs log-infidelity Dijkstra distance matrix $w(u, v) = -3\ln(1 - \epsilon_{2q}(u,v))$ and deterministic `AnalyticalFidelityEstimator` returning `Option<f64>` (`None` when uncalibrated).
- **Phase 100**: Add calibration/crosstalk-aware `WeightedPlacer`, `VF2PostLayout`, `fast.rs`, and `SabreHeuristic` parity for `--routing-objective max-fidelity` (failing closed if required calibration fields are `None`).
- **Phase 101**: Ingest real/fake Qiskit `BackendV2.target` snapshots directly in `crates/qcc-python/` (`target_bridge.py`) with exact second-to-ns unit conversion and faulty-qubit exclusion.
- **Phase 102**: Implement scheduled idle-window Dynamical Decoupling (`XX` / `XY4` / `DD-4` lowered to native `{rz, sx, x}`) respecting `BoxOp` regions and `< 1e-12` unitary equivalence.
- **Phase 103**: Benchmark calibrated `27q`–`133q` targets, run Tier 2 Release Gate, and tag `v0.7.0`.

### Stage `V4-S04` (`v0.7.5`): Non-Local Optimization (`Phase Polynomials`, `Pauli Networks`, `Cost-Gated ZX`)
- **Phase 104**: Author `ADR-0011` & extract maximal convex `{CNOT, RZ, X, Z, S, T}` subcircuits without crossing barriers/measurements/resets/`BoxOp` or violating DAG acyclicity.
- **Phase 105**: Implement `GraySynth` phase-polynomial + Patel–Markov–Hayes (`PMH`) linear reversible CNOT synthesis, gated strictly on non-increasing CNOT count.
- **Phase 106**: Implement Pauli-gadget (`exp(-i (theta/2) P)`) commutation, diagonal/Clifford push-through, and depth-minimizing balanced tree resynthesis.
- **Phase 107**: Implement gFlow-preserving bounded local ZX-calculus rewriting (`ZX` spider fusion, identity removal, color change, pi-copy, local complementation, pivoting) behind a hard post-extraction 2Q/T-count cost gate.
- **Phase 108**: Wire `OptimizationLevel::O3` orchestrating `PhasePolynomialPass`, `PauliNetworkPass`, bounded `ZxOptPass`, and Stage 4.5 KAK; evaluate closing remaining Phase 70 CX gap ($\le 261$).
- **Phase 109**: Full Tier 2 Release Gate + 1,080-corpus validation on `O2` and `O3`; tag `v0.7.5`.

### Stage `V4-S05` (`v0.8.0`): Dynamic Circuits (`ProgramCfg`), Control Flow, MCMR Qubit Reuse & TVD Oracle
- **Phase 110**: Author `ADR-0012` defining `ProgramCfg` (`entry`, `blocks: BTreeMap<BlockId, BasicBlock>`, `Terminator::{Return, Jump, Branch, BoundedLoop}`) cleanly above existing basic-block `CircuitGraph` DAGs without disturbing static-circuit latency.
- **Phase 111**: Extend OpenQASM 3 lexer/AST/parser/semantic/emitter for `if (c[i] == 1) { ... } else { ... }`, bounded static `for` loops, and mid-circuit measure/reset.
- **Phase 112**: Route `ProgramCfg` across branch boundaries with token-swapping layout reconciliation at every merge/loop-back edge.
- **Phase 113**: Implement opt-in Causal-Cone Mid-Circuit Measurement & Reset (`MCMR`) active qubit reuse enforcing strict `(1)` disjoint execution and `(2)` DAG acyclicity, plus dual-circuit time-reversal option.
- **Phase 114**: Add seeded trajectory simulator + exact tiny-circuit branch-tree enumerator + independent Qiskit Aer `1 - TVD` behavioral oracle & dynamic fault injections.
- **Phase 115**: Dynamic benchmarks (`QFT`, `IQPE`, `teleportation`, MCMR QAOA), Tier 2 Release Gate, and tag `v0.8.0`.

### Stage `V4-S06` (`v0.8.5`): Multi-Core Modular Routing & Zoned Neutral-Atom Hooks
- **Phase 116**: Author `ADR-0013` adding optional `ModularTopology` (compute vs. communication qubits, EPR/telegate/teledata link capacities) and `ZonedArchitecture` (`Target`) leaving monolithic targets untouched.
- **Phase 117**: Implement Hungarian Qubit Assignment (`HQA`, pure-Rust `O(k^3)` Kuhn–Munkres fixed-point solver) & Latency-Aware HQA slice partitioning.
- **Phase 118**: Implement `FGP-rOEE` lookahead partitioning + intra-core `FastTargetCache`/SABRE co-routing with layout-aware `< 1e-12` equivalence on small modular chips.
- **Phase 119**: Extend resource-constrained scheduler & validator for explicit EPR link contention and missing-duration `None` refusal.
- **Phase 120**: Add `ReconfigurableMapper` / `AtomShuttlingPlanner` reference traits with AOD non-crossing row/column validator for zoned neutral-atom arrays.
- **Phase 121**: Multi-core `2/4/8`-core benchmarks, Tier 2 Release Gate, and tag `v0.8.5`.

### Stage `V4-S07` (`v0.9.0`): Isolated C ABI (`crates/qcc-capi/`), MLIR Dual-Dialect & QIR 2.0 Lowering
- **Phase 122**: Author `ADR-0014` & create `crates/qcc-capi/` (`cdylib` + `staticlib`) with opaque handles (`qcc_circuit_t`, `qcc_target_t`, `qcc_layout_t`), `catch_unwind` FFI guards, `cbindgen` `include/qcc.h`, and clean ASan/UBSan C99 test suite.
- **Phase 123**: Implement pure-Rust deterministic textual MLIR export (`src/backend/mlir/`) supporting both imperative resource-reference (`!qcc.qubit`) and SSA value-semantic (`!qcc.val_qubit` with no-cloning dominance verification) dialects.
- **Phase 124**: Implement pure-Rust QIR 2.0 textual LLVM IR (`.ll`) emitter (`src/backend/qir/`) with opaque `ptr` pointers supporting Base & Adaptive Profiles.
- **Phase 125**: Add optional dev/CI QIR oracle (`tools/independent_oracle/qir_verify.py` + `qir-runner`) checking gate-count parity and `1 - TVD` equivalence with explicit endianness normalization.
- **Phase 126**: C ABI vs. Python/Rust latency benchmark & `examples/c_api/` CMake build.
- **Phase 127**: Full multi-crate Tier 2 Release Gate (`Rust + C ASan + Python + QIR`) and tag `v0.9.0`.

### Stage `V4-S08` (`v0.9.5`): Isolated FTQC (`crates/qcc-ftqc/`), Lattice Surgery & Quarantined qLDPC
- **Phase 128**: Author `ADR-0015` & create `crates/qcc-ftqc/` depending on `qcc` (never reverse); implement exact `T`-count, `T`-depth, magic-state demand, and logical error budget estimation.
- **Phase 129**: Implement pure-Rust `SolovayKitaevDecomposition` (+ Clifford+T exact dihedral/`pi/4` fast paths) converging within operator-norm `epsilon`.
- **Phase 130**: Implement `kg24`-style linear-depth/T-count multi-controlled $X$ (`MCX`) synthesis supporting `0`, `1`-clean, `1`-dirty, `2`-clean/`2`-dirty, and $V$-chain modes with verified ADR-0001 ancilla uncomputation.
- **Phase 131**: Implement 2D Lattice Surgery compiler: surface/color patch tiling, Pauli-Based Computation (`PBC`), and Vertex-Disjoint Path (`VDP`) Dijkstra routing per syndrome-cycle layer + movable logical qubit patch option.
- **Phase 132**: Add quarantined `crates/qcc-ftqc/src/experimental_qldpc/` behind feature flag `experimental-qldpc` (CSS orthogonality $H_X H_Z^T = 0$, PCS / lifted surgery accounting, strictly isolated from `v1.0.0` stability guarantees).
- **Phase 133**: FTQC Tier 2 Release Gate + `cargo tree` root isolation verification; tag `v0.9.5`.

### Stage `V4-S09` (`v0.9.8`): Differential/Metamorphic Fuzzing, PGO & Benchpress/MQT Bench
- **Phase 134**: Build `tests/fuzz/qdiff_runner.py` (differential QCC `O0–O3` & Qiskit `2.6.2` runner) with automated OpenQASM 3 delta-debugging shrinker writing minimal regression `.qasm` files.
- **Phase 135**: Build `tests/fuzz/morphq_mutator.py` implementing all 10 metamorphic equivalence relations (covering `>16q` circuits) + CI 200-iteration smoke gate.
- **Phase 136**: Build `tests/fuzz/dynamic_fuzzer.py` (`KQFuzz` style dynamic CFG + MCMR + QIR 2.0) and harden Rust `cargo-fuzz` targets (`fuzz_parser`, KAK 4x4, C API FFI); run $\ge 10,000$ combined iterations with zero panics or silent miscompilations.
- **Phase 137**: Run deep `cargo flamegraph` + `dhat` profiling on `127q`/`156q`, fix top 3 hotspots, build PGO `qcc-py` wheels (`maturin build --pgo`), and document HPC `-C target-cpu=native` flags.
- **Phase 138**: Execute RAM-bounded `Benchpress` (`--timeout-skip-list=3600`, `< 16 GB` host safe subsets) & `MQT Bench` (all 4 abstraction levels) against Qiskit `2.6.2`, exporting reproducible JSON + honest win/loss tables.
- **Phase 139**: Pre-`1.0.0` triage & full Tier 2 Release Gate; tag `v0.9.8`.

### Stage `V4-S10` (`v1.0.0`): Multi-OS `abi3` Wheels, Trusted Publishing, `wasm32` Playground & `v1.0.0`
- **Phase 140**: Configure `abi3-py310` wheels in `crates/qcc-python/` and `.github/workflows/wheels.yml` across Linux `manylinux`, macOS `x86_64`+`arm64`, and Windows `x64` with clean-room blank-`venv` smoke tests (zero Rust installed).
- **Phase 141**: Configure OIDC PyPI Trusted Publishing, audit `cargo package --list` & `cargo publish --dry-run` on `qcc` and `qcc-ftqc`, and verify minimal feature flags (`default`, `parallel`, `--no-default-features`).
- **Phase 142**: Ensure root `qcc` compiles cleanly on `wasm32-unknown-unknown --no-default-features`, create `crates/qcc-wasm/` (`wasm-bindgen`), and build lightweight static browser playground in `web/playground/`.
- **Phase 143**: Public API freeze, `docs/SEMVER_POLICY.md`, rustdoc doctest coverage across all public entrypoints, and complete documentation audit.
- **Phase 144**: Clean-checkout end-to-end `v1.0.0` acceptance rehearsal across every crate, C ASan, PyPI clean-venv, WASM, fuzz, and oracle gate.
- **Phase 145**: Align versions to `1.0.0`, publish `v1.0.0` release notes/benchmarks, create local annotated tag `v1.0.0` (awaiting explicit push authorization), and close Roadmap v4.0.

---

## Four-Level JIT Task Expansion Contract

Only the immediately active stage is expanded into atomic tasks under `docs/roadmap/v4/S{XX}_tasks.md`:
1. **Stage** (`V4-S01`..`V4-S10`): Major architectural milestone gated once by Tier 2 verification.
2. **Phase** (`P086`..`P145`): Cohesive feature deliverable with local checkpoint commit.
3. **Atomic Task** (`V4-S{XX}.P{YYY}.T{ZZ}`, 6 per phase → 36 per stage → 360 across v4.0): Single PR-sized implementation unit declaring:
   - Exact ID & prerequisites
   - Target files / crates (anchored to audited repo layout)
   - Explicit API signature & invariants
   - One runnable Tier 1 verification command
   - Explicit rollback / fallback trigger
4. **Verifiable Check** (`V4-S{XX}.P{YYY}.T{ZZ}.C{WW}`, 4 per task → 144 per stage → 1,440 across v4.0): Concrete unit assertion, property check, clippy rule, or benchmark metric.

**Active Expanded Stage**: [`docs/roadmap/v4/S01_tasks.md`](./v4/S01_tasks.md) (`V4-S01`, Phases `86–91`, `36` Atomic Tasks, `144` Verifiable Checks).
