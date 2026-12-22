# QCC Roadmap v4.0 — Stage `V4-S09` Atomic Execution Backlog (`v0.9.8`, Phases `134–139`)

- **Parent Roadmap**: [`docs/roadmap/roadmap-v4.0.md`](../roadmap-v4.0.md)
- **Architecture Decision**: [`docs/decisions/ADR-0016-fuzzing-pgo-benchmarking.md`](../../decisions/ADR-0016-fuzzing-pgo-benchmarking.md)
- **Baseline**: `main` at `76d6da8` (`tag: v0.9.5`, Stage `V4-S08` complete, `1,803` root + `5` `qcc-capi` + `21`/`25` `qcc-ftqc` Rust tests, `27` `pytest`, `17` independent oracles, `0` `unsafe` in `src/`, `crates/qcc-python/src/`, `crates/qcc-ftqc/src/`)
- **Structure**: `6` phases × `6` atomic tasks = **`36` tasks** × `4` verifiable checks = **`144` checks**
- **Offline Toolchain Reality (`2026-12-21` Probe)**:
  - **Present**: `rustc 1.97.0`, `cargo`, `clippy`, `rustfmt`, `gcc`, `g++`, `make`, `18` CPUs, `7.5 GiB` RAM (`6.2 GiB` available), `.venv` with `qcc-py==0.9.5`, `qiskit==2.6.2`, `qiskit-qasm3-import==0.6.0`, `openqasm3==1.0.1`, `numpy==2.5.4`, `scipy==1.18.1`, `jsonschema==4.26.0`.
  - **Absent Offline**: `llvm-profdata` (`llvm-tools-preview`), `cargo-fuzz`, `perf`, `hyperfine`, `cargo-flamegraph`, `valgrind`, `benchpress`, `mqt.bench`, `hypothesis` (documented with sanctioned pure-Rust/stdlib/Qiskit fallbacks in `ADR-0016`).
- **Two-Tier Verification Policy**: Phases `134–138` use **Tier 1 Fast Iteration Gate** only; Phase `139` runs the full **4-Crate Tier 2 Release Gate** prior to tagging `v0.9.8`.

---

## Phase 134 — Differential QCC `O0–O3` vs. Qiskit `2.6.2` Fuzzer & Delta-Debugging Shrinker (`V4-S09.P134`)

### `V4-S09.P134.T01` — Author `ADR-0016` & Expand Stage `V4-S09` Backlog
- **Prerequisites**: `V4-S08` complete (`v0.9.5` / `76d6da8`).
- **Target Files / Crates**: `docs/decisions/ADR-0016-fuzzing-pgo-benchmarking.md`, `docs/roadmap/v4/S09_tasks.md`.
- **API / Invariant Contract**: Freeze exact offline toolchain disclosures, seedable `u64` deterministic fuzzing & 1-command replay contract, common-global-phase + `ADR-0001` clean-ancilla differential comparator, 10 `MorphQ` metamorphic relations, offline profiling/PGO fallback policy, and RAM-bounded (`< 7.5 GiB` host) local Benchpress/MQT-style benchmark suite rules.
- **Tier 1 Command**: `test -f docs/decisions/ADR-0016-fuzzing-pgo-benchmarking.md && test -f docs/roadmap/v4/S09_tasks.md`
- **Rollback / Fallback**: Resolve contract ambiguities in `ADR-0016` before implementing runners.
- **Verifiable Checks**:
  - `V4-S09.P134.T01.C01`: `ADR-0016` documents exact offline probe results honestly (zero hallucinated tools).
  - `V4-S09.P134.T01.C02`: `ADR-0016` freezes differential/metamorphic/dynamic fuzzing, PGO, and benchmark comparability contracts.
  - `V4-S09.P134.T01.C03`: `S09_tasks.md` contains exactly 36 atomic tasks and 144 verifiable checks.
  - `V4-S09.P134.T01.C04`: Zero invented scope outside `V4-S09` Phases 134–139.

### `V4-S09.P134.T02` — Implement Deterministic Seedable OpenQASM 3 Circuit Generator (`tests/fuzz/qdiff_runner.py`)
- **Prerequisites**: `V4-S09.P134.T01`.
- **Target Files / Crates**: `tests/fuzz/__init__.py`, `tests/fuzz/qdiff_runner.py`.
- **API / Invariant Contract**: Build deterministic `generate_random_qasm(rng, num_qubits, num_gates, include_rotations=True)` emitting valid OpenQASM 3 circuits over `{x, y, z, h, s, sdg, t, tdg, rz, rx, ry, cx, cz, swap}` with explicit `u64` seed replay (`--seed <N>`).
- **Tier 1 Command**: `.venv/bin/python3 -m py_compile tests/fuzz/qdiff_runner.py`
- **Rollback / Fallback**: Keep generator strictly within QCC & Qiskit `2.6.2` shared semantic subset.
- **Verifiable Checks**:
  - `V4-S09.P134.T02.C01`: Same seed emits byte-identical OpenQASM 3 programs.
  - `V4-S09.P134.T02.C02`: Generated circuits cover 1Q Cliffords, `T`/`Tdg`, arbitrary rotations, `CX`, `CZ`, `SWAP`.
  - `V4-S09.P134.T02.C03`: Configurable qubit count, gate count, and target presets (`linear`, `ring`, `all_to_all`, spare ancillas).
  - `V4-S09.P134.T02.C04`: Zero external packages beyond `.venv` stdlib + `qiskit` + `qcc_py`.

