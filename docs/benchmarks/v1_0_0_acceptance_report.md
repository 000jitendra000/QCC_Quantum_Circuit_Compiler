# QCC `v1.0.0` Clean-Checkout Acceptance Rehearsal Report (`V4-S10.P144`)

- **Date**: 2026-12-22
- **Commit Rehearsed**: `245cd7d` (`main`, crate version `0.9.8`, pre-`1.0.0` bump)
- **Clean Checkout**: `git clone --local . /tmp/qcc_v1_rehearsal` (`ZERO_PREEXISTING_SO_OK`; removed cleanly after completion)
- **Environment**: Linux `x86_64`, `rustc 1.97.0`, `maturin 1.16.0`, Python `3.12.3`, `qiskit 2.6.2`, `qiskit-qasm3-import 0.6.0`, `openqasm3 1.0.1`, 100% offline.

---

## 1. Clean-Checkout 5-Workspace Scorecard

| Gate | Scope | Exact Result | Status |
|---|---|---|:---:|
| **`cargo fmt --check`** | All 5 workspaces (`qcc`, `qcc-python`, `qcc-capi`, `qcc-ftqc`, `qcc-wasm`) | Clean (`A1_FMT_ALL_5_OK`) | **PASS** |
| **`cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init`** | Root (`--no-default-features`, default, `--all-features`), `qcc-python` (`abi3-py310`), `qcc-capi`, `qcc-ftqc` (default + `--all-features`), `qcc-wasm` | `0` warnings / `0` errors (`A2_CLIPPY_ALL_5_OK`) | **PASS** |
| **`RUSTDOCFLAGS="-D warnings" cargo doc --offline --no-deps`** | Root `qcc`, `qcc-ftqc` (default + `experimental-qldpc`), `qcc-wasm` | `0` warnings (`A3_RUSTDOC_OK`) | **PASS** |
| **`cargo tree --offline` isolation** | Root (no `qcc-*`/`pyo3`), root `--no-default-features` (no `rayon`), `qcc-ftqc` (one-way -> `qcc`), `qcc-wasm` (one-way -> `qcc`, no `rayon`) | Clean (`A4_TREE_ISOLATION_OK`) | **PASS** |
| **Root `qcc` tests + doctests** | `cargo test --offline` (`56` entries) | **`1,808 passed / 0 failed / 0 ignored`** (`1,805` + `3` doctests) | **PASS** |
| **Root `--no-default-features` tests** | `backend_mlir`, `backend_qir`, `compiler_end_to_end`, `routing` | **`4/4`, `5/5`, `63/63`, `249/249`** (`321/321`) + `3/3` doctests | **PASS** |
| **`crates/qcc-capi` Rust tests** | `cargo test --offline` | **`5 passed / 0 failed / 0 ignored`** | **PASS** |
| **`crates/qcc-ftqc` default** | `cargo test --offline` | **`21` tests + `2` doctests = `23 passed`** (`0` experimental) | **PASS** |
| **`crates/qcc-ftqc` `experimental-qldpc`** | `cargo test --offline --features experimental-qldpc` | **`25` tests + `2` doctests = `27 passed`** (`4` experimental) | **PASS** |
| **`crates/qcc-wasm` tests + doctests** | `cargo test --offline` | **`3` tests + `1` doctest = `4 passed`** | **PASS** |
| **C99 ABI Release + Parity** | `libqcc_capi.{a,so}` vs `include/qcc.h` | **`46/46` symbols** (`diff_hdr=[]`, `diff_so=[]`) | **PASS** |
| **C99 ASan/UBSan/LSan** | `test_capi.c` + `fuzz_capi.c` (`2,000` iters) | `PASSED` (`242` compiles / `1,758` rejected, `asan_ubsan_lsan=CLEAN`) | **PASS** |
| **`examples/c_api/` + `ctypes`** | `make test`, `make test-shared`, `make clean`, `test_ctypes_smoke.py` | Static == shared diff, ASan clean, `2/2 OK` | **PASS** |
| **`cp310-abi3` wheel & `sdist`** | `maturin build --release` + `maturin sdist` | `2.3 MB` `.whl` + `1.3 MB` `.tar.gz` (`0` missing-metadata warnings) | **PASS** |
| **Blank-`venv` + packaging + playground** | `test_wheel_smoke.py`, `test_release_packaging.py`, `test_playground_assets.py` | **`8 / 8 OK`** (`0.276s`, zero Rust / zero Qiskit blank `venv`) | **PASS** |
| **`cargo package --offline`** | Root `qcc` (`--verify`) & `qcc-ftqc` (`--list --no-verify`) | Root **`458` files, `6.2 MiB` / `1.2 MiB`**, `0` yanked-`serde` warnings; `qcc-ftqc` **`33` files** | **PASS** |
| **`pytest` (extracted fresh wheel)** | `crates/qcc-python/tests/` | **`34 / 34 passed`** (`12.96s`, incl. `O0` `kak_resynthesis` parity) | **PASS** |
| **4 independent oracles + `s09_smoke`** | `fractional`, `o3_nonlocal`, `dynamic`, `qir`, `s09_benchmark_smoke` | **`20 / 20 OK`** (`66.232s`) | **PASS** |
| **3 fuzz suites + 200-iter `morphq`** | `qdiff`, `morphq`, `dynamic_fuzzer` + `morphq_mutator --seed 144 --iterations 200` | **`9 / 9 OK`** (`17.023s`) + **`200 / 200`** (`20/20` `>16q`, `worst=2.543e-11`) | **PASS** |
| **`ci_check.py` `core` & `campaign`** | Offline oracle CI runner | `core` **PASS** (`f865990ea401f717...`); `campaign` **PASS** (`1,080` corpus, `40/40` faults, `72` bench recs) | **PASS** |
| **Safety, CLI version & isolation** | Non-comment `unsafe` scan, `./target/release/qcc --version`, `Cargo.toml` | **`ZERO_UNSAFE_CODE`**, `qcc 0.9.8`, **`ROOT_PURE_RUST_OK`** | **PASS** |

