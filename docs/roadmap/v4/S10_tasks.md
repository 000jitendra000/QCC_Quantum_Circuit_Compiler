# QCC Roadmap v4.0 — Stage `V4-S10` Atomic Execution Backlog (`v1.0.0`, Phases `140–145`)

- **Parent Roadmap**: [`docs/roadmap/roadmap-v4.0.md`](../roadmap-v4.0.md)
- **Architecture Decision**: [`docs/decisions/ADR-0017-v1-packaging-abi-semver.md`](../../decisions/ADR-0017-v1-packaging-abi-semver.md)
- **Baseline**: `main` at `1d96fdb` (`tag: v0.9.8`, Stage `V4-S09` complete, `1,805` root + `5` `qcc-capi` + `21`/`25` `qcc-ftqc` Rust tests, `27` `pytest`, `20` oracle/smoke, `9` fuzz unit, `200/200` `morphq` `--seed 139`, `0` `unsafe` in `src/`, `crates/qcc-python/src/`, `crates/qcc-ftqc/src/`)
- **Structure**: `6` phases × `6` atomic tasks = **`36` tasks** × `4` verifiable checks = **`144` checks**
- **Offline Toolchain Reality (`2026-12-22` Probe)**:
  - **Present**: `rustc 1.97.0`, `cargo`, `clippy`, `rustfmt`, `maturin 1.16.0`, `pyo3 0.29.0` (`abi3-py310` cached offline), Python `3.12.3` (`venv`, `zipfile`, `qiskit 2.6.2`), `gcc`/`g++`/`make`, `rustup` targets `x86_64-unknown-linux-gnu`, `x86_64-pc-windows-gnu`, `aarch64-linux-android`.
  - **Absent Offline**: `wasm32-unknown-unknown` target, `wasm-bindgen`, `wasm-pack`, Linux `node`, `cargo-audit`, `cargo-semver-checks`, `twine`, macOS/Windows native runners, and live PyPI OIDC registry (all explicitly disclosed in `ADR-0017`).
- **Pre-`1.0.0` Audited API Item**: `crates/qcc-python/src/lib.rs:470,502,1020,1403,2013`, `qiskit_plugin.py:562,740`, and `dynamic_plugin.py:468` default `kak_resynthesis: bool = true` even at `opt_level=0`, overriding `CompilerConfig::for_level(O0).kak_resynthesis == false`. Scheduled for `Option<bool>` alignment in `V4-S10.P143.T01`.
- **Two-Tier Verification Policy**: Phases `140–143` use **Tier 1 Fast Iteration Gate** only; Phase `144` runs the full clean-checkout `v1.0.0` acceptance rehearsal; Phase `145` aligns versions to `1.0.0`, publishes release docs, and creates local annotated tag `v1.0.0` (awaiting explicit push authorization).

---

## Phase 140 — `abi3-py310` Wheels, Multi-OS `wheels.yml` & Blank-`venv` Smoke Tests (`V4-S10.P140`)

### `V4-S10.P140.T01` — Author `ADR-0017` & Expand Stage `V4-S10` Backlog
- **Prerequisites**: `V4-S09` complete (`v0.9.8` / `1d96fdb`).
- **Target Files / Crates**: `docs/decisions/ADR-0017-v1-packaging-abi-semver.md`, `docs/roadmap/v4/S10_tasks.md`.
- **API / Invariant Contract**: Freeze offline toolchain disclosures, `abi3-py310` packaging rules, workspace one-way isolation, PyPI OIDC Trusted Publishing contract, `v1.0.0` SemVer/MSRV/C-ABI/schema stability, `experimental-qldpc` quarantine, `kak_resynthesis: Option<bool>` audit scope, and `wasm32` strategy.
- **Tier 1 Command**: `test -f docs/decisions/ADR-0017-v1-packaging-abi-semver.md && test -f docs/roadmap/v4/S10_tasks.md`
- **Rollback / Fallback**: Resolve contract ambiguities in `ADR-0017` before modifying build configs.
- **Verifiable Checks**:
  - `V4-S10.P140.T01.C01`: `ADR-0017` records exact `2026-12-22` offline probe truth without fabricated tools.
  - `V4-S10.P140.T01.C02`: `ADR-0017` freezes `abi3-py310`, SemVer, MSRV, C ABI, schema, and `experimental-qldpc` quarantine rules.
  - `V4-S10.P140.T01.C03`: `S10_tasks.md` contains exactly `36` atomic tasks and `144` verifiable checks.
  - `V4-S10.P140.T01.C04`: Explicitly captures `crates/qcc-python/src/lib.rs:502` `kak_resynthesis` `O0` audit item.

### `V4-S10.P140.T02` — Enable `pyo3/abi3-py310` in `crates/qcc-python/`
- **Prerequisites**: `V4-S10.P140.T01`.
- **Target Files / Crates**: `crates/qcc-python/Cargo.toml`, `crates/qcc-python/pyproject.toml`.
- **API / Invariant Contract**: Add `"abi3-py310"` feature to `pyo3` in `Cargo.toml` and `"pyo3/abi3-py310"` to `[tool.maturin].features` in `pyproject.toml`; keep `requires-python = ">=3.10"`, `dependencies = []`, and root `Cargo.toml` 100% pure Rust.
- **Tier 1 Command**: `cargo clippy --offline --all-targets --manifest-path crates/qcc-python/Cargo.toml -- -D warnings -W clippy::needless-late-init`
- **Rollback / Fallback**: Revert feature addition immediately if any `pyo3` API fails under `abi3-py310`.
- **Verifiable Checks**:
  - `V4-S10.P140.T02.C01`: `crates/qcc-python/Cargo.toml` enables `abi3-py310` cleanly with zero new crates.
  - `V4-S10.P140.T02.C02`: `crates/qcc-python/pyproject.toml` lists `pyo3/extension-module` and `pyo3/abi3-py310`, `dependencies = []`.
  - `V4-S10.P140.T02.C03`: `crates/qcc-python` compiles cleanly with zero clippy warnings under `abi3-py310`.
  - `V4-S10.P140.T02.C04`: `ROOT_PURE_RUST_OK` and `ZERO_UNSAFE_CODE` preserved.