### `V4-S09.P134.T03` — Implement Independent Differential Statevector Comparator (`O0–O3` vs. Qiskit `2.6.2`)
- **Prerequisites**: `V4-S09.P134.T02`.
- **Target Files / Crates**: `tests/fuzz/qdiff_runner.py`.
- **API / Invariant Contract**: Compile each generated circuit via `qcc_py.compile_qasm` across `opt_level in (0, 1, 2, 3)` AND independently via `qiskit.transpile`, simulate in Qiskit `Statevector` (little-endian qubit ordering), normalize `initial_layout`/`final_layout`, enforce strict common global phase (`< 1e-10`) AND `ADR-0001` full-$2^{n_{\text{phys}}}$ clean-ancilla population (`< 1e-10`), never calling QCC's internal equivalence checker.
- **Tier 1 Command**: `.venv/bin/python3 tests/fuzz/qdiff_runner.py --seed 134 --cases 16`
- **Rollback / Fallback**: Emit structured `MismatchRecord` with exact replay command and error metrics.
- **Verifiable Checks**:
  - `V4-S09.P134.T03.C01`: Checks all 4 optimization levels `O0, O1, O2, O3` per generated circuit.
  - `V4-S09.P134.T03.C02`: Enforces single common global phase across the entire statevector.
  - `V4-S09.P134.T03.C03`: Enforces `ADR-0001` spare physical ancilla `|0⟩` residual check (`< 1e-10`).
  - `V4-S09.P134.T03.C04`: Never invokes QCC's internal equivalence checker for oracle verdict.

### `V4-S09.P134.T04` — Implement Automated OpenQASM 3 Delta-Debugging Shrinker (`ddmin`)
- **Prerequisites**: `V4-S09.P134.T03`.
- **Target Files / Crates**: `tests/fuzz/qdiff_runner.py`.
- **API / Invariant Contract**: Implement Zeller–Hildebrandt `shrink_qasm(qasm_source, fails_predicate)` over gate statements preserving OpenQASM 3 header and register declarations, plus `write_regression_artifact(output_dir, record)` saving minimal `.qasm` and replay metadata JSON deterministically.
- **Tier 1 Command**: `.venv/bin/python3 -m unittest tests/fuzz/test_qdiff_runner.py -v`
- **Rollback / Fallback**: Preserve unshrunk reproducer cleanly if `ddmin` budget is exceeded.
- **Verifiable Checks**:
  - `V4-S09.P134.T04.C01`: Shrinks multi-gate failing `.qasm` deterministically to minimal trigger statement(s).
  - `V4-S09.P134.T04.C02`: Preserves valid OpenQASM 3 header and register declarations in shrunk output.
  - `V4-S09.P134.T04.C03`: Writes minimal `.qasm` + JSON replay metadata with exact `--seed` command.
  - `V4-S09.P134.T04.C04`: Reproducible output across repeated shrink runs.

### `V4-S09.P134.T05` — Add Targeted Differential & Fault-Injection Tests (`tests/fuzz/test_qdiff_runner.py`)
- **Prerequisites**: `V4-S09.P134.T03`, `V4-S09.P134.T04`.
- **Target Files / Crates**: `tests/fuzz/test_qdiff_runner.py`.
- **API / Invariant Contract**: Stdlib `unittest` suite exercising deterministic generator replay, live `60+` differential cases across `O0–O3` vs. Qiskit `2.6.2` (incl. spare physical ancilla targets), `>= 4` fault-injection mutations (flipped gate, wrong layout, residual ancilla population, corrupted global phase), and automated `ddmin` shrinking verification.
- **Tier 1 Command**: `.venv/bin/python3 -m unittest tests/fuzz/test_qdiff_runner.py -v`
- **Rollback / Fallback**: Capture and file minimal `.qasm` reproducer on any real compiler bug immediately.
- **Verifiable Checks**:
  - `V4-S09.P134.T05.C01`: Live `60+` differential cases pass across `O0, O1, O2, O3` (`worst_diff < 1e-10`).
  - `V4-S09.P134.T05.C02`: `4/4` adversarial fault injections detected by comparator.
  - `V4-S09.P134.T05.C03`: `ddmin` shrinks a 20-gate failing circuit to `<= 2` gates and writes valid `.qasm`.
  - `V4-S09.P134.T05.C04`: Deterministic seed replay produces byte-identical summary JSON.

### `V4-S09.P134.T06` — Phase 134 Tier 1 Verification Gate
- **Prerequisites**: `V4-S09.P134.T01`–`T05`.
- **Target Files / Crates**: All 4 workspaces + `tests/fuzz/`.
- **API / Invariant Contract**: Pass `fmt`, `clippy` (root, `qcc-python`, `qcc-capi`, `qcc-ftqc` default + `--all-features`), root `--no-default-features`, `S09_tasks.md` count verification (`36`/`144`), `test_qdiff_runner.py`, `0` `unsafe`, and `ROOT_PURE_RUST_OK`.
- **Tier 1 Command**: `.venv/bin/python3 -m unittest tests/fuzz/test_qdiff_runner.py -v`
- **Rollback / Fallback**: Fix any warning or defect before Phase 135.
- **Verifiable Checks**:
  - `V4-S09.P134.T06.C01`: `fmt` and `clippy` clean across all 4 workspaces.
  - `V4-S09.P134.T06.C02`: `S09_tasks.md` has exactly `36` tasks and `144` checks.
  - `V4-S09.P134.T06.C03`: `test_qdiff_runner.py` passes cleanly.
  - `V4-S09.P134.T06.C04`: Zero `unsafe` in `src/`, `crates/qcc-python/src/`, `crates/qcc-ftqc/src/`, and `ROOT_PURE_RUST_OK`.

---

## Phase 135 — `MorphQ` Metamorphic Mutator (10 Relations, `>16q` Coverage) & CI Smoke Gate (`V4-S09.P135`)

### `V4-S09.P135.T01` — Implement Metamorphic Relations MR1–MR5 (Structural & Algebraic Invariants)
- **Prerequisites**: `V4-S09.P134` complete.
- **Target Files / Crates**: `tests/fuzz/morphq_mutator.py`.
- **API / Invariant Contract**: Implement 5 deterministic semantics-preserving mutations (`MR1` qubit permutation, `MR2` circuit inverse round-trip, `MR3` identity-pair insertion `H-H`/`X-X`/`CX-CX`, `MR4` `2π`/`4π` rotation wrapping, `MR5` commuting-layer reordering).
- **Tier 1 Command**: `.venv/bin/python3 -m py_compile tests/fuzz/morphq_mutator.py`
- **Rollback / Fallback**: Restrict parameter wrapping to preserve spinor global-phase convention.
- **Verifiable Checks**:
  - `V4-S09.P135.T01.C01`: Each relation `MR1–MR5` verified equivalent `< 1e-10` on small fixtures.
  - `V4-S09.P135.T01.C02`: Exact seed determinism verified.
  - `V4-S09.P135.T01.C03`: Preserves OpenQASM 3 validity.
  - `V4-S09.P135.T01.C04`: Supports circuits with `> 16` qubits (no statevector needed).

