# QCC Roadmap v4.0 — Stage `V4-S07` Atomic Execution Backlog (`v0.9.0`, Phases `122–127`)

- **Parent Roadmap**: [`docs/roadmap/roadmap-v4.0.md`](../roadmap-v4.0.md)
- **Architecture Decision**: [`docs/decisions/ADR-0014-capi-mlir-qir.md`](../../decisions/ADR-0014-capi-mlir-qir.md)
- **Baseline**: `main` at `8454eb0` (`tag: v0.8.5`, Stage `V4-S06` complete, `1,794` Rust tests, `27` `pytest`, `0` `unsafe` in `src/` & `crates/qcc-python/src/`)
- **Structure**: `6` phases × `6` atomic tasks = **`36` tasks** × `4` verifiable checks = **`144` checks**
- **Two-Tier Verification Policy**: Phases `122–126` use **Tier 1 Fast Iteration Gate** only; Phase `127` runs the full **Tier 2 Release Gate** once prior to tagging `v0.9.0`.
- **Environment Truth (Audited 2026-12-20)**: `cc`/`gcc` with `-fsanitize=address,undefined` **available**; `cbindgen`, `cmake`, `ninja`, `clang`, and `qir-runner` **not installed** in the local offline environment. Phase 122 ships a deterministic C99 `include/qcc.h` + `cbindgen.toml` (with automated signature verification); Phase 125 handles optional `qir-runner` cleanly with an independent textual QIR IR verifier/simulator fallback; Phase 126 ships both `CMakeLists.txt` and an offline `Makefile` harness verified with `gcc`.

---

## Phase 122 — `ADR-0014`, Isolated `crates/qcc-capi/`, `qcc.h` & ASan/UBSan C99 Harness (`V4-S07.P122`)

### `V4-S07.P122.T01` — Author `ADR-0014` & Expand Stage `V4-S07` Backlog
- **Prerequisites**: `V4-S06` complete (`v0.8.5` / `8454eb0`).
- **Target Files / Crates**: `docs/decisions/ADR-0014-capi-mlir-qir.md`, `docs/roadmap/v4/S07_tasks.md`.
- **API / Invariant Contract**: Freeze the isolated `crates/qcc-capi/` C99 ABI contract (opaque handles `qcc_circuit_t`, `qcc_target_t`, `qcc_layout_t`, `qcc_compile_result_t`, `qcc_status_t` codes, thread-local last error, `catch_unwind` panic firewall, narrowly audited `unsafe` strictly inside `crates/qcc-capi/src/`), dual-dialect MLIR contract (`!qcc.qubit` imperative vs. `!qcc.val_qubit` SSA linear value semantics), QIR 2.0 opaque-`ptr` Base/Adaptive Profile contract, and Phase 125–126 offline verification contracts.
- **Tier 1 Command**: `test -f docs/decisions/ADR-0014-capi-mlir-qir.md && test -f docs/roadmap/v4/S07_tasks.md`
- **Rollback / Fallback**: Resolve ABI or dialect ambiguities in `ADR-0014` before writing C FFI code.
- **Verifiable Checks**:
  - `V4-S07.P122.T01.C01`: `ADR-0014` specifies exact opaque handle ownership, `qcc_status_t`, `catch_unwind`, and `unsafe` isolation rules.
  - `V4-S07.P122.T01.C02`: `ADR-0014` freezes both MLIR dialects (`!qcc.qubit` and `!qcc.val_qubit`) and QIR 2.0 Base/Adaptive Profiles.
  - `V4-S07.P122.T01.C03`: `S07_tasks.md` contains exactly 36 atomic tasks and 144 verifiable checks anchored to live paths.
  - `V4-S07.P122.T01.C04`: Zero invented scope outside `V4-S07` Phases 122–127.

### `V4-S07.P122.T02` — Scaffold Isolated `crates/qcc-capi/` Workspace (`cdylib` + `staticlib`)
- **Prerequisites**: `V4-S07.P122.T01`.
- **Target Files / Crates**: `crates/qcc-capi/Cargo.toml`, `crates/qcc-capi/Cargo.lock`, `crates/qcc-capi/.gitignore`, `crates/qcc-capi/cbindgen.toml`, `crates/qcc-capi/src/error.rs`.
- **API / Invariant Contract**: Create standalone `[workspace]` crate `qcc-capi` (`version = "0.8.5"`, `edition = "2021"`, `crate-type = ["cdylib", "staticlib"]`) depending solely on `qcc = { path = "../.." }` with zero new external crates. Implement `QccStatus` (`#[repr(C)]`), thread-local last-error string storage, `ffi_guard` wrapping every `extern "C"` call in `std::panic::catch_unwind`, and `qcc_last_error_message` / `qcc_clear_last_error` / `qcc_string_free`. Keep root `Cargo.toml` and `src/` completely untouched.
- **Tier 1 Command**: `cargo check --offline --manifest-path crates/qcc-capi/Cargo.toml`
- **Rollback / Fallback**: Fix any workspace isolation or linkage issue before adding handle wrappers.
- **Verifiable Checks**:
  - `V4-S07.P122.T02.C01`: Root `Cargo.toml` has zero C/Python/PyO3 dependencies (`ROOT_PURE_RUST`) and `0` `unsafe` in `src/`.
  - `V4-S07.P122.T02.C02`: `crates/qcc-capi/Cargo.toml` builds offline with zero extra external crates.
  - `V4-S07.P122.T02.C03`: `ffi_guard` catches panics and translates them to `QCC_ERR_PANIC` with message.
  - `V4-S07.P122.T02.C04`: Both `libqcc_capi.so` (`cdylib`) and `libqcc_capi.a` (`staticlib`) artifacts build cleanly.

### `V4-S07.P122.T03` — Implement Opaque Handles (`qcc_circuit_t`, `qcc_target_t`, `qcc_layout_t`, `qcc_compile_result_t`)
- **Prerequisites**: `V4-S07.P122.T02`.
- **Target Files / Crates**: `crates/qcc-capi/src/lib.rs`, `crates/qcc-capi/src/handles.rs`.
- **API / Invariant Contract**: Expose opaque heap-boxed C handles with null-safe `_free` destructors, version query (`qcc_version`), circuit constructors (`qcc_circuit_new`, `qcc_circuit_from_qasm`, `qcc_circuit_to_qasm`, gate append helpers for `h`/`x`/`y`/`z`/`sx`/`rx`/`ry`/`rz`/`cx`/`cz`/`rzz`/`swap`/`measure`/`reset`/`barrier`, metadata getters `num_qubits`/`num_clbits`/`gate_count`/`depth`/`global_phase`), target constructors (`qcc_target_preset`, `qcc_target_from_json`, `qcc_target_to_json`, getters `num_qubits`/`name`/`is_modular`/`is_zoned`), and layout wrapper (`qcc_layout_num_logical`, `qcc_layout_num_physical`, `qcc_layout_get_physical`, `qcc_layout_get_logical`, `qcc_layout_to_json`). Fail closed on null pointers, invalid UTF-8, out-of-range qubits, non-finite angles, or unknown presets.
- **Tier 1 Command**: `cargo test --offline --manifest-path crates/qcc-capi/Cargo.toml`
- **Rollback / Fallback**: Reject any invalid FFI argument with a typed `QccStatus` error code and thread-local diagnostic message.
- **Verifiable Checks**:
  - `V4-S07.P122.T03.C01`: Null pointers on every input/output/free function fail safely with `QCC_ERR_NULL_POINTER` (or no-op on `*_free(NULL)`).
  - `V4-S07.P122.T03.C02`: Out-of-bounds qubits, non-finite parameters, invalid UTF-8, and bad QASM/JSON fail closed.
  - `V4-S07.P122.T03.C03`: `qcc_circuit_from_qasm` / `qcc_circuit_to_qasm` round-trip preserves gates and global phase.
  - `V4-S07.P122.T03.C04`: `qcc_target_preset` resolves `linear:<n>`, `ring:<n>`, `grid:<r>x<c>`, `heavy_hex_27/65/127/133/156`, `*_fractional`, and `heron_line_5_fractional`.

