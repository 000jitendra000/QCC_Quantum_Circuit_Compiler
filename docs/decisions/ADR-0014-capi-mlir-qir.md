# ADR-0014: Isolated C ABI (`crates/qcc-capi/`), Dual-Dialect MLIR Export & QIR 2.0 Lowering

- **Status**: Accepted & Implemented (Stage `V4-S07`, `v0.9.0` — Phases 122–127 complete)
- **Date**: 2026-12-20
- **Deciders**: QCC Core Engineering
- **Extends**: FFI isolation (`crates/qcc-capi/` mirroring `crates/qcc-python/`), backend emitters (`src/backend/`), and independent verification (`tools/independent_oracle/`). Preserves `ADR-0001` (clean ancillas), `ADR-0008` (root pure-Rust isolation), and Explicit Unknown Principle (`None` != `0.0`).

---

## 1. Context

Through `v0.8.5` (`Stage V4-S06`), QCC exposes a pure-Rust library/CLI and an isolated PyO3 + Qiskit 2.6 plugin (`crates/qcc-python/`), and emits OpenQASM 3 (`src/backend/openqasm/`). Three interoperability capabilities are scheduled for `Stage V4-S07` (`v0.9.0`, Phases `122–127`):

1. **Stable C99 ABI (`crates/qcc-capi/`)**: Enable C/C++, Julia, Go, and C# callers to construct circuits/targets and invoke `CompilerPipeline::compile` directly in-process via opaque handles with zero Python/GIL overhead and strict panic safety.
2. **Dual-Dialect Textual MLIR Export (`src/backend/mlir/`)**: Provide deterministic pure-Rust textual MLIR representing both imperative resource-reference semantics (`!qcc.qubit`) and SSA value semantics (`!qcc.val_qubit` with linear no-cloning verification).
3. **QIR 2.0 Lowering (`src/backend/qir/`)**: Emit deterministic LLVM IR (`.ll`) with opaque `ptr` pointers supporting both **Base Profile** and **Adaptive Profile**, verified independently in `tools/independent_oracle/qir_verify.py`.

---

## 2. Decisions

### 2.1 Strict Workspace & `unsafe` Isolation

- **Root `qcc` (`Cargo.toml`, `src/`)**: Remains **100% pure safe Rust** (`0` `unsafe`, zero C/Python/PyO3/Qiskit/LLVM dependencies).
- **`crates/qcc-python/src/`**: Remains **100% safe Rust** (`0` `unsafe`).
- **`crates/qcc-capi/`**: Standalone `[workspace]` crate (`crate-type = ["cdylib", "staticlib"]`) depending solely on `qcc = { path = "../.." }` with **zero new external crates**. Minimal, narrowly scoped `unsafe` blocks are permitted **exclusively** at raw-pointer dereference boundaries inside `crates/qcc-capi/src/`, subject to:
  1. Every `#[no_mangle] pub extern "C" fn` wraps its body in `std::panic::catch_unwind(std::panic::AssertUnwindSafe(...))` so **zero Rust panics unwind across the C ABI**.
  2. Every input and output pointer is explicitly null-checked (`QCC_ERR_NULL_POINTER`), except `*_free(NULL)` which is a guaranteed safe no-op.
  3. All strings cross the ABI as valid UTF-8 NUL-terminated `const char*` (input) or heap-owned `char*` freed via `qcc_string_free` (output).
  4. Errors return a `#[repr(C)] QccStatus` enum (`0` = `QCC_OK`, nonzero = typed error) and store diagnostic details in a thread-local `RefCell<Option<String>>` accessible via `qcc_last_error_message()`.

### 2.2 Frozen C99 ABI Contract (`crates/qcc-capi/include/qcc.h`)

- **Opaque Handles** (single-owner, heap-boxed, `*_free(NULL)` safe):
  - `qcc_circuit_t` — wraps `qcc::Circuit` (mutable builder/IR container).
  - `qcc_target_t` — wraps `qcc::Target`.
  - `qcc_layout_t` — wraps `qcc::routing::layout_map::LayoutMap`.
  - `qcc_compile_result_t` — wraps `qcc::CompilationResult` + measured `compile_time_ms`.
- **Value Structs (`#[repr(C)]`)**:
  - `qcc_compile_options_t`: `opt_level` (`0..=3`), `kak_resynthesis` (`bool`), `elide_swaps` (`bool`), `score_after_kak` (`bool`), `use_vf2_layout` (`bool`), `vf2_post_layout` (`bool`), `routing_candidates` (`uint32_t >= 1`), `threads` (`uint32_t`, `0` = auto), `seed` (`uint64_t`), `verify` (`bool`), `verify_max_qubits` (`uint32_t`).
  - `qcc_compile_metrics_t`: `initial_gates`, `final_gates`, `cx_count`, `cz_count`, `rzz_count`, `router_swaps_inserted`, `initial_depth`, `final_depth`, `global_phase`, `compile_time_ms`, `is_legal`, `is_verified`.