### `V4-S10.P140.T03` — Build Real Offline `cp310-abi3` Linux Wheel via `maturin`
- **Prerequisites**: `V4-S10.P140.T02`.
- **Target Files / Crates**: `crates/qcc-python/Cargo.lock` (if synced), wheel output under `target/wheels/` (untracked).
- **API / Invariant Contract**: Build `qcc_py-0.9.8-cp310-abi3-*.whl` offline via `CARGO_NET_OFFLINE=true maturin build --release`, verify wheel tag `cp310-abi3`, valid `METADATA` (`Requires-Python: >=3.10`, zero required deps), and `qcc.transpiler.routing` entry point.
- **Tier 1 Command**: `CARGO_NET_OFFLINE=true /home/ronanki_jitendra/.local/bin/maturin build --release --manifest-path crates/qcc-python/Cargo.toml --out target/wheels`
- **Rollback / Fallback**: Inspect `maturin` linker/ABI diagnostics before editing Rust code.
- **Verifiable Checks**:
  - `V4-S10.P140.T03.C01`: Output wheel filename matches `qcc_py-*-cp310-abi3-linux_x86_64.whl` (or manylinux tag).
  - `V4-S10.P140.T03.C02`: `dist-info/METADATA` lists `Requires-Python: >=3.10` and zero `Requires-Dist`.
  - `V4-S10.P140.T03.C03`: `dist-info/entry_points.txt` registers `qiskit.transpiler.routing` -> `qcc`.
  - `V4-S10.P140.T03.C04`: Zero Rust toolchain binaries or `.rs` sources bundled in wheel.

### `V4-S10.P140.T04` — Author Multi-OS `.github/workflows/wheels.yml`
- **Prerequisites**: `V4-S10.P140.T02`.
- **Target Files / Crates**: `.github/workflows/wheels.yml`.
- **API / Invariant Contract**: Define multi-OS wheel builds via `PyO3/maturin-action@v1` covering Linux `manylinux` (`x86_64`, `aarch64`), macOS (`x86_64`, `arm64`), and Windows (`x64`), followed by a clean-room blank-`venv` smoke test job stripping `CARGO_HOME`/`RUSTUP_HOME` from `PATH`.
- **Tier 1 Command**: `.venv/bin/python3 -c "import pathlib; t = pathlib.Path('.github/workflows/wheels.yml').read_text(); assert 'abi3' in t and 'manylinux' in t and 'macos' in t and 'windows' in t"`
- **Rollback / Fallback**: Keep workflow triggers scoped to `workflow_dispatch`, `pull_request` (path-filtered), and `v*` tags.
- **Verifiable Checks**:
  - `V4-S10.P140.T04.C01`: Covers Linux `manylinux` (`x86_64` + `aarch64`), macOS (`x86_64` + `arm64`), and Windows `x64`.
  - `V4-S10.P140.T04.C02`: Every built wheel artifact undergoes a blank-`venv` zero-Rust import & compile smoke test.
  - `V4-S10.P140.T04.C03`: Pins actions (`actions/checkout@v4`, `PyO3/maturin-action@v1`, `actions/upload-artifact@v4`) with minimal permissions.
  - `V4-S10.P140.T04.C04`: Clearly marks cross-OS CI matrix execution as online CI verification (disclosing offline container is Linux `x86_64` only).

### `V4-S10.P140.T05` — Add Clean-Room Blank-`venv` Wheel & Workflow Smoke Test
- **Prerequisites**: `V4-S10.P140.T03`, `V4-S10.P140.T04`.
- **Target Files / Crates**: `crates/qcc-python/tests/test_wheel_smoke.py`.
- **API / Invariant Contract**: Stdlib `unittest` suite validating: (1) `target/wheels/` `cp310-abi3` wheel tag, `METADATA`, and `entry_points.txt`; (2) extracting the wheel into a fresh blank `venv --without-pip` temp directory and running `compile_qasm` + `compile_circuit_batched` in a subprocess with stripped `PATH`/`CARGO_HOME`/`RUSTUP_HOME` (zero Rust, zero Qiskit); (3) structural validation of `.github/workflows/wheels.yml` (all 5 OS/arch targets, permissions, smoke job).
- **Tier 1 Command**: `.venv/bin/python3 -m unittest crates/qcc-python/tests/test_wheel_smoke.py -v`
- **Rollback / Fallback**: Skip-free failure if `cp310-abi3` wheel is missing when invoked directly, or clear build hint.
- **Verifiable Checks**:
  - `V4-S10.P140.T05.C01`: Blank `venv --without-pip` imports `qcc_py` cleanly with zero Rust and zero Qiskit on `PYTHONPATH`.
  - `V4-S10.P140.T05.C02`: `compile_qasm` Bell circuit compiles legally (`is_legal == True`) inside the blank `venv`.
  - `V4-S10.P140.T05.C03`: `METADATA` (`>=3.10`, zero deps), `WHEEL` tag (`cp310-abi3`), and `entry_points.txt` verified.
  - `V4-S10.P140.T05.C04`: `.github/workflows/wheels.yml` structural matrix check passes cleanly.

### `V4-S10.P140.T06` — Phase 140 Tier 1 Verification Gate
- **Prerequisites**: `V4-S10.P140.T01`–`T05`.
- **Target Files / Crates**: All 4 workspaces + `.github/workflows/wheels.yml`.
- **API / Invariant Contract**: Pass `fmt`, `clippy` (all 4 workspaces + `qcc-ftqc --all-features`), root `--no-default-features`, `S10_tasks.md` count verification (`36`/`144`), `test_wheel_smoke.py`, `ZERO_UNSAFE_CODE`, and `ROOT_PURE_RUST_OK`.
- **Tier 1 Command**: `cargo fmt --check && cargo check --offline --no-default-features`
- **Rollback / Fallback**: Fix any warning or error before Phase 141.
- **Verifiable Checks**:
  - `V4-S10.P140.T06.C01`: `fmt` and `clippy` clean across all 4 workspaces (`qcc-ftqc` default + `--all-features`).
  - `V4-S10.P140.T06.C02`: Root `--no-default-features` passes cleanly.
  - `V4-S10.P140.T06.C03`: `test_wheel_smoke.py` passes cleanly (`0` failures) and `S10_tasks.md` has `36`/`144`.
  - `V4-S10.P140.T06.C04`: `ZERO_UNSAFE_CODE` and `ROOT_PURE_RUST_OK`.

---

## Phase 141 — OIDC PyPI Trusted Publishing, `cargo package` Dry-Run & Feature Matrix (`V4-S10.P141`)

### `V4-S10.P141.T01` — Add OIDC PyPI Trusted Publishing Job to `.github/workflows/wheels.yml`
- **Prerequisites**: `V4-S10.P140` complete.
- **Target Files / Crates**: `.github/workflows/wheels.yml`.
- **API / Invariant Contract**: Add tag-gated `publish-pypi` job (`startsWith(github.ref, 'refs/tags/v')`) using `pypa/gh-action-pypi-publish@release/v1` with `permissions: { id-token: write }`, `environment: pypi`, zero stored API tokens, and `needs:` on all matrix + smoke jobs.
- **Tier 1 Command**: `.venv/bin/python3 -c "import pathlib; t = pathlib.Path('.github/workflows/wheels.yml').read_text(); assert 'id-token: write' in t and 'pypi-publish' in t"`
- **Rollback / Fallback**: Keep publish job gated strictly behind release tags.
- **Verifiable Checks**:
  - `V4-S10.P141.T01.C01`: Uses `id-token: write` OIDC with zero hardcoded token secrets.
  - `V4-S10.P141.T01.C02`: Depends on all OS wheel build & blank-`venv` smoke jobs.
  - `V4-S10.P141.T01.C03`: Triggers only on `refs/tags/v*` (never on PRs or pushes to `main`).
  - `V4-S10.P141.T01.C04`: Documents PyPI Trusted Publisher setup steps explicitly.

