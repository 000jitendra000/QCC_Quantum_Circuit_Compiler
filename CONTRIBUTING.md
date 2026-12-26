# Contributing to QCC

Thank you for your interest in contributing to **QCC (Quantum Circuit Compiler)**!
Participation in this project is governed by our [Code of Conduct](./CODE_OF_CONDUCT.md).
For security issues, please follow [SECURITY.md](./SECURITY.md) rather than opening a public issue.

## Repository Workspace Layout

QCC keeps its root Rust crate strictly pure Rust with zero Python, PyO3, or C/WASM runtime dependencies. Specialized bindings and extensions live in isolated crates:

| Path | Crate / Package | Purpose |
| --- | --- | --- |
| `.` (`src/`) | `qcc` | Pure safe Rust core compiler (IR, OpenQASM 3, optimizer, SABRE/VF2 routing, basis translation, scheduling, simulator, MLIR & QIR 2.0 emission, CLI). |
| `crates/qcc-ftqc/` | `qcc-ftqc` | Fault-tolerant compilation stack (Ross–Selinger/Gridsynth, `T`-par, `MCX`, lattice surgery, surface-code estimator, quarantined `experimental-qldpc`). |
| `crates/qcc-python/` | `qcc-py` | PyO3 `abi3` Python bindings and Qiskit 2.x transpiler plugins. |
| `crates/qcc-wasm/` | `qcc-wasm` | Isolated `wasm32` JSON facade powering the static zero-bundler playground in `web/playground/`. |
| `crates/qcc-capi/` | `qcc-capi` | Stable C99 ABI (`cdylib` / `staticlib`). Any raw-pointer FFI `unsafe` is strictly isolated here. |
| `tools/independent_oracle/` | *(dev/CI only)* | Independent Qiskit verification oracle (never a runtime dependency of `qcc`). |

## Local Development Commands

### Rust core (`qcc`)
```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

### Fault-tolerant crate (`qcc-ftqc`)
```bash
cargo fmt --manifest-path crates/qcc-ftqc/Cargo.toml --check
cargo clippy --manifest-path crates/qcc-ftqc/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path crates/qcc-ftqc/Cargo.toml --features experimental-qldpc
```

### Python / Qiskit plugin (`qcc-python`)
```bash
maturin develop --release --manifest-path crates/qcc-python/Cargo.toml
pytest crates/qcc-python/tests
```

### WASM facade & static playground (`qcc-wasm`, `web/playground/`)
```bash
cargo fmt --manifest-path crates/qcc-wasm/Cargo.toml --check
cargo clippy --manifest-path crates/qcc-wasm/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path crates/qcc-wasm/Cargo.toml
python3 -m unittest crates/qcc-wasm/tests/test_playground_assets.py -v
```

### C API (`qcc-capi`)
```bash
cargo test --manifest-path crates/qcc-capi/Cargo.toml
```

> Tip: For offline builds, pass `--offline` to `cargo` commands.

## Non-Negotiable Project Invariants

All pull requests must preserve these core contracts:

- **Zero `unsafe`**: `src/`, `crates/qcc-ftqc/src/`, `crates/qcc-python/src/`, and `crates/qcc-wasm/src/` must remain 100% safe Rust (raw-pointer FFI `unsafe` is strictly confined to `crates/qcc-capi/src/`).
- **Root pure-Rust & one-way isolation ([ADR-0015](./docs/decisions/ADR-0015-ftqc-lattice-surgery-qldpc.md))**: Root `qcc` must never depend on `qcc-ftqc`, `qcc-python`, `qcc-wasm`, `qcc-capi`, or Python/Qiskit. Dependencies flow strictly one way (`qcc-ftqc -> qcc`, etc.).
- **Determinism**: Graph traversals, layouts, emitted IR/QASM, and compilation metrics must be deterministic (prefer `BTreeMap`/`BTreeSet` over unordered iteration in compiler paths).
- **Formal semantics & `1e-9` unitary equivalence**: Little-endian qubit indexing (`q[0]` is LSB), column vectors with left multiplication, `CX` operand 0 = control / operand 1 = target, explicit global-phase preservation, and `<= 1e-9` unitary equivalence up to one common global phase (never per-state phase matching).
- **Strict clean ancillas ([ADR-0001](./docs/decisions/ADR-0001-ancilla-zero-state-policy.md))**: Every unused physical qubit must return to $|0\rangle$ across the full $2^{n_{\text{phys}}}$ physical state.
- **Stable Rust only**: No nightly feature flags.

## Branching & Pull Request Expectations

1. Fork the repository and create a focused branch from `main` (e.g., `fix/sabre-tiebreak`, `feat/grid-preset`, `docs/readme-typo`).
2. Keep each PR narrowly scoped to a single fix, feature, or doc improvement.
3. Add targeted unit/integration tests for behavior changes and rustdoc comments for new public items.
4. Ensure all relevant `fmt`, `clippy -D warnings`, and test commands pass before opening the PR.
5. Complete the checklist in the pull request template and reference the issue (`Closes #<id>`).

## Finding a `good first issue`

New contributors are warmly welcome! To get started:

1. Browse open issues labeled `good first issue` (or `help wanted`) on GitHub.
2. Comment on the issue to confirm it is unclaimed and outline your planned approach briefly.
3. Ask questions early in the issue thread or GitHub Discussions if any architecture contract is unclear.

## License

By contributing to QCC, you agree that your contributions will be licensed under the [MIT License](./LICENSE).
