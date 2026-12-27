# Changelog

All notable changes to QCC (**Quantum Circuit Compiler**) across Roadmap v4.0
(`v0.6.0` through `v1.0.0`), `v1.1.x`, and `v1.5.0` are documented here. Starting at `v1.0.0`, all
stable surfaces follow [Semantic Versioning 2.0.0](https://semver.org/) per
[`docs/SEMVER_POLICY.md`](./docs/SEMVER_POLICY.md).

## [1.5.0] - 2026-12-27

Combined minor release consolidating **Tracks A–D**, the redesigned zero-layout-shift **WASM Playground**, multi-vendor OpenQASM 3 preamble support, and open-source community health files across all **5 aligned workspaces** (`qcc`, `qcc-ftqc`, `qcc-wasm`, `qcc-capi`, `qcc-py`).

### Added
- **Multi-Vendor Targets & Composable 4-Stage Qiskit Plugins (Track B: `2d1f8b0`, `c175378`, `f094f3e`)**:
  - Added hardware targets and KAK basis support for Google Grid (`google_grid_cz`, `google_grid_iswap`), Trapped-Ion All-to-All (`trapped_ion_rxx`, `trapped_ion_rzz`) with `O(N)` routing fast-skip, Neutral-Atom King's Grid (`neutral_atom_kings_grid`), and IBM Falcon/Eagle ECR (`heavy_hex_27_ecr`, `heavy_hex_127_ecr`).
  - Added composable Qiskit `2.x` transpiler stage plugins (`layout`, `routing`, `translation`, `optimization`) with hardened `PropertySet` handling.
- **FTQC Synthesis, `T`-Optimization & Space-Time Estimation (Track C: `70c5e0c`, `b18b499`, `ce59c99`)**:
  - Pure-safe-Rust Ross–Selinger / Gridsynth `Rz(θ)` synthesis (`O(log(1/ε))` `T`-count), opt-in 4-`T` logical-AND Toffoli/CCZ gadgets, and exact `cs`/`csdg`/`csx` lowering in `crates/qcc-ftqc/`.
  - `T`-par phase-polynomial optimizer, zero-ancilla Pauli-`T` merging, and opt-in Hadamard gadgetization.
  - Litinski magic-state factory catalog, joint surface-code space-time estimator, PBC rotation compression, and end-to-end FTQC benchmarks.
- **Dynamic Circuits & QIR 2.0 Adaptive Profile Hardening (Track D: `c41f35a`, `afcdd30`, `95fe8a2`)**:
  - Mid-circuit `measure`/`reset` routing fallback, recursive intra-block `O1`–`O3` optimization, calibration-weighted branch-join layout selection, and bounded OpenQASM 3 `for`-loop unrolling (+ Qiskit `ForLoopOp`).
  - Hardened QIR 2.0 Adaptive Profile emission, CFG dominance verifier, small-circuit (`<= 6q`) dynamic verification in `compile_dynamic()`, and CI Adaptive fixtures.
- **WASM Playground Redesign & Multi-Vendor QASM 3 Preambles (`45aebe3`, `82ff503`, `af297d8`)**:
  - Added `iswap_count`, `rxx_count`, and `ecr_count` to `qcc-wasm` `CompileResponse` (included in `two_q_count`), added the 7 Track B showcase presets to `PRESET_NAMES`, and enabled dynamic `ControlFlow` compilation (`DynamicCapabilities::all_enabled()`) in `compile_qasm_json`.
  - Added exact self-contained OpenQASM 3 preamble definitions for `iswap`, `rxx`, and `ecr` (strict phase, verified against Qiskit `2.6.2`) in `src/backend/openqasm/emitter.rs`.
  - Redesigned `web/playground/` as a zero-CDN, fixed-height scrollable IDE with dark/light theme, multi-vendor target selector, MLIR dialect and QIR 2.0 profile toggles, qubit layout view, and zero button-click layout shifts.
- **Community Health & Ecosystem (`29a71d2`)**:
  - Added `CONTRIBUTING.md`, `SECURITY.md`, `.github/CODEOWNERS`, `.github/PULL_REQUEST_TEMPLATE.md`, `.github/ISSUE_TEMPLATE/{bug_report,feature_request,config}.yml`, and the Qiskit Ecosystem badge in `README.md`.

### Performance
- **Routing & Optimizer Latency Improvements (Track A: `a628468`, `a257632`, `e6483bb`, `0e42b29`)**:
  - Cut `kak_resynthesis` allocations and `O3` loop/phase-polynomial overhead with an `O3` non-regression guard.
  - Added commutation-aware SABRE routing (`Z`/`X` diagonal runs), fixed `B=4+skak` config parity, diversified initial layout trials, scoped `hub_align` to star front layers, kept `CP`/`CRZ`/`RZZ` atomic through routing, and added incremental front-layer scoring for wide commuting layers.

### Compatibility
- All 5 workspaces (`qcc`, `qcc-ftqc`, `qcc-wasm`, `qcc-capi`, `qcc-py`) aligned at **`1.5.0`** under SemVer `1.x`. Zero `unsafe` outside `crates/qcc-capi/src/`, root `qcc` remains 100% pure safe Rust, and `experimental-qldpc` remains quarantined behind its opt-in feature flag.

## [1.1.1] - 2026-12-25

### Changed
- **Optional `qcc-py[qiskit]` extra (`crates/qcc-python/pyproject.toml`)**: Declared `[project.optional-dependencies] qiskit = ["qiskit>=2.0,<3"]` in `qcc-py` package metadata for the registered `qiskit.transpiler.routing` entry point. Core `pip install qcc-py` remains zero-dependency. (`qcc` and `qcc-ftqc` crates remain at `1.1.0` on crates.io.)

## [1.1.0] - 2026-12-24

### Added
- **8 Standard 2Q Gate Lowerings (`aef89cc`)**: Exact zero-global-phase decompositions for `cy`, `cs`, `csdg`, `csx`, `dcx`, `iswap`, `rxx`, and `ryy` across the OpenQASM 3 frontend (`BasisTranslationEngine` / `RuleRegistry`) and `crates/qcc-python/` (`qcc_py`), unblocking `benchpress` Clifford-20 (`cy`) compilation.
- **Automatic Calibration-Aware Compilation (`9e4c786`)**:
  - Added `TargetCalibration::has_non_uniform_errors()`, `Target::has_non_uniform_calibration_error()`, and `Target::has_usable_2q_calibration_edges()` so noiseless and uniform-error targets take a zero-overhead fast path.
  - Added `find_best_vf2_layout_for_calibrated_target` (initial `VF2` 0-SWAP selection across up to 64 embeddings), `auto_calibration_aware` error-weighted SABRE activation, and Stage 4.6 `VF2PostLayout` with exact cumulative `-ln(1 - e)` log-infidelity scoring (handling uncalibrated virtual `rz`, symmetric `cz`/`rzz`/`swap` tuple fallback, and 1Q+measurement-only remapping) while preserving explicit `routing_objective="min-swaps"` as the hop-count baseline in `qcc-py`.
- **On-Demand External Verification Workflows (`0df3217`, `211a34d`, `86aa99c`)**: Added `.github/workflows/external-verify.yml` (real LLVM 20.1.8 `llvm-as` + `qir-runner 0.9.7` + real LLVM PGO) and `.github/workflows/external-benchmarks.yml` (`mqt-bench 2.4.0` + `Qiskit/benchpress`).

### Performance
- **SABRE Hot-Loop & Depth-Aware Parallel Multi-Trial Routing (`2b5d12c`, `c9e5fbb`)**: Cut SABRE hot-loop heap allocations by **`-86.7%` to `-88.5%`** on `127q`/`156q`, added depth-aware tie-breaking and deterministic parallel multi-trial sweeps (`t=1 == t=4` bit-identical OpenQASM 3 SHA-256), and anchored `VF2` Candidate 0 so `ghz_50_heron` stays at `0` SWAPs under `B=4+skak`.
- **Post-Routing Zero-Clone Fast Paths & KAK / `O3` Tuning (`c9e5fbb`)**:
  - Zero-alloc stack-buffer legality bypass in `TwoQubitDirectionCorrector` (`-79.2%` on `127q`, **`-94.8%`** on `156q`) and `BasisTranslationEngine::translate_circuit_in_place`.
  - Selective dirty-qubit eviction in `KakResynthesisPass` (`-84.9%` on `156q`, `-79.0%` allocs) and `>= 25%` wide-slice (`>= 4q`) `O3` locality gate in `PhasePolynomialPass` (`qft_20 O3`: `1,089 -> 860` 2Q).
- **Live GitHub Actions `v1.0.0 -> Track 3` Highlights** *(measured on pre-tag Track 3 candidate commit `c9e5fbb`)*:
  - **External QIR 2.0**: **`10/10` passed** against real `Ubuntu LLVM 20.1.8` + `qir-runner 0.9.7`.
  - **Real LLVM PGO**: `heavy_hex_156_frac|O2|t=4` **`-12.1%` faster** vs. `v1.0.0` PGO (`2,099.98 -> 1,844.88 ms`) with **`-63.9%` depth** (`13,522 -> 4,884`) and `-627` 2Q gates (`-3.45%` to `-6.76%` PGO speedup over non-PGO Track 3).
  - **`mqt-bench 2.4.0` + `Qiskit/benchpress` (`43` workloads)**: **`43/43` QCC pass rate** (`0` QCC errors, `214/214` legal, `0` Heron OOD `rzz` vs. Qiskit `658`), **`98.4%` aggregate `O2 B=1` `D2Q` gap closure** (`+685 -> +11`), **`O2 B=4+skak` winning aggregate `D2Q` (`-17`)**, `-40%` smaller `2Q` gap (`+2,864 -> +1,720`), and **`2.68×` faster total `O2` compile time** than `Qiskit 2.6.3` (`1.77 s` vs. `4.75 s`).

### Fixed
- **Terminal-`measure` Routing & Layout Chaining (`aef89cc`)**: Implemented `split_terminal_measures` in Rust bidirectional SABRE and fixed `qcc-py` `effective_num_physical` layout chaining (`ghz_5_with_measure` probe: `fail -> pass`).
- **`PhasePolynomialPass` Batch-Anchor Soundness (`db30fab`)**: Fixed `find_safe_anchor` to track contracted batch anchor positions (`contracted_anchor_pos`), eliminating an inter-slice causal inversion caught by the 12-gate CI proptest case (`PROPTEST_CASES=2000`: `0` failures).
- **CI Packaging & Oracle Thresholds (`aef89cc`, `db30fab`)**: Updated `mqt-bench 2.4.0` suite names (`vqe_real_amp`, `vqe_su2`), updated `test_kak_resynthesis.py` for KAK-optimal `08_qft4_showcase_ring` (`18 == 18`; `150 -> 131` aggregate CX), prevented recursive `maturin sdist` self-packing in `.github/workflows/wheels.yml` + `pyproject.toml`, and cleared Cargo 1.100 `redundant_homepage` warnings.

### Compatibility
- Strict SemVer `1.x` backward compatibility preserved across all 5 workspaces (`46/46` C99 ABI symbols unchanged, MSRV `1.80`, zero `unsafe` across `src/`, `crates/qcc-python/src/`, `crates/qcc-ftqc/src/`, and `crates/qcc-wasm/src/`).

## `v1.0.0` — 2026-12-22 (Stage `V4-S10`, Phases `140–145`, [`ADR-0017`](./docs/decisions/ADR-0017-v1-packaging-abi-semver.md))

First SemVer-stable major release, completing Roadmap v4.0 (`V4-S01`–`V4-S10`,
Phases `86–145`) across **5 isolated workspaces** (`qcc`, `qcc-python`/`qcc-py`,
`qcc-capi`, `qcc-ftqc`, `qcc-wasm`):

- **Packaging & Distribution (`5e57ae0`, `f39781b`)**:
  - Enabled `cp310-abi3` forward-compatible wheels (`qcc_py-1.0.0-cp310-abi3-*.whl`, `2.3 MB`) + `sdist` (`1.3 MB`) with zero required runtime dependencies (`dependencies = []`).
  - Converted Qiskit exports in `qcc_py.__init__` to PEP 562 lazy imports so blank `venv --without-pip` environments work with zero Rust and zero Qiskit installed.
  - Added multi-OS `.github/workflows/wheels.yml` (`manylinux` `x86_64`/`aarch64`, macOS `x86_64`/`arm64`, Windows `x64`) with blank-`venv` smoke gating and token-free **OIDC PyPI / TestPyPI Trusted Publishing** (`id-token: write`, `attestations: true`).
  - Completed crates.io metadata/excludes on `qcc` (`458` files, `1.2 MiB` compressed) and `qcc-ftqc` (`33` files; publish `qcc` before `qcc-ftqc`), upgraded all 5 lockfiles to `serde 1.0.230` (zero yanked-crate warnings), added feature-matrix CI, and authored [`docs/RELEASING.md`](./docs/RELEASING.md).
- **WebAssembly & Browser Playground (`3c3db5d`)**:
  - Added zero-overhead `crate::portable_time::MonotonicInstant` eliminating `std::time::Instant` runtime-panic hazards on bare `wasm32-unknown-unknown`.
  - Created isolated `crates/qcc-wasm/` (`default-features = false`, zero `rayon`, zero `unsafe`) exposing deterministic fail-closed JSON APIs (`compile_qasm_json`, `emit_mlir_json`, `emit_qir_json`, `list_target_presets_json`, `qcc_wasm_version`).
  - Added zero-bundler/zero-CDN static playground in [`web/playground/`](./web/playground/README.md) and [`.github/workflows/wasm.yml`](./.github/workflows/wasm.yml).
- **Public API Freeze & SemVer Governance (`245cd7d`, `34447ae`)**:
  - Aligned `qcc-py` `kak_resynthesis` default to `Option<bool> = None` (`O0` skips KAK by default; `O1–O3` enabled; explicit overrides preserved).
  - Published [`docs/SEMVER_POLICY.md`](./docs/SEMVER_POLICY.md) freezing MSRV `1.80`, deprecation windows (`>= 1` minor), C99 ABI ownership/parity (`46/46` symbols), JSON schema versioning, and `experimental-qldpc` quarantine.
  - Added runnable rustdoc doctests across `qcc` (`3`), `qcc-ftqc` (`2`), and `qcc-wasm` (`1`) with zero rustdoc warnings.
  - Passed full clean-checkout 5-workspace rehearsal ([`docs/benchmarks/v1_0_0_acceptance_report.md`](./docs/benchmarks/v1_0_0_acceptance_report.md)).

### Stability & Quarantine Boundaries
- **Stable at `v1.0.0`**: `qcc` (lib + CLI), `qcc-capi` (`include/qcc.h`), `qcc-py` (`abi3-py310`), `qcc-ftqc` (default features), `qcc-wasm`.
- **Quarantined (excluded from `v1.0.0` SemVer stability)**: `qcc-ftqc/experimental-qldpc` (OFF by default).

### Offline Disclosures (`2026-12-22`)
- The offline release host lacks `wasm32-unknown-unknown`, `wasm-bindgen`, `wasm-pack`, Linux `node`, `rustc 1.80` (tested on `rustc 1.97.0`), `cargo-audit`, `cargo-semver-checks`, `twine`, `llvm-profdata`, `cmake`/`cbindgen`, `qir-runner`, `benchpress`/`mqt.bench`, and non-Linux runners / live PyPI & crates.io publishing. Those checks are wired into CI workflows rather than fabricated offline.

---

## Previous Roadmap v4.0 Releases

- **`v0.9.8` (Stage `V4-S09`, Phases `134–139`, [`ADR-0016`](./docs/decisions/ADR-0016-fuzzing-pgo-benchmarking.md))**: `12,892`-iteration deterministic fuzzing campaign (`qdiff_runner` + `ddmin`, 10-relation `MorphQ` incl. `>16q` `StabilizerState`, `dynamic_fuzzer`, KAK `U(4)`, `fuzz_lexer`/`fuzz_parser`, C99 ASan/UBSan; `11/11` faults caught), `127q`/`156q` hotspot optimizations (`-14.4%` to `-23.0%` wall time, up to `-594 MB` allocated, 3 non-local convexity fixes, CI PGO guide), zero-`rz` Heron `CZ+SX` SWAP (`~93%` fewer `rz` gates), default fast-fail `VF2Layout` at `O2`/`O3`, batched disjoint swaps in `CommutationReorderPass`, and `46`-comparison local `Benchpress`/`MQT`-style benchmark report (`37/0/9` latency W/T/L vs. Qiskit `2.6.2`, `0` OOD Heron `rzz`).
- **`v0.9.5` (Stage `V4-S08`, Phases `128–133`, [`ADR-0015`](./docs/decisions/ADR-0015-ftqc-lattice-surgery-qldpc.md))**: Isolated `crates/qcc-ftqc/` (`T`-count/depth, `MagicStateDemand`, `LogicalErrorBudget`, Dawson–Nielsen `SolovayKitaevDecomposition`, `kg24`-style `MCX`, 2D Surface/Color lattice surgery compiler + validator, and quarantined `experimental-qldpc`).
- **`v0.9.0` (Stage `V4-S07`, Phases `122–127`, [`ADR-0014`](./docs/decisions/ADR-0014-capi-mlir-qir.md))**: Isolated C99 ABI (`crates/qcc-capi/`, `46` symbols, `catch_unwind`, ASan/UBSan/LSan clean), dual-dialect textual MLIR exporter, QIR 2.0 opaque-`ptr` Base/Adaptive emitter, independent QIR 2.0 oracle, and `examples/c_api/`.
- **`v0.8.5` (Stage `V4-S06`, Phases `116–121`, [`ADR-0013`](./docs/decisions/ADR-0013-modular-multicore-neutral-atom.md))**: Modular multi-core (`HQA`, `FGP-rOEE`, EPR link-contention scheduler) and zoned neutral-atom shuttling + AOD non-crossing validator.
- **`v0.8.0` (Stage `V4-S05`, Phases `110–115`, [`ADR-0012`](./docs/decisions/ADR-0012-dynamic-circuits-control-flow.md))**: Structured dynamic `ControlFlow` IR (`IfElse`, `WhileLoop`, `SwitchCase`), branch-layout reconciliation, opt-in causal-cone MCMR qubit reuse, seeded trajectory simulator, Qiskit `ControlFlowOp` bridge, and `1 - TVD` dynamic oracle.
- **`v0.7.5` (Stage `V4-S04`, Phases `104–109`, [`ADR-0011`](./docs/decisions/ADR-0011-nonlocal-phasepoly-zx.md))**: Pure-safe-Rust `PhasePolynomialPass` (`PMH`/`GraySynth`), symplectic `PauliNetworkPass`, bounded `ZxSimplifyPass` + gFlow extraction, and `OptimizationLevel::O3` orchestration.
- **`v0.7.0` (Stage `V4-S03`, Phases `98–103`, [`ADR-0010`](./docs/decisions/ADR-0010-calibration-fidelity-dd.md))**: Calibration provenance, sparse `zz_crosstalk_hz`, `BoxBoundary` annotations, log-infidelity Dijkstra + `max-fidelity` routing, Qiskit `BackendV2.target` bridge, and scheduled `XX`/`XY4` dynamical decoupling.
- **`v0.6.5` (Stage `V4-S02`, Phases `92–97`, [`ADR-0009`](./docs/decisions/ADR-0009-fractional-native-kak.md))**: Bounded `ParameterDomain::Interval`, Heron `133q`/`156q` topologies, `CZ`-native & fractional `RZZ(θ)` KAK lowering, compact `RzSxRx`, and independent fractional oracle.
- **`v0.6.0` (Stage `V4-S01`, Phases `86–91`)**: Threshold-gated `Rayon` parallelism, deterministic `VF2Layout`/`VF2PostLayout`, `--score-after-kak`, and batched GIL-released PyO3 FFI.