### `V4-S07.P122.T04` — Implement Compilation Entry Point & Result/Layout Accessors
- **Prerequisites**: `V4-S07.P122.T03`.
- **Target Files / Crates**: `crates/qcc-capi/src/lib.rs`, `crates/qcc-capi/src/handles.rs`.
- **API / Invariant Contract**: Define `#[repr(C)] QccCompileOptions` (`opt_level`, `kak_resynthesis`, `elide_swaps`, `score_after_kak`, `use_vf2_layout`, `vf2_post_layout`, `routing_candidates`, `threads`, `seed`, `verify`, `verify_max_qubits`) with `qcc_compile_options_default()`. Implement `qcc_compile(circuit, target, options, &out_result)` invoking `CompilerPipeline::compile` directly, plus getters on `qcc_compile_result_t` (`qcc_result_physical_circuit`, `qcc_result_initial_layout`, `qcc_result_final_layout`, `qcc_result_qasm`, `qcc_result_report_json`, `qcc_result_metrics`, `qcc_result_is_legal`, `qcc_result_is_verified`, `qcc_result_compile_time_ms`).
- **Tier 1 Command**: `cargo test --offline --manifest-path crates/qcc-capi/Cargo.toml`
- **Rollback / Fallback**: Return `QCC_ERR_COMPILE` with structured message on pipeline failure; never mutate input handles.
- **Verifiable Checks**:
  - `V4-S07.P122.T04.C01`: `qcc_compile` compiles Bell, QFT-4, and `heavy_hex_27` cleanly with `is_legal == true`.
  - `V4-S07.P122.T04.C02`: `initial_layout` and `final_layout` returned as independent owned `qcc_layout_t*` handles matching Rust `CompilationResult`.
  - `V4-S07.P122.T04.C03`: Invalid `opt_level > 3` or `routing_candidates == 0` fails closed with `QCC_ERR_INVALID_ARG`.
  - `V4-S07.P122.T04.C04`: Deterministic outputs across repeated calls with identical `seed` and `threads`.

### `V4-S07.P122.T05` — Author C99 Header `include/qcc.h`, Signature Parity Test & ASan/UBSan Harness
- **Prerequisites**: `V4-S07.P122.T04`.
- **Target Files / Crates**: `crates/qcc-capi/include/qcc.h`, `crates/qcc-capi/tests/test_capi.c`, `crates/qcc-capi/src/lib.rs`.
- **API / Invariant Contract**: Write clean C99/C++ (`#ifdef __cplusplus extern "C"`) header `crates/qcc-capi/include/qcc.h` matching every exported `#[no_mangle] extern "C"` symbol and `#[repr(C)]` struct layout 1-for-1 (configured identically to `cbindgen.toml`). Add C99 test program `crates/qcc-capi/tests/test_capi.c` exercising creation, compilation, layouts, QASM round-trip, target presets, JSON import/export, every error code, null-safety, `*_free(NULL)`, and memory ownership with zero leaks under `gcc -std=c99 -Wall -Wextra -Werror -fsanitize=address,undefined`.
- **Tier 1 Command**: `cargo build --offline --manifest-path crates/qcc-capi/Cargo.toml && gcc -std=c99 -Wall -Wextra -Werror -fsanitize=address,undefined -I crates/qcc-capi/include crates/qcc-capi/tests/test_capi.c crates/qcc-capi/target/debug/libqcc_capi.a -lpthread -ldl -lm -o crates/qcc-capi/target/test_capi && crates/qcc-capi/target/test_capi`
- **Rollback / Fallback**: Fix any header/struct mismatch, leak, or UB reported by ASan/UBSan before finishing Phase 122.
- **Verifiable Checks**:
  - `V4-S07.P122.T05.C01`: Every exported `qcc_*` symbol in `libqcc_capi` matches `include/qcc.h` 1-for-1.
  - `V4-S07.P122.T05.C02`: `test_capi.c` compiles with `-std=c99 -Wall -Wextra -Werror` and zero warnings.
  - `V4-S07.P122.T05.C03`: ASan + UBSan + LeakSanitizer report zero leaks, zero buffer overflows, and zero UB.
  - `V4-S07.P122.T05.C04`: Rust unit tests in `crates/qcc-capi` cover panic firewall, error clearing, and negative FFI paths.

### `V4-S07.P122.T06` — Phase 122 Tier 1 Verification Gate
- **Prerequisites**: `V4-S07.P122.T01`–`T05`.
- **Target Files / Crates**: `crates/qcc-capi/`, `docs/decisions/ADR-0014-capi-mlir-qir.md`, `docs/roadmap/v4/S07_tasks.md`.
- **API / Invariant Contract**: Pass `fmt` (root, `qcc-python`, `qcc-capi`), `clippy -D warnings -W clippy::needless-late-init` (root, `qcc-python`, `qcc-capi`), `--no-default-features`, `qcc-capi` Rust tests + ASan/UBSan C99 harness, `0` `unsafe` in `src/` & `crates/qcc-python/src/`, and `ROOT_PURE_RUST`.
- **Tier 1 Command**: `cargo fmt --check --manifest-path crates/qcc-capi/Cargo.toml && cargo clippy --offline --manifest-path crates/qcc-capi/Cargo.toml --all-targets -- -D warnings -W clippy::needless-late-init && cargo test --offline --manifest-path crates/qcc-capi/Cargo.toml`
- **Rollback / Fallback**: Fix any warning or failure before starting Phase 123.
- **Verifiable Checks**:
  - `V4-S07.P122.T06.C01`: `fmt` and `clippy` clean on root, `qcc-python`, and `qcc-capi`.
  - `V4-S07.P122.T06.C02`: `--no-default-features` compiles cleanly on root `qcc`.
  - `V4-S07.P122.T06.C03`: `qcc-capi` Rust tests and ASan/UBSan C99 harness pass cleanly.
  - `V4-S07.P122.T06.C04`: `0` `unsafe` in `src/` and `crates/qcc-python/src/`; `ROOT_PURE_RUST` preserved.

---

## Phase 123 — Pure-Rust Dual-Dialect Textual MLIR Export (`V4-S07.P123`)

