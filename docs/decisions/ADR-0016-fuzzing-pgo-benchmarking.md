# ADR-0016: Differential/Metamorphic Fuzzing, Offline Profiling/PGO & RAM-Bounded Benchmarking

- **Status**: Accepted (Stage `V4-S09`, `v0.9.8` — Phase 134 contract frozen; Phases 135–139 scheduled)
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