### `V4-S10.P141.T02` — Audit `cargo package --list` & Metadata on Root `qcc`
- **Prerequisites**: `V4-S10.P141.T01`.
- **Target Files / Crates**: `Cargo.toml` (add `exclude` list if oversized/non-crate files leak into tarball).
- **API / Invariant Contract**: Ensure `qcc` crate tarball contains clean Rust sources, `LICENSE`, `README.md`, `Cargo.toml`, and excludes `target/`, `.venv/`, `crates/`, `tools/`, `docs/source/*.docx`, and scratch outputs (`cargo publish --offline --dry-run` clean).
- **Tier 1 Command**: `cargo package --offline --allow-dirty --list`
- **Rollback / Fallback**: Tighten `exclude = [...]` in `Cargo.toml` without removing any compiled source/test/example.
- **Verifiable Checks**:
  - `V4-S10.P141.T02.C01`: `cargo package --offline --allow-dirty --list` omits `crates/`, `.venv/`, `tools/`, and `target/`.
  - `V4-S10.P141.T02.C02`: `Cargo.toml` includes `license`, `description`, `repository`, `readme`, `keywords`, `categories`, and `rust-version`.
  - `V4-S10.P141.T02.C03`: `cargo package --offline --allow-dirty` builds clean tarball locally.
  - `V4-S10.P141.T02.C04`: `ROOT_PURE_RUST_OK` preserved.

### `V4-S10.P141.T03` — Audit `cargo package --list` & Metadata on `crates/qcc-ftqc/`
- **Prerequisites**: `V4-S10.P141.T01`.
- **Target Files / Crates**: `crates/qcc-ftqc/Cargo.toml`.
- **API / Invariant Contract**: Ensure `qcc-ftqc` has complete crates.io metadata (`repository`, `readme`, `keywords`, `categories`, `rust-version`, explicit `experimental-qldpc` docs) and packs cleanly offline (`--allow-dirty` where path dep is unpublished).
- **Tier 1 Command**: `cargo package --offline --allow-dirty --no-verify --list --manifest-path crates/qcc-ftqc/Cargo.toml`
- **Rollback / Fallback**: Note clearly that crates.io publish requires publishing `qcc` first so `path = "../.."` can resolve a published version spec.
- **Verifiable Checks**:
  - `V4-S10.P141.T03.C01`: `qcc-ftqc/Cargo.toml` metadata complete (`license`, `description`, `repository`, `rust-version`).
  - `V4-S10.P141.T03.C02`: `cargo package --list` omits `target/` and stray files.
  - `V4-S10.P141.T03.C03`: Publish-order dependency (`qcc` before `qcc-ftqc`) documented explicitly.
  - `V4-S10.P141.T03.C04`: `experimental-qldpc` stays OFF by default.

### `V4-S10.P141.T04` — Verify Complete Feature-Flag Matrix Across Root & `qcc-ftqc`
- **Prerequisites**: `V4-S10.P141.T02`, `V4-S10.P141.T03`.
- **Target Files / Crates**: Root `qcc` and `crates/qcc-ftqc/`.
- **API / Invariant Contract**: Verify every supported feature combination compiles and passes targeted checks offline: `qcc` `--no-default-features`, `--features parallel`, default; `qcc-ftqc` `--no-default-features`, `--features experimental-qldpc`, `--all-features`.
- **Tier 1 Command**: `cargo check --offline --no-default-features && cargo check --offline --features parallel && cargo check --offline --manifest-path crates/qcc-ftqc/Cargo.toml --all-features`
- **Rollback / Fallback**: Fix any `#[cfg(feature = "...")]` dead-code or unused-import warning immediately.
- **Verifiable Checks**:
  - `V4-S10.P141.T04.C01`: `qcc --no-default-features` compiles cleanly with zero warnings.
  - `V4-S10.P141.T04.C02`: `qcc --features parallel` and default compile cleanly.
  - `V4-S10.P141.T04.C03`: `qcc-ftqc` default and `--features experimental-qldpc` compile cleanly.
  - `V4-S10.P141.T04.C04`: `cargo tree --offline --no-default-features` confirms `rayon` is absent when `parallel` is off.

### `V4-S10.P141.T05` — Add Release Packaging & Publishing Guide (`docs/RELEASING.md`)
- **Prerequisites**: `V4-S10.P141.T01`–`T04`.
- **Target Files / Crates**: `docs/RELEASING.md`.
- **API / Invariant Contract**: Document exact release checklist covering version alignment across all 4 workspaces, Tier 2 gate, tag-triggered `abi3-py310` wheel matrix, PyPI OIDC Trusted Publishing setup, crates.io publish order (`qcc` then `qcc-ftqc`), and `v1.0.0` rollback steps.
- **Tier 1 Command**: `test -f docs/RELEASING.md`
- **Rollback / Fallback**: Disclose `twine`/`cargo-audit`/`cargo-semver-checks` offline absence honestly.
- **Verifiable Checks**:
  - `V4-S10.P141.T05.C01`: Exact 4-workspace version sync checklist included.
  - `V4-S10.P141.T05.C02`: PyPI OIDC setup documented step-by-step (no API tokens).
  - `V4-S10.P141.T05.C03`: crates.io publish order and dry-run commands documented.
  - `V4-S10.P141.T05.C04`: Offline-absent tools disclosed transparently.

### `V4-S10.P141.T06` — Phase 141 Tier 1 Verification Gate
- **Prerequisites**: `V4-S10.P141.T01`–`T05`.
- **Target Files / Crates**: All 4 workspaces.
- **API / Invariant Contract**: Pass `fmt`, `clippy`, feature matrix checks, `cargo package --list`, `ZERO_UNSAFE_CODE`, and `ROOT_PURE_RUST_OK`.
- **Tier 1 Command**: `cargo fmt --check && cargo check --offline --no-default-features`
- **Rollback / Fallback**: Fix any warning/error before Phase 142.
- **Verifiable Checks**:
  - `V4-S10.P141.T06.C01`: `fmt` and `clippy` clean across all 4 workspaces.
  - `V4-S10.P141.T06.C02`: Feature-flag matrix green.
  - `V4-S10.P141.T06.C03`: `cargo package --list` clean on `qcc` and `qcc-ftqc`.
  - `V4-S10.P141.T06.C04`: `ZERO_UNSAFE_CODE` and `ROOT_PURE_RUST_OK`.

---

## Phase 142 — `wasm32-unknown-unknown` Core Audit, `crates/qcc-wasm/` & `web/playground/` (`V4-S10.P142`)