### `V4-S07.P123.T01` — Create `src/backend/mlir/` Module & Shared Options/Errors
- **Prerequisites**: `V4-S07.P122` complete.
- **Target Files / Crates**: `src/backend/mlir/mod.rs`, `src/backend/mod.rs`, `src/lib.rs`.
- **API / Invariant Contract**: Define `MlirDialect::{ImperativeRef, SsaValue}`, `MlirEmitOptions` (`dialect`, `module_name`, `include_global_phase`, `include_locations`), `MlirError`, and unified `emit_mlir(circuit, options)`. Zero new external crates; pure safe Rust.
- **Tier 1 Command**: `cargo test --offline --test backend_mlir`
- **Rollback / Fallback**: Return typed `MlirError` on unsupported operations or non-finite parameters.
- **Verifiable Checks**:
  - `V4-S07.P123.T01.C01`: `emit_mlir` re-exported cleanly from `qcc::backend::mlir` and `qcc`.
  - `V4-S07.P123.T01.C02`: Deterministic output (zero `HashMap`/`HashSet` iteration).
  - `V4-S07.P123.T01.C03`: Existing `src/backend/openqasm/` remains untouched and byte-identical.
  - `V4-S07.P123.T01.C04`: Zero `unsafe` in `src/`.

### `V4-S07.P123.T02` — Implement Imperative Resource-Reference Dialect (`!qcc.qubit`)
- **Prerequisites**: `V4-S07.P123.T01`.
- **Target Files / Crates**: `src/backend/mlir/imperative.rs`, `src/backend/mlir/mod.rs`.
- **API / Invariant Contract**: Emit well-formed textual MLIR `module @name { func.func @main() { ... } }` allocating `%q0 = qcc.alloc : !qcc.qubit` and `%c0 = qcc.alloc_bit : !qcc.bit`, emitting `qcc.gate`, `qcc.measure`, `qcc.reset`, `qcc.barrier`, `qcc.gphase`, and nested `qcc.if` / `qcc.while` / `qcc.switch` regions in deterministic topological order with proper indentation and `qcc.dealloc`.
- **Tier 1 Command**: `cargo test --offline --test backend_mlir imperative`
- **Rollback / Fallback**: Fail closed with `MlirError::UnsupportedOperation` for any unmapped construct.
- **Verifiable Checks**:
  - `V4-S07.P123.T02.C01`: Every allocated `!qcc.qubit` and `!qcc.bit` is defined before use and released cleanly.
  - `V4-S07.P123.T02.C02`: Preserves exact gate order, parameter expressions, and global phase attribute.
  - `V4-S07.P123.T02.C03`: Emits nested dynamic `IfElse`/`WhileLoop`/`SwitchCase` regions deterministically.
  - `V4-S07.P123.T02.C04`: Byte-identical across repeated emissions.

### `V4-S07.P123.T03` — Implement SSA Value-Semantic Dialect (`!qcc.val_qubit`)
- **Prerequisites**: `V4-S07.P123.T01`.
- **Target Files / Crates**: `src/backend/mlir/ssa_value.rs`, `src/backend/mlir/mod.rs`.
- **API / Invariant Contract**: Emit pure SSA value-semantic MLIR where every quantum operation consumes input `!qcc.val_qubit` SSA values and produces fresh output `!qcc.val_qubit` SSA values (e.g., `%q0_1, %q1_1 = qcc.val_gate "cx"(%q0_0, %q1_0) : (!qcc.val_qubit, !qcc.val_qubit) -> (!qcc.val_qubit, !qcc.val_qubit)`), ending with `qcc.val_dealloc` on every final wire version. Fail closed on unsupported control-flow constructs if linear-value region yielding cannot be verified.
- **Tier 1 Command**: `cargo test --offline --test backend_mlir ssa_value`
- **Rollback / Fallback**: Return `MlirError::UnsupportedInSsaDialect` rather than emitting invalid SSA IR.
- **Verifiable Checks**:
  - `V4-S07.P123.T03.C01`: Every `!qcc.val_qubit` SSA value is defined exactly once.
  - `V4-S07.P123.T03.C02`: Every `!qcc.val_qubit` SSA value is consumed **at most once** (no-cloning) and live wires terminate in `qcc.val_dealloc`.
  - `V4-S07.P123.T03.C03`: Classical `IfElse` regions thread yielded `!qcc.val_qubit` results via `qcc.val_yield`.
  - `V4-S07.P123.T03.C04`: Deterministic SSA naming across repeated emissions.

### `V4-S07.P123.T04` — Implement Linear No-Cloning & Dominance Verifier (`verify_mlir_module`)
- **Prerequisites**: `V4-S07.P123.T02`, `V4-S07.P123.T03`.
- **Target Files / Crates**: `src/backend/mlir/verifier.rs`, `src/backend/mlir/mod.rs`.
- **API / Invariant Contract**: Build a pure-Rust structural MLIR verifier checking balanced braces, unique SSA definitions per scope, strict def-before-use dominance, and linear single-use no-cloning on `!qcc.val_qubit` values (catching injected cloning, double-free, and use-before-def faults).
- **Tier 1 Command**: `cargo test --offline --test backend_mlir verifier`
- **Rollback / Fallback**: Fail closed on any structural or linearity violation.
- **Verifiable Checks**:
  - `V4-S07.P123.T04.C01`: Every emitted imperative and SSA MLIR output passes `verify_mlir_module`.
  - `V4-S07.P123.T04.C02`: Fault-injected qubit cloning (`!qcc.val_qubit` used twice) is rejected.
  - `V4-S07.P123.T04.C03`: Fault-injected use-before-def and duplicate SSA definition are rejected.
  - `V4-S07.P123.T04.C04`: Fault-injected unbalanced region brace is rejected.

### `V4-S07.P123.T05` — Wire `--emit-mlir` CLI & `qcc_circuit_to_mlir` C ABI
- **Prerequisites**: `V4-S07.P123.T04`.
- **Target Files / Crates**: `src/cli/compile.rs`, `crates/qcc-capi/src/lib.rs`, `crates/qcc-capi/include/qcc.h`, `tests/backend_mlir.rs`.
- **API / Invariant Contract**: Add optional `--emit-mlir <ref|value>` CLI flag and `qcc_circuit_to_mlir(circuit, dialect, &out_str)` C ABI helper without altering default CLI output or OpenQASM emission.
- **Tier 1 Command**: `cargo test --offline --test backend_mlir --test cli`
- **Rollback / Fallback**: Keep default CLI behavior byte-identical when `--emit-mlir` is omitted.
- **Verifiable Checks**:
  - `V4-S07.P123.T05.C01`: Both dialects emit cleanly from CLI and C ABI.
  - `V4-S07.P123.T05.C02`: Invalid dialect enum in C ABI returns `QCC_ERR_INVALID_ARG`.
  - `V4-S07.P123.T05.C03`: Comprehensive `tests/backend_mlir.rs` suite passes (Bell, QFT-4, GHZ, dynamic `IfElse`, fault injections).
  - `V4-S07.P123.T05.C04`: Existing `tests/cli.rs` remains green.