- **Header Generation Note (Offline Environment Truth)**: `cbindgen` is not installed in this offline environment. `crates/qcc-capi/cbindgen.toml` captures the authoritative generator config and `crates/qcc-capi/include/qcc.h` is maintained in exact 1-for-1 parity with every exported `extern "C"` symbol and `#[repr(C)]` struct, verified by `gcc -std=c99 -Wall -Wextra -Werror -fsanitize=address,undefined` and a symbol-parity unit test.
- **Target Presets**: `qcc_target_preset(name, &out)` reuses QCC's canonical preset constructors (`linear:<n>`, `ring:<n>`, `grid:<r>x<c>`, `heavy_hex_27`, `heavy_hex_65`, `heavy_hex_127`, `heavy_hex_133`, `heavy_hex_133_fractional`, `heavy_hex_156`, `heavy_hex_156_fractional`, `heron_line_5_fractional`), keeping all uncalibrated calibration/timing fields strictly `None`.
- **Ownership & Lifetime**: Input `const qcc_circuit_t*` and `const qcc_target_t*` are never mutated or consumed by `qcc_compile`. Owned handles returned from `qcc_result_physical_circuit`, `qcc_result_initial_layout`, and `qcc_result_final_layout` are independent clones freed by the caller.

### 2.3 Frozen Dual-Dialect Textual MLIR Contract (Phase 123 — `src/backend/mlir/`)

1. **Imperative Resource-Reference Dialect (`MlirDialect::ImperativeRef`)**:
   - Types: `!qcc.qubit`, `!qcc.bit`.
   - Ops: `qcc.alloc`, `qcc.alloc_bit`, `qcc.gate "<name>"(%q...)`, `qcc.gphase`, `qcc.measure`, `qcc.reset`, `qcc.barrier`, `qcc.dealloc`, and nested `qcc.if` / `qcc.while` / `qcc.switch`.
   - Preserves deterministic topological order and global phase metadata.
2. **SSA Value-Semantic Dialect (`MlirDialect::SsaValue`)**:
   - Type: `!qcc.val_qubit` (linear/affine quantum value).
   - Every quantum operation consumes input `!qcc.val_qubit` values **exactly once** and produces fresh output `!qcc.val_qubit` SSA values (`qcc.val_gate`, `qcc.val_measure`, `qcc.val_reset`), ending every live wire in `qcc.val_dealloc`.
   - **No-Cloning & Dominance Verification**: Pure-Rust `verify_mlir_module` enforces balanced braces, unique SSA definitions per scope, strict def-before-use dominance, and linear single-use constraints on `!qcc.val_qubit`.

### 2.4 Frozen QIR 2.0 Lowering Contract (Phase 124 — `src/backend/qir/`)

- **Opaque Pointers Exclusively**: All qubit and result arguments use LLVM opaque `ptr` (`null` for index 0, `inttoptr (i64 k to ptr)` for `k >= 1`). Legacy typed `%Qubit*` / `%Result*` pointers are strictly prohibited.
- **Required Module Attributes**: `qir_profiles`, `output_labeling_schema`, `required_num_qubits`, `required_num_results`, and `entry_point`.
- **Global Phase Preservation**: Explicit `qcc_global_phase_rad` metadata preserves `circuit.global_phase()`.
- **Base Profile (`QirProfile::Base`)**: Unitary gates + terminal `mz` + `__quantum__rt__result_record_output`. Rejects mid-circuit measurement, reset-after-measure, or `ControlFlow` fail-closed.
- **Adaptive Profile (`QirProfile::Adaptive`)**: Supports mid-circuit `mz`, `reset`, `read_result`, and structured `IfElse` / `WhileLoop` / `SwitchCase` lowered to valid single-terminator LLVM CFG basic blocks (`br i1`, `switch i64`, `ret void`).

### 2.5 Independent QIR Oracle & Benchmark Contracts (Phases 125–126)