### `V4-S10.P142.T01` — Audit Root `qcc` (`--no-default-features`) for `wasm32-unknown-unknown` Portability
- **Prerequisites**: `V4-S10.P141` complete.
- **Target Files / Crates**: `src/` (read-only audit + minimal `#[cfg(not(target_arch = "wasm32"))]` guards only if `std::time::Instant` / `std::fs` / `std::thread` leak into library compilation).
- **API / Invariant Contract**: Ensure library paths used by `qcc-wasm` avoid host-only `std::fs`, `std::thread`, and unguarded `std::time::Instant` calls on `wasm32`, keeping CLI (`src/cli/`, `src/main.rs`) untouched for native targets.
- **Tier 1 Command**: `cargo check --offline --lib --no-default-features`
- **Rollback / Fallback**: Disclose candidly that `wasm32-unknown-unknown` target is absent in this offline container (compile/CI check happens online).
- **Verifiable Checks**:
  - `V4-S10.P142.T01.C01`: Full inventory of `std::fs`/`std::thread`/`std::time` sites in `src/` documented.
  - `V4-S10.P142.T01.C02`: Zero unguarded host-only calls in `qcc` core library APIs needed by WASM.
  - `V4-S10.P142.T01.C03`: Native `--no-default-features` and default builds stay warning-free.
  - `V4-S10.P142.T01.C04`: Offline absence of `wasm32-unknown-unknown` target disclosed explicitly.

### `V4-S10.P142.T02` — Scaffold Isolated `crates/qcc-wasm/` Crate (`wasm-bindgen` Contract)
- **Prerequisites**: `V4-S10.P142.T01`.
- **Target Files / Crates**: `crates/qcc-wasm/Cargo.toml`, `crates/qcc-wasm/src/lib.rs`, `crates/qcc-wasm/README.md`.
- **API / Invariant Contract**: Create isolated workspace `[workspace]` depending one-way on `qcc = { path = "../..", default-features = false }` exposing pure-Rust compile/inspect helpers (`compile_qasm_json`, `list_target_presets_json`, `qcc_wasm_version`) with zero `unsafe` and feature-gated `wasm-bindgen` (`default = []` or clean offline-checkable pure-Rust core so offline `cargo check --offline` passes even without `wasm-bindgen` cached!).
- **Tier 1 Command**: `cargo check --offline --manifest-path crates/qcc-wasm/Cargo.toml`
- **Rollback / Fallback**: Never add `wasm-bindgen` to root `Cargo.toml`; disclose offline absence of `wasm-bindgen`/`wasm-pack` candidly.
- **Verifiable Checks**:
  - `V4-S10.P142.T02.C01`: Isolated `[workspace]` with one-way `qcc-wasm -> qcc` (`default-features = false`).
  - `V4-S10.P142.T02.C02`: Pure-Rust JSON core compiles & passes unit tests offline (`0` `unsafe`, zero new crates).
  - `V4-S10.P142.T02.C03`: Exposes `compile_qasm_json`, `list_target_presets_json`, and `qcc_wasm_version`.
  - `V4-S10.P142.T02.C04`: Root `Cargo.toml` stays 100% clean (`ROOT_PURE_RUST_OK`).

### `V4-S10.P142.T03` — Unit-Test `crates/qcc-wasm/` Compilation & Error Contracts Offline
- **Prerequisites**: `V4-S10.P142.T02`.
- **Target Files / Crates**: `crates/qcc-wasm/tests/wasm_api.rs`.
- **API / Invariant Contract**: Verify Bell/QFT compilation across `linear`, `ring`, `grid:2x2`, `heavy_hex_27`, and `heron_line_5_fractional`, structured JSON schema fields (`qasm`, `two_q_count`, `depth`, `swaps`, `legal`, `initial_layout`, `final_layout`), invalid QASM error JSON (zero panics), and exact `qcc_wasm_version()`.
- **Tier 1 Command**: `cargo test --offline --manifest-path crates/qcc-wasm/Cargo.toml`
- **Rollback / Fallback**: Fix any JSON contract mismatch before building playground UI.
- **Verifiable Checks**:
  - `V4-S10.P142.T03.C01`: Valid Bell/QFT circuits return `legal: true` with exact layouts & gate counts.
  - `V4-S10.P142.T03.C02`: Invalid OpenQASM 3 returns structured `{"ok": false, "error": ...}` with zero panics.
  - `V4-S10.P142.T03.C03`: Preset list includes Eagle/Heron/grid/ring/linear presets.
  - `V4-S10.P142.T03.C04`: Zero `unsafe` in `crates/qcc-wasm/src/`.

### `V4-S10.P142.T04` — Build Lightweight Static Browser Playground (`web/playground/`)
- **Prerequisites**: `V4-S10.P142.T02`.
- **Target Files / Crates**: `web/playground/index.html`, `web/playground/app.js`, `web/playground/styles.css`, `web/playground/README.md`.
- **API / Invariant Contract**: Zero-bundler vanilla HTML/CSS/JS static playground wired to `pkg/qcc_wasm.js` (`compile_qasm_json`, `list_target_presets_json`) with sample circuits (Bell, GHZ-4, QFT-4, Heron Ising), target selector, opt-level `O0–O3`, metrics panel, and honest fallback message when `pkg/` WASM bundle has not yet been built.
- **Tier 1 Command**: `test -f web/playground/index.html && test -f web/playground/app.js && test -f web/playground/styles.css`
- **Rollback / Fallback**: Zero CDN/external JS dependencies; works from any static HTTP server.
- **Verifiable Checks**:
  - `V4-S10.P142.T04.C01`: Static HTML/CSS/JS files present with zero external CDN scripts or build bundlers.
  - `V4-S10.P142.T04.C02`: Gracefully displays build instructions if `pkg/qcc_wasm.js` is absent.
  - `V4-S10.P142.T04.C03`: `app.js` matches exact `qcc-wasm` API function signatures.
  - `V4-S10.P142.T04.C04`: Includes `wasm-pack` build commands and offline disclosure in `README.md`.

### `V4-S10.P142.T05` — Add `.github/workflows/wasm.yml` for Online `wasm32` CI Verification
- **Prerequisites**: `V4-S10.P142.T02`, `V4-S10.P142.T04`.
- **Target Files / Crates**: `.github/workflows/wasm.yml`.
- **API / Invariant Contract**: CI workflow installing `wasm32-unknown-unknown`, verifying `cargo check --target wasm32-unknown-unknown --lib --no-default-features` on root `qcc` and `crates/qcc-wasm/`, and documenting `wasm-pack` smoke build.
- **Tier 1 Command**: `.venv/bin/python3 -c "import pathlib; t = pathlib.Path('.github/workflows/wasm.yml').read_text(); assert 'wasm32-unknown-unknown' in t and 'no-default-features' in t"`
- **Rollback / Fallback**: Mark runtime browser execution as online CI verification (absent offline).
- **Verifiable Checks**:
  - `V4-S10.P142.T05.C01`: Checks both root `qcc` and `crates/qcc-wasm/` on `wasm32-unknown-unknown`.
  - `V4-S10.P142.T05.C02`: Uses `--no-default-features` cleanly.
  - `V4-S10.P142.T05.C03`: Minimal workflow permissions.
  - `V4-S10.P142.T05.C04`: Path-filtered triggers + `workflow_dispatch`.