### `V4-S07.P123.T06` — Phase 123 Tier 1 Verification Gate
- **Prerequisites**: `V4-S07.P123.T01`–`T05`.
- **Target Files / Crates**: `src/backend/mlir/`, `crates/qcc-capi/`, `tests/backend_mlir.rs`.
- **API / Invariant Contract**: Pass `fmt`, `clippy -D warnings -W clippy::needless-late-init`, `--no-default-features`, `backend_mlir`, `qcc-capi` tests + ASan/UBSan C99 check.
- **Tier 1 Command**: `cargo fmt --check && cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init && cargo check --offline --no-default-features && cargo test --offline --test backend_mlir`
- **Rollback / Fallback**: Fix any warning or failure before Phase 124.
- **Verifiable Checks**:
  - `V4-S07.P123.T06.C01`: `fmt` and `clippy` clean across root and `crates/qcc-capi/`.
  - `V4-S07.P123.T06.C02`: `--no-default-features` compiles cleanly.
  - `V4-S07.P123.T06.C03`: `backend_mlir` and C99 ASan/UBSan tests pass.
  - `V4-S07.P123.T06.C04`: Zero `unsafe` in `src/`.

---

## Phase 124 — Pure-Rust QIR 2.0 Textual LLVM IR (`.ll`) Emitter (`V4-S07.P124`)

### `V4-S07.P124.T01` — Create `src/backend/qir/` Module, Profile Selection & Module Metadata
- **Prerequisites**: `V4-S07.P123` complete.
- **Target Files / Crates**: `src/backend/qir/mod.rs`, `src/backend/mod.rs`, `src/lib.rs`.
- **API / Invariant Contract**: Define `QirProfile::{Base, Adaptive}`, `QirEmitOptions` (`profile`, `entry_name`, `include_global_phase_metadata`, `auto_select_profile`), `QirError`, and `emit_qir(circuit, options)`. Always emit opaque LLVM `ptr` pointers (zero typed `%Qubit*` / `%Result*` legacy pointers) and QIR 2.0 attributes (`qir_profiles`, `output_labeling_schema`, `required_num_qubits`, `required_num_results`, `entry_point`).
- **Tier 1 Command**: `cargo test --offline --test backend_qir`
- **Rollback / Fallback**: Return typed `QirError` on unsupported operations or profile violations.
- **Verifiable Checks**:
  - `V4-S07.P124.T01.C01`: Emitted `.ll` uses opaque `ptr` exclusively (zero `%Qubit*` or `%Result*`).
  - `V4-S07.P124.T01.C02`: Module attributes carry exact `required_num_qubits` and `required_num_results`.
  - `V4-S07.P124.T01.C03`: Deterministic ordering of declarations, calls, and metadata.
  - `V4-S07.P124.T01.C04`: Zero `unsafe` and zero new external crates.

### `V4-S07.P124.T02` — Implement QIR 2.0 Base Profile Lowering & Gate Intrinsics
- **Prerequisites**: `V4-S07.P124.T01`.
- **Target Files / Crates**: `src/backend/qir/emitter.rs`, `src/backend/qir/intrinsics.rs`.
- **API / Invariant Contract**: Lower standard unitary gates (`h`, `x`, `y`, `z`, `s`, `sdg`, `t`, `tdg`, `sx`, `rx`, `ry`, `rz`, `cx`, `cz`, `rzz`, `swap`, `ccx`, etc. via exact QIS declarations `__quantum__qis__<gate>__body` and exact decompositions where needed without dropping global phase), terminal measurements (`__quantum__qis__mz__body`), and `__quantum__rt__result_record_output`. Reject mid-circuit measurement, reset-after-measure, or `ControlFlow` fail-closed when `QirProfile::Base` is requested.
- **Tier 1 Command**: `cargo test --offline --test backend_qir base_profile`
- **Rollback / Fallback**: Return `QirError::BaseProfileViolation` if dynamic constructs are present in Base mode.
- **Verifiable Checks**:
  - `V4-S07.P124.T02.C01`: Base Profile Bell, GHZ, QFT-4, and Heron `CZ`/`RZZ`/`RX` emit valid QIR 2.0 `.ll`.
  - `V4-S07.P124.T02.C02`: Static qubit/result pointers use `inttoptr (i64 k to ptr)` or `null` for index 0 cleanly.
  - `V4-S07.P124.T02.C03`: `mz` after `mz` or `ControlFlow` rejected fail-closed in `Base` mode.
  - `V4-S07.P124.T02.C04`: Global phase preserved as explicit metadata attribute (`qcc_global_phase_rad`).

### `V4-S07.P124.T03` — Implement QIR 2.0 Adaptive Profile Lowering (`IfElse`, `WhileLoop`, `SwitchCase`, `Reset`)
- **Prerequisites**: `V4-S07.P124.T02`.
- **Target Files / Crates**: `src/backend/qir/emitter.rs`, `src/backend/qir/mod.rs`.
- **API / Invariant Contract**: Under `QirProfile::Adaptive`, lower mid-circuit `mz`, `reset`, and structured `Operation::ControlFlow` (`IfElse`, `WhileLoop`, `SwitchCase`) into valid SSA LLVM IR basic blocks (`br i1`, `switch i64`, `call i1 @__quantum__qis__read_result__body(ptr)`, `__quantum__rt__tuple_record_output` / `__quantum__rt__result_record_output`), ensuring every basic block ends in a single valid terminator and unique block/SSA labels.
- **Tier 1 Command**: `cargo test --offline --test backend_qir adaptive_profile`
- **Rollback / Fallback**: Fail closed with `QirError::UnsupportedControlFlow` on symbolic or invalid condition widths.
- **Verifiable Checks**:
  - `V4-S07.P124.T03.C01`: Teleportation (`IfElse`), RUS (`WhileLoop`), and `SwitchCase` emit well-formed LLVM CFG blocks.
  - `V4-S07.P124.T03.C02`: Multi-bit little-endian `ClassicalCondition` matches QCC semantics (`c[0]` = LSB).
  - `V4-S07.P124.T03.C03`: Every basic block terminates strictly once (`br`, `switch`, or `ret void`).
  - `V4-S07.P124.T03.C04`: Zero duplicate basic-block labels or SSA value names across nested regions.

### `V4-S07.P124.T04` — Implement Pure-Rust Structural QIR 2.0 Validator (`validate_qir_module`)
- **Prerequisites**: `V4-S07.P124.T03`.
- **Target Files / Crates**: `src/backend/qir/validator.rs`, `src/backend/qir/mod.rs`.
- **API / Invariant Contract**: Implement structural `.ll` validator verifying opaque `ptr` compliance (no typed `%Qubit*`/`%Result*`), declaration/call arity and type matching, required QIR 2.0 attribute tags, CFG basic-block terminator legality, and Base Profile ordering rules (no gate after `mz`, no `br`/`switch`).
- **Tier 1 Command**: `cargo test --offline --test backend_qir validator`
- **Rollback / Fallback**: Reject malformed `.ll` with explicit line/reason error.
- **Verifiable Checks**:
  - `V4-S07.P124.T04.C01`: All emitted Base and Adaptive fixtures pass `validate_qir_module`.
  - `V4-S07.P124.T04.C02`: Injected typed `%Qubit*` pointer is rejected.
  - `V4-S07.P124.T04.C03`: Injected gate-after-measure in Base Profile is rejected.
  - `V4-S07.P124.T04.C04`: Injected unterminated basic block / arity mismatch is rejected.