### `V4-S09.P135.T02` — Implement Metamorphic Relations MR6–MR10 (Scaling, Decomposition & Target Invariants)
- **Prerequisites**: `V4-S09.P135.T01`.
- **Target Files / Crates**: `tests/fuzz/morphq_mutator.py`.
- **API / Invariant Contract**: Implement `MR6` gate decomposition equivalence (`SWAP <-> 3 CX`, `CZ <-> H CX H`), `MR7` idle qubit padding (`ADR-0001`), `MR8` `O0` vs. `O1`/`O2`/`O3` target legality & depth/gate consistency, `MR9` circuit concatenation `U · U† -> I` reduction check on `>16q`, and `MR10` bitstring/determinism stability across `--threads 1` vs. `--threads 4`.
- **Tier 1 Command**: `.venv/bin/python3 -m py_compile tests/fuzz/morphq_mutator.py`
- **Rollback / Fallback**: Skip statevector on `>16q` explicitly — never OOM on `7.5 GiB` RAM host.
- **Verifiable Checks**:
  - `V4-S09.P135.T02.C01`: All `10/10` relations registered and selectable by ID.
  - `V4-S09.P135.T02.C02`: `>16q` (`20q–65q`) metamorphic checks execute cleanly without allocating statevectors.
  - `V4-S09.P135.T02.C03`: `--threads 1` vs. `--threads 4` byte-identical QASM verified (`MR10`).
  - `V4-S09.P135.T02.C04`: Strict `ADR-0001` idle-qubit padding verified (`MR7`).

### `V4-S09.P135.T03` — Implement Metamorphic Runner & `U · U†` >16q Oracle
- **Prerequisites**: `V4-S09.P135.T02`.
- **Target Files / Crates**: `tests/fuzz/morphq_mutator.py`.
- **API / Invariant Contract**: Execute `>= 200` deterministic metamorphic checks combining `<= 10q` exact statevector checks and `17q–65q` structural/inverse/determinism/legality checks, feeding any failure directly into Phase 134's `shrink_qasm`.
- **Tier 1 Command**: `.venv/bin/python3 tests/fuzz/morphq_mutator.py --seed 135 --iterations 200`
- **Rollback / Fallback**: Persist failing seed + shrunk `.qasm` on mismatch.
- **Verifiable Checks**:
  - `V4-S09.P135.T03.C01`: `200/200` metamorphic iterations pass.
  - `V4-S09.P135.T03.C02`: Covers both `<= 10q` and `> 16q` (`20q–65q`) circuits.
  - `V4-S09.P135.T03.C03`: Integrates `shrink_qasm` for minimal reproducers.
  - `V4-S09.P135.T03.C04`: Emits reproducible JSON summary.

### `V4-S09.P135.T04` — Wire Optional 200-Iteration CI Smoke Gate Documentation / Script
- **Prerequisites**: `V4-S09.P135.T03`.
- **Target Files / Crates**: `tests/fuzz/morphq_mutator.py`, `.github/workflows/independent-oracle.yml` (additive smoke step only if appropriate, else standalone runner flag).
- **API / Invariant Contract**: Provide `--ci-smoke` deterministic 200-iteration mode completing in `< 30s` with zero external downloads.
- **Tier 1 Command**: `.venv/bin/python3 tests/fuzz/morphq_mutator.py --ci-smoke`
- **Rollback / Fallback**: Keep CI workflow edits minimal and strictly offline-safe.
- **Verifiable Checks**:
  - `V4-S09.P135.T04.C01`: `--ci-smoke` runs cleanly with exit code `0`.
  - `V4-S09.P135.T04.C02`: Completes under `30s` on local host.
  - `V4-S09.P135.T04.C03`: Zero network access required.
  - `V4-S09.P135.T04.C04`: Deterministic seed pinned.

### `V4-S09.P135.T05` — Add Metamorphic Unit & Fault-Injection Tests (`tests/fuzz/test_morphq_mutator.py`)
- **Prerequisites**: `V4-S09.P135.T03`, `V4-S09.P135.T04`.
- **Target Files / Crates**: `tests/fuzz/test_morphq_mutator.py`.
- **API / Invariant Contract**: Verify all 10 relations positively, confirm `>16q` coverage, and verify fault-injected mutations are caught immediately.
- **Tier 1 Command**: `.venv/bin/python3 -m unittest tests/fuzz/test_morphq_mutator.py -v`
- **Rollback / Fallback**: Fix any relation bug before Phase 136.
- **Verifiable Checks**:
  - `V4-S09.P135.T05.C01`: All `10/10` relations pass unit checks.
  - `V4-S09.P135.T05.C02`: Fault-injected broken relation caught cleanly.
  - `V4-S09.P135.T05.C03`: `>16q` check passes safely within RAM budget.
  - `V4-S09.P135.T05.C04`: Seed replay determinism verified.

### `V4-S09.P135.T06` — Phase 135 Tier 1 Verification Gate
- **Prerequisites**: `V4-S09.P135.T01`–`T05`.
- **Target Files / Crates**: `tests/fuzz/`.
- **API / Invariant Contract**: Pass `fmt`, `clippy`, `test_morphq_mutator.py`, `0` `unsafe`, and `ROOT_PURE_RUST_OK`.
- **Tier 1 Command**: `.venv/bin/python3 -m unittest tests/fuzz/test_morphq_mutator.py -v`
- **Rollback / Fallback**: Fix all errors before Phase 136.
- **Verifiable Checks**:
  - `V4-S09.P135.T06.C01`: `fmt` and `clippy` clean.
  - `V4-S09.P135.T06.C02`: `test_morphq_mutator.py` passes.
  - `V4-S09.P135.T06.C03`: Zero `unsafe` in safe Rust crates.
  - `V4-S09.P135.T06.C04`: `ROOT_PURE_RUST_OK`.