### `V4-S10.P142.T06` — Phase 142 Tier 1 Verification Gate
- **Prerequisites**: `V4-S10.P142.T01`–`T05`.
- **Target Files / Crates**: All 5 workspaces (`qcc`, `qcc-python`, `qcc-capi`, `qcc-ftqc`, `qcc-wasm`).
- **API / Invariant Contract**: Pass `fmt`, `clippy`, `qcc-wasm` unit tests, `ZERO_UNSAFE_CODE`, and `ROOT_PURE_RUST_OK`.
- **Tier 1 Command**: `cargo fmt --check --manifest-path crates/qcc-wasm/Cargo.toml && cargo test --offline --manifest-path crates/qcc-wasm/Cargo.toml`
- **Rollback / Fallback**: Fix any warning/error before Phase 143.
- **Verifiable Checks**:
  - `V4-S10.P142.T06.C01`: `fmt` and `clippy` clean across all workspaces incl. `qcc-wasm`.
  - `V4-S10.P142.T06.C02`: `qcc-wasm` tests pass cleanly.
  - `V4-S10.P142.T06.C03`: Zero `unsafe` in `src/`, `qcc-python/src/`, `qcc-ftqc/src/`, `qcc-wasm/src/`.
  - `V4-S10.P142.T06.C04`: `ROOT_PURE_RUST_OK`.

---

## Phase 143 — Public API Freeze, `kak_resynthesis` `O0` Fix, `SEMVER_POLICY.md` & Doctest Audit (`V4-S10.P143`)

### `V4-S10.P143.T01` — Align `qcc-py` `kak_resynthesis` Default to `Option<bool>` (`O0` Parity Fix)
- **Prerequisites**: `V4-S10.P142` complete.
- **Target Files / Crates**: `crates/qcc-python/src/lib.rs` (L470, L502, L1020, L1050, L1108, L1403, L1429, L1481, L2013, L2049, L2117), `crates/qcc-python/python/qcc_py/qiskit_plugin.py` (L562, L586, L615, L662, L740, L764), `crates/qcc-python/python/qcc_py/dynamic_plugin.py` (L468, L506, L539, L551), `crates/qcc-python/tests/test_qiskit_plugin.py`.
- **API / Invariant Contract**: Change `kak_resynthesis` from `bool = True` to `Option<bool> = None` (`None` inherits `CompilerConfig::for_level(level)` — `false` at `O0`, `true` at `O1–O3`), matching Rust CLI and `QccRoutingStagePlugin` (`kak = opt >= 1`). Add explicit regression test verifying `compile_qasm(..., opt_level=0)` skips KAK while `opt_level=0, kak_resynthesis=True` enables it explicitly.
- **Tier 1 Command**: `CARGO_NET_OFFLINE=true VIRTUAL_ENV="$(pwd)/.venv" /home/ronanki_jitendra/.local/bin/maturin develop --release --manifest-path crates/qcc-python/Cargo.toml && PYTHONPATH="$(pwd)/crates/qcc-python/python:$(pwd)/.venv/lib/python3.12/site-packages" /home/ronanki_jitendra/.local/bin/pytest crates/qcc-python/tests/test_qiskit_plugin.py -k kak -v`
- **Rollback / Fallback**: Revert only if an established `v1.0.0` contract requires KAK at `O0`.
- **Verifiable Checks**:
  - `V4-S10.P143.T01.C01`: `opt_level=0` with default `kak_resynthesis=None` skips KAK resynthesis.
  - `V4-S10.P143.T01.C02`: `opt_level=1,2,3` with default `kak_resynthesis=None` runs KAK resynthesis (byte-identical to `v0.9.8`).
  - `V4-S10.P143.T01.C03`: Explicit `kak_resynthesis=True/False` overrides still work on all functions/classes.
  - `V4-S10.P143.T01.C04`: Full `crates/qcc-python/tests/` suite stays green.

### `V4-S10.P143.T02` — Author `docs/SEMVER_POLICY.md`
- **Prerequisites**: `V4-S10.P143.T01`.
- **Target Files / Crates**: `docs/SEMVER_POLICY.md`.
- **API / Invariant Contract**: Formally specify `1.x` compatibility guarantees for Rust (`qcc`, `qcc-ftqc` excluding `experimental-qldpc`, `qcc-wasm`), C99 ABI (`qcc-capi` / `include/qcc.h`), Python (`qcc-py`, `abi3-py310`, `>= 3.10`), CLI flags, JSON manifest `schema_version`, MSRV (`1.80`), deprecation windows, and security/fix policy.
- **Tier 1 Command**: `test -f docs/SEMVER_POLICY.md`
- **Rollback / Fallback**: Cross-link directly from `README.md` and `ADR-0017`.
- **Verifiable Checks**:
  - `V4-S10.P143.T02.C01`: Explicitly lists stable vs. quarantined (`experimental-qldpc`) surfaces.
  - `V4-S10.P143.T02.C02`: Covers Rust MSRV, C99 ABI, Python `abi3-py310`, CLI, and manifest schemas.
  - `V4-S10.P143.T02.C03`: Defines deprecation window (`>= 1` minor release before major removal).
  - `V4-S10.P143.T02.C04`: Zero unverified compatibility overclaims.

### `V4-S10.P143.T03` — Public API Freeze & MSRV Consistency Audit Across All Workspaces
- **Prerequisites**: `V4-S10.P143.T01`.
- **Target Files / Crates**: `Cargo.toml`, `crates/qcc-python/Cargo.toml`, `crates/qcc-capi/Cargo.toml`, `crates/qcc-ftqc/Cargo.toml`, `crates/qcc-wasm/Cargo.toml`, `crates/qcc-capi/include/qcc.h`.
- **API / Invariant Contract**: Align `rust-version = "1.80"` explicitly across all workspace manifests (disclosing tested compiler is `rustc 1.97.0` offline), verify `qcc.h` exports match `nm -D` 1-for-1, and freeze `__all__` in `crates/qcc-python/python/qcc_py/__init__.py`.
- **Tier 1 Command**: `grep -n "rust-version" Cargo.toml crates/*/Cargo.toml`
- **Rollback / Fallback**: Disclose honestly that MSRV `1.80` toolchain itself is not installed offline (verified only on `rustc 1.97.0`).
- **Verifiable Checks**:
  - `V4-S10.P143.T03.C01`: `rust-version = "1.80"` aligned across all 5 `Cargo.toml` manifests.
  - `V4-S10.P143.T03.C02`: `qcc.h` declarations match compiled `qcc_*` dynamic exports 1-for-1.
  - `V4-S10.P143.T03.C03`: `qcc_py.__all__` lists every public symbol cleanly with no private leaks.
  - `V4-S10.P143.T03.C04`: Honest note that tested toolchain is `rustc 1.97.0` (MSRV `1.80` binary absent offline).