### `V4-S07.P124.T05` — Wire `--emit-qir` CLI & `qcc_circuit_to_qir` C ABI + Tests
- **Prerequisites**: `V4-S07.P124.T04`.
- **Target Files / Crates**: `src/cli/compile.rs`, `crates/qcc-capi/src/lib.rs`, `crates/qcc-capi/include/qcc.h`, `tests/backend_qir.rs`.
- **API / Invariant Contract**: Add optional `--emit-qir <base|adaptive>` CLI flag and `qcc_circuit_to_qir(circuit, profile, &out_str)` C ABI helper without altering default CLI output. Add comprehensive `tests/backend_qir.rs`.
- **Tier 1 Command**: `cargo test --offline --test backend_qir --test cli`
- **Rollback / Fallback**: Preserve existing CLI/OpenQASM behavior when `--emit-qir` is omitted.
- **Verifiable Checks**:
  - `V4-S07.P124.T05.C01`: CLI `--emit-qir base` and `--emit-qir adaptive` emit validated `.ll`.
  - `V4-S07.P124.T05.C02`: `qcc_circuit_to_qir` matches Rust `emit_qir` byte-for-byte.
  - `V4-S07.P124.T05.C03`: Unsupported dynamic circuit on `--emit-qir base` fails closed cleanly.
  - `V4-S07.P124.T05.C04`: Existing `tests/cli.rs` remains green.

### `V4-S07.P124.T06` — Phase 124 Tier 1 Verification Gate
- **Prerequisites**: `V4-S07.P124.T01`–`T05`.
- **Target Files / Crates**: `src/backend/qir/`, `crates/qcc-capi/`, `tests/backend_qir.rs`.
- **API / Invariant Contract**: Pass `fmt`, `clippy -D warnings -W clippy::needless-late-init`, `--no-default-features`, `backend_qir`, and `qcc-capi` tests + ASan/UBSan C99 harness.
- **Tier 1 Command**: `cargo fmt --check && cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init && cargo check --offline --no-default-features && cargo test --offline --test backend_qir`
- **Rollback / Fallback**: Resolve all issues before Phase 125.
- **Verifiable Checks**:
  - `V4-S07.P124.T06.C01`: `fmt` and `clippy` clean across root and `crates/qcc-capi/`.
  - `V4-S07.P124.T06.C02`: `--no-default-features` compiles cleanly.
  - `V4-S07.P124.T06.C03`: `backend_qir` and C99 ASan/UBSan harness pass.
  - `V4-S07.P124.T06.C04`: Zero `unsafe` in `src/`.

---

## Phase 125 — Independent QIR 2.0 Oracle (`qir_verify.py` + Optional `qir-runner`) (`V4-S07.P125`)

### `V4-S07.P125.T01` — Build `tools/independent_oracle/qir_verify.py` Parser & Profile Checker
- **Prerequisites**: `V4-S07.P124` complete.
- **Target Files / Crates**: `tools/independent_oracle/qir_verify.py`.
- **API / Invariant Contract**: Parse QCC-emitted QIR 2.0 `.ll` independently in Python (zero QCC internal verifier calls!), extract opaque-`ptr` declarations, gate/measure/reset/CFG ops, `required_num_qubits`, `required_num_results`, and `qir_profiles`, and expose `use_qir_runner` auto-detection (`shutil.which("qir-runner")`). Report transparently whether verification ran via `qir-runner` or the independent Python QIR 2.0 simulator fallback.
- **Tier 1 Command**: `.venv/bin/python3 -m py_compile tools/independent_oracle/qir_verify.py`
- **Rollback / Fallback**: Fail closed on malformed `.ll`, typed pointers, or undeclared intrinsics.
- **Verifiable Checks**:
  - `V4-S07.P125.T01.C01`: Rejects typed `%Qubit*`/`%Result*` pointers independently of Rust.
  - `V4-S07.P125.T01.C02`: Extracts exact `required_num_qubits`, `required_num_results`, and gate counts.
  - `V4-S07.P125.T01.C03`: Labels execution backend (`qir-runner` vs. `independent-python-qir-sim`) truthfully.
  - `V4-S07.P125.T01.C04`: Root `qcc` remains 100% pure Rust.

### `V4-S07.P125.T02` — Add Independent QIR 2.0 Base & Adaptive Simulator + Endianness Normalizer
- **Prerequisites**: `V4-S07.P125.T01`.
- **Target Files / Crates**: `tools/independent_oracle/qir_verify.py`.
- **API / Invariant Contract**: Execute parsed Base and Adaptive QIR 2.0 `.ll` programs using an independent Qiskit-backed statevector/trajectory simulator (or `qir-runner` when installed), normalizing qubit/result ordering explicitly to little-endian (`q[0]` = LSB) and computing `gate_count_parity`, `statevector_max_diff`, and `1 - TVD` against the canonical Qiskit logical reference.
- **Tier 1 Command**: `.venv/bin/python3 -m unittest tools/independent_oracle/tests/test_qir_oracle.py -v`
- **Rollback / Fallback**: Fail verification if any gate parity mismatch, endianness mismatch, or TVD drift occurs.
- **Verifiable Checks**:
  - `V4-S07.P125.T02.C01`: Exact gate-count parity across Base Profile Bell, GHZ, QFT-4, and Heron `CZ`/`RZZ`/`RX`.
  - `V4-S07.P125.T02.C02`: `1 - TVD` matches canonical Qiskit reference across Base and Adaptive (`teleport`, `if_else`, `while`, `switch`) cases.
  - `V4-S07.P125.T02.C03`: Explicit little-endian result-bit normalization verified on asymmetric states (`|01>` vs `|10>`).
  - `V4-S07.P125.T02.C04`: Handles absent `qir-runner` cleanly with truthful fallback status.

### `V4-S07.P125.T03` — Add Optional `qir-runner` Integration Adapter
- **Prerequisites**: `V4-S07.P125.T02`.
- **Target Files / Crates**: `tools/independent_oracle/qir_verify.py`.
- **API / Invariant Contract**: When `qir-runner` exists on `PATH`, invoke it as a subprocess with `--shots`/`--entry` and parse output counts into the same normalized `1 - TVD` comparator. Never silently swallow subprocess errors.
- **Tier 1 Command**: `.venv/bin/python3 -m unittest tools/independent_oracle/tests/test_qir_oracle.py -v`
- **Rollback / Fallback**: Report `qir_runner_available=False` when not installed locally; never pretend `qir-runner` ran.
- **Verifiable Checks**:
  - `V4-S07.P125.T03.C01`: Subprocess output parser unit-tested with synthetic `qir-runner` transcripts.
  - `V4-S07.P125.T03.C02`: Non-zero `qir-runner` exit code propagates as hard failure.
  - `V4-S07.P125.T03.C03`: Output counts normalized cleanly across endianness conventions.
  - `V4-S07.P125.T03.C04`: Zero external network fetches required.