- **Phase 125 (`tools/independent_oracle/qir_verify.py`)**: Independently parses QCC-emitted `.ll` (never calls QCC's Rust validator), auto-detects `qir-runner` on `PATH`, and transparently falls back to an independent Python QIR 2.0 simulator when `qir-runner` is absent locally (explicitly reporting which backend executed). Verifies gate-count parity, little-endian normalization, `1 - TVD` equivalence, and `5/5` fault injections.
- **Phase 126 (`examples/c_api/`)**: Provides standalone C99 example with both `CMakeLists.txt` and offline `Makefile` (verified with `gcc` static + shared + ASan/UBSan + `ctypes` smoke test), plus matched C ABI vs. Python vs. Rust latency benchmarks stored untracked under `target/v4_s07_bench/`.

---

## 3. Consequences

### Positive
- Zero impact on root `qcc` (`0` `unsafe`, pure safe Rust, zero new external crates) or `crates/qcc-python/`.
- Clean, leak-free C99 ABI verified under ASan/UBSan/LSan and usable from C, C++, `ctypes`, Julia, Go, and C#.
- Deterministic pure-Rust MLIR (dual-dialect) and QIR 2.0 (opaque-`ptr` Base/Adaptive) emitters with independent verification.

### Trade-offs
- Offline environment lacks `cbindgen`, `cmake`, `clang`, and `qir-runner`; Phase 122 uses an audited 1-for-1 `include/qcc.h` + `cbindgen.toml`, Phase 125 reports transparently when running the independent Python QIR simulator fallback, and Phase 126 verifies `examples/c_api/` via `Makefile` alongside `CMakeLists.txt`.

---

## 4. Verified Implementation Results (`v0.9.0`, Phases 122–127)

- **Isolated C99 ABI (`cb30d70`, `a740bf7`)**:
  - `46` exported `qcc_*` public symbols verified 1-for-1 against `crates/qcc-capi/include/qcc.h` (unit test) and `nm -D --defined-only libqcc_capi.so`.
  - Clean ASan + UBSan + LSan verification on both `crates/qcc-capi/tests/test_capi.c` and `examples/c_api/main.c` (`-std=c99 -Wall -Wextra -Werror`, zero leaks, zero UB); byte-identical static-vs-shared output; `2/2` stdlib `ctypes` portability tests PASS.
  - **5-Trial Apples-to-Apples Release Benchmark (`target/v4_s07_bench/v090_capi_bench.json`, `O2`, `threads=1`, `verify=false`, 100% `cx`/`depth`/`swaps`/`legal` parity)**:
    - `qft_4` (`linear:4`, `cx=17, d=42, sw=3`): Native Rust `1.80 ms` | C static `1.81 ms` (`+0.0064 ms` overhead) | C shared `1.87 ms` (`+0.0079 ms`) | Python `qcc-py` `1.89 ms` (`+0.1122 ms` overhead).
    - `heavy_hex_27` (`cx=1,418, d=590, sw=426`): Native Rust `44.97 ms` | C static `44.97 ms` (`+0.0076 ms`) | C shared `41.57 ms` (`+0.0097 ms`) | Python `qcc-py` `49.18 ms` (`+2.4371 ms` overhead).
    - `heavy_hex_65` (`cx=6,541, d=1,424, sw=2,053`): Native Rust `179.77 ms` | C static `179.78 ms` (`+0.0126 ms`) | C shared `177.60 ms` (`+0.0150 ms`) | Python `qcc-py` `199.47 ms` (`+6.9277 ms` overhead).
    - `heavy_hex_127` (`cx=19,559, d=3,488, sw=6,274`): Native Rust `669.14 ms` | C static `669.16 ms` (`+0.0187 ms`) | C shared `653.68 ms` (`+0.0323 ms`) | Python `qcc-py` `738.37 ms` (`+18.8645 ms` overhead).
- **Dual-Dialect Textual MLIR (`6b5f1f6`)**: `16/16` positive emissions verified (8 circuits × `{imperative_ref, ssa_value}` with byte-identical SHA-256 determinism) + `7/7` adversarial verifier fault injections caught (`QubitCloned`, `LeakedQubit`, `UseBeforeDef`, `DuplicateSsaDef`, `YieldMismatch`, `UnbalancedBraces`, asymmetric branch consumption).
- **QIR 2.0 Emitter & Independent `.ll` Oracle (`13fd13a`, `c06403f`)**:
  - Rust emitter + `.ll` verifier: `5/5` Base Profile + `5/5` Adaptive Profile verified (incl. `mcmr_bv_5q_2q`), `10/10` Base Profile fail-closed rejections, and `8/8` adversarial Rust `.ll` verifier mutations caught.
  - Independent Python oracle (`tools/independent_oracle/qir_verify.py`, `execution_backend = "python_qiskit_qir_interpreter"`, `qir_runner_available = False`): `6/6` Base Profile (`worst_sv_diff = 1.241e-16` on real `heron_line_5_fractional` `rzz`+`cz`+`rx`+`sx`+`rz`, `5.551e-17` on `spare_ancilla_3q`), `7/7` Adaptive Profile (`teleport` `1-TVD = 0.9915–1.0000`, `rus_while`/`switch_3arm`/`mcmr_bv_5q_2q` `1-TVD = 1.0000`), and `7/7` adversarial oracle fault injections caught.
- **Offline Environment Disclosures**: `cbindgen`, `cmake`, `clang`, and `qir-runner` are absent in this offline environment; `include/qcc.h`, `Makefile`, and `python_qiskit_qir_interpreter` provide the verified offline paths while `cbindgen.toml`, `CMakeLists.txt`, and `qir-runner` auto-detection remain ready when installed.