---

## Phase 136 — Dynamic/QIR Fuzzer (`dynamic_fuzzer.py`) & Pure-Rust Stress Fuzzing (`>= 10,000` Iterations) (`V4-S09.P136`)

### `V4-S09.P136.T01` — Build `tests/fuzz/dynamic_fuzzer.py` (`KQFuzz`-Style Dynamic CFG + MCMR + QIR 2.0)
- **Prerequisites**: `V4-S09.P135` complete.
- **Target Files / Crates**: `tests/fuzz/dynamic_fuzzer.py`.
- **API / Invariant Contract**: Deterministically generate dynamic OpenQASM 3 / QCC circuits with `if`/`else`, bounded `while`, `switch`/`case`, mid-circuit `measure`/`reset`, compile across dynamic targets, lower to QIR 2.0 Adaptive `.ll`, and verify via QCC trajectory simulator + `qir_verify.py` (`1 - TVD`).
- **Tier 1 Command**: `.venv/bin/python3 tests/fuzz/dynamic_fuzzer.py --seed 136 --cases 100`
- **Rollback / Fallback**: Save failing seed & `.qasm`/`.ll` artifact on mismatch or panic.
- **Verifiable Checks**:
  - `V4-S09.P136.T01.C01`: Zero panics or invalid QIR 2.0 emissions.
  - `V4-S09.P136.T01.C02`: Covers `IfElse`, bounded `WhileLoop`, `SwitchCase`, and MCMR `reset`.
  - `V4-S09.P136.T01.C03`: Explicit seedable replay verified.
  - `V4-S09.P136.T01.C04`: Fault-injected corrupted branch caught cleanly.

### `V4-S09.P136.T02` — Audit & Harden Existing `fuzz/fuzz_targets/{fuzz_lexer.rs,fuzz_parser.rs}`
- **Prerequisites**: `V4-S09.P136.T01`.
- **Target Files / Crates**: `fuzz/fuzz_targets/fuzz_lexer.rs`, `fuzz/fuzz_targets/fuzz_parser.rs`.
- **API / Invariant Contract**: Run existing offline `[[bin]]` harnesses (`cargo-fuzz` absent offline → sanctioned pure-Rust seeded runner mode!) covering UTF-8 edge cases, deeply nested parens/expressions, dynamic CFG keywords, and huge numeric literals with zero panics.
- **Tier 1 Command**: `cargo run --release --offline --bin fuzz_parser`
- **Rollback / Fallback**: Fix any panic discovered and add permanent regression test.
- **Verifiable Checks**:
  - `V4-S09.P136.T02.C01`: `fuzz_lexer` completes cleanly with zero panics.
  - `V4-S09.P136.T02.C02`: `fuzz_parser` completes cleanly with zero panics.
  - `V4-S09.P136.T02.C03`: Adversarial nested/malformed inputs rejected cleanly with structured errors.
  - `V4-S09.P136.T02.C04`: Zero new crates required.

### `V4-S09.P136.T03` — Add Pure-Rust KAK 4×4 & Synthesis Fuzz Stress Test (Offline Fallback for `cargo-fuzz`)
- **Prerequisites**: `V4-S09.P136.T02`.
- **Target Files / Crates**: `tests/fuzz_kak_and_capi.rs` (or `tests/synthesis/` targeted binary).
- **API / Invariant Contract**: Seeded deterministic SplitMix64 fuzz stress over random `SU(4)` / 2Q gate sequences verifying KAK `0/1/2/3-CX`, `CZ`, and fractional `RZZ(θ)` `< 1e-12` matrix reconstruction + exact global phase across `>= 2,000` random cases.
- **Tier 1 Command**: `cargo test --release --offline --test fuzz_kak_and_capi`
- **Rollback / Fallback**: Record exact seed and matrix on any numerical edge failure.
- **Verifiable Checks**:
  - `V4-S09.P136.T03.C01`: `>= 2,000` random `U(4)` KAK cases pass `< 1e-12`.
  - `V4-S09.P136.T03.C02`: Covers `CX`, `CZ`, and bounded `RZZ(θ)` targets.
  - `V4-S09.P136.T03.C03`: Deterministic seed replay verified.
  - `V4-S09.P136.T03.C04`: Zero panics or `NaN`.

### `V4-S09.P136.T04` — Add C API FFI ASan/UBSan Fuzz Stress Harness
- **Prerequisites**: `V4-S09.P136.T02`.
- **Target Files / Crates**: `crates/qcc-capi/tests/fuzz_capi.c` (compiled cleanly with `gcc -fsanitize=address,undefined`).
- **API / Invariant Contract**: Exercise `>= 2,000` malformed/random QASM strings, null pointers, out-of-range qubits, bad JSON targets, and MLIR/QIR exports through `qcc-capi` under ASan/UBSan/LSan verifying zero crashes, zero UB, zero leaks.
- **Tier 1 Command**: `gcc -std=c99 -O1 -fsanitize=address,undefined -Icrates/qcc-capi/include crates/qcc-capi/tests/fuzz_capi.c crates/qcc-capi/target/release/libqcc_capi.a -lpthread -ldl -lm -o /tmp/fuzz_capi && /tmp/fuzz_capi && rm -f /tmp/fuzz_capi`
- **Rollback / Fallback**: Fix any memory/panic firewall defect immediately.
- **Verifiable Checks**:
  - `V4-S09.P136.T04.C01`: `>= 2,000` fuzz inputs complete with zero ASan/UBSan/LSan findings.
  - `V4-S09.P136.T04.C02`: Zero Rust panics crossing C ABI boundary.
  - `V4-S09.P136.T04.C03`: Clean error codes and `qcc_last_error_message()` on malformed inputs.
  - `V4-S09.P136.T04.C04`: Zero stray binaries left in repository.