---

## 2. Clean-Checkout Findings & Notes

- **Zero P0/P1 blockers** across all 5 workspaces, C ABI, Python wheel, fuzzers, and independent oracles.
- **Minor clean-checkout test-runner quirk observed (non-blocking)**: `tools/independent_oracle/tests/test_dynamic_oracle.py:33` calls `sys.path.insert(0, REPO_ROOT / "crates/qcc-python/python")`. In a clean checkout where `qcc-py` is extracted into an external site-packages directory (rather than placed in `crates/qcc-python/python/qcc_py/` via `maturin develop`), Python resolves the sourceless package directory first. Placing the freshly built `_qcc_py.abi3.so` into `crates/qcc-python/python/qcc_py/` (matching `maturin develop` / CI) makes all `20/20` oracle & smoke tests pass.
- **Expected Cargo packaging notes**: Root `cargo package --offline` ignores `fuzz_lexer`/`fuzz_parser` binaries (nested `fuzz/Cargo.toml`) and reports zero yanked-crate warnings (all 5 lockfiles on `serde 1.0.230`).

---

## 3. Online-Only Checks Explicitly Unexecuted Offline (`2026-12-22`)

The following items require network access or non-Linux runners and are **not** fabricated here:
1. Multi-OS `abi3-py310` wheel matrix execution (`manylinux` `aarch64`, macOS `x86_64`/`arm64`, Windows `x64`) in `.github/workflows/wheels.yml`.
2. Live PyPI / TestPyPI OIDC Trusted Publishing and crates.io publication (`qcc` → `qcc-ftqc`).
3. `wasm32-unknown-unknown` target check, `wasm-bindgen` / `wasm-pack` build, and browser runtime execution of `web/playground/`.
4. MSRV `rustc 1.80` toolchain check (container runs `rustc 1.97.0` only), `cargo-audit`, `cargo-semver-checks`, `twine`, `llvm-profdata` PGO, `cmake`/`cbindgen`, and `qir-runner`.

---

## 4. Known Post-`1.0.0` Trade-Offs

- `qcc-ftqc/experimental-qldpc` remains quarantined (OFF by default, excluded from `v1.0.0` SemVer stability).
- Depth-blind Eagle/Heron `D_2Q` gap and `B=1` vs. Qiskit internal multi-trial SABRE compute budget.
- Disjoint-swap batching trade-off in `CommutationReorderPass` (`hh65 O3`: `6,245 → 6,442` 2Q; `hamiltonian_pauli_3q`: `CX 12→6` → `12→10`, `err = 1.11e-15`).
- `qiskit-qasm3-import 0.6.0` lacks `SwitchStatement` import support (handled via QCC's Python `SwitchCaseOp` bridge).