### `V4-S10.P143.T04` — Add Rustdoc Doctests Across Primary Public Entrypoints
- **Prerequisites**: `V4-S10.P143.T03`.
- **Target Files / Crates**: `src/lib.rs`, `crates/qcc-ftqc/src/lib.rs`, `crates/qcc-wasm/src/lib.rs`.
- **API / Invariant Contract**: Add concise, runnable rustdoc doctests demonstrating core compile, routing, equivalence, FTQC resource-budget, and WASM JSON entrypoints (turning `0` doc-tests into real verified examples).
- **Tier 1 Command**: `cargo test --offline --doc && cargo test --offline --doc --manifest-path crates/qcc-ftqc/Cargo.toml && cargo test --offline --doc --manifest-path crates/qcc-wasm/Cargo.toml`
- **Rollback / Fallback**: Keep doctests fast (`< 2s` total) and self-contained.
- **Verifiable Checks**:
  - `V4-S10.P143.T04.C01`: Root `qcc` doc-tests `>= 3` passing (`0` failed).
  - `V4-S10.P143.T04.C02`: `qcc-ftqc` doc-tests `>= 1` passing (`0` failed).
  - `V4-S10.P143.T04.C03`: `qcc-wasm` doc-tests `>= 1` passing (`0` failed).
  - `V4-S10.P143.T04.C04`: `RUSTDOCFLAGS="-D warnings" cargo doc --offline --no-deps` passes on all 3.

### `V4-S10.P143.T05` — Complete Documentation & Broken-Link Audit
- **Prerequisites**: `V4-S10.P143.T02`, `V4-S10.P143.T04`.
- **Target Files / Crates**: `README.md`, `docs/SEMVER_POLICY.md`, `docs/RELEASING.md`, `docs/00-project-charter.md` (cross-link check only).
- **API / Invariant Contract**: Verify every relative markdown link across `README.md`, `docs/SEMVER_POLICY.md`, `docs/RELEASING.md`, and `docs/decisions/ADR-0017-*.md` resolves cleanly to an existing file on disk.
- **Tier 1 Command**: `.venv/bin/python3 -c "import re, pathlib; docs=['README.md','docs/SEMVER_POLICY.md','docs/RELEASING.md','docs/decisions/ADR-0017-v1-packaging-abi-semver.md']; bad=[(d,m) for d in docs for m in re.findall(r'\]\((\./[^)#]+|\.\./[^)#]+)\)', pathlib.Path(d).read_text()) if not (pathlib.Path(d).parent/m).resolve().exists()]; assert not bad, bad; print('DOCS_LINKS_OK')"`
- **Rollback / Fallback**: Fix any broken link immediately.
- **Verifiable Checks**:
  - `V4-S10.P143.T05.C01`: Zero broken relative links across top-level release docs.
  - `V4-S10.P143.T05.C02`: `README.md` links cleanly to `SEMVER_POLICY.md`, `RELEASING.md`, and `web/playground/`.
  - `V4-S10.P143.T05.C03`: Every `ADR-0001`..`ADR-0017` indexable and consistent.
  - `V4-S10.P143.T05.C04`: Zero stale `0.9.x` claims inside `SEMVER_POLICY.md`.

### `V4-S10.P143.T06` — Phase 143 Tier 1 Verification Gate
- **Prerequisites**: `V4-S10.P143.T01`–`T05`.
- **Target Files / Crates**: All 5 workspaces.
- **API / Invariant Contract**: Pass `fmt`, `clippy`, doc-tests, zero-warning `cargo doc`, `qcc-python` `pytest`, `ZERO_UNSAFE_CODE`, and `ROOT_PURE_RUST_OK`.
- **Tier 1 Command**: `cargo fmt --check && cargo test --offline --doc`
- **Rollback / Fallback**: Resolve all issues before Phase 144 rehearsal.
- **Verifiable Checks**:
  - `V4-S10.P143.T06.C01`: `fmt`, `clippy`, and `cargo doc` clean across all 5 workspaces.
  - `V4-S10.P143.T06.C02`: All doc-tests pass (`0` failed).
  - `V4-S10.P143.T06.C03`: `qcc-python` `pytest` (incl. `O0` `kak_resynthesis` parity test) passes.
  - `V4-S10.P143.T06.C04`: `ZERO_UNSAFE_CODE` and `ROOT_PURE_RUST_OK`.

---

## Phase 144 — Clean-Checkout End-to-End `v1.0.0` Acceptance Rehearsal (`V4-S10.P144`)

### `V4-S10.P144.T01` — Execute Clean-Checkout Offline Build Matrix Across All 5 Workspaces
- **Prerequisites**: `V4-S10.P143` complete.
- **Target Files / Crates**: Temporary clone under `/tmp/qcc_v1_rehearsal/` (cleaned after test).
- **API / Invariant Contract**: Clone local `HEAD` cleanly (`git clone --local`), verify offline release builds of `qcc`, `qcc-capi`, `qcc-ftqc` (default + `experimental-qldpc`), `qcc-wasm`, and `qcc-python` (`cp310-abi3` wheel) with zero dirty files or untracked dependencies.
- **Tier 1 Command**: `test -d /home/ronanki_jitendra/rust/QCC/.git`
- **Rollback / Fallback**: Fix any missing committed file or lockfile drift exposed by clean clone.
- **Verifiable Checks**:
  - `V4-S10.P144.T01.C01`: Clean clone builds all 5 workspaces offline with zero errors.
  - `V4-S10.P144.T01.C02`: Zero untracked-file reliance.
  - `V4-S10.P144.T01.C03`: Clean `cargo tree` one-way isolation verified.
  - `V4-S10.P144.T01.C04`: Temp clone removed cleanly afterward.

### `V4-S10.P144.T02` — Full Rust Test & Doc-Test Rehearsal (`qcc`, `qcc-capi`, `qcc-ftqc`, `qcc-wasm`)
- **Prerequisites**: `V4-S10.P144.T01`.
- **Target Files / Crates**: All 4 Rust test workspaces.
- **API / Invariant Contract**: Run full `cargo test --offline` (incl. doc-tests) on root `qcc`, `qcc-capi`, `qcc-ftqc` (default + `experimental-qldpc`), and `qcc-wasm` with zero failures/ignored tests.
- **Tier 1 Command**: `PATH="$(pwd)/.venv/bin:$PATH" cargo test --offline`
- **Rollback / Fallback**: Hold `v1.0.0` release on any single failure.
- **Verifiable Checks**:
  - `V4-S10.P144.T02.C01`: Root `qcc` tests + doc-tests `100%` pass.
  - `V4-S10.P144.T02.C02`: `qcc-capi` tests `100%` pass.
  - `V4-S10.P144.T02.C03`: `qcc-ftqc` default + `experimental-qldpc` tests `100%` pass.
  - `V4-S10.P144.T02.C04`: `qcc-wasm` tests + doc-tests `100%` pass.

