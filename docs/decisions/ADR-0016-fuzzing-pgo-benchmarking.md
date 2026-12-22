# ADR-0016: Differential/Metamorphic Fuzzing, Offline Profiling/PGO & RAM-Bounded Benchmarking

- **Status**: Accepted & Implemented (`v0.9.8`, Stage `V4-S09`, Phases `134–139` complete)
- **Date**: 2026-12-21
- **Deciders**: QCC Core Engineering
- **Extends**: Verification rigor of `ADR-0003`/`ADR-0004` (independent oracle) and `ADR-0001` (clean ancillas) across Stages `V4-S01`..`V4-S08` (`v0.9.5`).

---

## 1. Context & Verified Offline Toolchain Disclosures (`2026-12-21`)

Stage `V4-S09` (`v0.9.8`, Phases `134–139`) hardens QCC ahead of `v1.0.0` through differential fuzzing, metamorphic testing, dynamic/QIR/KAK/C-API fuzzing, hotspot profiling/PGO guidance, and matched-basis large-scale benchmarking. A live offline environment probe established the following ground truth:

| Tool / Package | Status | Sanctioned Stage `V4-S09` Strategy |
|---|---|---|
| `rustc 1.97.0`, `cargo`, `clippy`, `rustfmt` | **Present** | Primary build, lint, test, and offline `[[bench]]` toolchain |
| `gcc`, `g++`, `make` | **Present** | C99 ASan/UBSan/LSan fuzz stress (`crates/qcc-capi/tests/fuzz_capi.c`) |
| Host RAM / CPUs (`7.5 GiB` RAM, `6.2 GiB` avail, `18` CPUs) | **Present** | Strictly RAM-bounded benchmarks (`<= 16q` statevector only) |
| `.venv`: `qcc-py 0.9.5`, `qiskit 2.6.2`, `qiskit-qasm3-import 0.6.0`, `openqasm3 1.0.1`, `numpy 2.5.4`, `scipy 1.18.1`, `jsonschema 4.26.0` | **Present** | Differential, metamorphic, dynamic, QIR, and matched-basis benchmark runner |
| `llvm-profdata` (`llvm-tools-preview`) | **Absent offline** | Do NOT fabricate PGO numbers; measure `-C target-cpu=native` offline and ship ready-to-run `maturin build --pgo` CI recipe |
| `cargo-fuzz` / libFuzzer, `perf`, `hyperfine`, `cargo-flamegraph`, `valgrind` | **Absent offline** | Run existing `[[bin]]` `fuzz_lexer`/`fuzz_parser` + seeded pure-Rust KAK 4×4 + C ASan fuzzers + zero-dep bench-local counting `GlobalAlloc` |
| `benchpress`, `mqt.bench`, `hypothesis` | **Absent offline** | Build deterministic local `Benchpress`-style & 4-level `MQT` (`alg`/`indep`/`nativegates`/`mapped`) suite in `tools/independent_oracle/benchmarks/s09_suite.py` |

Zero new external Cargo crates and zero `pip install` operations are permitted in Stage `V4-S09`.

---

## 2. Frozen Contracts

### 2.1 Seedability, Determinism & Replayability
- Every fuzz generator, metamorphic mutator, and benchmark runner MUST take an explicit integer seed (`u64` / Python `int`).
- Any failure MUST print the exact seed, failing target/optimization level, error metric, and a copy-pasteable 1-command replay CLI.
- All Rust/Python collections iterated during generation, shrinking, or reporting must be deterministic (zero unordered `HashMap`/`HashSet` iteration).

### 2.2 Differential Fuzzing & Delta-Debugging (`tests/fuzz/qdiff_runner.py`, Phase 134)
- Compares `qcc_py.compile_qasm` across **`O0, O1, O2, O3`** independently against Qiskit `2.6.2` `Statevector` simulation (and optionally Qiskit `transpile`), **never** invoking QCC's internal equivalence checker to establish pass/fail.
- Enforces:
  1. Little-endian qubit ordering (`q[0]` = LSB) and explicit `initial_layout` / `final_layout` normalization.
  2. One single common global phase across the entire $2^{n_{\text{phys}}}$ physical statevector (`max_amp_err < 1e-10`).
  3. Strict `ADR-0001` clean-ancilla population check on all spare physical qubits outside `final_layout` (`ancilla_leak < 1e-10`).