### `V4-S07.P125.T04` — Add QIR Oracle Fault-Injection Tests
- **Prerequisites**: `V4-S07.P125.T02`.
- **Target Files / Crates**: `tools/independent_oracle/tests/test_qir_oracle.py`.
- **API / Invariant Contract**: Inject at least 5 QIR mutations (reversed `cx` operand order, dropped `rz` rotation, flipped `read_result` branch condition, endianness bit swap on asymmetric state, and legacy typed `%Qubit*` pointer) and verify the oracle catches **5/5**.
- **Tier 1 Command**: `.venv/bin/python3 -m unittest tools/independent_oracle/tests/test_qir_oracle.py -v`
- **Rollback / Fallback**: Tighten comparator or parser on any missed fault.
- **Verifiable Checks**:
  - `V4-S07.P125.T04.C01`: Reversed `cx` operand fault caught.
  - `V4-S07.P125.T04.C02`: Dropped rotation / wrong angle fault caught.
  - `V4-S07.P125.T04.C03`: Inverted Adaptive `br i1` condition fault caught.
  - `V4-S07.P125.T04.C04`: Endianness swap and typed `%Qubit*` pointer faults caught (`5/5`).

### `V4-S07.P125.T05` — Wire End-to-End QCC-CLI -> QIR Oracle Verification
- **Prerequisites**: `V4-S07.P125.T04`.
- **Target Files / Crates**: `tools/independent_oracle/tests/test_qir_oracle.py`.
- **API / Invariant Contract**: Invoke `./target/release/qcc compile --emit-qir <base|adaptive>` black-box on canonical static, Heron, and dynamic circuits, verifying both Base and Adaptive outputs through `qir_verify.py`.
- **Tier 1 Command**: `.venv/bin/python3 -m unittest tools/independent_oracle/tests/test_qir_oracle.py -v`
- **Rollback / Fallback**: Fix emitter/lowering discrepancies before Phase 126.
- **Verifiable Checks**:
  - `V4-S07.P125.T05.C01`: Compiled Bell/GHZ/QFT-4 pass QIR Base Profile oracle.
  - `V4-S07.P125.T05.C02`: Compiled Heron `CZ`/`RZZ`/`RX` circuit passes QIR Base Profile oracle.
  - `V4-S07.P125.T05.C03`: Compiled dynamic `teleport`/`if_else`/`while`/`switch` pass QIR Adaptive Profile oracle.
  - `V4-S07.P125.T05.C04`: Temporary artifacts kept inside `target/` or `TemporaryDirectory`.

### `V4-S07.P125.T06` — Phase 125 Tier 1 Verification Gate
- **Prerequisites**: `V4-S07.P125.T01`–`T05`.
- **Target Files / Crates**: `tools/independent_oracle/qir_verify.py`, `tools/independent_oracle/tests/test_qir_oracle.py`.
- **API / Invariant Contract**: Pass `test_qir_oracle.py`, `fmt`, `clippy`, and verify zero changes to root `Cargo.toml` dependencies.
- **Tier 1 Command**: `.venv/bin/python3 -m unittest tools/independent_oracle/tests/test_qir_oracle.py -v`
- **Rollback / Fallback**: Resolve all failures before Phase 126.
- **Verifiable Checks**:
  - `V4-S07.P125.T06.C01`: `test_qir_oracle.py` passes with `5/5` fault injections caught.
  - `V4-S07.P125.T06.C02`: Backend mode (`qir-runner` vs. fallback) explicitly printed.
  - `V4-S07.P125.T06.C03`: Zero Python/QIR deps added to root `Cargo.toml`.
  - `V4-S07.P125.T06.C04`: Working tree free of scratch files.

---

## Phase 126 — C ABI vs. Python/Rust Latency Benchmark & `examples/c_api/` Build (`V4-S07.P126`)

### `V4-S07.P126.T01` — Create `examples/c_api/` Standalone C99 Example + `CMakeLists.txt` & `Makefile`
- **Prerequisites**: `V4-S07.P125` complete.
- **Target Files / Crates**: `examples/c_api/main.c`, `examples/c_api/CMakeLists.txt`, `examples/c_api/Makefile`, `examples/c_api/README.md`.
- **API / Invariant Contract**: Provide a minimal self-contained C99 example building a 4-qubit QFT, compiling for `heavy_hex_27` via `qcc_compile`, printing metrics + initial/final layouts + OpenQASM 3 + MLIR + QIR 2.0 snippets, and freeing every handle cleanly. Provide both `CMakeLists.txt` (standard integration) and `Makefile` (offline `gcc` verification path when `cmake` is absent).
- **Tier 1 Command**: `make -C examples/c_api test`
- **Rollback / Fallback**: Fix linker flags or header paths until `examples/c_api` runs clean under ASan/UBSan.
- **Verifiable Checks**:
  - `V4-S07.P126.T01.C01`: `examples/c_api/main.c` builds with `-std=c99 -Wall -Wextra -Werror`.
  - `V4-S07.P126.T01.C02`: Runs cleanly under ASan/UBSan with zero leaks.
  - `V4-S07.P126.T01.C03`: `CMakeLists.txt` cleanly documents `cmake` integration (noting `cmake` unavailable locally if skipped).
  - `V4-S07.P126.T01.C04`: `README.md` documents exact static/shared linking commands.

### `V4-S07.P126.T02` — Add Release C ABI Latency Benchmark Harness
- **Prerequisites**: `V4-S07.P126.T01`.
- **Target Files / Crates**: `examples/c_api/bench_capi.c`, `examples/c_api/Makefile`.
- **API / Invariant Contract**: Measure wall-clock compile latency (`CLOCK_MONOTONIC`, 5 trials median + min/max) for C ABI (`qcc_compile` on `qft_4/linear`, `heavy_hex_27`, `heavy_hex_65`, `heavy_hex_127`) alongside exact physical metrics (`cx`, `depth`, `swaps`).
- **Tier 1 Command**: `make -C examples/c_api bench`
- **Rollback / Fallback**: Ensure release `libqcc_capi.a` is built prior to benchmarking.
- **Verifiable Checks**:
  - `V4-S07.P126.T02.C01`: Benchmarks run in release mode (`--release`) with zero debug distortion.
  - `V4-S07.P126.T02.C02`: Prints deterministic JSON results cleanly.
  - `V4-S07.P126.T02.C03`: Verifies `is_legal == 1` on every benchmark run.
  - `V4-S07.P126.T02.C04`: Zero memory leaks across repeated iterations.