### `V4-S09.P136.T05` — Execute Combined `>= 10,000`-Iteration Fuzz Campaign & Summary Report
- **Prerequisites**: `V4-S09.P136.T01`–`T04`.
- **Target Files / Crates**: `tests/fuzz/`, `fuzz/`, `docs/benchmarks/v4_s09_fuzz_report.md`.
- **API / Invariant Contract**: Run combined deterministic campaign totaling `>= 10,000` iterations across `qdiff_runner`, `morphq_mutator`, `dynamic_fuzzer`, `fuzz_lexer`, `fuzz_parser`, KAK 4×4, and C API ASan fuzzing; record exact iteration counts, seeds, timings, and `0` panics / `0` silent miscompilations.
- **Tier 1 Command**: `test -f docs/benchmarks/v4_s09_fuzz_report.md`
- **Rollback / Fallback**: Fix and add regression test for any failure found before closing Phase 136.
- **Verifiable Checks**:
  - `V4-S09.P136.T05.C01`: Combined iterations `>= 10,000`.
  - `V4-S09.P136.T05.C02`: `0` panics and `0` silent miscompilations.
  - `V4-S09.P136.T05.C03`: Every seed recorded for 1-command reproduction.
  - `V4-S09.P136.T05.C04`: Explicit offline disclosure that `cargo-fuzz`/libFuzzer is absent.

### `V4-S09.P136.T06` — Phase 136 Tier 1 Verification Gate
- **Prerequisites**: `V4-S09.P136.T01`–`T05`.
- **Target Files / Crates**: All 4 workspaces.
- **API / Invariant Contract**: Pass `fmt`, `clippy`, `--no-default-features`, targeted fuzz tests, `0` `unsafe` in safe crates, and `ROOT_PURE_RUST_OK`.
- **Tier 1 Command**: `cargo fmt --check && cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init`
- **Rollback / Fallback**: Fix any warning/error before Phase 137.
- **Verifiable Checks**:
  - `V4-S09.P136.T06.C01`: `fmt` and `clippy` clean across all 4 workspaces.
  - `V4-S09.P136.T06.C02`: All fuzz tests pass.
  - `V4-S09.P136.T06.C03`: `0` `unsafe` in `src/`, `crates/qcc-python/src/`, `crates/qcc-ftqc/src/`.
  - `V4-S09.P136.T06.C04`: `ROOT_PURE_RUST_OK`.

---

## Phase 137 — `127q`/`156q` Stage + Allocation Profiling, Top-3 Hotspot Fixes & Build-Flag/PGO Guide (`V4-S09.P137`)

### `V4-S09.P137.T01` — Add Zero-Dep Release Stage + Counting-Allocator Profiler (`benches/v4_s09_profile.rs`)
- **Prerequisites**: `V4-S09.P136` complete.
- **Target Files / Crates**: `benches/v4_s09_profile.rs`, `Cargo.toml` (`[[bench]]`).
- **API / Invariant Contract**: Mirror `benches/v4_s01_baseline.rs` offline pattern (bench-local counting `GlobalAlloc`, zero `unsafe` in `src/`, zero `flamegraph`/`dhat` crates) profiling every pipeline stage + peak/total allocations on `heavy_hex_127` and `heavy_hex_156_fractional`.
- **Tier 1 Command**: `cargo bench --offline --bench v4_s09_profile`
- **Rollback / Fallback**: Keep `Cargo.toml` dependency list strictly unchanged.
- **Verifiable Checks**:
  - `V4-S09.P137.T01.C01`: Reports per-stage wall ms, allocation count, and peak bytes on `127q` & `156q`.
  - `V4-S09.P137.T01.C02`: Zero `unsafe` in `src/`.
  - `V4-S09.P137.T01.C03`: Identifies ranked top-3 latency/allocation hotspots quantitatively.
  - `V4-S09.P137.T01.C04`: Deterministic JSON/markdown summary captured.

### `V4-S09.P137.T02` — Fix Hotspot #1 (Highest Measured Wall-Time / Allocation Contributor)
- **Prerequisites**: `V4-S09.P137.T01`.
- **Target Files / Crates**: Determined strictly by `v4_s09_profile` measurement.
- **API / Invariant Contract**: Implement safe, zero-new-crate optimization preserving 100% determinism and byte-identical QASM/layout outputs on Phase 70 and Heavy-Hex `127q`/`156q`.
- **Tier 1 Command**: `cargo bench --offline --bench v4_s09_profile`
- **Rollback / Fallback**: Revert immediately if output changes or speedup `< 3%` without allocation win.
- **Verifiable Checks**:
  - `V4-S09.P137.T02.C01`: Measurable before/after delta recorded.
  - `V4-S09.P137.T02.C02`: Byte-identical SHA-256 outputs preserved.
  - `V4-S09.P137.T02.C03`: Zero `unsafe` added.
  - `V4-S09.P137.T02.C04`: Targeted tests pass.

### `V4-S09.P137.T03` — Fix Hotspot #2
- **Prerequisites**: `V4-S09.P137.T02`.
- **Target Files / Crates**: Determined strictly by updated `v4_s09_profile` measurement.
- **API / Invariant Contract**: Same strict determinism, zero-regression, and safe-Rust contract as `T02`.
- **Tier 1 Command**: `cargo bench --offline --bench v4_s09_profile`
- **Rollback / Fallback**: Revert if no measurable gain or any semantic drift.
- **Verifiable Checks**:
  - `V4-S09.P137.T03.C01`: Measurable before/after delta recorded.
  - `V4-S09.P137.T03.C02`: Byte-identical SHA-256 outputs preserved.
  - `V4-S09.P137.T03.C03`: Zero `unsafe` added.
  - `V4-S09.P137.T03.C04`: Targeted tests pass.

### `V4-S09.P137.T04` — Fix Hotspot #3
- **Prerequisites**: `V4-S09.P137.T03`.
- **Target Files / Crates**: Determined strictly by updated `v4_s09_profile` measurement.
- **API / Invariant Contract**: Same strict determinism, zero-regression, and safe-Rust contract as `T02`.
- **Tier 1 Command**: `cargo bench --offline --bench v4_s09_profile`
- **Rollback / Fallback**: Revert if no measurable gain or any semantic drift.
- **Verifiable Checks**:
  - `V4-S09.P137.T04.C01`: Measurable before/after delta recorded.
  - `V4-S09.P137.T04.C02`: Byte-identical SHA-256 outputs preserved.
  - `V4-S09.P137.T04.C03`: Zero `unsafe` added.
  - `V4-S09.P137.T04.C04`: Targeted tests pass.

