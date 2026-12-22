# QCC Semantic Versioning & API Stability Policy (`v1.0.0`)

Starting at **`v1.0.0`**, QCC adheres to [Semantic Versioning 2.0.0](https://semver.org/) (`MAJOR.MINOR.PATCH`) across its stable public surfaces. This document freezes the compatibility, deprecation, MSRV, ABI, and quarantine rules established in [`ADR-0017`](./decisions/ADR-0017-v1-packaging-abi-semver.md).

---

## 1. Stable vs. Quarantined Surfaces

| Workspace / Surface | Stability at `v1.0.0` | Breaking Changes Allowed |
|---|---|---|
| `qcc` (Rust library & `qcc` CLI) | **Stable** | `MAJOR` only |
| `qcc-capi` (C99 ABI & `include/qcc.h`) | **Stable** | `MAJOR` only |
| `qcc-python` / `qcc-py` (`abi3-py310`, `>= 3.10`) | **Stable** | `MAJOR` only |
| `qcc-ftqc` (default features) | **Stable** | `MAJOR` only |
| `qcc-ftqc` (`--features experimental-qldpc`) | **Quarantined (OFF by default)** | **Any `MINOR` release** (excluded from `v1.0.0` SemVer guarantees) |
| `qcc-wasm` (JSON facade) | **Stable** | `MAJOR` only |
| `tools/independent_oracle/` & `tests/fuzz/` | Dev / CI tooling | Not covered by public SemVer |

---

## 2. Change Classification

- **`MAJOR` (`X.0.0`)**: Removing or renaming public Rust items, C ABI symbols, Python exports, CLI flags, or required JSON fields; changing observable mathematical semantics (little-endian indexing, common-global-phase invariance, `ADR-0001` clean-ancilla enforcement).
- **`MINOR` (`x.Y.0`)**: Additive public items, new target presets, new optional CLI flags/kwargs with backward-compatible defaults, new additive JSON fields, new `qcc_status_t` enum variants, performance improvements preserving legality and equivalence, or MSRV bumps (documented in release notes).
- **`PATCH` (`x.y.Z`)**: Bug fixes, soundness/safety fixes, documentation fixes, and internal optimizations that preserve API contracts.

---

## 3. Deprecation Window

1. Any stable public Rust item, C symbol, Python function/kwarg, or CLI flag scheduled for removal MUST remain functional and emit `#[deprecated]` / Python `DeprecationWarning` / CLI warning for **at least one `MINOR` release cycle** before removal in the next `MAJOR` release.
2. Security or soundness defects may be patched immediately in a `PATCH` release.

---

## 4. Language, ABI, Schema & MSRV Guarantees

### Rust (`qcc`, `qcc-ftqc`, `qcc-wasm`)
- **MSRV**: All 5 workspace manifests declare **`rust-version = "1.80"`**.
  - *Honest offline disclosure (`2026-12-22`)*: The offline verification container carries `rustc 1.97.0` only; MSRV `1.80` itself is not installed offline and should be confirmed on CI when desired.
- Internal helper modules (e.g., `portable_time`) remain `pub(crate)` and are never part of public SemVer.
- Safe-Rust invariant: `src/`, `crates/qcc-python/src/`, `crates/qcc-ftqc/src/`, and `crates/qcc-wasm/src/` contain **zero `unsafe` code**.

### C99 ABI (`crates/qcc-capi/` & `crates/qcc-capi/include/qcc.h`)
- Opaque handle types (`qcc_circuit_t`, `qcc_target_t`, `qcc_layout_t`, `qcc_compile_result_t`) hide all Rust layout details.
- Ownership contract: callers free every allocated handle or string via its paired `qcc_*_free` / `qcc_string_free` function; `NULL` frees are guaranteed no-ops.
- No Rust panic may unwind across the `extern "C"` boundary (`catch_unwind` + thread-local `qcc_last_error_message()`).
- Raw-pointer `unsafe` FFI code lives strictly inside `crates/qcc-capi/src/`.

### Python (`qcc-py`, `crates/qcc-python/`)
- Ships forward-compatible **`cp310-abi3`** wheels targeting Python **`>= 3.10`** with zero required runtime dependencies (`dependencies = []`).
- Optional Qiskit integration (`>= 2.0`) is loaded lazily via PEP 562 `__getattr__`, keeping blank-`venv` imports working cleanly without Qiskit or Rust.
- **Pre-`1.0.0` `O0` Parity Alignment (`V4-S10.P143.T01`)**: `kak_resynthesis` defaults to `None` (`Option<bool>`), inheriting `CompilerConfig::for_level(opt_level).kak_resynthesis` (`false` at `O0`, `true` at `O1–O3`). Explicit `True`/`False` overrides always take precedence.

### JSON Manifests, `qcc-wasm` Envelopes & CLI Flags
- Compilation manifests carry explicit `schema_version`; incompatible changes increment the major schema version and QCC `MAJOR`.
- `qcc-wasm` returns deterministic JSON objects with `ok: true | false` (errors always carry a non-empty `error` string and never panic).
- Existing CLI flags (`--target`, `--opt-level`, `--[no-]kak-resynthesis`, `--[no-]vf2-layout`, `--emit-mlir`, `--emit-qir`, `--emit-manifest`, `--routing-objective`, `--dd-sequence`, `--mcmr-reuse`, etc.) are preserved across `1.x`.

---

## 5. Offline Verification Disclosures

- `cargo-semver-checks`, `cargo-audit`, `twine`, `wasm32-unknown-unknown`, `wasm-bindgen`, `wasm-pack`, `llvm-profdata`, and `rustc 1.80` are absent in the offline build container and must be executed on online CI/release runners where required.