### `V4-S07.P126.T03` — Run Matched C ABI vs. Python (`qcc-py`) vs. Rust CLI Comparison
- **Prerequisites**: `V4-S07.P126.T02`.
- **Target Files / Crates**: `target/v4_s07_bench/` (untracked benchmark outputs).
- **API / Invariant Contract**: Measure identical circuits (`qft_4`, `heavy_hex_27`, `heavy_hex_65`, `heavy_hex_127`) across pure Rust kernel, C ABI (`libqcc_capi.a`), and Python (`qcc-py` batched FFI) using 5 uncontended trials each; record exact FFI overhead deltas honestly without cherry-picking.
- **Tier 1 Command**: `test -s target/v4_s07_bench/v090_capi_bench.json`
- **Rollback / Fallback**: Re-run any contended measurement before recording numbers.
- **Verifiable Checks**:
  - `V4-S07.P126.T03.C01`: Identical `cx`, `depth`, and `swaps` across Rust, C ABI, and Python for every workload.
  - `V4-S07.P126.T03.C02`: Exact FFI overhead (`C - Rust` vs. `Python - Rust`) recorded in ms.
  - `V4-S07.P126.T03.C03`: Benchmark JSON remains untracked under `target/v4_s07_bench/`.
  - `V4-S07.P126.T03.C04`: Zero temporary files left in `src/` or `examples/`.

### `V4-S07.P126.T04` — Verify Shared Library (`cdylib`) Dynamic Linking
- **Prerequisites**: `V4-S07.P126.T01`.
- **Target Files / Crates**: `examples/c_api/Makefile`.
- **API / Invariant Contract**: Link and execute `examples/c_api/main.c` against `libqcc_capi.so` (`-Wl,-rpath,...`) as well as `libqcc_capi.a` to confirm both `cdylib` and `staticlib` export identical symbols cleanly.
- **Tier 1 Command**: `make -C examples/c_api test-shared`
- **Rollback / Fallback**: Fix missing symbol visibility or rpath flags.
- **Verifiable Checks**:
  - `V4-S07.P126.T04.C01`: Dynamic binary links and runs with exit code 0.
  - `V4-S07.P126.T04.C02`: Static and shared outputs are byte-identical.
  - `V4-S07.P126.T04.C03`: `nm -D` confirms only intended `qcc_*` public symbols exported.
  - `V4-S07.P126.T04.C04`: Zero ASan errors on shared-linked smoke run.