### `V4-S09.P137.T05` — Measure `-C target-cpu=native` / Thin-LTO vs. Default & Document PGO Recipe
- **Prerequisites**: `V4-S09.P137.T04`.
- **Target Files / Crates**: `docs/benchmarks/v4_s09_profile_and_pgo.md`.
- **API / Invariant Contract**: Benchmark default release vs. `RUSTFLAGS="-C target-cpu=native"` offline on `127q`/`156q`, and document the exact `llvm-tools-preview` + `maturin build --pgo` recipe honestly disclosing that `llvm-profdata` is absent offline in this container.
- **Tier 1 Command**: `test -f docs/benchmarks/v4_s09_profile_and_pgo.md`
- **Rollback / Fallback**: Do NOT fabricate PGO numbers when `llvm-profdata` is unavailable!
- **Verifiable Checks**:
  - `V4-S09.P137.T05.C01`: Before/after hotspot table recorded with exact ms & allocations.
  - `V4-S09.P137.T05.C02`: `-C target-cpu=native` measured honestly offline.
  - `V4-S09.P137.T05.C03`: `llvm-profdata` / PGO absence disclosed explicitly with ready-to-run CI script.
  - `V4-S09.P137.T05.C04`: Reproducible build flags documented for HPC users.

### `V4-S09.P137.T06` — Phase 137 Tier 1 Verification Gate
- **Prerequisites**: `V4-S09.P137.T01`–`T05`.
- **Target Files / Crates**: All touched Rust crates.
- **API / Invariant Contract**: Pass `fmt`, `clippy`, `--no-default-features`, targeted tests covering all touched modules, `0` `unsafe`, and `ROOT_PURE_RUST_OK`.
- **Tier 1 Command**: `cargo fmt --check && cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init`
- **Rollback / Fallback**: Revert or fix any regression before Phase 138.
- **Verifiable Checks**:
  - `V4-S09.P137.T06.C01`: `fmt` and `clippy` clean.
  - `V4-S09.P137.T06.C02`: Targeted regression tests pass.
  - `V4-S09.P137.T06.C03`: Zero `unsafe` in `src/`.
  - `V4-S09.P137.T06.C04`: `ROOT_PURE_RUST_OK`.

---

## Phase 138 — RAM-Bounded Local Benchpress & MQT-Level Benchmark Suite vs. Qiskit `2.6.2` (`V4-S09.P138`)

### `V4-S09.P138.T01` — Build Deterministic Local `Benchpress`-Style & `MQT` 4-Level Benchmark Generator
- **Prerequisites**: `V4-S09.P137` complete.
- **Target Files / Crates**: `tools/independent_oracle/benchmarks/s09_suite.py`.
- **API / Invariant Contract**: Disclose transparently that external `benchpress`/`mqt.bench` PyPI packages are absent offline; generate deterministic matched workloads across all 4 MQT abstraction levels (`alg`, `indep`, `nativegates`, `mapped`) and Benchpress-style families (`QFT`, `QAOA`, `QV`, `GHZ`, `BV`, `Ising`, `Random`) safely bounded for `< 7.5 GiB` RAM.
- **Tier 1 Command**: `.venv/bin/python3 -m py_compile tools/independent_oracle/benchmarks/s09_suite.py`
- **Rollback / Fallback**: Enforce strict per-case timeout and skip oversized statevector checks above `16q`.
- **Verifiable Checks**:
  - `V4-S09.P138.T01.C01`: Covers all 4 abstraction levels (`alg`, `indep`, `nativegates`, `mapped`).
  - `V4-S09.P138.T01.C02`: Strictly RAM-bounded (`< 7.5 GiB` host safe).
  - `V4-S09.P138.T01.C03`: Honest offline disclosure for absent `benchpress`/`mqt.bench`.
  - `V4-S09.P138.T01.C04`: Deterministic seeds across repeated runs.

### `V4-S09.P138.T02` — Execute Matched-Basis `QCC` (`O2`/`O3`) vs. `Qiskit 2.6.2` (`O2`/`O3`) Suite
- **Prerequisites**: `V4-S09.P138.T01`.
- **Target Files / Crates**: `tools/independent_oracle/benchmarks/s09_suite.py`.
- **API / Invariant Contract**: Run equal declared trial counts (`N = 3`) on identical basis, coupling, width, and directionality recording individual seeds, best/median/worst wall time, `cx`/`cz`, `depth`, `swaps`, `legal`, and `Statevector` error (`<= 16q`).
- **Tier 1 Command**: `.venv/bin/python3 tools/independent_oracle/benchmarks/s09_suite.py --trials 3 --out target/v4_s09_bench/s09_results.json`
- **Rollback / Fallback**: Abort cleanly on any illegal output or `> 1e-10` equivalence error.
- **Verifiable Checks**:
  - `V4-S09.P138.T02.C01`: Equal trial counts and matched targets across QCC & Qiskit `2.6.2`.
  - `V4-S09.P138.T02.C02`: `100%` legal outputs verified.
  - `V4-S09.P138.T02.C03`: All `<= 16q` cases verified `< 1e-12` equivalent.
  - `V4-S09.P138.T02.C04`: Full raw per-trial JSON emitted cleanly.

### `V4-S09.P138.T03` — Run Large-`n` (`27q`/`65q`/`127q`/`133q`/`156q`) Honest Scaling Comparison
- **Prerequisites**: `V4-S09.P138.T02`.
- **Target Files / Crates**: `tools/independent_oracle/benchmarks/s09_suite.py`.
- **API / Invariant Contract**: Measure post-Phase-137 `heavy_hex_27/65/127` (Eagle) and `heavy_hex_133/156` (Heron fractional) against Qiskit `2.6.2` `O2`/`O3`, publishing both wins and losses honestly.
- **Tier 1 Command**: `.venv/bin/python3 tools/independent_oracle/benchmarks/s09_suite.py --large-only --trials 3 --out target/v4_s09_bench/s09_large.json`
- **Rollback / Fallback**: Keep per-case timeout guard active.
- **Verifiable Checks**:
  - `V4-S09.P138.T03.C01`: `100%` target legality verified on all large chips.
  - `V4-S09.P138.T03.C02`: Honest W/T/L tables for 2Q count, depth, and wall-clock time.
  - `V4-S09.P138.T03.C03`: Compares directly against `v0.6.0`/`v0.6.5`/`v0.9.5` baselines.
  - `V4-S09.P138.T03.C04`: Peak RAM stays comfortably under `7.5 GiB`.