- Automated Zeller–Hildebrandt `ddmin` shrinker reduces any failing multi-gate OpenQASM 3 input over gate statements while keeping the OpenQASM 3 header and register declarations valid, emitting a minimal `.qasm` file + JSON metadata artifact.

### 2.3 Downstream Stage `V4-S09` Contracts (Phases 135–138)
- **Phase 135 (`tests/fuzz/morphq_mutator.py`)**: Implements 10 deterministic metamorphic relations (`MR1–MR10`) including `>16q` structural/inverse/determinism checks without statevector allocation, plus `--ci-smoke` 200-iteration mode (`< 30s`).
- **Phase 136 (`dynamic_fuzzer.py`, `fuzz_lexer`, `fuzz_parser`, KAK 4×4, C API ASan)**: Combined deterministic campaign `>= 10,000` iterations with `0` panics and `0` silent miscompilations.
- **Phase 137 (`benches/v4_s09_profile.rs`)**: Zero-dep bench-local counting `GlobalAlloc` (`0` `unsafe` in `src/`), top-3 measured hotspot fixes preserving byte-identical SHA-256 outputs, `-C target-cpu=native` measurement, and ready-to-run CI PGO recipe.
- **Phase 138 (`tools/independent_oracle/benchmarks/s09_suite.py`)**: Matched-basis, equal-trial (`N = 3`), RAM-bounded (`< 7.5 GiB` host safe) suite across 4 abstraction levels and large `27q–156q` targets publishing honest win/tie/loss tables.

---

## 3. Consequences
- Complete transparency on offline tool availability eliminates unverified or fabricated claims.
- Every failing case discovered during fuzzing leaves a minimal, replayable `.qasm` regression fixture.
- Root `Cargo.toml` / `src/` stay 100% pure safe Rust (`0` `unsafe`, zero Python/Qiskit/FTQC dependencies).

---

## 4. Verified `v0.9.8` Empirical Results & Pre-`1.0.0` Triage

- **Phase 136 Combined Deterministic Fuzz Campaign (`12,892` iterations, [`v4_s09_fuzz_report.md`](../benchmarks/v4_s09_fuzz_report.md))**:
  - `fuzz_lexer` (`4,000` + `14` edge), `fuzz_parser` (`4,000` + `19` edge), `fuzz_kak_and_capi` (`2,400`: `CX=1.555e-15`, `CZ=1.888e-15`, `RZZ=1.887e-15`), `fuzz_capi.c` ASan/UBSan/LSan (`2,000`: `242` compiles / `1,758` clean rejections), `qdiff_runner.py` (`192` across `O0–O3` vs. Qiskit `2.6.2`, `worst_err=3.944e-12`, `anc=0.0`), `morphq_mutator.py` (`200`, incl. `20` `>16q` `StabilizerState`), and `dynamic_fuzzer.py` (`100`, `min(1-TVD)=0.9141`).
  - **Result**: `0` crashes, `0` leaks, `0` UB, `0` silent miscompilations, and **`11/11` adversarial fault injections caught** (`4/4` `qdiff`, `4/4` `morphq`, `3/3` `dynamic`).