### `V4-S07.P126.T05` — Verify `ctypes` Smoke Interop From Python (No Root Coupling)
- **Prerequisites**: `V4-S07.P126.T04`.
- **Target Files / Crates**: `crates/qcc-capi/tests/test_ctypes_smoke.py` (dev verification only).
- **API / Invariant Contract**: Load `libqcc_capi.so` from stdlib `ctypes` in Python (verifying C ABI portability for foreign runtimes like Julia/Go/C#) and confirm `qcc_version()` and `qcc_compile()` match expected results with proper `*_free`.
- **Tier 1 Command**: `.venv/bin/python3 -m unittest crates/qcc-capi/tests/test_ctypes_smoke.py -v`
- **Rollback / Fallback**: Fix any ABI struct alignment mismatch caught by `ctypes`.
- **Verifiable Checks**:
  - `V4-S07.P126.T05.C01`: `ctypes` matches `QccCompileOptions` struct size/offsets cleanly.
  - `V4-S07.P126.T05.C02`: Compiles Bell circuit and reads exact `cx == 1`, `is_legal == 1`.
  - `V4-S07.P126.T05.C03`: Invalid preset triggers `QCC_ERR_*` and readable `qcc_last_error_message`.
  - `V4-S07.P126.T05.C04`: Root `qcc` remains zero-Python (`ROOT_PURE_RUST`).

### `V4-S07.P126.T06` — Phase 126 Tier 1 Verification Gate
- **Prerequisites**: `V4-S07.P126.T01`–`T05`.
- **Target Files / Crates**: `examples/c_api/`, `crates/qcc-capi/`.
- **API / Invariant Contract**: Pass `make -C examples/c_api test test-shared`, `test_ctypes_smoke.py`, `fmt`, and `clippy` on `qcc-capi`.
- **Tier 1 Command**: `make -C examples/c_api test test-shared && .venv/bin/python3 -m unittest crates/qcc-capi/tests/test_ctypes_smoke.py -v`
- **Rollback / Fallback**: Fix any warning or failure before Phase 127.
- **Verifiable Checks**:
  - `V4-S07.P126.T06.C01`: Static + shared `examples/c_api` pass cleanly.
  - `V4-S07.P126.T06.C02`: `ctypes` smoke test passes.
  - `V4-S07.P126.T06.C03`: Uncontended C/Python/Rust benchmark JSON captured.
  - `V4-S07.P126.T06.C04`: Zero scratch files tracked.

---

## Phase 127 — `v0.9.0` Multi-Crate Tier 2 Release Gate & Local Tag (`V4-S07.P127`)

### `V4-S07.P127.T01` — Bump Versions to `0.9.0` & Rebuild All 3 Artifacts Offline
- **Prerequisites**: `V4-S07.P126` complete.
- **Target Files / Crates**: `Cargo.toml`, `Cargo.lock`, `crates/qcc-python/Cargo.toml`, `crates/qcc-python/Cargo.lock`, `crates/qcc-python/pyproject.toml`, `crates/qcc-capi/Cargo.toml`, `crates/qcc-capi/Cargo.lock`.
- **API / Invariant Contract**: Bump `0.8.5` → `0.9.0` across root `qcc`, `qcc-python`, and `qcc-capi`; rebuild `./target/release/qcc`, `.venv` `qcc-py`, and `crates/qcc-capi/target/release/libqcc_capi.{so,a}` offline.
- **Tier 1 Command**: `cargo build --release --offline && cargo build --release --offline --manifest-path crates/qcc-capi/Cargo.toml && ./target/release/qcc --version`
- **Rollback / Fallback**: Revert bump if any lockfile fails to sync.
- **Verifiable Checks**:
  - `V4-S07.P127.T01.C01`: `./target/release/qcc --version` outputs `qcc 0.9.0`.
  - `V4-S07.P127.T01.C02`: `qcc-py` reports `0.9.0`.
  - `V4-S07.P127.T01.C03`: `qcc_version()` from `libqcc_capi` returns `"0.9.0"`.
  - `V4-S07.P127.T01.C04`: All 3 builds succeed strictly offline.

### `V4-S07.P127.T02` — Refresh `README.md`, `ADR-0014`, `S07_tasks.md` & `progress.md`
- **Prerequisites**: `V4-S07.P127.T01`.
- **Target Files / Crates**: `README.md`, `docs/decisions/ADR-0014-capi-mlir-qir.md`, `docs/roadmap/v4/S07_tasks.md`, `docs/project-state/progress.md`.
- **API / Invariant Contract**: Record exact `V4-S07` commit ledger, C ABI vs. Python vs. Rust benchmark table, MLIR/QIR verification stats (explicitly noting offline `qir-runner` / `cbindgen` / `cmake` availability), and verified Tier 2 metrics.
- **Tier 1 Command**: `git diff --stat`
- **Rollback / Fallback**: Sync docs with final Tier 2 output before committing.
- **Verifiable Checks**:
  - `V4-S07.P127.T02.C01`: `README.md` reflects `v0.9.0` and exact verified benchmark JSON.
  - `V4-S07.P127.T02.C02`: `ADR-0014` records `Accepted & Implemented (v0.9.0)` with empirical results.
  - `V4-S07.P127.T02.C03`: `S07_tasks.md` completion ledger lists Phases 122–127 commits.
  - `V4-S07.P127.T02.C04`: `progress.md` updated only with verified evidence.

### `V4-S07.P127.T03` — Run Multi-Crate Rust, Doc & Feature Tier 2 Gates
- **Prerequisites**: `V4-S07.P127.T02`.
- **Target Files / Crates**: Root `qcc`, `crates/qcc-python/`, `crates/qcc-capi/`.
- **API / Invariant Contract**: Run `cargo fmt --check`, `cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init` across all 3 workspaces, `cargo check --offline --no-default-features`, `RUSTDOCFLAGS="-D warnings" cargo doc --offline --no-deps`, and full `cargo test --offline` on root + `qcc-capi`.
- **Tier 1 Command**: `cargo fmt --check && cargo check --offline --no-default-features && RUSTDOCFLAGS="-D warnings" cargo doc --offline --no-deps`
- **Rollback / Fallback**: Hold `v0.9.0` tag on any failure.
- **Verifiable Checks**:
  - `V4-S07.P127.T03.C01`: `fmt` and `clippy` clean on all 3 workspaces.
  - `V4-S07.P127.T03.C02`: `--no-default-features` clean.
  - `V4-S07.P127.T03.C03`: `cargo doc --no-deps` zero warnings.
  - `V4-S07.P127.T03.C04`: Zero failures across all Rust test binaries + doc-tests.

### `V4-S07.P127.T04` — Run C ASan/UBSan, Python, QIR & Independent Oracle Tier 2 Gates
- **Prerequisites**: `V4-S07.P127.T03`.
- **Target Files / Crates**: `crates/qcc-capi/`, `examples/c_api/`, `crates/qcc-python/`, `tools/independent_oracle/`.
- **API / Invariant Contract**: Pass ASan/UBSan C99 tests + `examples/c_api` (static + shared) + `test_ctypes_smoke.py`, full `pytest crates/qcc-python/tests/`, all 4 independent oracles (`fractional`, `o3_nonlocal`, `dynamic`, `qir`), `ci_check.py --stage core`, and `ci_check.py --stage campaign --benchmark-trials 2`.
- **Tier 1 Command**: `.venv/bin/python3 tools/independent_oracle/ci_check.py --stage core --artifact-dir target/v4_s07_oracle_core`
- **Rollback / Fallback**: Hold `v0.9.0` tag on any failure.
- **Verifiable Checks**:
  - `V4-S07.P127.T04.C01`: C ASan/UBSan + shared + `ctypes` tests pass with zero leaks/UB.
  - `V4-S07.P127.T04.C02`: Full `pytest` passes.
  - `V4-S07.P127.T04.C03`: All 4 independent oracles (`fractional`, `o3_nonlocal`, `dynamic`, `qir`) pass.
  - `V4-S07.P127.T04.C04`: `ci_check.py --stage core` and `--stage campaign` pass.

### `V4-S07.P127.T05` — Pure-Rust Root, `unsafe` Audit & Clean-Tree Verification
- **Prerequisites**: `V4-S07.P127.T04`.
- **Target Files / Crates**: `Cargo.toml`, `src/`, `crates/qcc-python/src/`, `crates/qcc-capi/src/`.
- **API / Invariant Contract**: Verify `0` `unsafe` in `src/` and `crates/qcc-python/src/`, `unsafe` strictly scoped inside `crates/qcc-capi/src/` raw-pointer shims, `ROOT_PURE_RUST`, zero untracked scratch files staged, and clean `git diff --check`.
- **Tier 1 Command**: `(grep -rn "unsafe" src/ crates/qcc-python/src/ || echo "ZERO_UNSAFE_MATCHES") && (grep -nE "pyo3|python|qiskit" Cargo.toml || echo "ROOT_PURE_RUST") && git diff --check`
- **Rollback / Fallback**: Clean up any violation before tagging.
- **Verifiable Checks**:
  - `V4-S07.P127.T05.C01`: `0` `unsafe` in `src/` and `crates/qcc-python/src/`.
  - `V4-S07.P127.T05.C02`: `ROOT_PURE_RUST` confirmed.
  - `V4-S07.P127.T05.C03`: Zero `target/` artifacts staged.
  - `V4-S07.P127.T05.C04`: `git diff --check` clean.

### `V4-S07.P127.T06` — Local Release Commit & Annotated Tag `v0.9.0`
- **Prerequisites**: `V4-S07.P127.T05`.
- **Target Files / Crates**: Git metadata (local only; no unrequested push).
- **API / Invariant Contract**: Commit `v0.9.0` locally, create annotated tag `v0.9.0`, verify clean `git status`, and stop for review.
- **Tier 1 Command**: `git status -s && git show v0.9.0 --no-patch`
- **Rollback / Fallback**: Hold tag if any check fails.
- **Verifiable Checks**:
  - `V4-S07.P127.T06.C01`: Working tree clean after commit.
  - `V4-S07.P127.T06.C02`: Annotated tag `v0.9.0` points to release commit.
  - `V4-S07.P127.T06.C03`: Commit/tag messages accurately summarize `V4-S07`.
  - `V4-S07.P127.T06.C04`: No unrequested `git push` executed.

---

## Stage `V4-S07` Completion Ledger (`v0.9.0`)

| Phase | Commit | Summary | Status |
|:---:|:---:|---|:---:|
| `V4-S07.P122` | `cb30d70` | `ADR-0014`, `S07_tasks.md` (`36` tasks / `144` checks), isolated `crates/qcc-capi/`, `include/qcc.h`, `catch_unwind` guards, ASan/UBSan C99 suite | **Completed** |
| `V4-S07.P123` | `6b5f1f6` | Pure-Rust dual-dialect MLIR exporter (`!qcc.qubit` & linear `!qcc.val_qubit`), verifier (`16/16` positive, `7/7` faults caught), `--emit-mlir`, `qcc_circuit_to_mlir` | **Completed** |
| `V4-S07.P124` | `13fd13a` | Pure-Rust QIR 2.0 opaque-`ptr` Base/Adaptive `.ll` emitter, verifier (`10/10` Base fail-closed, `8/8` faults caught), `--emit-qir`, `qcc_circuit_to_qir` | **Completed** |
| `V4-S07.P125` | `c06403f` | Independent Python QIR 2.0 oracle (`qir_verify.py` + `test_qir_oracle.py`, `6/6` Base `< 1e-12`, `7/7` Adaptive `1-TVD >= 0.9915`, `7/7` faults caught) | **Completed** |
| `V4-S07.P126` | `a740bf7` | Standalone `examples/c_api/` (`CMakeLists.txt` + offline `Makefile`), `test_ctypes_smoke.py`, and 5-trial release C ABI vs. Rust vs. Python benchmark | **Completed** |
| `V4-S07.P127` | `v0.9.0` | Multi-crate bump `0.9.0`, docs refresh, 10-check Tier 2 Gate (`1,803/0/0` root + `5/0/0` `qcc-capi`, `27/27` `pytest`, `17/17` oracles, C ASan/UBSan + shared + `ctypes`, `core`/`campaign` PASS), local tag `v0.9.0` | **Completed** |