### `V4-S09.P138.T04` — Author Reproducible Benchmark Report (`docs/benchmarks/v4_s09_benchmark_report.md`)
- **Prerequisites**: `V4-S09.P138.T02`, `V4-S09.P138.T03`.
- **Target Files / Crates**: `docs/benchmarks/v4_s09_benchmark_report.md`.
- **API / Invariant Contract**: Summarize all wins, ties, losses, methodology, hardware specs (`18` CPUs, `7.5 GiB` RAM, offline disclosures), and exact reproduction commands.
- **Tier 1 Command**: `test -f docs/benchmarks/v4_s09_benchmark_report.md`
- **Rollback / Fallback**: Never cherry-pick workloads or omit losses.
- **Verifiable Checks**:
  - `V4-S09.P138.T04.C01`: Honest win/tie/loss breakdown for both `2Q` count and compile time.
  - `V4-S09.P138.T04.C02`: Every number traces directly to JSON artifacts.
  - `V4-S09.P138.T04.C03`: Hardware and offline constraints disclosed cleanly.
  - `V4-S09.P138.T04.C04`: Exact replay CLI commands included.

### `V4-S09.P138.T05` — Add Benchmark Schema & Sanity Test
- **Prerequisites**: `V4-S09.P138.T02`.
- **Target Files / Crates**: `tools/independent_oracle/tests/test_s09_benchmark_smoke.py`.
- **API / Invariant Contract**: Fast smoke test checking `s09_suite.py` schema validity, determinism, matched-basis enforcement, and `<= 16q` equivalence assertion.
- **Tier 1 Command**: `.venv/bin/python3 -m unittest tools/independent_oracle/tests/test_s09_benchmark_smoke.py -v`
- **Rollback / Fallback**: Fix any drift between script and schema.
- **Verifiable Checks**:
  - `V4-S09.P138.T05.C01`: Smoke run completes cleanly `< 10s`.
  - `V4-S09.P138.T05.C02`: All required JSON fields verified.
  - `V4-S09.P138.T05.C03`: Matched-basis invariants verified.
  - `V4-S09.P138.T05.C04`: Zero external downloads.

### `V4-S09.P138.T06` — Phase 138 Tier 1 Verification Gate
- **Prerequisites**: `V4-S09.P138.T01`–`T05`.
- **Target Files / Crates**: `tools/independent_oracle/benchmarks/`, `docs/benchmarks/`.
- **API / Invariant Contract**: Pass smoke test, `fmt`/`clippy`, `0` `unsafe`, and `ROOT_PURE_RUST_OK`.
- **Tier 1 Command**: `.venv/bin/python3 -m unittest tools/independent_oracle/tests/test_s09_benchmark_smoke.py -v`
- **Rollback / Fallback**: Fix all errors before Phase 139.
- **Verifiable Checks**:
  - `V4-S09.P138.T06.C01`: Smoke test passes cleanly.
  - `V4-S09.P138.T06.C02`: All 4 workspaces remain `fmt`/`clippy` clean.
  - `V4-S09.P138.T06.C03`: Zero `unsafe` in safe crates.
  - `V4-S09.P138.T06.C04`: `ROOT_PURE_RUST_OK`.

---

## Phase 139 — Pre-`1.0.0` Triage, Bump to `0.9.8`, 4-Crate Tier 2 Release Gate & Local Tag `v0.9.8` (`V4-S09.P139`)

### `V4-S09.P139.T01` — Pre-`1.0.0` Issue Triage & Version Bump to `0.9.8` Across All 4 Workspaces
- **Prerequisites**: `V4-S09.P138` complete.
- **Target Files / Crates**: `Cargo.toml`, `Cargo.lock`, `crates/qcc-python/`, `crates/qcc-capi/`, `crates/qcc-ftqc/`.
- **API / Invariant Contract**: Audit all fuzz/benchmark findings (confirm zero open P0/P1 correctness bugs), bump all 4 workspaces `0.9.5 -> 0.9.8`, and rebuild all release artifacts offline.
- **Tier 1 Command**: `cargo build --release --offline && ./target/release/qcc --version`
- **Rollback / Fallback**: Revert bump if any lockfile or build fails.
- **Verifiable Checks**:
  - `V4-S09.P139.T01.C01`: Zero open P0/P1 correctness issues.
  - `V4-S09.P139.T01.C02`: `./target/release/qcc --version` prints `qcc 0.9.8`.
  - `V4-S09.P139.T01.C03`: `qcc_version()` and `qcc-py` report `0.9.8`.
  - `V4-S09.P139.T01.C04`: All 4 lockfiles synchronized offline.

### `V4-S09.P139.T02` — Refresh `README.md`, `ADR-0016`, `S09_tasks.md` & `progress.md`
- **Prerequisites**: `V4-S09.P139.T01`.
- **Target Files / Crates**: `README.md`, `docs/decisions/ADR-0016-fuzzing-pgo-benchmarking.md`, `docs/roadmap/v4/S09_tasks.md`, `docs/project-state/progress.md`.
- **API / Invariant Contract**: Record verified `V4-S09` fuzz iteration totals, hotspot speedups, honest benchmark W/T/L tables, offline disclosures, and commit ledger.
- **Tier 1 Command**: `git diff --stat`
- **Rollback / Fallback**: Ensure every published figure matches raw artifacts.
- **Verifiable Checks**:
  - `V4-S09.P139.T02.C01`: `README.md` reflects `v0.9.8` accurately.
  - `V4-S09.P139.T02.C02`: `ADR-0016` marked `Accepted & Implemented (v0.9.8)`.
  - `V4-S09.P139.T02.C03`: `S09_tasks.md` completion ledger lists Phases 134–139.
  - `V4-S09.P139.T02.C04`: `progress.md` updated with verified evidence only.