### `V4-S10.P144.T03` — C99 ASan/UBSan/LSan, `examples/c_api/`, `ctypes` & Blank-`venv` `abi3` Wheel Rehearsal
- **Prerequisites**: `V4-S10.P144.T01`.
- **Target Files / Crates**: `crates/qcc-capi/`, `examples/c_api/`, `crates/qcc-python/`.
- **API / Invariant Contract**: Re-verify C99 ASan/UBSan/LSan, `make test` + `make test-shared` + `make clean`, `ctypes`, `pytest`, and blank-`venv` zero-Rust `cp310-abi3` wheel smoke test.
- **Tier 1 Command**: `.venv/bin/python3 -m unittest crates/qcc-python/tests/test_wheel_smoke.py crates/qcc-capi/tests/test_ctypes_smoke.py -v`
- **Rollback / Fallback**: Hold `v1.0.0` on any sanitizer or clean-room wheel error.
- **Verifiable Checks**:
  - `V4-S10.P144.T03.C01`: C99 ASan/UBSan/LSan zero findings.
  - `V4-S10.P144.T03.C02`: `examples/c_api/` static & shared pass and cleaned.
  - `V4-S10.P144.T03.C03`: `pytest` passes `100%`.
  - `V4-S10.P144.T03.C04`: Blank-`venv` zero-Rust `abi3` wheel test passes.

### `V4-S10.P144.T04` — All 4 Independent Oracles, Fuzz Suites & `ci_check.py` Core/Campaign Rehearsal
- **Prerequisites**: `V4-S10.P144.T02`, `V4-S10.P144.T03`.
- **Target Files / Crates**: `tools/independent_oracle/`, `tests/fuzz/`.
- **API / Invariant Contract**: Run all 4 independent oracles + `s09_smoke`, all 3 fuzz unit suites, 200-iter `morphq_mutator.py`, `ci_check.py --stage core`, and `ci_check.py --stage campaign --benchmark-trials 2`.
- **Tier 1 Command**: `.venv/bin/python3 tools/independent_oracle/ci_check.py --stage core --artifact-dir target/v1_oracle_core`
- **Rollback / Fallback**: Hold `v1.0.0` on any mismatch or fault-injection miss.
- **Verifiable Checks**:
  - `V4-S10.P144.T04.C01`: `4/4` independent oracles + `s09_smoke` pass.
  - `V4-S10.P144.T04.C02`: Fuzz unit suites + 200-iter `morphq` pass.
  - `V4-S10.P144.T04.C03`: `ci_check.py --stage core` passes.
  - `V4-S10.P144.T04.C04`: `ci_check.py --stage campaign --benchmark-trials 2` passes (`1,080` corpus + `40/40` faults).

### `V4-S10.P144.T05` — Safety, `cargo package` Dry-Run & Honest Offline Acceptance Report
- **Prerequisites**: `V4-S10.P144.T02`–`T04`.
- **Target Files / Crates**: `docs/benchmarks/v1_0_0_acceptance_report.md`.
- **API / Invariant Contract**: Record every executed check verbatim, `ZERO_UNSAFE_CODE`, `ROOT_PURE_RUST_OK`, `cargo package --list` audits, and explicit disclosures of online-only checks (cross-OS wheel matrix, PyPI OIDC, `wasm32` target execution, MSRV `1.80` toolchain, PGO).
- **Tier 1 Command**: `test -f docs/benchmarks/v1_0_0_acceptance_report.md`
- **Rollback / Fallback**: Zero fabricated metrics.
- **Verifiable Checks**:
  - `V4-S10.P144.T05.C01`: Exact pass totals recorded across all 5 workspaces.
  - `V4-S10.P144.T05.C02`: `ZERO_UNSAFE_CODE` and `ROOT_PURE_RUST_OK` documented.
  - `V4-S10.P144.T05.C03`: Online-only checks explicitly listed as unexecuted offline.
  - `V4-S10.P144.T05.C04`: All known post-`1.0.0` trade-offs summarized cleanly.

### `V4-S10.P144.T06` — Phase 144 Rehearsal Sign-Off Check
- **Prerequisites**: `V4-S10.P144.T01`–`T05`.
- **Target Files / Crates**: Repository root.
- **API / Invariant Contract**: Confirm `0` open P0/P1 blockers and zero leftover temp directories before Phase 145 version bump.
- **Tier 1 Command**: `git status -s`
- **Rollback / Fallback**: Remediate any rehearsal defect before bumping to `1.0.0`.
- **Verifiable Checks**:
  - `V4-S10.P144.T06.C01`: Zero P0/P1 blockers remain.
  - `V4-S10.P144.T06.C02`: `/tmp/qcc_v1_rehearsal/` cleaned up.
  - `V4-S10.P144.T06.C03`: Acceptance report complete.
  - `V4-S10.P144.T06.C04`: Working tree clean of stray artifacts.

---

## Phase 145 — Align Versions to `1.0.0`, Final Docs, Tier 2 Gate & Local Tag `v1.0.0` (`V4-S10.P145`)

### `V4-S10.P145.T01` — Bump All 5 Workspaces & Hardcoded Assertions to `1.0.0`
- **Prerequisites**: `V4-S10.P144` complete.
- **Target Files / Crates**: `Cargo.toml`, `Cargo.lock`, `crates/qcc-python/`, `crates/qcc-capi/`, `crates/qcc-ftqc/`, `crates/qcc-wasm/`.
- **API / Invariant Contract**: Sync all 5 workspace versions + `pyproject.toml` + `test_capi.c` + `test_ctypes_smoke.py` + `qcc_wasm_version()` to `1.0.0` and rebuild all release artifacts offline (incl. `cp310-abi3` wheel).
- **Tier 1 Command**: `./target/release/qcc --version`
- **Rollback / Fallback**: Revert version bump on any build failure.
- **Verifiable Checks**:
  - `V4-S10.P145.T01.C01`: `./target/release/qcc --version` == `qcc 1.0.0`.
  - `V4-S10.P145.T01.C02`: `qcc_version()` == `1.0.0`.
  - `V4-S10.P145.T01.C03`: `qcc_wasm_version()` == `1.0.0`.
  - `V4-S10.P145.T01.C04`: `qcc_py-1.0.0-cp310-abi3-*.whl` built cleanly.

