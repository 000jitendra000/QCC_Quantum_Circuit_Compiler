# QCC — Quantum Circuit Compiler [![Qiskit Ecosystem](https://qisk.it/e-bf3d537d)](https://qisk.it/e)

A pure-safe-Rust quantum circuit compiler (`qcc`), C99 ABI (`qcc-capi`), Python
`abi3-py310` / Qiskit 2.6 plugin (`qcc-py`), fault-tolerant compilation crate
(`qcc-ftqc`), and isolated WebAssembly/JSON facade (`qcc-wasm`). Compiles
OpenQASM 3 circuits through optimization, native basis synthesis (`{rz, sx, cx}`,
`{rz, sx, cz, rzz(θ), rx}`), SABRE/`VF2Layout` routing, KAK resynthesis, and
OpenQASM 3 / MLIR / QIR 2.0 emission.

```bash
# Default -O2 optimization & routing (live v1.1.0 output)
./target/release/qcc compile --target linear -O2 --stats examples/commutative_cancellation.qasm
```

| Metric (`examples/commutative_cancellation.qasm`, `linear`, `-O2`) | Before | After |
|---|---:|---:|
| Gates | 4 | **2** (-50%) |
| Depth | 4 | **1** (-75%) |
| Original SWAPs | 0 | 0 |
| Router SWAPs inserted | 0 | 0 |

On a 27-qubit Heavy-Hex target (`examples/showcase.qasm`, 4-qubit QFT, `-O2`),
QCC elides both input logical SWAPs (`ADR-0006`) and lowers into native
`{rz, sx, cx}`: `Original SWAPs: 2 → 0`, `Router SWAPs inserted: 0 → 2`,
`Gates: 36 → 58`, `Depth: 23 → 38`.

```bash
# Emit verified QIR 2.0 (opaque ptr, pure Rust)
./target/release/qcc compile --target linear -O2 --emit-qir base examples/commutative_cancellation.qasm

# In-process Python (cp310-abi3 wheel, zero required runtime dependencies)
python3 -c 'import qcc_py; _, r = qcc_py.compile_qasm(open("examples/commutative_cancellation.qasm").read(), target="linear", opt_level=2); print(r.is_legal, r.cx_count, r.depth)'
# True 1 1
```

Every optimization pass is checked for unitary equivalence (up to one common
global phase) with strict `ADR-0001` clean-ancilla enforcement, and physical
outputs can be independently verified against Qiskit `2.6.2` via the
independent verification oracle.

### Install & Live Registries