### `V4-S09.P139.T03` — Run 4-Crate Rust, Doc, Tree Isolation & Feature Tier 2 Gates
- **Prerequisites**: `V4-S09.P139.T02`.
- **Target Files / Crates**: All 4 workspaces.
- **API / Invariant Contract**: Pass `fmt`, `clippy`, `--no-default-features`, zero-warning `cargo doc`, `cargo tree` isolation audit, and full Rust test suites across root, `qcc-capi`, and `qcc-ftqc` (default + `experimental-qldpc`).
- **Tier 1 Command**: `cargo test --offline --manifest-path crates/qcc-ftqc/Cargo.toml --features experimental-qldpc`
- **Rollback / Fallback**: Hold `v0.9.8` tag on any failure.
- **Verifiable Checks**:
  - `V4-S09.P139.T03.C01`: `fmt`, `clippy`, `--no-default-features`, `cargo doc` all clean.
  - `V4-S09.P139.T03.C02`: `cargo tree` isolation verified.
  - `V4-S09.P139.T03.C03`: Full Rust tests pass across all 3 test crates.
  - `V4-S09.P139.T03.C04`: `0` `unsafe` in safe crates.

### `V4-S09.P139.T04` — Run C ASan/UBSan, Python, 4 Oracles, Fuzz Suites & CI Campaign
- **Prerequisites**: `V4-S09.P139.T03`.
- **Target Files / Crates**: `crates/qcc-capi/`, `crates/qcc-python/`, `tools/independent_oracle/`, `tests/fuzz/`.
- **API / Invariant Contract**: Verify C99 ASan/UBSan + `examples/c_api/` + `ctypes`, `pytest`, all 4 independent oracles, `tests/fuzz/` unit suites, `ci_check.py --stage core`, and `ci_check.py --stage campaign --benchmark-trials 2`.
- **Tier 1 Command**: `.venv/bin/python3 -m unittest tests/fuzz/test_qdiff_runner.py tests/fuzz/test_morphq_mutator.py -v`
- **Rollback / Fallback**: Hold `v0.9.8` tag on any failure.
- **Verifiable Checks**:
  - `V4-S09.P139.T04.C01`: C99 ASan/UBSan + `examples/c_api` + `ctypes` pass.
  - `V4-S09.P139.T04.C02`: `pytest` and all 4 oracles pass.
  - `V4-S09.P139.T04.C03`: Fuzz regression suites pass.
  - `V4-S09.P139.T04.C04`: `ci_check.py` `core` & `campaign` pass.

### `V4-S09.P139.T05` — Verify Zero Stray Artifacts & Clean Pre-Release Diff
- **Prerequisites**: `V4-S09.P139.T04`.
- **Target Files / Crates**: Repository root.
- **API / Invariant Contract**: Ensure zero temporary binaries, cache dumps, or unintended edits outside tracked release files remain.
- **Tier 1 Command**: `git status -s`
- **Rollback / Fallback**: Clean up any stray artifacts before committing.
- **Verifiable Checks**:
  - `V4-S09.P139.T05.C01`: Zero stray build binaries outside `target/`.
  - `V4-S09.P139.T05.C02`: `examples/c_api/` cleaned via `make clean`.
  - `V4-S09.P139.T05.C03`: `ROOT_PURE_RUST_OK` confirmed.
  - `V4-S09.P139.T05.C04`: Only intended release files staged.

### `V4-S09.P139.T06` — Local Release Commit & Annotated Tag `v0.9.8`
- **Prerequisites**: `V4-S09.P139.T05`.
- **Target Files / Crates**: Git metadata (local only; no unrequested push).
- **API / Invariant Contract**: Commit `v0.9.8` locally, create annotated tag `v0.9.8`, verify clean `git status`, and stop for review.
- **Tier 1 Command**: `git status -s && git show v0.9.8 --no-patch`
- **Rollback / Fallback**: Hold tag on any failure.
- **Verifiable Checks**:
  - `V4-S09.P139.T06.C01`: Working tree clean after commit.
  - `V4-S09.P139.T06.C02`: Annotated tag `v0.9.8` points to release commit.
  - `V4-S09.P139.T06.C03`: Accurate release commit & tag messages.
  - `V4-S09.P139.T06.C04`: No unrequested `git push`.

---

## Stage `V4-S09` Completion Ledger (`v0.9.8` — Completed Locally)

| Phase | Commit | Key Deliverable | Status |
|---|---|---|---|
| **P134** | `c2894db` | `ADR-0016`, `S09_tasks.md` (`36`/`144`), differential `qdiff_runner.py` (`O0–O3` vs. Qiskit `2.6.2`) & `ddmin` shrinker | **Completed** |
| **P135** | `d2ddfa1` | `MorphQ` 10-relation metamorphic mutator (incl. `>16q` `StabilizerState`) & 200-iter `--ci-smoke` gate | **Completed** |
| **P136** | `a541473` | `dynamic_fuzzer.py`, KAK 4×4, `fuzz_lexer`/`fuzz_parser` & C99 ASan/UBSan (`12,892` iters, `11/11` faults caught) | **Completed** |
| **P137** | `9e04872` | `benches/v4_s09_profile.rs`, top-3 hotspot fixes (`-14.4%` to `-23.0%`), 3 non-local convexity fixes & CI PGO recipe | **Completed** |
| **P138** | `4954745` | `s09_suite.py` (`46` comps), `O3` loop/strict-2Q fixes, zero-`rz` Heron `CZ+SX` SWAP, default fast-fail `VF2Layout` & batched `CommutationReorderPass` | **Completed** |
| **P139** | `tag: v0.9.8` | Pre-`1.0.0` triage (`0` P0/P1 blockers), 4-workspace bump to `0.9.8`, docs refresh & 4-Crate Tier 2 Release Gate | **Completed** |
