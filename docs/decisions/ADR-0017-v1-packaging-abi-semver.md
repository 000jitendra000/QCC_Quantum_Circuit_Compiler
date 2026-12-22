# ADR-0017: `v1.0.0` Packaging, `abi3-py310` Wheels, Trusted Publishing, `wasm32` Core & SemVer Stability

- **Status**: Accepted (Stage `V4-S10`, `v1.0.0` — Phase 140 contract frozen; Phases 141–145 scheduled)
- **Date**: 2026-12-22
- **Deciders**: QCC Core Engineering
- **Extends**: `ADR-0001`..`ADR-0016` across the 4 isolated workspaces (`qcc`, `qcc-python`, `qcc-capi`, `qcc-ftqc`).

---

## 1. Context & Verified Offline Toolchain Disclosures (`2026-12-22`)

Stage `V4-S10` (`v1.0.0`, Phases `140–145`) prepares QCC for its first SemVer-stable major release covering multi-OS `abi3-py310` Python wheels, OIDC PyPI Trusted Publishing, crates.io dry-run packaging, `wasm32-unknown-unknown` core compilation + browser playground, public API freeze / `SEMVER_POLICY.md`, and clean-checkout `v1.0.0` acceptance. Live offline probing verified:

| Tool / Target | Status | Sanctioned Stage `V4-S10` Strategy |
|---|---|---|
| `rustc 1.97.0`, `cargo`, `clippy`, `rustfmt`, `maturin 1.16.0` | **Present** | Local `abi3-py310` `.whl` build, lint, test, and `cargo package` verification |
| `pyo3 0.29.0` (with `abi3-py310` feature) in offline Cargo cache | **Present** | Direct `cp310-abi3` wheel builds with zero new external crates |
| Python `3.12.3` (`venv`, `zipfile`, `subprocess`, `qiskit 2.6.2`) | **Present** | Real blank-`venv` clean-room install & zero-Rust smoke testing |
| `rustup` targets: `x86_64-unknown-linux-gnu`, `x86_64-pc-windows-gnu`, `aarch64-linux-android` | **Present** | Native Linux build & verification |
| `wasm32-unknown-unknown` target, `wasm-bindgen`, `wasm-pack`, Linux `node` | **Absent offline** | Do NOT fabricate WASM binary execution; ship offline-clean feature/target guards, `crates/qcc-wasm/` + `web/playground/` sources, and CI workflow disclosing unexecuted WASM runtime offline |
| `cargo-audit`, `cargo-semver-checks`, `twine`, macOS/Windows runners, live PyPI OIDC | **Absent offline** | Ship validated `.github/workflows/wheels.yml` & publishing config; verify offline via structural checks, `cargo package --list`, and blank-`venv` Linux `abi3` wheel test |

Zero new external Cargo crates and zero `pip install` operations are permitted offline in Stage `V4-S10`.

---

## 2. Frozen `v1.0.0` Contracts

### 2.1 `abi3-py310` Python Wheel Packaging & Isolation (`Phase 140`)
- `crates/qcc-python/` enables `pyo3/abi3-py310` alongside `pyo3/extension-module`, targeting Python `>= 3.10` with a single forward-compatible Stable ABI wheel per OS/arch (`cp310-abi3-<platform>`).
- Runtime `dependencies = []` remains strictly zero in `crates/qcc-python/pyproject.toml` (Qiskit `>= 2.0` stays an optional integration; `compile_qasm` and `compile_circuit_batched` must work inside a blank `venv` with zero Rust toolchain and zero Qiskit installed).
- `.github/workflows/wheels.yml` defines the multi-OS build matrix (`manylinux` `x86_64`/`aarch64`, macOS `x86_64`/`arm64`, Windows `x64`) using `PyO3/maturin-action@v1`, each gated by a clean-room blank-`venv` smoke test.

### 2.2 Workspace Isolation & Publishing Boundaries (`Phase 141`)
- Root `qcc` remains 100% pure safe Rust (`ZERO_UNSAFE_CODE`, `ROOT_PURE_RUST_OK`) with zero dependencies on `qcc-python`, `qcc-capi`, `qcc-ftqc`, or `pyo3`.
- One-way dependency edges only: `qcc-python -> qcc`, `qcc-capi -> qcc`, `qcc-ftqc -> qcc`, and (in Phase 142) `qcc-wasm -> qcc` (`default-features = false`).
- PyPI Trusted Publishing uses OIDC (`id-token: write`, zero long-lived API tokens) scoped to `workflow_dispatch` / release tags `v*`.

### 2.3 Public API Stability, MSRV, Deprecation & Quarantine (`Phase 143`)
- **SemVer**: From `v1.0.0` onward, `qcc`, `qcc-capi`, `qcc-python` (`qcc-py`), and stable modules of `qcc-ftqc` follow strict Semantic Versioning `MAJOR.MINOR.PATCH`.
- **MSRV**: Root `qcc` declares `rust-version = "1.80"` (audited across all 4 crates in Phase 143; MSRV bumps require a `MINOR` release and explicit release notes).
- **C99 ABI (`crates/qcc-capi/`)**: `include/qcc.h` stays 1-for-1 synchronized with all exported `qcc_*` symbols; opaque handle structs (`qcc_circuit_t`, `qcc_target_t`, `qcc_layout_t`, `qcc_compile_result_t`) and `qcc_status_t` enum values are additive-only within `1.x`. Raw-pointer `unsafe` remains strictly confined inside `crates/qcc-capi/src/`.
- **Manifest & Oracle Schemas**: JSON manifests carry explicit `schema_version`; incompatible schema changes require a major version bump.
- **Quarantined Experimental Features**: `qcc-ftqc/experimental-qldpc` (OFF by default) is **explicitly excluded** from `v1.0.0` SemVer stability guarantees and may break in `1.x` minor releases.
- **Deprecation Policy**: Deprecated public items emit `#[deprecated]` / Python `DeprecationWarning` for at least one minor release cycle before removal in a major version.
- **Pre-`1.0.0` Python `kak_resynthesis` Audit Item (Deferred to `V4-S10.P143.T01`)**: Audited live at `v0.9.8`: `crates/qcc-python/src/lib.rs:470,502,1020,1403,2013`, `qiskit_plugin.py:562,740`, and `dynamic_plugin.py:468` currently default `kak_resynthesis: bool = true`, overriding `CompilerConfig::for_level(OptimizationLevel::O0).kak_resynthesis == false` (unlike Rust CLI `Option<bool>` and `QccRoutingStagePlugin`, which already sets `kak = opt >= 1`). Aligning `qcc-py` to `kak_resynthesis: Option<bool> = None` (inheriting `for_level`) is scheduled in `V4-S10.P143.T01` before the `v1.0.0` API freeze.

### 2.4 `wasm32` Strategy (`Phase 142`)
- Root `qcc` compiles with `--no-default-features` (disabling `rayon` / `parallel`) to preserve pure single-threaded `wasm32-unknown-unknown` compatibility.
- `crates/qcc-wasm/` (`wasm-bindgen`) and `web/playground/` are isolated outside root `qcc`. Any toolchain/target absent offline is disclosed candidly without fabricated runtime claims.

---

## 3. Consequences
- A single `cp310-abi3` wheel per OS/arch cuts release build matrix cost while supporting Python `3.10+` uniformly.
- Blank-`venv` verification proves zero hidden Rust, Qiskit, or runtime-library leakage in shipped Python wheels.
- Experimental `qLDPC` code stays cleanly quarantined without delaying or weakening `v1.0.0` stability.
