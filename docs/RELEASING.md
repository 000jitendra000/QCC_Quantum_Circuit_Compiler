# QCC Release, Packaging & Publishing Guide

This guide documents the end-to-end release procedure for QCC's 4 isolated workspaces (`qcc`, `qcc-python` / `qcc-py`, `qcc-capi`, and `qcc-ftqc`, plus `crates/qcc-wasm/` once added in Phase 142).

---

## 1. Version Alignment Checklist (4 Workspaces)

Update the release version identically in all manifests and hardcoded assertions before rebuilding release artifacts:

1. `Cargo.toml` (+ sync `Cargo.lock`)
2. `crates/qcc-python/Cargo.toml` (+ sync `crates/qcc-python/Cargo.lock`) & `crates/qcc-python/pyproject.toml`
3. `crates/qcc-capi/Cargo.toml` (+ sync `crates/qcc-capi/Cargo.lock`), `crates/qcc-capi/tests/test_capi.c`, `crates/qcc-capi/tests/test_ctypes_smoke.py`
4. `crates/qcc-ftqc/Cargo.toml` (+ sync `crates/qcc-ftqc/Cargo.lock`), including the `qcc = { version = "<X.Y.Z>", path = "../.." }` dependency spec

Verify versions cleanly:
- `./target/release/qcc --version` prints `qcc <X.Y.Z>`
- `qcc_version()` via C ABI / `ctypes` returns `<X.Y.Z>`

---

## 2. PyPI OIDC Trusted Publishing (`qcc-py`, Zero API Tokens)

`.github/workflows/wheels.yml` builds `cp310-abi3` wheels across Linux `manylinux` (`x86_64`, `aarch64`), macOS (`x86_64`, `arm64`), and Windows (`x64`) plus a source distribution (`sdist`), gates every artifact through a blank-`venv` zero-Rust smoke test, and publishes via **OIDC Trusted Publishing** (`permissions: { id-token: write }`, `pypa/gh-action-pypi-publish@release/v1`, `attestations: true`).

### One-Time Repository Setup (PyPI & TestPyPI)
1. On **PyPI** (`https://pypi.org/manage/account/publishing/`) and **TestPyPI** (`https://test.pypi.org/manage/account/publishing/`), register a pending Trusted Publisher with:
   - **Owner**: `000jitendra000`
   - **Repository**: `QCC_Quantum_Circuit_Compiler`
   - **Workflow filename**: `wheels.yml`
   - **Environment name**: `pypi` (production) / `testpypi` (staging)
2. In GitHub repository **Settings → Environments**, create `pypi` and `testpypi` environments (recommended: require reviewer approval on `pypi`).
3. **Never** create or store `PYPI_API_TOKEN` repository secrets.
4. Trigger a staging upload via **Actions → Build abi3 Wheels & Publish → Run workflow** (`publish_testpypi = true`).
5. Production publishing fires automatically **only** on pushing a release tag matching `refs/tags/v*`.

---

## 3. crates.io Publication Order (`qcc` → `qcc-ftqc`)

Because `qcc-ftqc` depends on `qcc` with both `version` and `path = "../.."`, publish in strict dependency order:

```bash
# 1. Inspect packaged file lists (must omit target/, .venv/, crates/, tools/, docs/)
cargo package --list --allow-dirty
cargo package --list --allow-dirty --no-verify --manifest-path crates/qcc-ftqc/Cargo.toml

# 2. Dry-run root crate first, then publish
cargo publish --dry-run
cargo publish

# 3. After `qcc` appears on crates.io index, dry-run and publish `qcc-ftqc`
cargo publish --dry-run --manifest-path crates/qcc-ftqc/Cargo.toml
cargo publish --manifest-path crates/qcc-ftqc/Cargo.toml
```

*(Note: `qcc-ftqc/experimental-qldpc` stays OFF by default and is excluded from `v1.0.0` SemVer stability guarantees.)*

---

## 4. Rollback Steps

- **PyPI**: If a defective release is published, **yank** (do not delete) the version on PyPI and release a patch (`X.Y.(Z+1)`).
- **crates.io**: Run `cargo yank --version <X.Y.Z> qcc` (and `qcc-ftqc` if affected); ship a forward patch release.
- **Git tags**: Never force-push over a published `v*` tag; tag a new patch version.

---

## 5. Offline Verification Disclosures (`2026-12-22`)

The following tools and services are **absent** in this offline build container and must be executed on online CI/release runners:
- `twine` (local wheel/sdist metadata is verified instead via stdlib `zipfile`, `tarfile`, and `email.parser`)
- `cargo-audit` and `cargo-semver-checks`
- Live PyPI / TestPyPI OIDC publishing and crates.io index verification (`qcc-ftqc` offline packaging uses `--no-verify` because `qcc` is not yet published on crates.io)
- macOS (`x86_64`/`arm64`), Windows (`x64`), and `linux/aarch64` native runners