- **Python (`qcc-py`, `cp310-abi3`, zero required dependencies)**: `pip install qcc-py` (standalone) or `pip install "qcc-py[qiskit]"` (with optional `qiskit>=2.0,<3`) — [PyPI](https://pypi.org/project/qcc-py/)
- **Rust (`qcc` compiler & CLI)**: `cargo add qcc` / `cargo install qcc` — [crates.io/crates/qcc](https://crates.io/crates/qcc)
- **Rust FTQC (`qcc-ftqc`)**: `cargo add qcc-ftqc` — [crates.io/crates/qcc-ftqc](https://crates.io/crates/qcc-ftqc)
- **Browser WASM Playground**: [000jitendra000.github.io/QCC_Quantum_Circuit_Compiler](https://000jitendra000.github.io/QCC_Quantum_Circuit_Compiler/) *(deployed automatically from [`web/playground/`](./web/playground/README.md) via [`.github/workflows/pages.yml`](./.github/workflows/pages.yml))*

---

## Project Status

- **Current Release**: **`v1.1.0`** (Roadmap v4.0 + Track 3 `v1.1.0` **COMPLETE** across **5 isolated workspaces**: `qcc`, `qcc-py` `abi3-py310`, `qcc-capi` C99 ABI, `qcc-ftqc`, and `qcc-wasm` + static `web/playground/`). See [`CHANGELOG.md`](./CHANGELOG.md), [`SEMVER_POLICY.md`](./docs/SEMVER_POLICY.md), [`RELEASING.md`](./docs/RELEASING.md), and [`v1_0_0_acceptance_report.md`](./docs/benchmarks/v1_0_0_acceptance_report.md).
- **What's New in `v1.1.0` (`aef89cc`..`db30fab`)**:
  - **8 Standard 2Q Lowerings & Terminal-Measure Routing (`aef89cc`)**: Zero-global-phase decompositions for `cy`, `cs`, `csdg`, `csx`, `dcx`, `iswap`, `rxx`, `ryy`; `split_terminal_measures` in bidirectional SABRE + `qcc-py` layout-chaining fix (`43/43` QCC pass rate across `mqt-bench 2.4.0` + `Qiskit/benchpress`).
  - **SABRE, Direction, KAK & `O3` Performance (`2b5d12c`, `c9e5fbb`)**: `-86.7%` to `-88.5%` SABRE hot-loop allocs, depth-aware parallel multi-trial routing (`t=1 == t=4` bit-identical SHA-256), zero-clone `direction` (`-94.8%` on `156q`) & `translation` fast paths, selective KAK dirty-qubit eviction (`-84.9%` on `156q`), and `O3` wide-slice `PhasePolynomialPass` locality gate (`98.4%` aggregate `O2` `D2Q` gap closure vs. `Qiskit 2.6.3`, `2.68×` faster total `O2` compile time, real LLVM 20.1.8 + `qir-runner 0.9.7` `10/10`, PGO `156q O2 t=4` `-12.1%` faster vs. `v1.0.0` PGO).
  - **Automatic Calibration-Aware Compilation (`9e4c786`)**: Zero-overhead noiseless fast path, calibrated initial `VF2`, error-weighted SABRE, and Stage 4.6 `VF2PostLayout` with exact log-infidelity scoring (`0` extra SWAPs, `SV err < 1e-12`, up to `134.9×` ESP improvement on heterogeneous noisy `heavy_hex_27`).
  - **Soundness & Packaging Hardening (`db30fab`)**: Contracted batch-anchor ordering fix in `PhasePolynomialPass` (`2,000/2,000` proptests green), KAK oracle baseline check update, and non-recursive `maturin sdist` CI fix.
- **Previously Shipped in `v1.0.0` (Roadmap v4.0 Stage `V4-S10`, Phases 140–145, [`ADR-0017`](./docs/decisions/ADR-0017-v1-packaging-abi-semver.md))**:
  - **`abi3-py310` Wheels & Lazy Qiskit Exports (`5e57ae0`)**: Forward-compatible `cp310-abi3` wheel (`2.3 MB`) + `sdist` (`1.3 MB`), `dependencies = []`, PEP 562 lazy Qiskit imports (blank `venv --without-pip` zero-Rust/zero-Qiskit smoke verified), and multi-OS [`.github/workflows/wheels.yml`](./.github/workflows/wheels.yml).
  - **OIDC PyPI Trusted Publishing & Crates.io Metadata (`f39781b`)**: Token-free `id-token: write` PyPI/TestPyPI publishing gated by smoke tests, `qcc` tarball trimmed `643 → 458` files (`1.2 MiB` compressed), `qcc-ftqc` metadata complete (`qcc` → `qcc-ftqc` publish order), feature-matrix CI, and [`docs/RELEASING.md`](./docs/RELEASING.md).
  - **`wasm32` Portability, `crates/qcc-wasm/` & Static Playground (`3c3db5d`)**: Zero-overhead `MonotonicInstant` guarding all `std::time::Instant` callsites in `src/`, isolated `qcc-wasm` (`default-features = false`, zero `rayon`, zero `unsafe`), zero-bundler/zero-CDN [`web/playground/`](./web/playground/README.md), and [`.github/workflows/wasm.yml`](./.github/workflows/wasm.yml). *(Honest disclosure: `wasm32-unknown-unknown`, `wasm-bindgen`, `wasm-pack`, and Linux `node` are absent offline; native `.wasm` execution runs on online CI.)*
  - **Public API Freeze, `O0` `kak_resynthesis` Parity & Doctests (`245cd7d`)**: Aligned `qcc-py` `kak_resynthesis` default to `Option<bool> = None` (`O0` skips KAK by default; `O1–O3` enabled), published [`docs/SEMVER_POLICY.md`](./docs/SEMVER_POLICY.md) (MSRV `1.80`, `experimental-qldpc` quarantined), upgraded all 5 lockfiles to `serde 1.0.230` (zero yanked warnings), added runnable doctests across `qcc`/`qcc-ftqc`/`qcc-wasm`, and verified `46/46` `qcc.h` ↔ `libqcc_capi.so` parity.
  - **Clean-Checkout `v1.0.0` Acceptance Rehearsal (`34447ae`)**: Zero P0/P1 blockers across all 5 workspaces in a fresh `git clone --local` (`1,808` root + `5` `qcc-capi` + `23`/`27` `qcc-ftqc` + `4` `qcc-wasm` Rust tests & doctests, `34/34` `pytest`, `20/20` oracles/`s09_smoke`, `9/9` fuzz unit + `200/200` `morphq`, `1,080` corpus, `40/40` faults, `ZERO_UNSAFE_CODE`, `ROOT_PURE_RUST_OK`).
- **Previously Shipped in `v0.9.8` (Roadmap v4.0 Stage `V4-S09`, Phases 134–139, [`ADR-0016`](./docs/decisions/ADR-0016-fuzzing-pgo-benchmarking.md))**:
  - **12,892-Iteration Deterministic Fuzzing Suite ([`v4_s09_fuzz_report.md`](./docs/benchmarks/v4_s09_fuzz_report.md))**: Differential `O0–O3` vs. Qiskit `2.6.2` fuzzer + Zeller–Hildebrandt `ddmin` shrinker (`tests/fuzz/qdiff_runner.py`), 10-relation `MorphQ` metamorphic mutator covering `>16q` `StabilizerState` (`tests/fuzz/morphq_mutator.py`, `--ci-smoke`), dynamic CFG/MCMR/QIR 2.0 fuzzer (`tests/fuzz/dynamic_fuzzer.py`), pure-Rust KAK `U(4)` (`2,400` cases), `fuzz_lexer`/`fuzz_parser` (`8,000` cases), and C99 ASan/UBSan/LSan fuzzing (`2,000` cases) — **`0` crashes/leaks/UB, `11/11` fault injections caught**.
  - **`127q`/`156q` Hotspot Speedups & CI PGO Guide ([`v4_s09_profile_and_pgo.md`](./docs/benchmarks/v4_s09_profile_and_pgo.md))**: Zero-dep bench-local counting allocator (`benches/v4_s09_profile.rs`), cached KAK synthesis targets, reused SABRE SWAP buffers (**`-93.3%` reallocs** on `156q`), and 3 non-local convexity fixes — **`-14.4%` to `-23.0%` wall time**, up to **`-594 MB`** allocated bytes, byte-identical SHA-256 parity across all 6/6 configs, plus a ready-to-run 4-step CI PGO recipe (`llvm-profdata` absent offline).
  - **Zero-`rz` Heron `CZ+SX` SWAP & Default Fast-Fail `VF2Layout`**: Exact identity `((SX ⊗ SX) · CZ)^3 · e^{+i3π/2} = SWAP` cuts Heron `hh133_routed_ising_200` `rz` gates by **`~93%`** (`6,472 → 437`) and depth by **`-42.5%` to `-44.2%`**; fast-fail `VF2Layout` (default ON at `O2`/`O3`, `Option<bool>` override via `--[no-]vf2-layout` / `use_vf2_layout`) achieves **`0` SWAPs** on `mapped_random_9q_grid3x3`; batched disjoint swaps in `CommutationReorderPass` cut `hh27 O3` `-56.0%`, `hh65 O3` `-57.4%`, and `hh127 O3` `-40.4%`.
  - **Local `Benchpress`-Style & `MQT` 4-Level Benchmark Summary (`46` Comparisons, `N = 3`, [`v4_s09_benchmark_report.md`](./docs/benchmarks/v4_s09_benchmark_report.md))**:

| Scope | Comps | `2Q` (`W / T / L`) | `Depth` (`W / T / L`) | `median_ms` (`W / T / L`) | Legal | `SV` (`≤ 10q`) | Peak HWM |
|---|---:|---:|---:|---:|---|---|---:|
| Suite 1 (`≤ 10q`, `O2`/`O3`) | 30 | `0 / 19 / 11` | `5 / 11 / 14` | **`26 / 0 / 4`** | 30/30 | 30/30 (`≤ 1.49e-15`) | 123.2 MB |
| Suite 2 (`27q–156q`, `O2`/`O3`) | 16 | `2 / 4 / 10` | `3 / 4 / 9` | **`11 / 0 / 5`** | 16/16 | N/A (`>10q`) | 255.2 MB |
| **Combined Total** | **46** | **`2 / 23 / 21`** | **`8 / 15 / 23`** | **`37 / 0 / 9`** | **46/46** | **30/30 PASS** | **255.2 MB** |

  - *Disclosures*: Upstream `benchpress`/`mqt.bench` are absent offline; QCC enforces strict Heron `0 < θ ≤ π/2` (`0` OOD `rzz` vs. Qiskit `9–71`). Pre-`1.0.0` triage confirms **`0` P0/P1** correctness, safety, memory-leak, or legality blockers remain.
- **Previously Shipped in `v0.9.5` (Roadmap v4.0 Stage `V4-S08`, Phases 128–133, [`ADR-0015`](./docs/decisions/ADR-0015-ftqc-lattice-surgery-qldpc.md))**:
  - **Strict One-Way Isolation (`crates/qcc-ftqc/`)**: Standalone `[workspace]` (`qcc-ftqc -> qcc`, never reverse), `0` `unsafe`, zero new external crates (reuses the offline cache), leaving root `qcc` 100% pure Rust.
  - **Summary Table**:

| Module | Commit | Key Capabilities & Verified Results | Stability |
|---|---|---|---|
| Resource & Error Budget | `5d1ee03` | Exact `T`-count, causal DAG `T`-depth (`CCX`/`CCZ` `T=7, d=3`), `MagicStateDemand`, `LogicalErrorBudget` with Explicit Unknown `Option::None` (`5/5` tests) | Stable (`qcc-ftqc`) |
| `SolovayKitaevDecomposition` | `1a32835` | Dawson–Nielsen balanced GC (`7.049e-16` max residual), `24/24` Cliffords (`0` `T`), `24/24` `kπ/4` dihedral (`≤1` `T`, `2.220e-16`), `d=0..3` monotonic convergence, QFT-4 fidelity `0.99998565` *(Dawson–Nielsen ~`449–517` `T` at `d=3`, higher than Ross–Selinger)* | Stable (`qcc-ftqc`) |
| `kg24`-Style `MCX` | `e13192e` | `VChainClean` (`8n-9` `T`), `OneClean`/`TwoClean`/`OneDirty`/`TwoDirty` linear-`T`, `ADR-0001` clean `|0⟩` & dirty-state restoration (`worst_err = 2.220e-16`), dropped-uncompute fault caught; `NoAncilla` emits exact `rz(±π/2^{n-1})` (`det(MCX_n) = -1` for `n≥3`) | Stable (`qcc-ftqc`) |
| 2D Lattice Surgery | `fb9b123` | `Surface`/`Color` floorplans, exact Heisenberg `PBC` (`worst_err = 9.447e-16`), `VDP` Dijkstra router + movable patch option, independent validator (`6/6` adversarial faults caught); Color saves 1 cycle on `mcx3_vchain`/`rich_4q` | Stable (`qcc-ftqc`) |
| `experimental-qldpc` | `236b6f1` | Exact GF(2) `H_X H_Z^T = 0` & `rank_gf2` (`steane_7_1_3`, `planar_surface_9_1_3`, `hgp_rep3_rep3`, `bb_72_12_6`, `bb_144_12_12_gross`), PCS lifted-surgery accounting (`300` vs `1,435` surface qubits on 5Q `mcx3_vchain`), `4/4` faults caught | **Quarantined** (opt-in feature, OFF by default, excluded from `v1.0.0` stability) |

- **Previously Shipped in `v0.9.0` (Roadmap v4.0 Stage `V4-S07`, Phases 122–127, [`ADR-0014`](./docs/decisions/ADR-0014-capi-mlir-qir.md))**:
  - **Isolated C99 ABI (`crates/qcc-capi/`, `cb30d70`, `a740bf7`)**: Standalone `[workspace]` (`cdylib` + `staticlib`, zero new external crates) exposing `46` `qcc_*` public symbols via opaque handles (`qcc_circuit_t`, `qcc_target_t`, `qcc_layout_t`, `qcc_compile_result_t`), `catch_unwind` panic firewall, thread-local `qcc_last_error_message()`, 1-for-1 synchronized [`include/qcc.h`](./crates/qcc-capi/include/qcc.h) + `cbindgen.toml`, standalone [`examples/c_api/`](./examples/c_api/) (`CMakeLists.txt` + offline `Makefile`), ASan/UBSan/LSan clean C99 tests, and stdlib `ctypes` portability verification.
  - **Pure-Rust Dual-Dialect Textual MLIR (`src/backend/mlir/`, `--emit-mlir <ref|value>`, `6b5f1f6`)**: Deterministic exporter supporting imperative resource-reference (`!qcc.qubit`) and strictly linear SSA value-semantic (`!qcc.val_qubit`) dialects with full dynamic `scf.if`/`scf.while`/`scf.index_switch` threading and an independent structural/dominance/no-cloning verifier (`16/16` emissions verified, `7/7` adversarial fault injections caught).
  - **Pure-Rust QIR 2.0 Opaque-`ptr` Emitter (`src/backend/qir/`, `--emit-qir <base|adaptive>`, `13fd13a`)**: Deterministic LLVM IR (`.ll`) with zero legacy typed pointers (`%Qubit*`/`%Result*`/`i8*`), Base Profile fail-closed checks (`10/10` rejected), full Adaptive Profile CFG lowering (`teleport`, `rus_while`, `switch_3arm`, `nested_if_while`, `mcmr_bv_5q_2q`), `qcc_circuit_to_qir` C ABI, and independent Rust `.ll` verifier (`8/8` faults caught).
  - **Independent QIR 2.0 Oracle (`tools/independent_oracle/qir_verify.py`, `c06403f`)**: Standalone Python parser + Qiskit `2.6.2` `Statevector`/Born-rule CFG interpreter with `qir-runner` auto-detection (`6/6` Base Profile `worst_sv_diff = 1.241e-16` incl. real `heron_line_5_fractional` `rzz`/`cz`, `7/7` Adaptive `1 - TVD = 0.9915–1.0000`, `7/7` fault injections caught).
  - **Apples-to-Apples Release Latency Benchmark (`target/v4_s07_bench/v090_capi_bench.json`, `5` trials, `O2`, `threads=1`, 100% `cx`/`depth`/`swaps` parity)**:

| Workload | `cx / d / sw` | Native Rust med (ms) | C static `compile` / `full` (ms) | C shared `compile` / `full` (ms) | Python `qcc-py` `wall` (ms) | FFI Overhead: C static / C shared / Py (ms) |
|---|---|---:|---:|---:|---:|---:|
| `qft_4` (`linear:4`) | `17 / 42 / 3` | `1.80` | `1.81 / 1.89` | `1.87 / 1.97` | `1.89` | **`+0.0064` / `+0.0079` / `+0.1122`** |
| `heavy_hex_27` | `1,418 / 590 / 426` | `44.97` | `44.97 / 47.18` | `41.57 / 44.36` | `49.18` | **`+0.0076` / `+0.0097` / `+2.4371`** |
| `heavy_hex_65` | `6,541 / 1,424 / 2,053` | `179.77` | `179.78 / 187.81` | `177.60 / 186.17` | `199.47` | **`+0.0126` / `+0.0150` / `+6.9277`** |
| `heavy_hex_127` | `19,559 / 3,488 / 6,274` | `669.14` | `669.16 / 694.89` | `653.68 / 682.73` | `738.37` | **`+0.0187` / `+0.0323` / `+18.8645`** |

  - **Offline Disclosures**: `cbindgen`, `cmake`, `clang`, and `qir-runner` are absent in this offline verification environment (`qir_verify.py` transparently reports `execution_backend = "python_qiskit_qir_interpreter"`; `examples/c_api/` is verified via `Makefile` + `gcc`).
- **Previously Shipped in `v0.8.5` (Roadmap v4.0 Stage `V4-S06`, Phases 116–121, [`ADR-0013`](./docs/decisions/ADR-0013-modular-multicore-neutral-atom.md))**:
  - **Modular Multi-Core & Zoned Neutral-Atom Target Models (`b9aa226`)**: Adds strictly additive optional `Target::modular_topology` (`ModularTopology`, `CoreDescriptor`, `InterCoreLink`, coupling isolation validation) and `Target::zoned_architecture` (`ZonedArchitecture`, `ZoneDescriptor`, `AodConstraints`, finite coordinate/bounds checks), leaving all monolithic targets byte-identical and preserving `Option::None` for unknown latencies/speeds.
  - **Pure-Rust `O(k^3)` Kuhn–Munkres `HQA` & `FGP-rOEE` Modular Co-Routing (`04adafb`, `6548bb0`)**: Fixed-point `i64` Hungarian solver (`240/240` `i64` + `220/220` `f64` exact vs. brute force, scales to `128×128`), latency-aware `HQA` slice partitioning, `FGP-rOEE` lookahead partitioning, and intra-core `FastTargetCache`/SABRE co-routing (`20/20` small modular chips verified `< 1e-12` full-$2^{n_{\text{phys}}}$ equivalence, `worst_err = 3.511e-16`, `ancilla_clean = true`).
  - **EPR Link-Contention Scheduler & Sweep-Line Validator (`d23beb2`)**: Resource-constrained `InterCoreLink(u32)` scheduling enforcing simultaneous link capacity and communication-qubit endpoint reservations, failing closed with `ScheduleError::UnknownDuration` when `latency_ns` is `None` (`4/4` validator fault injections caught).
  - **Zoned Neutral-Atom Shuttling & AOD Non-Crossing Validator (`93eb199`)**: Provider-neutral `ReconfigurableMapper` and `AtomShuttlingPlanner` traits, zoned shuttling planner (`Storage` / `Entangling` / `Readout`), and strict `validate_aod_batch` enforcing non-crossing rows/columns, merge/split prevention, destination exclusivity, and optional spacing/speed limits (`10/10` adversarial fault injections caught; `20/20` random plans valid).
  - **Uncontended `v0.8.5` Modular Multi-Core Benchmarks (`target/v4_s06_v085_bench/v085_results.json`, 3-trial medians, all `valid = true`, `cont = 0.0 ns`, `peak = 1`)**:

| Cores | Workload | Naive EPR | `HQA` EPR / Makespan / ms | `FGP-rOEE` EPR / Makespan / ms |
|:---:|---|---:|---:|---:|
| `2c` | `ghz` / `qft` / `qaoa` / `rand` | `14 / 64 / 64 / 20` | `4 / 16 / 16 / 8` · `76,700 ns` | `4 / 16 / 14 / 8` · `72,855 ns` |
| `4c` | `ghz` / `qft` / `qaoa` / `rand` | `22 / 288 / 144 / 88` | `12 / 128 / 56 / 62` · `217,315 ns` | `12 / 116 / 50 / 48` · `189,250 ns` |
| `8c` | `ghz` / `qft` / `qaoa` / `rand` | `30 / 1024 / 128 / 172` | `28 / 178 / 128 / 53` · `269,165 ns` | `28 / 178 / 135 / 54` · `253,285 ns` |
| **Total** | **12 workloads** | **`2,058`** | **`689`** (`-66.5%`) · **`563,180 ns`** | **`663`** (`-67.8%`, `-26` vs `HQA`) · **`515,390 ns`** (`-8.5%`) |

  - **Asymmetric `4c` (`50 ns` vs. `500 ns`, `qaoa12`)**: `hqa_hop`: `84` EPR / `86,390 ns` (`15.78 ms`) | `hqa_lat`: `88` EPR / `91,905 ns` (`17.09 ms`) | `fgp_lat`: **`82` EPR / `82,255 ns` (`15.35 ms`)**.
  - **Zoned Neutral-Atom Shuttling (`duration_ns = None`, all `valid = true`)**: `ghz_6` (`18` stg / `13` bat / `30` mov / `1,038.8 um` / `0.08 ms`), `qft_6` (`30 / 51 / 70 / 2,297.2 um / 0.21 ms`), `qaoa_6` (`39 / 31 / 58 / 1,949.4 um / 0.16 ms`), `rand_8` (`30 / 50 / 80 / 2,839.9 um / 0.16 ms`), `rand_16` (`30 / 76 / 160 / 10,001.2 um / 0.36 ms`).
  - **Static Phase 70 Regression Check (`18/18` `Statevector < 1e-12`)**: `O2 B=1: 293 CX / d 601 (9.233e-16)`, `O2 B=4 + skak: 266 CX / d 597 (6.408e-16)`, `O3 B=4 + skak: 270 CX / d 633 (8.951e-16)`.
  - **Honest Trade-offs**: `FGP-rOEE` regresses slightly vs. `HQA` on `8c qaoa` (`135` vs. `128` EPR, `87,355` vs. `84,420 ns`) and `8c rand` (`54` vs. `53` EPR, though faster makespan `18,575` vs. `18,940 ns`); on asymmetric `4c`, `hqa_lat` trails `hqa_hop` (`88` vs. `84` EPR) due to local idle eviction overhead while `fgp_lat` achieves the best EPR and makespan.
- **Previously Shipped in `v0.8.0` (Roadmap v4.0 Stage `V4-S05`, Phases 110–115, [`ADR-0012`](./docs/decisions/ADR-0012-dynamic-circuits-control-flow.md))**:
  - **Structured `ControlFlow` IR & Dynamic Target Capabilities (`4a22f67`, `d35d153`)**: Adds nested-region `Operation::ControlFlow` (`IfElse`, `WhileLoop`, `SwitchCase`, little-endian `ClassicalCondition` `<= 64` bits) with opaque barrier guards across all static optimizers, explicit opt-in `Target::dynamic_capabilities` (static targets remain fail-closed), OpenQASM 3 dynamic parsing/emission (`c[i] == true`/`false` for Qiskit `2.6.2` `qasm3.loads`; standard `switch`/`case`/`default` verified by `openqasm3 1.0.1` + QCC round-trip), and recursive `TargetLegalityValidator`.
  - **Branch-Layout Reconciliation & Dynamic Compilation (`ab1770e`)**: Adds exact two-phase `reconcile_layout_swaps` (greedy + BFS spanning-tree leaf peeling, `100/100` pass across `linear_6`, `ring_6`, `heavy_hex_27` + `20/20` `heron_line_5` CZ/RZ/SX with exact `+1.5π` phase), `DynamicCircuitRouter` enforcing all 4 `ADR-0012` branch/loop join invariants, and recursive Stage 2/4/4.5 lowering while keeping static compilation untouched.
  - **Causal-Cone MCMR Active Qubit Reuse (`e6b6c21`, opt-in `--mcmr-reuse`)**: `McmrQubitReusePass` with dual disjointness + `!has_path(birth, death)` DAG acyclicity guards, dual forward/reverse priority heuristic, conservative `BoxBoundary`/`ControlFlow` exclusion, and CLI/Python `mcmr_reuse_stats`.
  - **Seeded Trajectory Simulator, Exact Branch Enumerator & Qiskit `ControlFlowOp` Bridge (`a177738`)**: Pure-Rust `SplitMix64` `simulate_dynamic_shots`, `enumerate_dynamic_branches`, `1 - TVD` helpers, GIL-released PyO3 bindings (`compile_dynamic_circuit`, `simulate_dynamic_qasm`, `enumerate_dynamic_qasm`), Qiskit `IfElseOp`/`WhileLoopOp`/`SwitchCaseOp` bridge (`dynamic_plugin.py`), and independent dynamic oracle (`tools/independent_oracle/tests/test_dynamic_oracle.py`, `4/4` fault injections caught).
  - **Uncontended `v0.8.0` Dynamic, MCMR & Static Benchmarks (`target/v4_s05_v080_bench/v080_results.json`, 3 trials)**:

| Target | Workload | QCC 2Q / SW | QCC Rust / Py ms | `1 - TVD` | Qiskit `2.6.2` O2 (2Q / ms) | Qiskit `2.6.2` O3 (2Q / ms) |
|---|---|---:|---:|---:|---:|---:|
| `eagle_5` | `teleport_1` | `2 / 0` | `2.41 / 2.81` | `1.0000` | `2 / 7.58` | `2 / 11.20` |
| `eagle_5` | `rus_while` | `1 / 0` | `2.00 / 2.43` | `1.0000` | `1 / 6.46` | `1 / 7.74` |
| `eagle_5` | `if_else_2branch` | `2 / 0` | `0.82 / 1.23` | `1.0000` | `2 / 7.34` | `2 / 7.36` |
| `eagle_5` | `switch_3arm_def` | `1 / 0` | `1.73 / 2.19` | `1.0000` | `1 / 15.82` | `1 / 18.86` |
| `heron_5` | `teleport_1` | `2 / 0` | `4.52 / 5.16` | `1.0000` | `2 / 6.72` | `2 / 16.49` |
| `heron_5` | `rus_while` | `1 / 0` | `3.55 / 4.02` | `1.0000` | `1 / 6.03` | `1 / 6.16` |
| `heron_5` | `if_else_2branch` | `2 / 0` | `3.24 / 4.18` | `1.0000` | `2 / 10.55` | `2 / 10.28` |
| `heron_5` | `switch_3arm_def` | `1 / 0` | `2.80 / 3.43` | `1.0000` | `1 / 10.79` | `1 / 13.45` |

  - **MCMR Bernstein-Vazirani & Dynamic Heavy-Hex 27**: `BV 5q: 5 → 2` qubits (`resets=3`, `CX: 6 → 3`, `0.47 ms`, `1 - TVD = 1.0000`); `BV 10q: 10 → 2` (`resets=8`, `CX: 24 → 6`, `1.02 ms`, `legal=true`); `BV 16q: 16 → 2` (`resets=14`, `CX: 70 → 10`, `-85.7%`, `2.04 ms`, `legal=true`); `HH27 dynamic: 2Q=5, sw=0, 1.04 / 1.96 ms, legal=true`.
  - **Static Phase 70 Regression Check (`18/18` `Statevector < 1e-12`)**: `O2 B=1: 293 CX / d 601 (9.233e-16)`, `O2 B=4 + skak: 266 CX / d 597 (6.408e-16)`, `O3 B=4 + skak: 270 CX / d 633 (8.951e-16)`.
  - **Honest Trade-offs**: Pinned `qiskit-qasm3-import 0.6.0` lacks `SwitchStatement` import support (handled via QCC's structural Python `SwitchCaseOp` bridge); `McmrQubitReusePass` stays opt-in (`--mcmr-reuse`, default `false`) and conservatively excludes `ControlFlow`/`BoxBoundary` wires.
- **Previously Shipped in `v0.7.5` (Roadmap v4.0 Stage `V4-S04`, Phases 104–109, [`ADR-0011`](./docs/decisions/ADR-0011-nonlocal-phasepoly-zx.md))**:
  - **Affine Phase-Polynomial IR, `PMH` & `GraySynth` (`f31d6f2`, `38bee9b`)**: Strictly convex `{CX, RZ, Z, S, Sdg, T, Tdg, X}` extraction (`u64` bitmasks, exact spinor global phase, `500`-case round-trip worst error `1.546e-15`), Patel–Markov–Hayes linear CNOT synthesis (`16q`: `160.0 → 101.7 CX`, `-36.5%`), Amy–Azimzadeh–Mosca recursive `GraySynth`, and hard cost-gated `PhasePolynomialPass` (`500`-case `CX: 1103 → 989`, `-10.3%`, worst error `1.399e-15`).
  - **Symplectic `PauliNetworkPass` (`df9696d`)**: Compact `u64` signed Pauli strings with $O(1)$ symplectic commutation, exact $C^\dagger P C$ conjugation across all 11 Clifford generators (`608` matrix checks), commutation-aware gadget merging, balanced-depth $O(\log w)$ CNOT trees, and hard cost-gating (`Hamiltonian 2Q: 16 → 6`, `QAOA RZZ+2π: 3 → 1`, `500`-case `worst_err = 8.400e-16`).
  - **Pure-Safe-Rust Bounded `ZxSimplifyPass` & gFlow Extraction (`657107b`)**: Deterministic `Vec`/`BTreeMap`/`BTreeSet` open `ZxGraph` (zero new crates, zero `unsafe`) with exact global-phase tracking across `lcomp` (`1.388e-16`), `pivot` (`2.001e-16`), and `gadget_fuse` (`1.755e-16`), plus Backens et al. GF(2) frontier extraction (`H-CX-H-CZ: 2 → 0`, `3Q: 4 → 0`, `500`-case `2Q: 1440 → 1233`, `-14.4%`, `aborted = 0`, `worst_err = 9.092e-16`).
  - **`OptimizationLevel::O3` Orchestration & Overrides (`800b4c7`)**: Wires `PhasePolynomialPass -> PauliNetworkPass -> ZxSimplifyPass -> TrailingPeephole` into `O3` (leaving `O0`–`O2` **100% byte-identical** with zero non-local diagnostics), adds CLI `--[no-]phase-poly` / `--[no-]pauli-network` / `--[no-]zx-opt` and Python `enable_phase_polynomial` / `enable_pauli_network` / `enable_zx_opt` kwargs (`opt_level=2` default preserved), and adds independent Qiskit `2.6.2` `O3` oracle verification (`tools/independent_oracle/tests/test_o3_nonlocal_oracle.py`).
  - **Phase 70 `O2` vs. `O3` vs. Qiskit `2.6.2` (`18` workloads × `3` trials, `18/18` `Statevector < 1e-12`, `target/v4_s04_v075_bench/v075_results.json`)**:

| Config | Total CX | Agg. Depth | Med Rust ms | Med Py ms | W/T/L vs QO2 / QO3 | Worst SV Err |
|---|---:|---:|---:|---:|:---:|---:|
| `QCC O2 (B=1)` | 293 | 601 | 2.18 | 2.82 | `0 / 10 / 8` | `9.23e-16` |
| `QCC O3 (B=1)` | 295 | 623 | 3.41 | 3.94 | `2 / 9 / 7` | `8.95e-16` |
| `QCC O2 (B=4 + score_after_kak)` | **266** | 597 | 7.97 | 8.90 | `4 / 9 / 5` | `6.41e-16` |
| `QCC O3 (B=4 + score_after_kak)` | 270 | 633 | 7.72 | 8.48 | **`5 / 9 / 4`** | `8.95e-16` |
| `Qiskit 2.6.2 O2` / `O3` | 267 / 267 | 553 / 551 | — | 14.46 / 15.86 | — | `9.06e-16` |

  - **Honest Trade-offs**: `O3` wins sharply on non-local parity/Clifford workloads (`05_nontrivial_routing: 6 → 2`, `c0036: 12 → 9` at `B=1` / `10 → 7` at `B=4+skak`, `parity_cascade_3q: 20 → 7`, `hamiltonian_pauli_3q: 12 → 6`, `zx_hadamard_cancel_3q: 4 → 0`) and cuts `hh133_routed_ising_200` depth by **`-21.3%`** (`1345 → 1059`, `rzz 187 → 185`, `cz 2304 → 2424`, `843.26 ms` vs `624.30 ms`), while pre-routing topology-blind ZX rewriting regresses `c0076_logical_swap_stress_5q_ring` (`22 → 35` CX at `B=1`, `22 → 33` CX at `B=4+skak`), leaving `O2` as the default.
- **Previously Shipped in `v0.7.0` (Roadmap v4.0 Stage `V4-S03`, Phases 98–103)**:
  - **Calibration Provenance, Crosstalk & `BoxBoundary` (`2453717`, [`ADR-0010`](./docs/decisions/ADR-0010-calibration-fidelity-dd.md))**: Extends `TargetCalibration` backward-compatibly with `MetricKind` / `MetricValue<T>` provenance accessors, sparse canonical `zz_crosstalk_hz`, and strict `Operation::BoxBoundary` timing-region annotations (`Ns` vs `Dt` vs `Stretch`, opaque to every optimizer pass). Uncalibrated presets (`heavy_hex_27/65/127/133/156`, `heron_line_5_fractional`) keep all calibration/timing fields strictly `None`.
  - **Sub-Millisecond Log-Infidelity Dijkstra & Analytical $F_{\text{est}}$ (`3c79261`)**: All-pairs log-infidelity edge-weight matrix (`heavy_hex_156` in **`0.554 ms` min / `0.571 ms` med**) plus analytical independent-error `AnalyticalFidelityEstimator` (explicitly a proxy, **not** density-matrix simulation).
  - **Calibration-Aware `max-fidelity` Routing (`0985bcf` + `v0.7.0` cut-escape fix)**: Upgrades `WeightedPlacer`, `VF2PostLayout`, and SABRE (`fast.rs` ↔ reference `SabreHeuristic` parity verified; `--routing-objective max-fidelity`, fail-closed on uncalibrated targets; `--threads 1 == --threads 4` byte-identical SHA-256). Adds normalized `swap_edge_weight` scaling and a guaranteed-progress hop-distance release escape for full-width heterogeneous Heavy-Hex cuts.
  - **Qiskit `BackendV2.target` Calibration Bridge (`8b6794f`)**: Adds `extract_target_from_qiskit_target` / `extract_target_from_qiskit_backend` inside isolated `crates/qcc-python/` with exact unit conversions (`s → µs` for `T1`/`T2`, `s → ns` for durations, `Hz → GHz` for frequency), strict `None` preservation, faulty/disabled qubit exclusion, and `estimated_fidelity` exposure (`18/18` `pytest` pass).
  - **Scheduled Idle-Window Dynamical Decoupling (`a77e16b`)**: Adds opt-in `DynamicalDecouplingPass` (`--dd-sequence <none|xx|xy4>`, Python `dd_sequence="xx"|"xy4"`) lowering phase-neutral `XX` and `XY4`/`DD-4` (`global_phase += π`, zero virtual-Z frame drift, zero makespan blowup, strict `BoxBoundary`/`Measure`/`Reset`/`Barrier`/unknown-timing guards) plus $O(1)$/`O(n log n)` `AsapScheduler` and sweep-line `ScheduleValidator` fast paths.
- **Previously Shipped in `v0.6.5` (Roadmap v4.0 Stage `V4-S02`, Phases 92–97)**:
  - **Bounded `ParameterDomain::Interval` & Heron `133q`/`156q` Topologies (`c634f68`, [`ADR-0009`](./docs/decisions/ADR-0009-fractional-native-kak.md))**: Freezes canonical $R_{ZZ}(\theta) = \exp(-i\frac{\theta}{2} Z\otimes Z)$ matrix/simulation (preserving `GateCatalog::lookup("rzz").is_none()`), adds fail-closed `Interval` legality (`T0008`, including rejecting unresolved symbolic params on bounded ops), and ships uncalibrated `heavy_hex_133` (`133q`, `150` edges), `heavy_hex_156` (`156q`, `176` edges), their `*_fractional` variants, and `heron_line_5_fractional` (all timing/error fields strictly `None`).
  - **Pure-Rust `CZ`-Native KAK Lowering & `CZ`-Only SWAP Routing (`507a5e0`)**: Direct `0/1/2/3-CZ` synthesis absorbing basis-change Hadamards before `RzSx` lowering (`1,000`-case $U(4)$ worst error `2.29e-15`; `-46` 1Q gates vs. naive wrapper) plus direct `CZ`-only physical SWAP expansion in SABRE.
  - **Fractional `RZZ(θ)` Weyl-Chamber Synthesis & `(0, π/2]` Folding (`d01b0da`)**: Pure-Rust `TwoQubitNativeBasis::CzRzz` lowering (`1,000`-case $U(4)$ worst error `2.05e-15`; `500`-case 1-entangler optimal worst error `1.36e-15`) with exact angle folding (`X⊗I` flip, `π`/`2π` spinor phase, `RZZ(π/2) = e^{-iπ/4}(S⊗S)CZ`) and zero-angle snapping so every emitted `rzz(θ)` strictly satisfies `0 < θ ≤ π/2`.
  - **Compact `SingleQubitBasis::RzSxRx` & OpenQASM 3 `rzz` Preamble (`1b1a56c`)**: Native `rx(θ)` 1Q lowering (`500`-case $U(2)$ worst error `1.27e-15`, respecting optional `[0, π]` domains), pulse-aware Stage 4.5 fusion, and automatic `gate rzz(theta) a, b { cx a, b; rz(theta) b; cx a, b; }` QASM3 preamble emission.
  - **Heron PyO3 Bridge & Independent Fractional Oracle (`a6ce408`)**: Wires Heron presets and `OP_RZZ`/`OP_RX`/`OP_CZ` round-tripping through batched FFI in `crates/qcc-python/` (`12/12` `pytest`) and adds `tools/independent_oracle/tests/test_fractional_oracle.py` (`5/5` tests / `18/18` subtests, worst error `1.52e-15`, ancilla leakage `0.0`).
- **Previously Shipped in `v0.6.0` (Roadmap v4.0 Stage `V4-S01`, Phases 86–91)**:
  - **Threshold-Gated `Rayon` Parallelism (`38ad71c`, default `parallel` feature)**: Parallelizes `WeightedPlacer` candidate anchor sweeps (`n >= 40 && anchors >= 80`, **`6.54×`** faster on `heavy_hex_127`: `52.21 → 7.99 ms`) and `MultiCandidateSearchRunner` (`B >= 2 && (n >= 12 || 2Q >= 32)` without cumulative budget caps, **`2.1×–2.9×`** faster at `B=4` across `12q–127q`) with bit-identical `--threads 1` vs. `--threads N` determinism and clean `--no-default-features` compilation.
  - **Deterministic `VF2Layout` & `VF2PostLayout` (`bc319dd`)**: Pure-safe-Rust bounded subgraph isomorphism (`call_limit = 50,000`, $O(V \log V + E)$ degree-sequence pre-pruning aborts dense `127q` & `K_5` in `< 5 ms` with `calls_used = 0`), exact `0`-SWAP embeddings on embeddable linear/ring/grid/Heavy-Hex subgraphs (`--vf2-layout`), and calibration-scored post-routing subgraph remapping (`--vf2-post-layout`) updating every operation plus `initial_layout`/`final_layout` (explicitly preserving `None` for uncalibrated targets).
  - **Opt-In Post-KAK Candidate Scoring (`631c448`, `--score-after-kak`)**: Re-scores the top-`K` legal multi-candidate routes *after* Stage 4/4.5 KAK consolidation and native-`RzSx` 1Q fusion, consuming the winning candidate directly with zero duplicate lowering work. On Phase 70 `B=4`, cuts **`278 → 266 CX`** (`-12 CX`, **`3 / 10 / 5` W/T/L vs. Qiskit O2's `261 CX`** — first net wins on `c0034`, `c0036`, and `c0074`).
  - **Batched Opcode PyO3 FFI & GIL Release (`a66163a`)**: Adds `compile_circuit_batched` (`u16` opcode table + flat CSR buffers + singleton Qiskit gate reconstruction), releases the Python GIL via PyO3 `0.29.0` `py.detach(...)` across all Rust compilation entrypoints, plumbs V4-S01 kwargs (`threads`, `use_vf2_layout`, `vf2_post_layout`, `score_after_kak`, `post_kak_top_k`), and cuts `heavy_hex_127` Python marshaling overhead from `~99.4 ms` (`v0.5.1`) to **`69.8 ms`** (`-29.8%`, `69.1 ms` in P90 trials).
- **Previously Shipped in `v0.5.1` (WP13–WP14 Compact `RzSx` & Post-KAK 1Q Fusion)**:
  - **Minimal `0/1/2-SX` `RzSx` Lowering (`src/synthesis/single_qubit.rs`)**: Exact minimal-gate single-qubit synthesis in `{rz, sx}` (`0` gates for scalar identity, `1 rz` for diagonal $Z$-rotations, `<= 3` gates / `1 sx` for $|\theta - \pi/2| \le \epsilon$, `[sx, sx]` / `<= 3` gates for $\theta \approx \pi$ flips, and outer/zero-angle `rz` elision for general $U(2)$) with spinor-tracked global phase (`< 1e-12`).
  - **Stage 4.5 Batched Native-`RzSx` 1Q Fusion (`src/optimizer/passes/one_qubit_fusion.rs`, `src/compiler/pipeline.rs`)**: Collapses colliding 1Q tails/heads across neighboring KAK blocks into one minimal `0/1/2-sx` sequence via `replace_sequences_batch`, eliminating the `690 -> 774` `v0.5.0` KAK depth overhead (`774 -> 601` aggregate depth on Phase 70 `B=1`, `3,425 -> 3,237` on `heavy_hex_127`) with zero CX regressions and faster pure-Rust compilation (`2.64 ms` Phase 70 median, `802.9 ms` on `heavy_hex_127`).
- **Previously Shipped in `v0.5.0` (WP9–WP12 Performance Overhaul)**:
  - **Dense Flat-Array Placement & Zero-Clone SABRE Routing (`7e661fb`)**: Rewrote `WeightedPlacer` with incremental `logical_affinity` and flat distance lookups, eliminated per-SWAP `combined_coupling_graph()` calls, introduced a dense flat-array zero-clone `LookaheadSet` and in-place layout tracking inside `src/routing/sabre/fast.rs`, and deferred `CircuitGraph` (`StableDiGraph`) materialization exclusively to the winning forward pass — cutting `heavy_hex_127` Stage 3 routing from `12,172 ms` (`v0.4.0` WP9) down to `366.31 ms` (and `465.07 ms` in WP10).
  - **Batched Single-Rebuild Optimizer & IR DAG Scans (`907a1ef`)**: Converted `RotationMergePass`, `OneQubitFusionPass`, `IdentityEliminationPass`, `InverseCancellationPass`, and `KakResynthesisPass` to lazy `CircuitTransaction::begin` and single-batch `replace_sequences_batch` DAG rebuilds per sweep; switched `deterministic_topological_order` to dense `Vec` in-degrees + `BinaryHeap<Reverse<OperationId>>`; added zero-allocation neighbor/wire/legality helpers and Stage 4 fast paths — cutting `heavy_hex_127` Stage 1 from `1,874.74 ms` to `26.89 ms` and achieving sub-second pure-Rust end-to-end compilation on `heavy_hex_127` (`621.72 ms` pure Rust CLI; `855.8 ms` pure-Rust kernel via `qcc_py`, `14.4x` faster than `v0.4.0`'s `12,355.3 ms`).
- **Previously Shipped in `v0.4.0` (WP5–WP8)**:
  - **Pure-Rust KAK $U(4)$ Two-Qubit Resynthesis Default `true` ([`ADR-0007`](./docs/decisions/ADR-0007-kak-two-qubit-resynthesis.md))**: Stage 4.5 post-routing 2Q block consolidation lowers contiguous multi-CX physical blocks to minimal `0/1/2/3-CX` synthesis using zero new crates (`--no-kak-resynthesis` to opt out).
  - **Grid & IBM-Style Heavy-Hex Topologies (`27q`, `65q`, `127q`)**: `grid:<R>x<C>`, `heavy_hex_27`, `heavy_hex_65`, and `heavy_hex_127` presets with truthful `skipped_exceeds_qubit_limit` verification reporting above 16 qubits.
  - **Isolated PyO3 FFI & Qiskit 2.6 Plugin ([`ADR-0008`](./docs/decisions/ADR-0008-pyo3-qiskit-plugin.md))**: Separate `crates/qcc-python/` workspace exposes in-memory `compile_circuit`, `compile_qasm`, `QccTranspilePass`, `compile_with_qcc`, and `PassManagerStagePlugin` (`routing_method="qcc"`), while keeping root `qcc` 100% pure Rust.
- **Preserved Historical Baseline (Checkpoint: Phase 59)**: Milestones M1–M6 (Phases 1–59) complete and verified.
- **Active Engineering Plan (Roadmap v3.1, Phases 60–85)**: Milestones M7–M10 & M12 complete and accepted; Milestone M11 skipped per governance.
- **Completed v3.1 Milestones**:
  - **Milestone M7 — Independent Verification Oracle v0.2** (Phases 60–70, Sessions 1–5 complete & accepted)
  - **Milestone M8 — Compiler Introspection and Diagnostics** (Phases 71–73 complete & accepted)
  - **Milestone M9 — Multi-Candidate Routing Improvements** (Phases 74–77 complete & accepted)
  - **Milestone M10 — Evidence-Selected Optimizer Improvements** (Phases 78–81 evaluated & accepted)
  - **Milestone M12 — Integrated Upgrade Acceptance** (Phase 85 complete & accepted)
- **Governance Exclusions**:
  - **Milestone M11 (Phases 82–84, Bounded Hardware Profiles)**: **Explicitly SKIPPED** per project governance decision.

### Preserved Baseline (Phases 1–59)
- **Milestone M1**: Bell Vertical Slice (Phases 1–11; see [Milestone M1 Report](./docs/project-state/reports/milestone-m01.md))
- **Milestone M2**: Compiler Foundations & OpenQASM 3 Frontend (Phases 12–27; see [Milestone M2 Report](./docs/project-state/reports/milestone-m02.md))
- **Milestone M3**: Verified Logical Optimizer (Phases 28–36; see [Milestone M3 Report](./docs/project-state/reports/milestone-m03.md))
- **Milestone M4**: Generic Target & Basis Translation (Phases 37–43; see [Milestone M4 Report](./docs/project-state/reports/milestone-m04.md))
- **Milestone M5**: Logical-to-Physical Mapping & Routing (Phases 44–53; see [Milestone M5 Report](./docs/project-state/reports/milestone-m05.md))
- **Milestone M6**: Scheduling & Integrated Compilation (Phases 54–59; see [Milestone M6 Report](./docs/project-state/reports/milestone-m06.md))

### Active Continuation Milestones (Roadmap v3.1: Phases 60–85)
- **Milestone M7 *(Completed — v0.2 Gate Accepted)***: Independent Verification Oracle (Phases 60–70, executed in 5 sessions; see [`tools/independent_oracle/README.md`](./tools/independent_oracle/README.md) and [Milestone M7 Report](./docs/project-state/reports/milestone-m07.md))
- **Milestone M8 *(Completed — Diagnostics Gate Accepted)***: Compiler Introspection and Diagnostics (Phases 71–73; see [Milestone M8 Report](./docs/project-state/reports/milestone-m08.md))
- **Milestone M9 *(Completed — Routing Search Gate Accepted)***: Multi-Candidate Routing Improvements (Phases 74–77; see [Milestone M9 Report](./docs/project-state/reports/milestone-m09.md))
- **Milestone M10 *(Completed — Optimizer Gate Accepted)***: Evidence-Selected Optimizer Improvements (Phases 78–81; see [Milestone M10 Report](./docs/project-state/reports/milestone-m10.md))
- **Milestone M11 *(Explicitly Skipped)***: Bounded Hardware Profiles (Phases 82–84; skipped per project governance; see [Milestone M11 Report](./docs/project-state/reports/milestone-m11.md))
- **Milestone M12 *(Completed — Integrated Acceptance)***: Integrated Upgrade Acceptance and Roadmap Closeout (Phase 85; see [Milestone M12 Report](./docs/project-state/reports/milestone-m12.md))

---

## Independent Verification Oracle v0.2 (Milestone M7)

QCC includes an isolated, CI-enforced Qiskit verification oracle under [`tools/independent_oracle/`](./tools/independent_oracle/README.md) ([`independent-oracle.yml`](./.github/workflows/independent-oracle.yml)). Python and Qiskit are never dependencies of `qcc-core` or normal Rust execution (`cargo test` / `cargo build`).

- **Semantic & Clean-Ancilla Verification**: `1,080 / 1,080` distinct deterministic corpus circuits passed (`836` exhaustive full-$2^m$ unitary comparisons + `244` explicitly labeled non-exhaustive seeded statevector checks; max amplitude error `2.29e-15`; residual ancilla population `0.0`).
- **Fault Sensitivity**: `40 / 40` injected mutations across `17` fault families detected correctly (`0` undetected semantic defects).
- **Fair Matched-Basis In-Process Qiskit Benchmark (`18` workloads × `5` trials, basis `{rz, sx, cx}`)**:
  - Measured in-process via `compile_with_qcc` (`qcc-py 0.6.0` PyO3 release wheel, batched FFI) vs. `qiskit.transpile(..., optimization_level=2)` (`qiskit 2.6.2`). Both compilers achieved **`100% PASS`** (`18 / 18` workloads, `90 / 90` trials; worst QCC amplitude error `9.23e-16` at $B=1$, `6.41e-16` at $B=4$ / `B=4 + postKAK`) with strict ADR-0001 clean-ancilla compliance.
  - **Fairness Disclosures**: QCC default (`B=1`) runs deterministic SABRE; `qiskit 2.6.2` (`optimization_level=2`, seeds `1000..1004`) runs **20 internal randomized SABRE layout/swap trials** per call (`equal_internal_compute_budget = false`).
  - **CX, Depth & Latency Summary (`v0.6.0` vs. Qiskit O2; `v0.5.1` baseline `B=1`: `293 CX / depth 601 / 2.64 ms rust / 3.25 ms Py`)**:
    - KAK OFF (`B=1`, `kak=False`): **330 CX**, depth **565**, median `2.59 ms` pure Rust (`3.16 ms` full Python), W/T/L `0 / 7 / 11`, worst error `5.01e-16`.
    - `v0.6.0` Default (`B=1`, `kak=True`): **293 CX** (**-37 CX / -11.2%** vs KAK OFF), depth **`601`**, median **`2.72 ms`** pure Rust / **`3.38 ms`** full Python (`85.59 ms` / `99.68 ms` sum) — **`5.79x` / `4.66x` faster median** than Qiskit O2 (`15.75 ms`), W/T/L **`0 / 10 / 8`**.
    - Opt-in `KAK + B=4` (`routing_objective="min-swaps"`): **278 CX** (**-52 CX / -15.8%** vs KAK OFF), depth **`575`**, median `5.83 ms` pure Rust (`6.51 ms` full Python), `2.70x` / `2.42x` faster median than Qiskit O2, W/T/L **`0 / 12 / 6`**.
    - Opt-in `KAK + B=4 + score_after_kak=True` (`top_k=4`): **`266 CX`** (**-64 CX / -19.4%** vs KAK OFF, within **`+5 CX` / `+1.9%`** of Qiskit O2's `261 CX`), depth **`597`** (`+22` depth trade-off vs. `B=4` `575`), median `7.25 ms` pure Rust (`8.04 ms` full Python; `212.71 ms` / `227.25 ms` sum vs `252.62 ms` for Qiskit O2), **`2.17x` / `1.96x` faster median** than Qiskit O2, W/T/L **`3 / 10 / 5`** (`c0034`: `8 vs 10`, `c0036`: `10 vs 12`, `c0074`: `5 vs 7`).
    - Qiskit O2 (`20` internal trials): **261 CX**, depth **568**, median `15.75 ms` (`252.62 ms` total across 18 workloads), worst error `9.04e-16`.

| Workload ID | Target | Width ($n \to m$) | KAK OFF $B=1$ CX | `v0.6.0` $B=1$ CX / D | `v0.6.0` $B=4$ CX / D | `B=4 + postKAK` CX / D | Qiskit O2 CX / D | `B=1` Rust / Py ms | `B=4+PK` Rust ms | Qiskit O2 ms | Best QCC vs Qiskit CX Delta |
|---|---|:---:|:---:|:---:|:---:|:---:|:---:|---:|---:|---:|:---:|
| `02_cx_both_directions` | linear | $2 \to 2$ | 2 | 1 / 7 | 1 / 7 | 1 / 7 | 1 / 9 | 0.48 / 0.77 | 1.03 | 6.55 | **0 (TIE)** |
| `03_bell_pair` | linear | $2 \to 2$ | 1 | 1 / 4 | 1 / 4 | 1 / 4 | 1 / 4 | 0.22 / 0.52 | 0.47 | 6.25 | **0 (TIE)** |
| `04_logical_swap` | linear | $2 \to 2$ | 0 | 0 / 3 | 0 / 3 | 0 / 3 | 0 / 3 | 0.39 / 0.69 | 0.86 | 7.20 | **0 (TIE)** |
| `05_nontrivial_routing` | linear | $3 \to 3$ | 6 | 6 / 9 | 6 / 9 | 6 / 9 | 4 / 14 | 0.57 / 0.91 | 1.20 | 10.95 | +2 |
| `06_nonzero_global_phase_spare_ancilla` | linear | $1 \to 2$ | 0 | 0 / 3 | 0 / 3 | 0 / 3 | 0 / 3 | 0.24 / 0.52 | 0.51 | 6.23 | **0 (TIE)** |
| `07_qft4_showcase_linear` | linear | $4 \to 4$ | 21 | 17 / 42 | 17 / 42 | 17 / 41 | 15 / 34 | 4.65 / 5.57 | 9.23 | 16.56 | +2 |
| `08_qft4_showcase_ring` | ring | $4 \to 4$ | 18 | 16 / 34 | 16 / 34 | 16 / 34 | 16 / 29 | 3.63 / 4.38 | 8.28 | 15.22 | **0 (TIE)** |
| `09_parameterized_bound` | linear | $3 \to 3$ | 2 | 2 / 6 | 2 / 6 | 2 / 6 | 2 / 6 | 0.47 / 0.87 | 1.09 | 7.40 | **0 (TIE)** |
| `c0011_qft_like_nonadjacent_4q_ring` | ring | $4 \to 4$ | 18 | 16 / 34 | 16 / 34 | 16 / 34 | 16 / 30 | 3.90 / 4.67 | 9.40 | 16.10 | **0 (TIE)** |
| `c0034_ghz_entanglement_6q_linear` | linear | $6 \to 6$ | 14 | 14 / 20 | 14 / 20 | **8** / 33 | 10 / 17 | 1.79 / 2.38 | 6.22 | 15.40 | **-2 (WIN)** |
| `c0036_logical_swap_stress_6q_linear` | linear | $6 \to 6$ | 12 | 12 / 19 | 12 / 19 | **10** / 23 | 12 / 22 | 4.35 / 5.12 | 11.15 | 16.19 | **-2 (WIN)** |
| `c0037_random_layered_dense_6q_linear` | linear | $6 \to 6$ | 60 | 54 / 91 | **48** / 78 | **48** / 74 | 48 / 81 | 13.68 / 15.08 | 33.77 | 21.51 | **0 (TIE)** |
| `c0066_ghz_entanglement_4q_linear` | linear | $4 \to 4$ | 3 | 3 / 10 | 3 / 10 | 3 / 10 | 3 / 10 | 1.00 / 1.48 | 2.43 | 8.79 | **0 (TIE)** |
| `c0068_logical_swap_stress_4q_linear` | linear | $4 \to 4$ | 25 | 23 / 45 | 23 / 45 | 23 / 45 | 20 / 47 | 4.92 / 5.93 | 12.24 | 18.93 | +3 |
| `c0069_random_layered_dense_4q_linear` | linear | $4 \to 4$ | 69 | 61 / 123 | **52** / 110 | **52** / 110 | 52 / 110 | 10.62 / 12.66 | 33.31 | 24.40 | **0 (TIE)** |
| `c0074_ghz_entanglement_5q_ring` | ring | $5 \to 5$ | 7 | 7 / 10 | 7 / 10 | **5** / 16 | 7 / 10 | 1.82 / 2.27 | 4.97 | 16.28 | **-2 (WIN)** |
| `c0076_logical_swap_stress_5q_ring` | ring | $5 \to 5$ | 26 | 22 / 53 | 22 / 53 | 22 / 53 | 20 / 51 | 12.92 / 14.13 | 31.42 | 19.23 | +2 |
| `c0077_random_layered_dense_5q_ring` | ring | $5 \to 5$ | 46 | 38 / 88 | 38 / 88 | **36** / 92 | 34 / 88 | 19.97 / 21.73 | 45.14 | 19.43 | +2 |
| **Aggregate Total / Median** | — | — | **330** (d 565) | **293** / **601** | **278** / **575** | **266** / **597** | **261** / **568** | **2.72 / 3.38 ms** | **7.25 ms med** (212.71 sum) | **15.75 ms med** (252.62 sum) | **+5 CX (B=4+PK)** / **3W-10T-5L** |

### Heavy-Hex `27q` / `65q` / `127q` In-Process Scaling (`v0.5.1` vs. `v0.6.0` vs. Qiskit O2, 3 Trials Each)

Deterministic layered random 2Q circuits compiled on uncalibrated `{rz, sx, cx}` Heavy-Hex coupling maps (`O2`, `elide_swaps=True`, `kak_resynthesis=True`) vs. `qiskit 2.6.2` `O2`:

| Topology | Input CX | `v0.5.1` $B=1$ (Rust / Py ms) | `v0.6.0` $B=1$ (CX / D, Rust / Py / Marsh ms) | `v0.6.0` $B=4$ Rayon (CX / D, Rust / Py / Marsh ms) | Qiskit O2 (CX / D, ms) | Best QCC vs Qiskit CX Delta | Target Legality |
|---|---:|---:|---|---|---|---|---:|
| `heavy_hex_27` ($27$q) | 200 | 37.7 / 51.0 | 1,451 / 592 (`43.4 / 53.2 / 9.7`) | **1,441 / 521** (`50.7 / 59.0 / 8.4`) | 1,386 / 523 (`64.4`) | +55 (+4.0%, **-2 depth**) | 100% Legal |
| `heavy_hex_65` ($65$q) | 500 | 211.2 / 258.9 | 6,409 / 1,298 (`231.5 / 265.4 / 34.0`) | **6,383 / 1,309** (`261.1 / 298.1 / 31.0`) | 6,379 / 1,246 (`199.6`) | **+4 (+0.06%)** | 100% Legal |
| `heavy_hex_127` ($127$q) | 1,000 | 802.9 / 902.3 | 20,004 / 3,237 (`849.3 / 919.2 / 69.8`) | **19,995 / 2,680** (`1,184.9 / 1,263.1 / 78.7`) | 19,634 / 2,480 (`839.8`) | +361 (+1.84%) | 100% Legal |

- **Honest Scaling Assessment**:
  - **Batched FFI Marshaling Drop**: On `heavy_hex_127` (`~23,577` physical ops), Python+Qiskit DAG marshaling dropped from `~99.4 ms` (`v0.5.1`) to **`69.8 ms`** (`-29.8%`).
  - **Single-Candidate (`B=1`) vs. Multi-Candidate (`B=4` Rayon)**: Single-candidate `heavy_hex_127` runs serial inside `fast_route_single_pass` and `KakResynthesisPass` (`849.3 ms` rust / `919.2 ms` Python vs. `839.8 ms` Qiskit O2 — essentially parity at `1.09×` full Python). With `B=4`, Rayon parallelizes all 4 candidates so `heavy_hex_127` takes only `1,263.1 ms` full Python (`+37.4%` wall-clock over `B=1` for 4× candidates!) while cutting depth **`3,237 → 2,680` (`-17.2%`)**. On `heavy_hex_27`, both `B=1` (`53.2 ms`) and `B=4` (`59.0 ms`) beat Qiskit O2 (`64.4 ms`), and `B=4` beats Qiskit O2 depth (`521 vs. 523`). On `heavy_hex_65`, `B=4` lands within **`+4 CX` (`+0.06%`)** of Qiskit O2 (`6,383 vs. 6,379`).
  - **Explicit Scope & Calibration Caveats**: Topologies are uncalibrated (`None` for unknown timing/error metrics, never defaulted to zero); `>16q` circuits report `verification_status="skipped_exceeds_qubit_limit"` alongside mandatory `TargetLegalityValidator` enforcement; and `--score-after-kak` remains opt-in (`default: false`) due to its modest depth trade-off on Phase 70 (`575 → 597`).

### Heron Fractional Matched-Basis Benchmarks (`v0.6.5` vs. Qiskit `2.6.2` O2/O3, 3 Trials Each)

Measured in-process via `QccTranspilePass` (`qcc-py 0.6.5`) vs. `qiskit.transpile(..., optimization_level=2/3)` on matched `{rz, sx, x, rx, cz, rzz}` targets (`target/v4_s02_v065_bench/heron_v065_results.json`):

> **Honest Fairness & Domain Disclosure**: QCC enforces Heron's strict bounded domain **`0 < θ ≤ π/2`** (`0` out-of-domain `rzz` gates across every workload below), whereas Qiskit's `RZZGate` accepts arbitrary angles (so most Qiskit-emitted `rzz` gates fall outside `(0, π/2]`). Qiskit O2/O3 also run 20 internal randomized trials (`equal_internal_compute_budget = false`). All Heron timing/error metadata remains strictly `None`.

#### Suite A — `heron_line_5_fractional` (Full `Statevector` Equivalence `< 1e-12` + `ADR-0001`)

| Workload | QCC `CZ`-Only (2Q / D, Rust / Py ms) | QCC Fractional (2Q = `cz+rzz` / D, Rust / Py ms, OOD) | Qiskit O2 (2Q = `cz+rzz` / D, ms, OOD) | Qiskit O3 (2Q = `cz+rzz` / D, ms, OOD) |
|---|---|---|---|---|
| `qaoa_4q_on_5q` | 18 / 78 (`6.35 / 7.12`) | **9** (`0+9`) / **22** (`5.03 / 5.82`, **0** OOD) | 9 (`0+9`) / 23 (`9.19`, 9 OOD) | 9 (`0+9`) / 23 (`9.33`, 9 OOD) |
| `ising_mixed_5q` | 7 / 37 (`5.29 / 5.91`) | **4** (`1+3`) / **12** (`3.96 / 4.46`, **0** OOD) | 4 (`0+4`) / 15 (`7.50`, 4 OOD) | 4 (`0+4`) / 14 (`8.96`, 4 OOD) |
| `qft4_on_5q` | 24 / 95 (`6.42 / 7.37`) | 18 (`12+6`) / 51 (`6.23 / 7.28`, **0** OOD) | **14** (`6+8`) / **37** (`14.24`, 7 OOD) | **14** (`6+8`) / **37** (`12.75`, 7 OOD) |

*(Worst QCC fractional statevector amplitude error across Suite A: `2.30e-15`.)*

#### Suite B — Heron `133q` & `156q` (100% Legal; `>16q` `skipped_exceeds_qubit_limit`)

| Workload | QCC `CZ`-Only (2Q / D, Rust / Py ms) | QCC Fractional (2Q = `cz+rzz` / D, Rust / Py ms, OOD) | Qiskit O2 (2Q = `cz+rzz` / D, ms, OOD) | Qiskit O3 (2Q = `cz+rzz` / D, ms, OOD) |
|---|---|---|---|---|
| `hh133_native_ising_2p` (`133q`) | 600 / 400 (`107.6 / 122.6`) | **300** (`0+300`) / 105 (`70.7 / 80.1`, **0** OOD) | 300 (`0+300`) / 101 (`32.1`, 300 OOD) | 300 (`0+300`) / **100** (`49.7`, 300 OOD) |
| `hh156_native_ising_2p` (`156q`) | 704 / 454 (`144.4 / 164.0`) | **352** (`0+352`) / 112 (`88.2 / 100.9`, **0** OOD) | 352 (`0+352`) / 113 (`34.4`, 352 OOD) | 352 (`0+352`) / **109** (`56.4`, 352 OOD) |
| `hh133_routed_ising_200` (`133q`) | 2,657 / 1,449 (`462.5 / 516.6`) | 2,491 (`2,304+187`) / 1,345 (`458.1 / 511.5`, **0** OOD) | 2,072 (`1,827+245`) / **461** (`111.4`, 237 OOD) | **2,026** (`1,773+253`) / 584 (`145.9`, 247 OOD) |
| `hh156_routed_ising_200` (`156q`) | 2,620 / 1,319 (`517.1 / 567.4`) | 2,456 (`2,265+191`) / 1,285 (`476.2 / 540.1`, **0** OOD) | 2,172 (`1,914+258`) / **468** (`131.1`, 246 OOD) | **1,928** (`1,689+239`) / 484 (`149.5`, 228 OOD) |

*(Honest gap note: on routed random 200-CX Ising workloads, QCC fractional cuts 2Q count by `-166` / `-164` vs. `QCC CZ-only` while enforcing strict `(0, π/2]`, but trails Qiskit O2/O3 in 2Q count, depth, and compile time because QCC currently routes decomposed `cx; rz; cx` without pre-routing 2Q `RZZ` recognition.)*

- **`v0.6.5` Phase 70 Regression Check (`{rz, sx, cx}`, `18/18` `< 1e-12`)**: `B=1 (KAK ON)` **`293 CX / depth 601`** (`2.36 ms` med rust, worst error `1.02e-15`); `B=4 + score_after_kak=True` **`266 CX / depth 597`** (`6.09 ms` med rust, worst error `1.09e-15`) — exact gate-for-gate parity with `v0.6.0`.

### Calibrated Routing & Dynamical Decoupling Benchmarks (`v0.7.0` vs. Qiskit `2.6.2` O2/O3, 3 Trials Each)

> **Important Disclaimer**: `F_est` is an **analytical independent-error proxy** ($\prod_g(1-\epsilon_g)\prod_m(1-\epsilon_{\text{ro}})\prod_q e^{-t_{\text{idle}}/T_2}$) evaluated identically on every QCC and Qiskit output using the same deterministic **synthetic** (`Estimated`) target calibration (`0.3%–0.5%` clean 2Q vs. `5%–9%` hot 2Q, `0.03%–0.06%` 1Q, `0.8%–4%` readout, `T1=120–220 µs`, `T2=80–160 µs`, `sx=x=rx=32 ns`, `cx=cz=rzz=280 ns`, `measure=800 ns`). It is **NOT** density-matrix or open-system noise simulation. Uncalibrated QCC presets keep all calibration/timing fields strictly `None`.

#### Suite A — Exact-Verified Calibrated `12q` Ring (`Statevector < 1e-12` + `ADR-0001`, Worst Err `≤ 9.04e-16`)

| Workload | QCC `min-swaps` (`F` / 2Q / D) | QCC `max-fid B=1` (`F` / 2Q / D) | QCC `max-fid B=4` (`F` / 2Q / D) | QCC `max-fid B=4 + XY4` (`F` / DD / Idle % / D) | Qiskit O2 (`F` / 2Q / D) | Qiskit O3 (`F` / 2Q / D) |
|---|---|---|---|---|---|---|
| `ghz_6q_on_12q` | 0.650 / 5 / 8 | **0.940** / 5 / 8 | **0.940** / 5 / 8 | **0.940** / 0 / — / 8 | **0.940** / 5 / 8 | 0.939 / 5 / 8 |
| `qaoa_6q_on_12q` | 0.168 / 22 / 38 | 0.785 / 27 / 37 | **0.826** / 22 / 38 | 0.821 / 48 / **95.3%** / 56 | 0.784 / 25 / 39 | 0.784 / 25 / 39 |
| `qft_6q_on_12q` | 0.017 / 51 / 77 | **0.688** / 45 / 84 | **0.688** / 45 / 84 | 0.680 / 88 / **97.6%** / 122 | 0.671 / 47 / 65 | 0.671 / 47 / 65 |
| `rand_layered_6q_on_12q` | 0.010 / 58 / 71 | 0.579 / 68 / 88 | 0.591 / 67 / 88 | 0.575 / 192 / **99.7%** / 150 | **0.697** / 55 / 59 | **0.697** / 55 / 59 |

#### Suite B — Calibrated Heavy-Hex Scaling (`27q`/`65q`/`127q` Eagle & `133q` Heron, 100% Legal)

| Workload | QCC `min-swaps` (`F` / 2Q / Rust ms) | QCC `max-fid B=1` (`F` / 2Q / Rust ms) | QCC `max-fid B=4` (`F` / 2Q / Rust ms) | QCC `max-fid B=4 + XY4` (DD / Idle % / Rust ms) | Qiskit O2 (`F` / 2Q / ms) | Qiskit O3 (`F` / 2Q / ms) |
|---|---|---|---|---|---|---|
| `hh27_island_12q` | 1.42e-5 / 188 / 8.1 | 5.19e-2 / 240 / 11.4 | 5.19e-2 / 240 / 12.8 | 712 / **99.8%** / 67.4 | 2.95e-1 / 153 / 22.0 | **3.17e-1** / 147 / 27.1 |
| `hh27_layered_27q` | 1.03e-14 / 782 / 29.8 | 1.63e-19 / 919 / 44.3 | 2.06e-18 / 906 / 51.8 | 2,640 / **99.8%** / 615.0 | **7.07e-14** / 750 / 38.3 | 6.63e-14 / 744 / 41.2 |
| `hh65_layered_65q` | 5.32e-70 / 3,088 / 117.7 | 4.57e-67 / 3,639 / 195.7 | 4.57e-67 / 3,639 / 250.6 | 9,152 / **99.9%** / 7,888 | **1.96e-52** / 2,746 / 104.5 | 5.36e-53 / 2,719 / 114.8 |
| `hh127_layered_127q` | 5.20e-259 / 9,512 / 547.5 | 3.00e-238 / 10,403 / 606.3 | 2.18e-215 / 9,970 / 941.2 | 24,848 / **99.9%** / 77,381 | **1.04e-156** / 7,671 / 544.9 | 4.91e-161 / 7,742 / 809.6 |
| `hh133_heron_ising_133q` | 1.23e-120 / 4,472 / 1,125 | 1.84e-110 / 5,108 / 1,862 | 3.99e-117 / 4,995 / 2,929 | 6,164 / **99.9%** / 27,226 | 3.48e-76 / 3,658 / 292.6 | **3.71e-76** / 3,572 / 502.8 |

- **Honest Assessment**:
  - **Wins**: On `12q` chips, QCC `max-fidelity` lifts `F_est` up to **56.8×** over `min-swaps` and beats Qiskit O2/O3 on `ghz_6q` (`0.940` tie/win), `qaoa_6q` (`0.826 vs 0.784`), and `qft_6q` (`0.688 vs 0.671`). On `hh27_island_12q`, `hh65`, `hh127`, and `hh133`, `max-fidelity` delivers dramatic `F_est` lifts over `min-swaps` (`+21` to `+44` orders of magnitude on `hh127`, `+10` on `hh133`, `3,650×` on `hh27_island_12q`), and `XY4` covers **`95.3%–99.9%`** of all interior idle time while preserving exact global-phase-inclusive unitary equivalence.
  - **Honest Losses / Future Work**: On full-width Heavy-Hex layered circuits (`hh27`/`hh65`/`hh127`/`hh133`) and `rand_layered_6q_on_12q`, Qiskit O2/O3 still achieve lower 2Q count, depth, and higher `F_est` (and `hh127` `XY4` scheduling/validation takes `77s` due to remaining `to_output` / `generate_timeline` / validator overhead on ~50k ops; `py_ms` includes local ASAP `F_est` evaluation). Also `hh27_layered_27q` shows `max-fidelity` adding extra SWAPs (`906 vs 782`) that offset its error-avoidance gain under this uniform-hot-cut profile.
- **`v0.7.0` Phase 70 Regression Check (`{rz, sx, cx}`, `18/18` `< 1e-12`, all `estimated_fidelity is None`)**: `B=1 (KAK ON)` **`293 CX / depth 601`** (`2.17 ms` med rust, worst error `9.23e-16`); `B=4 + score_after_kak=True` **`266 CX / depth 597`** (`5.69 ms` med rust, worst error `6.41e-16`).

### Why QCC Closed Most of the Gap — and Where Losses Remain

1. **Logical SWAP Elision ([`ADR-0006`](./docs/decisions/ADR-0006-logical-swap-elision.md), `v0.3.0`)**: Eliminated `-48 CX` by composing explicit logical SWAPs into layout permutations.
2. **Stage 4.5 Post-Routing KAK $U(4)$ Resynthesis ([`ADR-0007`](./docs/decisions/ADR-0007-kak-two-qubit-resynthesis.md), `v0.4.0` Default)**: Eliminated another `-37 CX` at $B=1$ (`-2,010 CX` across the 1,080-circuit corpus) by re-synthesizing post-routing multi-CX two-qubit blocks into optimal `0/1/2/3-CX` Cartan decompositions, raising Phase 70 ties from 7 to **10 workloads** (`12` at $B=4$).
3. **Compact `RzSx` & Post-KAK Native 1Q Fusion (`v0.5.1`)**: Cut Phase 70 `B=1` aggregate depth from `774 -> 601` (`-22.4%`, within `+5.8%` of Qiskit O2's `568`; `B=4` at `575`) and `heavy_hex_127` depth from `3,425 -> 3,237`, removing the 1Q depth penalty from KAK resynthesis.
4. **Remaining Honest Losses**:
   - **Entanglement Tree Restructuring (`c0034`)**: QCC still emits +4 CX on `c0034` where Qiskit restructures the logical GHZ star graph into a linear cascade.
   - **SABRE Search Gap**: On dense workloads without $B=4$ (`c0068`, `c0076`, `c0077`, `05_nontrivial_routing`), Qiskit's 20 internal randomized trials still find fewer router SWAPs (`equal_internal_compute_budget = false`).

---

## Python & Qiskit 2.6 Integration (`crates/qcc-python`)

`crates/qcc-python/` is a standalone `cdylib` PyO3 crate (`qcc-py 1.1.1`) that links against root `qcc` without adding any Python/Qiskit dependency to the Rust library or CLI:

```python
from qiskit import QuantumCircuit, transpile
from qiskit.transpiler import CouplingMap
from qcc_py import compile_with_qcc

qc = QuantumCircuit(4)
qc.h(0)
qc.cx(0, 3)

# Direct in-memory compilation with QCC (Stage 4.5 KAK enabled by default)
cm = CouplingMap.from_line(4, bidirectional=True)
phys_qc = compile_with_qcc(qc, coupling_map=cm, routing_candidates=4)

# Or use QCC inside Qiskit's PassManager via the registered routing stage plugin
qiskit_qc = transpile(qc, coupling_map=cm, basis_gates=["rz", "sx", "cx"], routing_method="qcc")
```

### Composable 4-Stage Qiskit 2.x Plugins & Multi-Vendor Targets

`qcc-py` registers QCC under all four core Qiskit 2.x transpiler stage plugin groups (`layout_method="qcc"`, `routing_method="qcc"`, `translation_method="qcc"`, `optimization_method="qcc"`), which can be used together or mixed freely with Qiskit built-in stages:

```python
from qiskit import QuantumCircuit, transpile
from qiskit.circuit import Parameter
from qiskit.circuit.library import CZGate, Measure, Reset, RXGate, RZGate, SXGate, XGate
from qiskit.transpiler import Target

# 2x2 Google-style grid target with native {rz, sx, x, rx, cz}
theta = Parameter("theta")
target = Target(num_qubits=4)
q1 = {(i,): None for i in range(4)}
for gate in (RZGate(theta), SXGate(), XGate(), RXGate(theta), Measure(), Reset()):
    target.add_instruction(gate, q1)
edges = {(u, v): None for u, v in [(0, 1), (1, 0), (0, 2), (2, 0), (1, 3), (3, 1), (2, 3), (3, 2)]}
target.add_instruction(CZGate(), edges)

qc = QuantumCircuit(4)
qc.h(0)
qc.cx(0, 3)

compiled = transpile(
    qc,
    target=target,
    optimization_level=2,
    layout_method="qcc",
    routing_method="qcc",
    translation_method="qcc",
    optimization_method="qcc",
    seed_transpiler=42,
)
print(compiled.count_ops(), compiled.layout.initial_index_layout(filter_ancillas=True))
```

Supported multi-vendor hardware targets (available across the `qcc` CLI `--target`, Rust builders, `qcc-py`, and `qcc-wasm`):

| Target Preset | Topology | Native 2Q Basis |
|---|---|---|
| `google_grid_cz:<R>x<C>` | 2D grid (`R×C`) | `cz` (`{rz, sx, x, rx, cz}`) |
| `google_grid_iswap:<R>x<C>` | 2D grid (`R×C`) | `iswap` (`{rz, sx, x, rx, iswap}`) |
| `ion_rxx:<N>` (`trapped_ion_rxx`) | All-to-All (`N` qubits) | `rxx(θ)` (`{rz, sx, x, rx, rxx}`) |
| `ion_rzz:<N>` (`trapped_ion_rzz`) | All-to-All (`N` qubits) | `rzz(θ)` (`{rz, sx, x, rx, rzz}`) |
| `neutral_atom_kings:<R>x<C>` | 8-neighbor King's grid (`R×C`) | `cz` (`{rz, sx, x, rx, cz}`) |
| `heavy_hex_27_ecr` | 27q Heavy-Hex | `ecr` (`{rz, sx, x, ecr}`) |
| `heavy_hex_127_ecr` | 127q Heavy-Hex | `ecr` (`{rz, sx, x, ecr}`) |

### Qiskit V2 Primitives (`StatevectorSampler`) Quickstart

```python
from qiskit import QuantumCircuit
from qiskit.primitives import StatevectorSampler
from qiskit.transpiler import CouplingMap, PassManager
from qcc_py import QccTranspilePass

qc = QuantumCircuit(3)
qc.h(0)
qc.cx(0, 2)
qc.measure_all()

cm = CouplingMap.from_line(3, bidirectional=True)
pm = PassManager([QccTranspilePass(coupling_map=cm, opt_level=2)])
isa_qc = pm.run(qc)

result = StatevectorSampler(seed=42).run([isa_qc], shots=1024).result()
counts = result[0].data.meas.get_counts()
print(counts)  # {'101': 509, '000': 515}
```

---

## Multi-Candidate Routing Search (Milestone M9)

Milestone M9 introduces opt-in multi-candidate routing search (`--routing-candidates <N>`, `--routing-objective <OBJ>`), exploring diverse placement and routing trajectories while preserving strict target legality and baseline non-regression:

- **Candidate Evaluation & Ranking**: Evaluates candidates under a strict lexicographic comparator: `valid_target > objective_cost > total_swaps > total_depth > candidate_id`.
- **Baseline Provenance & Fallback Guarantee**: Candidate 0 is always generated by the deterministic baseline configuration and marked `is_baseline: true`. Candidate 0 is retained as a fallback; tie-breaking strictly favors lower candidate ID.
- **Benchmark Performance ($B \in \{1, 4, 8, 16\}$, 288 compilations, 96 unique physical circuits)**:
  - **Verification**: `96 / 96 PASS` independent Qiskit oracle verification with 100% ADR-0001 clean-ancilla compliance.
  - **Trajectory Diversification**: On non-trivial topologies (e.g. ring), multi-candidate search explores distinct routing trajectories and reduces SWAP counts.
  - **Default Policy**: Because multi-candidate search increases compilation time roughly linearly with candidate count ($\approx 8.7\times$ at $B=16$), single-candidate routing ($B=1$) remains the universal default. Multi-candidate routing is opt-in for users prioritizing physical circuit quality over compile latency.

---

## Evidence-Selected Optimizer Improvements (Milestone M10)

Milestone M10 introduces the `CommutativeTwoQubitCancellationPass` (`--enable-commutative-cancellation`), addressing the two-qubit gate count deficit identified in the Phase 70 Qiskit baseline:

- **Mathematical Foundations**: Implements forward topological DAG reachability to cancel identical adjacent or commuting two-qubit gates ($CX(c, t) \cdot CX(c, t) = I$, $CZ(a, b) \cdot CZ(b, a) = I$). Commutation checks along control/target wires isolate classical hazards (RAW, WAR, WAW) and non-unitary barriers (`Barrier`, `Measure`, `Reset`).
- **Comparative Benchmark Results (130 circuits × 3 trials, Treatment B vs Control A)**:
  - **Net Physical Reductions**: **538 net physical gates saved** (across 59 improved circuits), **160 net two-qubit gates saved** (63 cancelled logical pairs), **14 router SWAPs saved** (across 10 circuits), and **286 circuit depth reduction**.
  - **Independent Oracle Verification**: **`260 / 260 PASS`** (130/130 Control A + 130/130 Treatment B; max amplitude error $< 10^{-15}$; 100% ADR-0001 clean ancilla zero-state compliance).
- **Mandatory Empirical Qualifications**:
  - *Stage Attribution Unavailable*: For the 378 non-two-qubit eliminated gates: "Observed aggregate reduction; exact stage-level causal attribution unavailable." (160 gates are directly eliminated 2Q gates).
  - *Wall-Clock Timing*: Timing overhead is preliminary and modest (mean pass duration: 0.15 ms; overall runtime multiplier $\approx 1.00\times$).
  - *Routing Interactions*: In 3 dense ring-topology cases, commutative reordering altered the front-layer DAG and slightly increased router SWAPs (+1 to +4 SWAPs).
  - *Release Decision*: In accordance with evidence-based governance, `enable_commutative_cancellation` remains **opt-in** (default `false`) pending future topology-aware thresholding.

---

## Prerequisites & Installation

QCC requires a **stable Rust toolchain** (1.80 or newer). Nightly features are strictly prohibited.

To install stable Rust via `rustup`:
```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
rustup default stable
rustup component add rustfmt clippy
```

---

## Clean-Build Quickstart

After cloning the repository, build, test, and run the CLI version command without manual configuration:

```bash
# 1. Clone repository
git clone https://github.com/000jitendra000/QCC_Quantum_Circuit_Compiler.git
cd QCC_Quantum_Circuit_Compiler

# 2. Build the project
cargo build

# 3. Verify the CLI binary
cargo run -- --version
# Output: qcc 0.5.1

# 4. Run the automated test suite (including golden & proptest property tests)
PATH="$PWD/.venv/bin:$PATH" cargo test

# 5. Run formatting and linting validation
cargo fmt --check
cargo clippy --all-targets -- -D warnings

# 6. Compile an OpenQASM 3 file with pass diagnostics or large topologies
cargo run -- compile examples/routing.qasm --target linear --pass-summary
cargo run -- compile examples/routing.qasm --target grid:3x3 --stats
cargo run -- compile examples/routing.qasm --target heavy_hex_27 --stats
cargo run -- compile examples/routing.qasm --target linear --no-kak-resynthesis --stats

# 7. Compile with multi-candidate routing search
cargo run -- compile examples/routing.qasm --target ring --routing-candidates 4 --routing-objective min-swaps

# 8. Compile with evidence-selected commutative two-qubit cancellation
cargo run -- compile examples/commutative_cancellation.qasm --target linear --enable-commutative-cancellation --stats
```

---

## Compiler CLI & Diagnostic Tooling (Milestones M8–M10)

The `qcc compile` subcommand provides comprehensive per-pass diagnostic and introspection tooling conforming to the `qcc.pass_diagnostic` v1.0.0 schema, alongside configurable routing search and optimization flags:

| Option | Argument | Description | Default |
|---|---|---|---|
| `-O, --opt-level` | `<0\|1\|2\|3>` | Optimization aggressiveness level (0 = none, 1 = basic, 2 = standard, 3 = aggressive) | `2` |
| `--target` | `<TARGET>` | Target topology (`linear`, `ring`, `grid:<R>x<C>`, `heavy_hex_27`, `heavy_hex_65`, `heavy_hex_127`, `heavy_hex_133`, `heavy_hex_156`, `heavy_hex_27_ecr`, `heavy_hex_127_ecr`, `google_grid_cz:<R>x<C>`, `google_grid_iswap:<R>x<C>`, `ion_rxx:<N>`, `ion_rzz:<N>`, `neutral_atom_kings:<R>x<C>`) | `None` (frontend only) |
| `--elide-swaps` / `--no-elide-swaps` | *(none)* | Enable or disable logical SWAP elision into layout permutations ([`ADR-0006`](./docs/decisions/ADR-0006-logical-swap-elision.md)) | `true` |
| `--kak-resynthesis` / `--no-kak-resynthesis` | *(none)* | Enable or disable post-routing KAK two-qubit block resynthesis ([`ADR-0007`](./docs/decisions/ADR-0007-kak-two-qubit-resynthesis.md)) | `true` (off at `-O0`) |
| `--pass-report` | `<FILE>` | Export `qcc.pass_diagnostic` JSON report array to `<FILE>` | `None` |
| `--inspect-pass` | `<ID>` | Print comprehensive human-readable diagnostic report for pass `<ID>` to `stderr` | `None` |
| `--pass-summary` | *(none)* | Print concise ASCII table of pass order, status, duration, deltas, and verification to `stderr` | `false` |
| `--pass-diagnostics` | `<MODE>` | Diagnostic mode preset: `'basic'`, `'metrics'`, `'fingerprints'`, `'standard'`, `'full'` | `'basic'` when diagnostics requested |
| `--pass-metrics` | *(none)* | Collect before/after circuit snapshot metrics | `false` |
| `--pass-fingerprints` | *(none)* | Compute SHA-256 circuit representation fingerprints | `false` |
| `--pass-verify` | *(none)* | Run in-tree unitary equivalence verification hooks | `false` |
| `--emit-manifest` | `<FILE>` | Write machine-readable `qcc.compile_manifest` JSON manifest | `None` |
| `--routing-candidates` | `<N>` | Number of routing candidates to explore (opt-in multi-candidate search; requires `--target`) | `1` |
| `--routing-objective` | `<OBJ>` | Candidate evaluation objective: `'min-swaps'` (default), `'min-depth'`, `'min-cx'`, `'min-gates'` | `'min-swaps'` |
| `--enable-commutative-cancellation` | *(none)* | Enable commutative two-qubit ($CX/CZ$) cancellation pass (opt-in) | `false` |
| `--stats` | *(none)* | Print compilation statistics (gates, depth, SWAPs) to `stderr` | `false` |

---

## Dynamic Circuits, QIR 2.0 Adaptive Profile & FTQC Companion (`qcc-ftqc`)

QCC compiles structured dynamic OpenQASM 3 and Qiskit `2.6` circuits (`if`/`else`, `while`, `switch`, bounded `for` unrolling, and mid-circuit `measure`/`reset`) with intra-block `O1`–`O3` optimization, calibration-weighted branch-join reconciliation, and fail-closed static-target capability checks (`ADR-0012`):

- **OpenQASM 3 Bounded `for` Unrolling**: `for int i in [start:end]`, `[start:step:end]` (inclusive `end`, non-zero signed step), and `{v0, v1, ...}` sets up to `MAX_FOR_UNROLL_ITERATIONS = 4096`; untyped `for`, `break`, and `continue` remain fail-closed (`E0005`).
- **Mid-Circuit `measure`/`reset` Fallback**: Straight-line circuits with mid-circuit `measure`/`reset` (no `ControlFlow`) route cleanly via single-pass forward SABRE under `O0`–`O3`.
- **QIR 2.0 Adaptive Profile (`--emit-qir adaptive`)**: Emits opaque-`ptr` LLVM 20 IR with `"irreversible"` declarations, accurate `!llvm.module.flags` (`qubit_resetting`, `backwards_branching`, `irreversible_result_interpretation`), monotonic static result-slot tracking across straight-line re-measurements, and an upgraded verifier checking CFG reachability, iterative dominator sets, strict SSA dominance, and static resource bounds.
- **Small-Circuit Dynamic Verification**: `compile_dynamic()` runs exact `enumerate_dynamic_branches` (`1 - TVD >= 1 - 1e-9`) when `verification.enabled` and `num_physical <= 6` (returning `SkippedExceedsQubitLimit` above 6q).

```python
from qiskit import QuantumCircuit
from qiskit.circuit import IfElseOp, Measure, WhileLoopOp
from qiskit.circuit.library import CXGate, Reset, RZGate, SXGate, XGate
from qiskit.transpiler import Target
from qcc_py import compile_dynamic_with_qcc, simulate_dynamic_with_qcc

t = Target(num_qubits=5)
p1 = {(q,): None for q in range(5)}
p2 = {(i, i + 1): None for i in range(4)} | {(i + 1, i): None for i in range(4)}
for gate, props in [(RZGate(0.0), p1), (SXGate(), p1), (XGate(), p1), (CXGate(), p2), (Measure(), p1), (Reset(), p1)]:
    t.add_instruction(gate, props)
t.add_instruction(IfElseOp, name="if_else")
t.add_instruction(WhileLoopOp, name="while_loop")

qc = QuantumCircuit(3, 3)
qc.x(0); qc.h(1); qc.cx(1, 2); qc.cx(0, 1); qc.h(0)
qc.measure(0, 0); qc.measure(1, 1)
with qc.if_test((qc.clbits[1], 1)): qc.x(2)
with qc.if_test((qc.clbits[0], 1)): qc.z(2)
qc.measure(2, 2)

compiled, info = compile_dynamic_with_qcc(qc, target=t, opt_level=2)
counts = simulate_dynamic_with_qcc(compiled, shots=256, seed=42)
assert info["is_legal"] and all(k.startswith("1") for k in counts)
print(f"legal={info['is_legal']} shots={sum(counts.values())} outcomes={sorted(counts)}")
```

For fault-tolerant compilation — pure-Rust Ross–Selinger/`Gridsynth` `Rz(theta)` synthesis, `4-T` measurement-assisted logical-AND Toffoli/`CCZ` gadgets, `T`-par & zero-ancilla Pauli-`T` optimization, the Litinski distillation factory catalog, the joint rotated surface-code spacetime estimator, and `PBC` rotation compression — see [`crates/qcc-ftqc/README.md`](./crates/qcc-ftqc/README.md).

---

## Compilation Pipeline Overview

The compilation workflow transforms logical quantum circuits into physically executable schedules through strictly verified stages:

```mermaid
flowchart LR
    Frontend["Rust Builder /\nOpenQASM 3"] --> QccIR["QccIR\nDependency DAG"]
    QccIR --> Opt["Logical\nOptimizer"]
    Opt --> Trans["Target Basis\nTranslation"]
    Trans --> Route["Placement &\nSABRE Routing"]
    Route --> Legal["Target Legality\nValidator"]
    Legal --> Sched["Physical\nScheduler"]
    Sched --> Backend["Simulation /\nOpenQASM Export"]
```

---

## Authoritative Specification & Documentation

Active engineering direction follows **Roadmap v3.1** (`QCC_Quantum_Circuit_Compiler_Engineering_Roadmap_v3.1.docx`, 12 November 2026) for **Phases 60–85 (Milestones M7–M12)**. Phases 1–59 (Milestones M1–M6) were completed against `QCC_Quantum_Circuit_Compiler_Engineering_Roadmap(1).docx` (preserved in [`docs/source/original-roadmap.docx`](./docs/source/original-roadmap.docx), superseded beyond Phase 59 by Roadmap v3.1).

### Architectural Knowledge Base
- [**00. Project Charter**](./docs/00-project-charter.md): Product thesis, Phase 59 checkpoint, v3.1 release horizons, scope boundaries, and deferred tracks.
- [**01. Architecture Overview**](./docs/01-architecture-overview.md): Subsystems, `tools/independent_oracle/` layout, and dependency policy.
- [**02. Formal Semantics & Contracts**](./docs/02-formal-semantics-and-contracts.md): Little-endian qubit indexing ($q_0$ is LSB), column vectors, circuit multiplication order ($B \cdot A$), global phase tracking, wire effects, and QccIR data contracts.
- [**03. Compilation Pipeline**](./docs/03-compilation-pipeline.md): Pipeline ordering rules, pass manager contracts, and verification modes.
- [**04. Correctness & Verification**](./docs/04-correctness-and-verification.md): Unitary equivalence with one common global phase, numerical tolerances, and the M7 independent Qiskit oracle policy.
- [**05. Target, Routing, & Layout**](./docs/05-target-routing-and-layout.md): Generic target model, injective layouts, baseline router vs SABRE, and ADR-0001.
- [**06. Simulator Design**](./docs/06-simulator-design.md): In-place $\mathcal{O}(2^n)$ amplitude kernels, terminal sampling, and deferred dynamic/density specifications.
- [**07. Milestones & Critical Path**](./docs/07-milestones-and-critical-path.md): Active v3.1 critical path, Milestones M1–M12, and the M7 five-session plan.
- [**08. Risks & Deferred Scope**](./docs/08-risks-and-deferred-scope.md): Risk register, deferred features, and accepted v3.1 continuation decisions.
- [**09. Engineering Glossary**](./docs/09-glossary.md): Detailed terminology definitions.

### Compiler Milestone Roadmap

- [**Roadmap Overview**](./docs/roadmap/README.md)
- [**Phase Index (Phases 1–85)**](./docs/roadmap/phase-index.md)
- **Preserved Historical Baseline (Phases 1–59 / Checkpoint: Phase 59)**:
  - [Milestone M1: Bell Vertical Slice (Phases 1–11)](./docs/roadmap/phases-001-011.md)
  - [Milestone M2: Compiler Foundations & QASM Frontend (Phases 12–27)](./docs/roadmap/phases-012-027.md)
  - [Milestone M3: Verified Logical Optimizer (Phases 28–36)](./docs/roadmap/phases-028-036.md)
  - [Milestone M4: Generic Target & Basis Translation (Phases 37–43)](./docs/roadmap/phases-037-043.md)
  - [Milestone M5: Logical-to-Physical Mapping & Routing (Phases 44–53)](./docs/roadmap/phases-044-053.md)
  - [Milestone M6: Scheduling & Integrated Compiler (Phases 54–59)](./docs/roadmap/phases-054-059.md)
- **Active Continuation (Roadmap v3.1 — Phases 60–85 / Milestones M7–M12)**:
  - [Milestones M7–M12 & M7 Five-Session Plan (Phases 60–85)](./docs/roadmap/phases-060-085.md)

### Project State & Decisions
- [**Implementation Progress Ledger**](./docs/project-state/progress.md): Milestones M1–M10 & M12 completed; M11 skipped.
- [**ADR-0001: Strict Ancilla Zero-State Policy**](./docs/decisions/ADR-0001-ancilla-zero-state-policy.md): Explicit requirement that all unused physical qubits start and finish in $|0\rangle$.
- [**ADR-0003: Independent Oracle & Manifest Contract**](./docs/decisions/ADR-0003-independent-oracle-and-manifest-contract.md): Oracle isolation, domain boundary, and `qcc.compile_manifest` (`1.0.0`).
- [**ADR-0004: QASM3 Importer Register Collision Adapter**](./docs/decisions/ADR-0004-qasm3-importer-register-collision-fallback.md): Semantics-preserving AST register alpha-renaming for `qiskit-qasm3-import`.
- [**ADR-0005: Evidence-Selected Optimizer Priority**](./docs/decisions/ADR-0005-evidence-selected-optimizer-priority.md): Commutative two-qubit cancellation prioritization and proof obligations.
- [**ADR-0006: Logical SWAP Elision**](./docs/decisions/ADR-0006-logical-swap-elision.md): Zero-cost virtual permutation composition (`--elide-swaps`, default `true`).
- [**ADR-0007: Pure-Rust KAK Two-Qubit Resynthesis**](./docs/decisions/ADR-0007-kak-two-qubit-resynthesis.md): Stage 4.5 $U(4)$ Cartan resynthesis (`--kak-resynthesis`, default `true` in `v0.4.0`).
- [**ADR-0008: Isolated PyO3 FFI & Qiskit 2.6 Plugin**](./docs/decisions/ADR-0008-pyo3-qiskit-plugin.md): Zero-subprocess `crates/qcc-python/` bindings and `PassManagerStagePlugin`.

---

## Verification Scope & Limitations (Anti-Overclaim Boundaries)

1. **Finite Verification vs. Formal Proof**: The built-in unitary simulator and independent Qiskit verification oracle validate finite test suites and sampled states up to numerical tolerances ($< 10^{-12}$ / $< 10^{-14}$). These tests provide high confidence in compiler behavior across evaluated workloads, but do not constitute formal machine-checked correctness proofs for infinite circuit classes.
2. **Statevector Width Ceiling (`> 16` Qubits)**: For targets above `16` physical qubits (`heavy_hex_27`, `heavy_hex_65`, `heavy_hex_127`), `TargetLegalityValidator` remains strictly enforced on every gate and coupling edge, while full-$2^m$ statevector equivalence verification is explicitly skipped and reported as `skipped_exceeds_qubit_limit` (never claimed as verified).
3. **Empirical Benchmarks vs. Global Optimality**: Routing and optimization algorithms are heuristic. While SWAP elision, multi-candidate search, and KAK resynthesis demonstrate empirical CX reductions on tested corpora, QCC makes no claim of global optimality across arbitrary quantum circuits.
4. **Hardware Modeling & Unknown Quantities**: Calibration data, gate fidelities, and execution durations not specified in standard topology presets are modeled explicitly as unknown (`None`), never assumed to be zero.
5. **Explicitly Deferred Features**:
   - Noise simulation and density-matrix state representations.
   - Dynamic control-flow execution (mid-circuit measurement collapse and quantum trajectories).
   - Matrix product state (MPS) simulation.
   - Remote quantum cloud provider adapters and execution services.

---

## Agent Guidelines & Workflow

AI coding agents and human contributors must consult:
1. [**AGENTS.md**](./AGENTS.md): Core agent rules, M7 implementation decisions, and roadmap anti-drift governance.
2. [**Project Invariants Rule**](./.agents/rules/qcc-project-invariants.md): Non-negotiable workspace invariants.
3. [**Phase & Session Execution Workflow**](./.agents/workflows/qcc-phase-execution.md): Step-by-step execution protocol.

---

## Primary Technology Stack

- **Primary Language**: Rust (Stable toolchain)
- **Error Modeling**: `thiserror` (Typed top-level error hierarchy)
- **Property Testing**: `proptest` (Property-based invariant testing)
- **Graph Engine**: `petgraph` (`StableDiGraph` behind typed QccIR abstraction, Milestone M1)
- **Complex Arithmetic**: `num-complex` (`Complex64`, Milestone M1)
- **Random Number Generation**: `rand` (Seeded deterministic RNG, Milestone M1)
- **Text Interchange**: OpenQASM 3.0 supported subset

---

## Support & Maintenance

- **Bug Reports & Questions**: Open an issue on [GitHub Issues](https://github.com/000jitendra000/QCC_Quantum_Circuit_Compiler/issues).
- **Maintenance & Stability**: QCC is actively maintained under the [Semantic Versioning `1.x` policy](./docs/SEMVER_POLICY.md) across `qcc`, `qcc-py`, `qcc-capi`, `qcc-ftqc`, and `qcc-wasm` (`experimental-qldpc` remains quarantined behind an opt-in feature flag).
- **Code of Conduct**: Participation is governed by the Contributor Covenant v2.1 in [`CODE_OF_CONDUCT.md`](./CODE_OF_CONDUCT.md).