- **Phase 137 `127q`/`156q` Profiling & Top-3 Hotspot Optimizations ([`v4_s09_profile_and_pgo.md`](../benchmarks/v4_s09_profile_and_pgo.md))**:
  - **`-14.4%` to `-23.0%`** end-to-end wall-time reduction (`heavy_hex_127 O2 t=1: 756.08 → 644.01 ms`, `O2 t=4: 735.92 → 609.45 ms`, `O3 t=1: 1,641.44 → 1,404.35 ms`; `heavy_hex_156_frac O2 t=1: 14,728.38 → 11,347.92 ms`, `O2 t=4: 14,077.04 → 11,130.89 ms`).
  - Up to **`-594 MB` (`-16.9%`)** total bytes allocated (`156q O2`: `3.53 GB → 2.93 GB`; KAK stage alone `-673 MB`, `-30.3%`; SABRE reallocs `19,137 → 1,275`, `-93.3%`).
  - Discovered and fixed **3 latent convexity bugs** in pre-mutation `individual_replacements` batching across `pauli_network.rs`, `phase_polynomial.rs`, and `zx_simplify.rs`.
  - **Byte-identical OpenQASM 3 SHA-256 parity** preserved across all 6/6 E2E configs (`baseline`, `after`, and `-C target-cpu=native`).
  - **Offline PGO Status**: **Unmeasured offline** (`llvm-profdata` / `llvm-tools-preview` absent); ready-to-run 4-step CI PGO recipe published in `v4_s09_profile_and_pgo.md`.
- **Phase 138 `Benchpress`-Style & `MQT` 4-Level Benchmark Suite (`46` Comparisons, `N = 3`, [`v4_s09_benchmark_report.md`](../benchmarks/v4_s09_benchmark_report.md))**:
  - **Aggregate W/T/L (`QCC` vs. `Qiskit 2.6.2`, lower is better)**:
    - `2Q`: **`2 / 23 / 21`** (`Suite 1`: `0/19/11`, `Suite 2`: `2/4/10`)
    - `Depth`: **`8 / 15 / 23`** (`Suite 1`: `5/11/14`, `Suite 2`: `3/4/9`)
    - `median_ms`: **`37 / 0 / 9`** (`Suite 1`: **`26/0/4`**, `Suite 2`: **`11/0/5`**)
  - **Legality & Accuracy**: **`46/46` legal**, **`30/30` small-width `Statevector` PASS** (`worst_err = 1.49e-15`, `ancilla_leak = 0.0`), peak HWM **`255.2 MB`** (`< 3.4%` of `7.5 GiB`).
  - **Heron Fractional Strictness**: **`0`** out-of-domain `rzz` gates across every QCC workload vs. Qiskit **`9–71`** OOD `rzz` gates (`alg_qaoa_5q_heron`: `9`, `hh133_routed_ising_200`: `71/70`, `hh156_routed_ising_200`: `63/48`).
  - **Diagnostic Fixes & Final Surgical Tweaks**: Zero-`rz` Heron `((SX ⊗ SX) · CZ)^3 · e^{+i3π/2} = SWAP` cut `hh133_routed_ising_200` `rz` gates by **`~93%`** (`6,472 → 437`) and Heron depth by **`-42.5%` to `-44.2%`**; fast-fail `VF2Layout` enabled by default at `O2`/`O3` achieved **`0` SWAPs** on `mapped_random_9q_grid3x3` (beating Qiskit `O3` depth `26` vs. `27`); batched disjoint swaps in `CommutationReorderPass` cut `hh27 O3` by `-56.0%`, `hh65 O3` by `-57.4%`, and `hh127 O3` by `-40.4%` (`2,529.61 → 1,506.51 ms`).
  - **Honest Trade-offs & Pre-`1.0.0` Triage**: **`0` P0/P1** correctness, safety, memory-leak, or legality blockers remain across `V4-S01`–`V4-S09`. Post-`1.0.0` tracked items: (a) depth-blind Eagle/Heron `D_2Q` gap; (b) `B=1` vs. Qiskit internal multi-trial SABRE compute budget; (c) disjoint-swap batching trade-off (`hh65 O3` `2Q`: `6,245 → 6,442` vs. Qiskit `6,381`; `hamiltonian_pauli_3q`: `CX 12→6` → `12→10`, `err = 1.11e-15`); (d) observed Qiskit run-to-run variance on `hh127` (`O2`: `771.05 → 843.65 ms`, `O3`: `1,013.16 → 1,407.89 ms`); (e) offline-absent tools (`llvm-profdata`, `cargo-fuzz`, `perf`, `hyperfine`, `benchpress`, `mqt.bench`, `cmake`, `cbindgen`, `qir-runner`).