### `V4-S10.P145.T02` — Finalize `README.md`, `CHANGELOG.md` & Release Notes for `v1.0.0`
- **Prerequisites**: `V4-S10.P145.T01`.
- **Target Files / Crates**: `README.md`, `CHANGELOG.md`.
- **API / Invariant Contract**: Publish concise, honest `v1.0.0` release notes summarizing Roadmap v4.0 (`V4-S01`–`V4-S10`), headline verified benchmarks, stability guarantees, `experimental-qldpc` quarantine, and offline disclosures.
- **Tier 1 Command**: `test -f CHANGELOG.md`
- **Rollback / Fallback**: Cross-check every metric against raw JSON/report artifacts.
- **Verifiable Checks**:
  - `V4-S10.P145.T02.C01`: `README.md` announces `v1.0.0` accurately.
  - `V4-S10.P145.T02.C02`: `CHANGELOG.md` covers `v0.6.0` through `v1.0.0`.
  - `V4-S10.P145.T02.C03`: Stability & quarantine boundaries prominently stated.
  - `V4-S10.P145.T02.C04`: Zero unverified claims.

### `V4-S10.P145.T03` — Update `ADR-0017`, `S10_tasks.md` & `progress.md` Closing Roadmap v4.0
- **Prerequisites**: `V4-S10.P145.T02`.
- **Target Files / Crates**: `docs/decisions/ADR-0017-v1-packaging-abi-semver.md`, `docs/roadmap/v4/S10_tasks.md`, `docs/project-state/progress.md`.
- **API / Invariant Contract**: Record full commit ledger (`P140–P145`), mark `ADR-0017` `Accepted & Implemented (v1.0.0)`, and close Roadmap v4.0 (`Phases 86–145`, `V4-S01`–`V4-S10`).
- **Tier 1 Command**: `grep -n "v1.0.0" docs/project-state/progress.md`
- **Rollback / Fallback**: Update evidence only after Tier 2 completes.
- **Verifiable Checks**:
  - `V4-S10.P145.T03.C01`: `ADR-0017` marked `Accepted & Implemented (v1.0.0)`.
  - `V4-S10.P145.T03.C02`: `S10_tasks.md` completion ledger lists `P140–P145`.
  - `V4-S10.P145.T03.C03`: `progress.md` reflects Roadmap v4.0 complete.
  - `V4-S10.P145.T03.C04`: Zero stale milestone headers.

### `V4-S10.P145.T04` — Run Final `v1.0.0` 5-Crate Tier 2 Release Gate
- **Prerequisites**: `V4-S10.P145.T03`.
- **Target Files / Crates**: All 5 workspaces + `tools/independent_oracle/` + `tests/fuzz/`.
- **API / Invariant Contract**: Sequential execution of `fmt`, `clippy`, `--no-default-features`, zero-warning `cargo doc`, `cargo tree`, full Rust tests + doc-tests, C99 ASan/UBSan + `examples/c_api` + `ctypes`, `pytest` + blank-`venv` `abi3` wheel smoke, 4 oracles + `s09_smoke` + fuzz + 200-iter `morphq`, `core`, `campaign`, `ZERO_UNSAFE_CODE`, `ROOT_PURE_RUST_OK`.
- **Tier 1 Command**: `cargo fmt --check && ./target/release/qcc --version`
- **Rollback / Fallback**: Hold tag `v1.0.0` on any failure.
- **Verifiable Checks**:
  - `V4-S10.P145.T04.C01`: All Rust build/lint/doc/test/doc-test gates pass (`0` warnings/failures).
  - `V4-S10.P145.T04.C02`: C99 ASan/UBSan, `ctypes`, `pytest`, and blank-`venv` `abi3` wheel pass.
  - `V4-S10.P145.T04.C03`: All oracles, fuzz suites, `core`, and `campaign` pass.
  - `V4-S10.P145.T04.C04`: `ZERO_UNSAFE_CODE`, `ROOT_PURE_RUST_OK`, and versions `1.0.0` confirmed.

### `V4-S10.P145.T05` — Clean Pre-Tag Audit
- **Prerequisites**: `V4-S10.P145.T04`.
- **Target Files / Crates**: Repository root.
- **API / Invariant Contract**: Confirm zero stray build/cache/temp files outside `target/` and clean `examples/c_api/`.
- **Tier 1 Command**: `git status -s`
- **Rollback / Fallback**: Remove stray artifacts before committing.
- **Verifiable Checks**:
  - `V4-S10.P145.T05.C01`: Zero untracked stray binaries or caches.
  - `V4-S10.P145.T05.C02`: `examples/c_api/` cleaned cleanly.
  - `V4-S10.P145.T05.C03`: `git diff --stat` matches intended release files only.
  - `V4-S10.P145.T05.C04`: Clean lockfile alignment across all 5 workspaces.

### `V4-S10.P145.T06` — Local Release Commit & Annotated Tag `v1.0.0`
- **Prerequisites**: `V4-S10.P145.T05`.
- **Target Files / Crates**: Git metadata (local only; await explicit push authorization).
- **API / Invariant Contract**: Commit `v1.0.0` locally, create annotated tag `v1.0.0`, verify clean `git status` and `git show v1.0.0 --no-patch`, and stop for explicit user push authorization.
- **Tier 1 Command**: `git status -s && git show v1.0.0 --no-patch`
- **Rollback / Fallback**: Hold tag on any mismatch.
- **Verifiable Checks**:
  - `V4-S10.P145.T06.C01`: Working tree clean after commit.
  - `V4-S10.P145.T06.C02`: Annotated tag `v1.0.0` points to release commit.
  - `V4-S10.P145.T06.C03`: Accurate release commit & tag messages.
  - `V4-S10.P145.T06.C04`: No unrequested `git push`.

---

## Stage `V4-S10` Completion Ledger (`v1.0.0` — Roadmap `v4.0` Complete Locally)

| Phase | Commit | Key Deliverable | Status |
|---|---|---|---|
| **P140** | `5e57ae0` | `ADR-0017`, `S10_tasks.md` (`36`/`144`), `abi3-py310` wheels, PEP 562 lazy Qiskit exports & `.github/workflows/wheels.yml` | **Completed** |
| **P141** | `f39781b` | OIDC PyPI/TestPyPI Trusted Publishing, crates.io metadata/excludes (`qcc` & `qcc-ftqc`), feature-matrix CI & `docs/RELEASING.md` | **Completed** |
| **P142** | `3c3db5d` | `src/portable_time.rs` `wasm32` guards, isolated `crates/qcc-wasm/`, static `web/playground/` & `.github/workflows/wasm.yml` | **Completed** |
| **P143** | `245cd7d` | `docs/SEMVER_POLICY.md`, `qcc-py` `kak_resynthesis: Option<bool> = None` (`O0` parity), MSRV `1.80`, doctests, `serde 1.0.230` & `qcc.h` `46/46` parity | **Completed** |
| **P144** | `34447ae` | Clean-checkout 5-workspace `v1.0.0` acceptance rehearsal (`docs/benchmarks/v1_0_0_acceptance_report.md`, `0` P0/P1 blockers) | **Completed** |
| **P145** | `tag: v1.0.0` | 5-workspace bump to `1.0.0`, new `README.md` hero showcase, `CHANGELOG.md`, Final 5-Workspace Tier 2 Release Gate & local annotated tag `v1.0.0` | **Completed** |
