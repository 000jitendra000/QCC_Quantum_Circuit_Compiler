# QCC Implementation Progress Ledger

```text
Project: QCC
Repository: QCC_Quantum_Circuit_Compiler
Historical Checkpoint: Phase 59 (Integrated Compilation Pipeline — Phases 1–59 Complete)
Active Roadmap: Roadmap v4.0 COMPLETE (Stages V4-S01..V4-S10 Phases 86–145 Complete -> v1.0.0; v3.1 Phases 60–85 Complete)
Active Next Task: v1.0.0 Released Locally — Awaiting Explicit Push Authorization
```

## Current Checkpoint

- **Historical Baseline Checkpoint**: **Phase 59** (`59` phases complete across Milestones M1–M6, preserved and verified)
- **Active Engineering Plan**: **Roadmap v3.1** (`QCC_Quantum_Circuit_Compiler_Engineering_Roadmap_v3.1.docx`, 12 November 2026 — Phases 60–85 across Milestones M7–M12). The previous 105-phase roadmap (old Phases 60–105) is **superseded**.
- **Completed v3.1 Milestones**:
  - **Milestone M7 — Independent Verification Oracle v0.2 (Phases 60–70, Sessions 1–5 Complete & Accepted 2026-11-12)**
  - **Milestone M8 — Compiler Introspection and Diagnostics (Phases 71–73 Complete & Accepted 2026-11-13)**
  - **Milestone M9 — Multi-Candidate Routing Improvements (Phases 74–77 Complete & Accepted 2026-11-13)**
  - **Milestone M10 — Evidence-Selected Optimizer Improvements (Phases 78–81 Evaluated & Complete 2026-11-13)**
  - **Milestone M12 — Integrated Upgrade Acceptance (Phase 85 Complete & Accepted 2026-11-13)**
- **Skipped Milestones**:
  - **Milestone M11 — Bounded Hardware Profiles (Phases 82–84)**: Explicitly SKIPPED per project governance decision.
- **Active Next Action**: **Roadmap v4.0 (`v1.0.0`) Complete & Verified Locally**
- **Latest Accepted Checkpoint**: **Phase 145 (`v1.0.0`)** (`Phases 60–81`, `Phase 85`, `WP0–WP14`, and Roadmap v4.0 Stages `V4-S01`..`V4-S10` `Phases 86–145` complete; Milestone M11 skipped).

---

## Milestone Progress Overview

> [!NOTE]
> Phases 1–59 (M1–M6) represent the completed historical baseline at the Phase 59 checkpoint.
> Active continuation follows **Roadmap v3.1 (Phases 60–85)**. Noise simulation, density-matrix simulation, dynamic CFG execution, KAK, MPS, and provider adapters remain deferred outside Phases 60–85.

| Milestone | Code | Phases | Completed | Status | Milestone Report |
|---|:---:|:---:|:---:|:---:|:---:|
| **Milestone M1: Bell Vertical Slice** | `M1` | 1–11 | 11 / 11 | **Completed (Baseline)** | [`milestone-m01.md`](./reports/milestone-m01.md) |
| **Milestone M2: Compiler Foundations & QASM** | `M2` | 12–27 | 16 / 16 | **Completed (Baseline)** | [`milestone-m02.md`](./reports/milestone-m02.md) |
| **Milestone M3: Verified Logical Optimizer** | `M3` | 28–36 | 9 / 9 | **Completed (Baseline)** | [`milestone-m03.md`](./reports/milestone-m03.md) |
| **Milestone M4: Generic Target & Basis Translation** | `M4` | 37–43 | 7 / 7 | **Completed (Baseline)** | [`milestone-m04.md`](./reports/milestone-m04.md) |
| **Milestone M5: Logical-to-Physical Mapping & Routing** | `M5` | 44–53 | 10 / 10 | **Completed (Baseline)** | [`milestone-m05.md`](./reports/milestone-m05.md) |
| **Milestone M6: Scheduling & Integrated Compiler** | `M6` | 54–59 | 6 / 6 | **Completed (Checkpoint)** | [`milestone-m06.md`](./reports/milestone-m06.md) |
| **Milestone M7: Independent Verification Oracle (v0.2)** | `M7` | 60–70 *(5 Sessions)* | 11 / 11 *(5 / 5 sessions)* | **Completed (v0.2 Accepted)** | [`milestone-m07.md`](./reports/milestone-m07.md) |
| **Milestone M8: Compiler Introspection & Diagnostics** | `M8` | 71–73 | 3 / 3 | **Completed (Accepted)** | [`milestone-m08.md`](./reports/milestone-m08.md) |
| **Milestone M9: Multi-Candidate Routing Improvements** | `M9` | 74–77 | 4 / 4 | **Completed (Accepted)** | [`milestone-m09.md`](./reports/milestone-m09.md) |
| **Milestone M10: Evidence-Selected Optimizer Improvements** | `M10` | 78–81 | 4 / 4 | **Completed (Accepted)** | [`milestone-m10.md`](./reports/milestone-m10.md) |
| **Optional Milestone M11: Bounded Hardware Profiles** | `M11` | 82–84 | 0 / 3 | **Skipped (Governance)** | [`milestone-m11.md`](./reports/milestone-m11.md) |
| **Milestone M12: Integrated Upgrade Acceptance** | `M12` | 85 | 1 / 1 | **Completed (Accepted)** | [`milestone-m12.md`](./reports/milestone-m12.md) |

---

## M7 Five-Session Tracker (Phases 60–70 Execution Plan)

| Session | Phases Covered | Focus | Status | Exit Gate Proof |
|---|---|---|---|---|
| **Session 1** | 60, 63 *(manifest)* | Contract, ADR, manifest schema, manifest-first Rust emission | **Completed** (2026-11-12) | ADR-0003, JSON Schema, `--emit-manifest`, 1,401 tests + `jsonschema` pass ([Milestone M7 Report](./reports/milestone-m07.md)) |
| **Session 2** | 61, 63 *(QASM import)* | Pinned Python/Qiskit env & real QCC-emitted QASM import validation | **Completed** (2026-11-12) | Pinned `requirements.txt`, ADR-0004, `qasm3_compat.py`, 5 real fixtures, 20 Python compat tests + 1,401 Rust tests pass ([Milestone M7 Report](./reports/milestone-m07.md)) |
| **Session 3** | 62–66 | Canonical cases, independent runners, layout/endian/phase/ancilla comparator + informational phase accounting | **Completed** (2026-11-12) | 10 canonical cases, independent Qiskit/QCC runners, layout/ancilla/common-phase comparator, 34 Python + 1,401 Rust tests pass ([Milestone M7 Report](./reports/milestone-m07.md)) |
| **Session 4** | 67, 68, 70 *(baseline)* | Fault injection, 1,000+ difficult deterministic corpus, matched-$N$ Qiskit baseline | **Completed** (2026-11-12) | 1,080/1,080 corpus PASS, 40/40 faults (17 families) caught, 180 benchmark trials (90/90 QCC+Qiskit PASS), 41 Python + 1,401 Rust tests ([Milestone M7 Report](./reports/milestone-m07.md)) |
| **Session 5** | 69, 70 *(acceptance)* | Required CI oracle job, reproducible artifacts, README & v0.2 acceptance report | **Completed** (2026-11-12) | `.github/workflows/independent-oracle.yml`, `ci_check.py`, `README.md`, 45 Python + 1,401 Rust tests pass, M7 v0.2 ACCEPTED ([Milestone M7 Report](./reports/milestone-m07.md)) |

---

## Detailed Phase Status Ledger (Baseline 1–59 + v3.1 Phases 60–85)

> [!NOTE]
> Phases 60–105 of the previous 105-phase roadmap have been **superseded** by Roadmap v3.1 Phases 60–85 listed below.

| Phase # | Title | Milestone | Effort | Status | Completion Date | Exit Gate Satisfied |
|:---:|---|:---:|:---:|:---:|:---:|:---:|
| 1 | Repository scaffold, CI and error infrastructure | `M1` | **M** | **Completed** | 2026-11-01 | Passed |
| 2 | Quantum semantics and gate definitions | `M1` | **M** | **Completed** | 2026-11-01 | Passed |
| 3 | Single-qubit in-place statevector kernels | `M1` | **M** | **Completed** | 2026-11-01 | Passed |
| 4 | Two-qubit and controlled-gate kernels | `M1` | **L** | **Completed** | 2026-11-01 | Passed |
| 5 | Terminal measurement and seeded sampling | `M1` | **M** | **Completed** | 2026-11-01 | Passed |
| 6 | DAG-based QccIR | `M1` | **XL** | **Completed** | 2026-11-01 | Passed |
| 7 | Rust circuit builder API | `M1` | **M** | **Completed** | 2026-11-01 | Passed |
| 8 | QccIR execution adapter | `M1` | **L** | **Completed** | 2026-11-01 | Passed |
| 9 | OpenQASM 3 emitter | `M1` | **M** | **Completed** | 2026-11-01 | Passed |
| 10 | Global-phase-aware unitary equivalence checker | `M1` | **XL** | **Completed** | 2026-11-01 | Passed |
| 11 | Bell vertical-slice acceptance | `M1` | **M** | **Completed** | 2026-11-01 | Passed |
| 12 | Pass manager interface | `M2` | **L** | **Completed** | 2026-11-01 | Passed |
| 13 | Transactional DAG rewrite infrastructure | `M2` | **XL** | **Completed** | 2026-11-01 | Passed |
| 14 | Gate algebra and inverse registry | `M2` | **M** | **Completed** | 2026-11-01 | Passed |
| 15 | OpenQASM parser dependency evaluation | `M2` | **M** | **Completed** | 2026-11-01 | Passed |
| 16 | QASM frontend adapter boundary | `M2` | **M** | **Completed** | 2026-11-01 | Passed |
| 17 | QASM source buffer and lexer | `M2` | **L** | **Completed** | 2026-11-01 | Passed |
| 18 | OpenQASM AST model | `M2` | **L** | **Completed** | 2026-11-01 | Passed |
| 19 | QASM register declaration parsing | `M2` | **M** | **Completed** | 2026-11-01 | Passed |
| 20 | Standard gate statement parsing | `M2` | **M** | **Completed** | 2026-11-02 | Passed |
| 21 | Parameter expression parser | `M2` | **L** | **Completed** | 2026-11-02 | Passed |
| 22 | Measurement, reset and barrier parser | `M2` | **M** | **Completed** | 2026-11-02 | Passed |
| 23 | Semantic analysis and diagnostics | `M2` | **L** | **Completed** | 2026-11-02 | Passed |
| 24 | Unsupported syntax detection | `M2` | **M** | **Completed** | 2026-11-02 | Passed |
| 25 | AST-to-QccIR lowering | `M2` | **L** | **Completed** | 2026-11-02 | Passed |
| 26 | QASM import/export round-trip | `M2` | **L** | **Completed** | 2026-11-02 | Passed |
| 27 | QASM fuzzing, conformance and frontend CLI | `M2` | **L** | **Completed** | 2026-11-02 | Passed |
| 28 | Identity-gate elimination | `M3` | **S** | **Completed** | 2026-11-02 | Passed |
| 29 | Inverse-gate cancellation | `M3` | **M** | **Completed** | 2026-11-02 | Passed |
| 30 | Same-axis rotation merging | `M3` | **M** | **Completed** | 2026-11-02 | Passed |
| 31 | Single-qubit Euler decomposition | `M3` | **XL** | **Completed** | 2026-11-03 | Passed |
| 32 | One-qubit gate fusion | `M3` | **L** | **Completed** | 2026-11-03 | Passed |
| 33 | Commutation analysis rules | `M3` | **L** | **Completed** | 2026-11-03 | Passed |
| 34 | DAG-aware commutation rewriting | `M3` | **XL** | **Completed** | 2026-11-03 | Passed |
| 35 | Optimizer integration and reports | `M3` | **L** | **Completed** | 2026-11-03 | Passed |
| 36 | Canonical logical gate catalog | `M3` | **M** | **Completed** | 2026-11-03 | Passed |
| 37 | Generic Target data model | `M4` | **L** | **Completed** | 2026-11-04 | Passed |
| 38 | Target capability queries and cost models | `M4` | **M** | **Completed** | 2026-11-04 | Passed |
| 39 | Fixed decomposition template library | `M4` | **L** | **Completed** | 2026-11-04 | Passed |
| 40 | Native single-qubit synthesis | `M4` | **XL** | **Completed** | 2026-11-04 | Passed |
| 41 | Basis translation engine | `M4` | **XL** | **Completed** | 2026-11-04 | Passed |
| 42 | Two-qubit direction correction | `M4` | **M** | **Completed** | 2026-11-04 | Passed |
| 43 | Final target legality validator | `M4` | **M** | **Completed** | 2026-11-04 | Passed |
| 44 | Logical/physical layout model | `M5` | **M** | **Completed** | 2026-11-04 | Passed |
| 45 | Layout-aware equivalence | `M5` | **L** | **Completed** | 2026-11-04 | Passed |
| 46 | Initial placement algorithms | `M5` | **L** | **Completed** | 2026-11-04 | Passed |
| 47 | Baseline shortest-path router | `M5` | **XL** | **Completed** | 2026-11-04 | Passed |
| 48 | SWAP insertion and dependency maintenance | `M5` | **L** | **Completed** | 2026-11-04 | Passed |
| 49 | Routing objectives and metrics | `M5` | **M** | **Completed** | 2026-11-04 | Passed |
| 50 | SABRE front-layer analysis | `M5` | **L** | **Completed** | 2026-11-05 | Passed |
| 51 | SABRE heuristic, candidate scoring and decay | `M5` | **XL** | **Completed** | 2026-11-05 | Passed |
| 52 | Bidirectional SABRE and layout refinement | `M5` | **XL** | **Completed** | 2026-11-05 | Passed |
| 53 | Router validation and comparative benchmarks | `M5` | **XL** | **Completed** | 2026-11-05 | Passed |
| 54 | Target timing and resource model | `M6` | **L** | **Completed** | 2026-11-05 | Passed |
| 55 | ASAP scheduler | `M6` | **L** | **Completed** | 2026-11-05 | Passed |
| 56 | ALAP scheduler | `M6` | **L** | **Completed** | 2026-11-05 | Passed |
| 57 | Resource-constrained scheduling | `M6` | **XL** | **Completed** | 2026-11-05 | Passed |
| 58 | Schedule serialization and visualization data | `M6` | **M** | **Completed** | 2026-11-05 | Passed |
| 59 | Integrated compilation pipeline | `M6` | **XL** | **Completed** | 2026-11-05 | Passed |
| 60 | Independent oracle architecture and acceptance contract | `M7` *(Session 1)* | **M** | **Completed** | 2026-11-12 | Passed |
| 61 | Pinned Python and Qiskit development environment | `M7` *(Session 2)* | **M** | **Completed** | 2026-11-12 | Passed |
| 62 | Canonical circuit cases and deterministic generators | `M7` *(Session 3)* | **L** | **Completed** | 2026-11-12 | Passed |
| 63 | QCC black-box runner and compilation manifest | `M7` *(Sessions 1–3)* | **M/L** | **Completed** | 2026-11-12 | Passed |
| 64 | Qiskit logical reference and transpilation baseline | `M7` *(Session 3)* | **L** | **Completed** | 2026-11-12 | Passed |
| 65 | Endianness and initial/final layout normalization | `M7` *(Session 3)* | **L** | **Completed** | 2026-11-12 | Passed |
| 66 | Common-global-phase and full physical-state comparator | `M7` *(Session 3)* | **XL** | **Completed** | 2026-11-12 | Passed |
| 67 | Oracle self-tests and fault-injection validation | `M7` *(Session 4)* | **L** | **Completed** | 2026-11-12 | Passed |
| 68 | Deterministic circuit corpus and scale-up campaign | `M7` *(Session 4)* | **XL** | **Completed** | 2026-11-12 | Passed |
| 69 | CI oracle integration and reproducible regression gates | `M7` *(Session 5)* | **L** | **Completed** | 2026-11-12 | Passed |
| 70 | Fair Qiskit comparison and v0.2 acceptance report | `M7` *(Sessions 4–5)* | **L** | **Completed** | 2026-11-12 | Passed |
| 71 | Per-pass diagnostic and report schema | `M8` | **M** | **Completed** | 2026-11-13 | Passed |
| 72 | Pass-manager instrumentation and verification hooks | `M8` | **L** | **Completed** | 2026-11-13 | Passed |
| 73 | CLI and documentation for compiler introspection | `M8` | **M** | **Completed** | 2026-11-13 | Passed |
| 74 | Multi-candidate routing configuration and objectives | `M9` | **M** | **Completed** | 2026-11-13 | Passed |
| 75 | Seeded multi-run SABRE candidate generation | `M9` | **L** | **Completed** | 2026-11-13 | Passed |
| 76 | Deterministic candidate ranking and selection | `M9` | **M** | **Completed** | 2026-11-13 | Passed |
| 77 | Routing search validation and comparative benchmark | `M9` | **L** | **Completed** | 2026-11-13 | Passed |
| 78 | Benchmark-gap analysis and optimizer work selection | `M10` | **M** | **Completed** | 2026-11-13 | Passed |
| 79 | Selected optimizer rule specification and local proof obligations | `M10` | **L** | **Completed** | 2026-11-13 | Passed |
| 80 | Implement one evidence-selected optimizer improvement | `M10` | **L** | **Completed** | 2026-11-13 | Passed |
| 81 | Independent optimizer validation and release decision | `M10` | **L** | **Active Next** | — | Pending |
| 82 | Hardware target capability gap audit | `M11` *(Optional)* | **M** | **Not Started** | — | Pending |
| 83 | Per-qubit hardware properties and target profile loading | `M11` *(Optional)* | **L** | **Not Started** | — | Pending |
| 84 | Hardware-profile-aware legality and scheduling validation | `M11` *(Optional)* | **L** | **Not Started** | — | Pending |
| 85 | Integrated upgrade acceptance and roadmap closeout | `M12` | **L** | **Not Started** | — | Pending |

---

## Completed Phase Evidence Log

### Phase 1 — Repository scaffold, CI and error infrastructure
- **Completion Date**: 2026-11-01
- **Milestone**: Milestone M1 (`M1`)
- **Files Created**: `Cargo.toml`, `Cargo.lock`, `src/lib.rs`, `src/main.rs`, `src/errors.rs`, `src/diagnostics/{mod,span,diagnostic}.rs`, `tests/smoke.rs`, `.github/workflows/ci.yml`.
- **Files Modified**: `README.md`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m01.md`](./reports/milestone-m01.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo test`: Passed (13 tests passed, 0 failed, 0 ignored: 8 unit tests in `src/lib.rs`, 5 integration tests in `tests/smoke.rs` including 500 proptest iterations)
  - `cargo build`: Passed (code 0)
  - `cargo run -- --version`: Passed (code 0, outputs `qcc 0.1.0`)
- **Exit Gate Proof**: CI workflow authored and validated with matching commands; CLI version command and smoke tests pass.

### Phase 2 — Quantum semantics and gate definitions
- **Completion Date**: 2026-11-01
- **Milestone**: Milestone M1 (`M1`)
- **Files Created**: `src/quantum/{mod,gate,gate_matrix,semantics,parameter}.rs`, `tests/quantum_semantics.rs`, `docs/semantics.md`.
- **Files Modified**: `Cargo.toml`, `Cargo.lock`, `src/lib.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m01.md`](./reports/milestone-m01.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo test`: Passed (58 tests passed, 0 failed, 0 ignored: 30 unit tests, 23 quantum semantics tests including proptests, 5 smoke tests)
  - `cargo build`: Passed (code 0)
  - `cargo run -- --version`: Passed (code 0, outputs `qcc 0.1.0`)
- **Exit Gate Proof**: Documented semantic conventions in `docs/semantics.md`; exact matrix definitions, unitarity, inverse-composition, rotation identity, and operand order tests pass.

### Phase 18 — OpenQASM AST model
- **Completion Date**: 2026-11-01
- **Milestone**: Milestone M2 (`M2`)
- **Files Created**: `src/frontend/ast/{mod,program,declaration,statement,expression}.rs`, `tests/ast.rs`, `tests/ast/{program,declaration,statement,expression,golden,spans}.rs`.
- **Files Modified**: `docs/project-state/progress.md`.
- **Files Removed**: `src/frontend/ast.rs` (replaced by modular directory).
- **Milestone Report**: [`docs/project-state/reports/milestone-m02.md`](./reports/milestone-m02.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo test --all-targets`: Passed (361 tests passed across 20 test targets, 0 failed, 0 ignored)
  - `cargo doc --no-deps`: Passed (code 0, zero warnings)
  - Examples and Python reference: Passed (code 0)
- **Exit Gate Proof**: AST completely covers the documented input subset (program headers, version, includes, sized/scalar register declarations, gate applications, measurements, resets, barriers, global phase directives, parameter expressions, and hierarchical source spans). Deterministic structural serialization and span containment tests pass.

### Phase 19 — QASM register declaration parsing
- **Completion Date**: 2026-11-01
- **Milestone**: Milestone M2 (`M2`)
- **Files Created**: `src/frontend/parser/{mod,registers,declarations}.rs`, `tests/qasm3.rs`, `tests/qasm3/declarations.rs`.
- **Files Modified**: `src/frontend/mod.rs`, `src/frontend/adapter.rs`, `src/lib.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m02.md`](./reports/milestone-m02.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo test --all-targets`: Passed (375 tests passed across 21 test targets, 0 failed, 0 ignored)
  - `cargo doc --no-deps`: Passed (code 0, zero warnings)
  - `cargo run --example bell` and `cargo run --example qasm`: Passed (code 0)
  - Python `openqasm3` reference parser: Passed (code 0)
- **Exit Gate Proof**: Register declaration syntax parsing (`OPENQASM 3.0;`, `include`, sized/scalar `qubit` and `bit` declarations) and semantic validation (symbol table, duplicate detection across namespaces, zero/invalid sizes, undeclared registers, $[0, n)$ bounds validation, and declaration order preservation) fully tested and passed.

### Phase 20 — Standard gate statement parsing
- **Completion Date**: 2026-11-02
- **Milestone**: Milestone M2 (`M2`)
- **Files Created**: `src/frontend/parser/{gates,operands}.rs`, `tests/qasm3/gates.rs`.
- **Files Modified**: `src/frontend/parser/mod.rs`, `src/frontend/adapter.rs`, `src/frontend/mod.rs`, `src/lib.rs`, `tests/qasm3.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m02.md`](./reports/milestone-m02.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo test --all-targets`: Passed (389 tests passed across 21 test targets, 0 failed, 0 ignored)
  - `cargo build`: Passed (code 0)
  - `cargo doc --no-deps`: Passed (code 0, zero warnings)
  - `cargo run --example bell` and `cargo run --example qasm`: Passed (code 0)
  - Python `openqasm3` reference parser: Passed (code 0)
- **Exit Gate Proof**: Parsing of all supported standard MVP gates (`x`, `y`, `z`, `h`, `s`, `sdg`, `t`, `tdg`, `rx`, `ry`, `rz`, `cx`, `cz`, `swap`), case-sensitive validation, parameter-first syntax, parameter expression AST preservation, operand ordering preservation ($CX$ control/target and $SWAP$/$CZ$ sequences), register bounds checks, and source-located diagnostics pass with zero errors and zero warnings.

### Phase 21 — Parameter expression parser
- **Completion Date**: 2026-11-02
- **Milestone**: Milestone M2 (`M2`)
- **Files Created**: `src/frontend/parser/expressions.rs`, `tests/qasm3/expressions.rs`.
- **Files Modified**: `src/frontend/parser/mod.rs`, `src/frontend/parser/gates.rs`, `src/frontend/adapter.rs`, `src/frontend/mod.rs`, `src/lib.rs`, `tests/qasm3.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m02.md`](./reports/milestone-m02.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo test --all-targets`: Passed (408 tests passed across 21 test targets, 0 failed, 0 ignored)
  - `cargo build`: Passed (code 0)
  - `cargo doc --no-deps`: Passed (code 0, zero warnings)
  - `cargo run --example bell` and `cargo run --example qasm`: Passed (code 0)
  - Python `openqasm3` reference parser: Passed (code 0)
- **Exit Gate Proof**: Parameter expressions parse correctly with Pratt precedence and left associativity, preserve exact AST structure and source spans without lossy eager conversion, round-trip cleanly, reject literal division by zero with `E0030`, reject post-binding division by zero with `E0030`, and reject unbound symbols at evaluation time with `E0031` rather than silently defaulting to zero.

### Phase 22 — Measurement, reset and barrier parser
- **Completion Date**: 2026-11-02
- **Milestone**: Milestone M2 (`M2`)
- **Files Created**: `src/frontend/parser/{measurement,reset,barrier}.rs`, `tests/qasm3/non_unitary.rs`.
- **Files Modified**: `src/frontend/parser/registers.rs`, `src/frontend/parser/operands.rs`, `src/frontend/parser/mod.rs`, `src/frontend/adapter.rs`, `src/frontend/mod.rs`, `src/lib.rs`, `tests/qasm3.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m02.md`](./reports/milestone-m02.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo test --all-targets`: Passed (419 tests passed across 21 test targets, 0 failed, 0 ignored)
  - `cargo build`: Passed (code 0)
  - `cargo doc --no-deps`: Passed (code 0, zero warnings)
  - `cargo run --example bell` and `cargo run --example qasm`: Passed (code 0)
  - Python `openqasm3` reference parser: Passed (code 0)
- **Exit Gate Proof**: Measurement statement parsing (single-bit and whole-register in both assignment and arrow forms), active reset statement parsing, global and selective barrier synchronization parsing, quantum source and classical target type validation, bounds checks, register size matching (`E0025`), non-unitary classification, and statement ordering pass all automated tests with zero warnings and zero errors.

### Phase 23 — Semantic analysis and diagnostics
- **Completion Date**: 2026-11-02
- **Milestone**: Milestone M2 (`M2`)
- **Files Created**: `src/diagnostics/qasm.rs`, `src/frontend/semantic/{mod,symbols,checks}.rs`, `tests/qasm3/semantic.rs`.
- **Files Modified**: `src/diagnostics/mod.rs`, `src/frontend/adapter.rs`, `src/frontend/mod.rs`, `src/lib.rs`, `tests/qasm3.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m02.md`](./reports/milestone-m02.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets --all-features -- -D warnings`: Passed (code 0)
  - `cargo test --all`: Passed (463 tests passed across 21 test targets, 0 failed, 0 ignored)
  - `cargo build --all-targets`: Passed (code 0)
  - `cargo doc --no-deps`: Passed (code 0, zero warnings)
  - `cargo run --example bell` and `cargo run --example qasm`: Passed (code 0)
  - Python `openqasm3` reference parser: Passed (code 0)
- **Exit Gate Proof**: Semantic negative corpus and positive validation suite (43 semantic tests, 102 total qasm3 tests) pass cleanly with zero warnings and zero errors. The semantic analyzer rejects undeclared registers (`E0012`), out-of-bounds indices (`E0014`), parameter and qubit arity mismatches (`E0021`, `E0022`), invalid measurement destinations/sources (`E0013`), whole-register size mismatches (`E0025`), unresolved parameters (`E0031`), division by zero (`E0030`), non-finite parameters (`E0032`), parameter domain violations (`E0024`), duplicate qubit operands in multi-qubit gates (`E0023`), and invalid reset/barrier operands (`E0013`), attaching stable diagnostic codes and exact source spans.

### Phase 24 — Unsupported syntax detection
- **Completion Date**: 2026-11-02
- **Milestone**: Milestone M2 (`M2`)
- **Files Created**: `src/frontend/unsupported.rs`, `tests/qasm3/unsupported/{mod,conditionals,loops,subroutines,gate_defs,calibrations,types,gates,recovery}.rs`, `docs/qasm-supported-subset.md`.
- **Files Modified**: `src/frontend/{token,lexer,adapter,mod}.rs`, `src/frontend/parser/gates.rs`, `src/frontend/semantic/checks.rs`, `src/diagnostics/qasm.rs`, `src/diagnostics/mod.rs`, `src/lib.rs`, `tests/qasm3.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m02.md`](./reports/milestone-m02.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets --all-features -- -D warnings`: Passed (code 0)
  - `cargo test --all`: Passed (514 tests passed across 21 test targets, 0 failed, 0 ignored)
  - `cargo build --all-targets`: Passed (code 0)
  - `cargo doc --no-deps`: Passed (code 0, zero warnings)
  - `cargo run --example bell` and `cargo run --example qasm`: Passed (code 0)
  - Python `openqasm3` reference parser: Passed (code 0)
- **Exit Gate Proof**: Unsupported-feature conformance tests pass cleanly (`130/130` in `tests/qasm3.rs`, `514/514` workspace total). Unsupported constructs (conditionals, loops, subroutines, gate definitions, calibrations, unsupported types, modifiers, timing delays, legacy keywords, three-qubit gates, and un-decomposed standard gates) produce deterministic, source-located diagnostics (`E0002`–`E0005`), recover cleanly via `AstStatement::Unsupported` without silent statement omission, and fail closed before lowering.

### Phase 25 — AST-to-QccIR lowering
- **Completion Date**: 2026-11-02
- **Milestone**: Milestone M2 (`M2`)
- **Files Created**: `src/frontend/lowering/{mod,registers,operations}.rs`, `tests/qasm3/lowering.rs`.
- **Files Modified**: `src/diagnostics/qasm.rs`, `src/frontend/adapter.rs`, `src/frontend/mod.rs`, `src/lib.rs`, `tests/qasm3.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m02.md`](./reports/milestone-m02.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets --all-features -- -D warnings`: Passed (code 0)
  - `cargo test --all`: Passed (537 tests passed across 21 test targets, 0 failed, 0 ignored)
  - `cargo build --all-targets`: Passed (code 0)
  - `cargo doc --no-deps`: Passed (code 0, zero warnings)
  - `cargo run --example bell` and `cargo run --example qasm`: Passed (code 0)
  - Python `openqasm3` reference parser: Passed (code 0)
- **Exit Gate Proof**: Semantic equivalence between supported OpenQASM-lowered circuits and equivalent Rust builder-created circuits verified via UnitaryEquivalenceChecker (max error < 1e-10) for Bell states, parameterized rotations, bound symbolic expressions, and global phase accumulation. Register allocation, typed QubitId/ClassicalBitId mapping, CX operand ordering (control=0, target=1), single-bit and whole-register measurement, active reset, synchronization barriers, and graph invariants validated cleanly across 23 lowering integration and exit-gate validation tests (153 total in `tests/qasm3.rs`, 537 total workspace tests). Non-unitary measurement and reset operations are rigorously excluded from unitary equivalence checking, while structural, topological (wire dependencies), and behavioral sampling equivalence are proven against builder circuits.

### Phase 26 — QASM import/export round-trip
- **Completion Date**: 2026-11-02
- **Milestone**: Milestone M2 (`M2`)
- **Files Created**: `tests/fixtures/qasm3/{bell,rotations,non_unitary,multi_register,global_phase,teleportation}.qasm`, `tests/qasm3/roundtrip.rs`, `docs/qasm3_support.md`.
- **Files Modified**: `tests/qasm3.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m02.md`](./reports/milestone-m02.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets --all-features -- -D warnings`: Passed (code 0)
  - `cargo test --all`: Passed (553 tests passed across all 21 test targets, 0 failed, 0 ignored)
  - `cargo build --all-targets`: Passed (code 0)
  - `cargo doc --no-deps`: Passed (code 0, zero warnings)
  - `cargo run --example bell` and `cargo run --example qasm`: Passed (code 0)
  - Python `openqasm3` reference parser (pinned v1.0.1): Passed (code 0 on all fixtures and emitted programs)
- **Exit Gate Proof**: Independent parse and semantic round-trip suite passes cleanly (16 round-trip tests, 169 total in `tests/qasm3.rs`, 553 total workspace tests). Emitted QASM text validates against independent reference parser `openqasm3` v1.0.1. Re-imported circuits match original circuits structurally, topologically, and behaviorally (unitary equivalence for pure-unitary circuits, identical seeded sampling for measurement circuits). Double round-trip re-emission is strictly idempotent ($S_1 == S_2$), and formatting insensitivity (whitespace, comments, multi-line expressions, arrow vs assignment syntax) is verified. Unitary and non-unitary randomized property tests, runtime symbol binding round trips, and automated reference parser checks all pass with zero warnings and zero errors.

### Phase 27 — QASM fuzzing, conformance and frontend CLI
- **Completion Date**: 2026-11-02
- **Milestone**: Milestone M2 (`M2`) — **Milestone Complete**
- **Files Created**: `fuzz/Cargo.toml`, `fuzz/fuzz_targets/{fuzz_lexer,fuzz_parser}.rs`, `fuzz/corpus/{lexer,parser}/*`, `src/cli/{mod,compile,inspect}.rs`, `tests/cli.rs`, `tests/qasm3/fuzz_regression.rs`, `tests/qasm3/conformance/{mod,fixtures/*}`, `docs/qasm-conformance.md`, `docs/qasm-fuzzing.md`, `docs/cli-reference.md`.
- **Files Modified**: `Cargo.toml`, `src/diagnostics/qasm.rs`, `src/frontend/lowering/registers.rs`, `src/frontend/parser/{declarations,expressions,gates,operands}.rs`, `src/lib.rs`, `src/main.rs`, `tests/qasm3.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m02.md`](./reports/milestone-m02.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets --all-features -- -D warnings`: Passed (code 0)
  - `cargo test --all`: Passed (615 tests passed across all 24 test targets, 0 failed, 0 ignored)
  - `cargo build --all-targets`: Passed (code 0)
  - `cargo run --bin fuzz_lexer -- --smoke`: Passed (code 0, 1000 iterations + 14 synthetic edge cases)
  - `cargo run --bin fuzz_parser -- --smoke`: Passed (code 0, 1000 iterations + 19 synthetic edge cases)
  - `cargo run --bin fuzz_lexer -- fuzz/corpus/lexer/` and `cargo run --bin fuzz_parser -- fuzz/corpus/parser/`: Passed (code 0)
  - `cargo run --bin qcc -- --help`: Passed (code 0)
  - `cargo run --example bell` and `cargo run --example qasm`: Passed (code 0)
  - `cargo doc --no-deps`: Passed (code 0, zero warnings)
  - Python `openqasm3` reference parser (pinned v1.0.1): Passed (code 0 on all 7 supported fixtures)
- **Exit Gate Proof**: Complete frontend conformance suite (34 automated tests covering 7 supported fixtures, 13 unsupported fail-closed constructs including gate `p` requiring decomposition, and 13 syntax/semantic error fixtures), fuzz targets and regression corpus (6 tests + standalone binaries with recursion and operand limits), and CLI integration suite (20 tests covering `qcc compile` and `qcc inspect`, format flags, parameter bindings, stdin, rendered diagnostics, and stable exit codes 0/1/2/3) all pass cleanly (615 total workspace tests across all 24 test targets, +62 net new tests from Phase 26 baseline). Diagnostic code immutability (E0010–E0016, E0020–E0025) validated with `test_diagnostic_code_stability_constants`. Milestone M2 (Phases 12–27) is fully completed.

### Phase 28 — Identity-gate elimination
- **Completion Date**: 2026-11-02
- **Milestone**: Milestone M3 (`M3`)
- **Files Created**: `src/optimizer/passes/identity.rs`, `tests/optimizer/identity.rs`.
- **Files Modified**: `src/optimizer/passes/mod.rs`, `src/optimizer/mod.rs`, `src/lib.rs`, `tests/optimizer.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m03.md`](./reports/milestone-m03.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo test --all`: Passed (650 tests passed across all 25 test targets, 0 failed, 0 ignored)
  - `cargo build --all-targets`: Passed (code 0)
  - `cargo doc --no-deps`: Passed (code 0)
  - `cargo run --example bell` and `cargo run --example qasm`: Passed (code 0)
  - Python `openqasm3` reference parser: Passed (code 0)
- **Exit Gate Proof**: Identity-elimination pass satisfies all equivalence and DAG invariant tests (35 tests in `tests/optimizer.rs`, 650 total workspace tests). Explicit identities (`id`, `i`), continuous rotations zero modulo $4\pi$ (exact zero), and rotations $2\pi$ modulo $4\pi$ (with $+\pi$ scalar global-phase tracking) are eliminated while preserving circuit unitary equivalence up to one common global phase. Non-unitary boundaries (measure, reset, barrier, classical computation) and unresolved symbolic expressions are strictly preserved.

### Phase 29 — Inverse-gate cancellation
- **Completion Date**: 2026-11-02
- **Milestone**: Milestone M3 (`M3`)
- **Files Created**: `src/optimizer/passes/cancellation.rs`, `tests/optimizer/cancellation.rs`.
- **Files Modified**: `src/optimizer/passes/mod.rs`, `src/lib.rs`, `tests/optimizer.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m03.md`](./reports/milestone-m03.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo test --all`: Passed (689 tests passed across all 26 test targets, 0 failed, 0 ignored)
  - `cargo build --all-targets`: Passed (code 0)
  - `cargo doc --no-deps`: Passed (code 0)
  - `cargo run --example bell` and `cargo run --example qasm`: Passed (code 0)
  - Python `openqasm3` reference parser: Passed (code 0)
- **Exit Gate Proof**: Inverse-gate cancellation pass strictly preserves circuit semantics and DAG invariants (74 tests in `tests/optimizer.rs`, 689 total workspace tests). Single-qubit discrete self-inverses (H, X, Y, Z), discrete adjoint pairs (S-Sdg, T-Tdg), two-qubit self-inverses (CX-CX, CZ-CZ, SWAP-SWAP), and continuous rotation pairs ($0 \pmod{4\pi}$) cancel cleanly. Strict exact ordered operand contract enforced at pass boundary (`CZ(0,1)`/`CZ(1,0)` and `SWAP(0,1)`/`SWAP(1,0)` rejected as candidate pairs). Intervening gates on shared wires and non-unitary boundaries (`Measure`, `Reset`, `Barrier`) strictly block cancellation, while commuting disjoint wires cancel safely.

### Phase 30 — Same-axis rotation merging
- **Completion Date**: 2026-11-02
- **Milestone**: Milestone M3 (`M3`)
- **Files Created**: `src/quantum/angle.rs`, `src/optimizer/passes/rotation_merge.rs`, `tests/optimizer/rotation_merge.rs`.
- **Files Modified**: `src/ir/operation.rs`, `src/lib.rs`, `src/optimizer/passes/mod.rs`, `src/quantum/mod.rs`, `tests/optimizer.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m03.md`](./reports/milestone-m03.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo test --all`: Passed (731 tests passed across all 26 test targets [22 active targets], 0 failed, 0 ignored)
  - `cargo build --all-targets`: Passed (code 0)
  - `cargo doc --no-deps`: Passed (code 0)
  - `cargo run --example bell` and `cargo run --example qasm`: Passed (code 0)
  - Python `openqasm3` reference parser (pinned v1.0.1): Passed (code 0)
- **Exit Gate Proof**: Rotation merging passes randomized unitary-equivalence checks across 30 randomized multi-qubit trials and property-based tests (113 tests in `tests/optimizer.rs`, 731 total workspace tests). Adjacent same-axis single-qubit rotations ($R_x, R_y, R_z$) combine angles accurately. Exact $4\pi$ matrix periodicity eliminates exact zero identities ($0$ phase adjustment), and $2\pi$ shifts apply $+\pi$ global phase adjustments. Unresolved symbolic parameters remain unchanged under `PreserveUnresolved`, while algebraic opposites ($p$ and $-p$, including simplified forms) safely cancel to zero. Expressions containing division by zero fail closed. Intervening operations, non-unitary boundaries (`Measure`, `Reset`, `Barrier`), and different rotation axes strictly prevent merging, while operations on unrelated wires commute in the DAG. Stable IDs, provenance, and transactional rollback are fully preserved.

### Phase 31 — Single-qubit Euler decomposition
- **Completion Date**: 2026-11-03
- **Milestone**: Milestone M3 (`M3`)
- **Files Created**: `src/decomposition/mod.rs`, `src/decomposition/euler.rs`, `tests/euler.rs`.
- **Files Modified**: `src/quantum/gate_matrix.rs`, `src/lib.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m03.md`](./reports/milestone-m03.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo test --all`: Passed (756 tests passed across all 27 test targets [23 active targets], 0 failed, 0 ignored)
  - `cargo build --all-targets`: Passed (code 0)
  - `cargo doc --no-deps`: Passed (code 0)
  - `cargo run --example bell` and `cargo run --example qasm`: Passed (code 0)
  - Python `openqasm3` reference parser (pinned v1.0.1): Passed (code 0)
- **Exit Gate Proof**: Matrix reconstruction and phase tests pass over randomized cases (25 tests in `tests/euler.rs`, 756 total workspace tests). Arbitrary $2 \times 2$ unitary matrices factor cleanly into $SU(2)$ rotation sequences and scalar global phase factors. Canonical $Z\text{-}Y\text{-}Z$ and $Z\text{-}X\text{-}Z$ bases strictly observe column-vector and left-multiplication conventions. Polar angle $\theta$ is extracted stably in $[0, \pi]$, and gimbal-lock configurations ($\theta = 0$ and $\theta = \pi$) resolve deterministically without numerical instability. Double-cover spinor alignment correctly tracks $2\pi$ phase adjustments, ensuring reconstructed matrices $U_{\text{rec}} = e^{i\alpha} V$ match the original within machine precision ($\le 10^{-10}$). Verified against 100 Haar-distributed random unitaries, proptest property suites, canonical quantum gates, and Phase 10 unitary equivalence checking.

### Phase 32 — One-qubit gate fusion
- **Completion Date**: 2026-11-03
- **Milestone**: Milestone M3 (`M3`)
- **Files Created**: `src/optimizer/passes/one_qubit_fusion.rs`, `tests/optimizer/fusion.rs`.
- **Files Modified**: `src/ir/rewrite/replace.rs`, `src/ir/rewrite/mod.rs`, `src/optimizer/passes/mod.rs`, `src/lib.rs`, `tests/optimizer.rs`, `tests/ir_rewrites.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m03.md`](./reports/milestone-m03.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo test --all`: Passed (796 tests passed across all 27 test targets [23 active targets], 0 failed, 0 ignored)
  - `cargo build --all-targets`: Passed (code 0)
  - `cargo doc --no-deps`: Passed (code 0)
  - `cargo run --example bell` and `cargo run --example qasm`: Passed (code 0)
  - Python `openqasm3` reference parser (pinned v1.0.1): Passed (code 0)
- **Exit Gate Proof**: Random fused blocks pass common-phase equivalence (34 tests in `tests/optimizer/fusion.rs`, 6 tests in `tests/ir_rewrites.rs`, 796 total workspace tests). Single-qubit sequences on each wire are fused in left-multiplication order ($M = U_k \dots U_1$), decomposed into canonical Euler rotations via Phase 31 (`decompose_euler`), and resynthesized with exact scalar global phase preservation. Non-unitary boundaries (`Measure`, `Reset`, `Barrier`, `Classical`), multi-qubit gates ($CX, CZ, SWAP$), and unresolvable symbolic parameters strictly terminate fusion windows. Disjoint wire operations fuse independently. 50 randomized fused blocks of lengths 2 to 8 verified against Phase 10 unitary equivalence checker with common global phase, passing with machine-precision residuals ($\le 10^{-14}$).

### Phase 33 — Commutation analysis rules
- **Completion Date**: 2026-11-03
- **Milestone**: Milestone M3 (`M3`)
- **Files Created**: `src/commutation/mod.rs`, `src/commutation/pauli.rs`, `src/commutation/cx.rs`, `tests/optimizer/commutation.rs`.
- **Files Modified**: `src/lib.rs`, `tests/optimizer.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m03.md`](./reports/milestone-m03.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo test --all`: Passed (838 tests passed across all 27 test targets [23 active targets], 0 failed, 0 ignored)
  - `cargo build --all-targets`: Passed (code 0)
  - `cargo doc --no-deps`: Passed (code 0)
  - `cargo run --example bell` and `cargo run --example qasm`: Passed (code 0)
  - Python `openqasm3` reference parser (pinned v1.0.1): Passed (code 0)
- **Exit Gate Proof**: All commutation rules pass pairwise matrix tests (34 tests in `tests/optimizer/commutation.rs`, 8 unit tests in `src/lib.rs`, 838 total workspace tests). Established mathematically verified commutation analysis registry with explicit semantic preconditions across 12 verified rules. Enforced symmetric two-direction classical hazard checks (RAW, WAR, WAW) ensuring no classical reordering can be approved. Proved pairwise commutation via matrix commutator Frobenius norm ($\|[A, B]\|_F < 10^{-12}$) for disjoint wires, Z-axis operations on CX control ($Z, S, S^\dagger, T, T^\dagger, R_z$), X-axis operations on CX target ($X, R_x$), symmetric CZ with Z-axis, CX shared-control, CX shared-target, and CX-CZ control overlap pairs. Pauli algebra verifies commuting and anticommuting pairs ($\{X, Y\} = 0$ never classified as commuting). Non-commuting pairs ($X$ on control, $Z$ on target, reversed $CX(0, 1)$ vs $CX(1, 0)$) and non-unitary operations (`Measure`, `Reset`, `Barrier`, `Classical`) strictly rejected. Verified against Phase 10 unitary equivalence checker and basis state permutations.

### Phase 34 — DAG-aware commutation rewriting
- **Completion Date**: 2026-11-03
- **Milestone**: Milestone M3 (`M3`)
- **Files Created**: `src/ir/rewrite/swap.rs`, `src/optimizer/passes/commutation_reorder.rs`, `tests/optimizer/commutation_reorder.rs`.
- **Files Modified**: `src/ir/rewrite/mod.rs`, `src/optimizer/passes/mod.rs`, `src/lib.rs`, `tests/optimizer.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m03.md`](./reports/milestone-m03.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo test --all`: Passed (879 tests passed across all 27 test targets [23 active targets], 0 failed, 0 ignored)
  - `cargo build --all-targets`: Passed (code 0)
  - `cargo doc --no-deps`: Passed (code 0)
  - `cargo run --example bell` and `cargo run --example qasm`: Passed (code 0)
  - Python `openqasm3` reference parser (pinned v1.0.1): Passed (code 0)
- **Exit Gate Proof**: Pass is deterministic, bounded and equivalence-tested (31 tests in `tests/optimizer/commutation_reorder.rs`, 9 unit tests in `src/lib.rs`, 879 total workspace tests). Bounded reordering pass (`CommutationReorderPass`) evaluates adjacent candidates within `window_size` and reorders commuting operations via transactional swapping (`swap_adjacent_operations`, `reorder_operations`). Operations never cross side-effect boundaries (`Measure`, `Reset`, `Barrier`, `Classical`) or classical hazard boundaries (RAW, WAR, WAW). Bounded-window discovery strictly enforces intervening dependency checking and cannot skip intervening non-commuting operations. Anti-oscillation history tracking and finite rewrite budgets (`max_rewrites`, `max_iterations`) guarantee termination and strict cycle freedom. Opportunity-driven strategy successfully exposes adjacent cancellation ($R_z/CX$ control in Phase 29, $X/CX$ target, $CX$-$CX$ shared control) and same-axis merging ($R_z/CZ$ in Phase 30). Non-commuting operations ($H$ on $CX$ control or target, $X$ on $CX$ control, $Z$ on $CX$ target, reversed $CX(0, 1)$ vs $CX(1, 0)$) are strictly rejected. All reorderings pass unitary equivalence against Phase 10 checker under a common global phase.

### Phase 35 — Optimizer integration and reports
- **Completion Date**: 2026-11-03
- **Milestone**: Milestone M3 (`M3`)
- **Files Created**: `src/optimizer/config.rs`, `src/optimizer/pipeline.rs`, `src/optimizer/report.rs`, `tests/optimizer/pipeline.rs`.
- **Files Modified**: `src/optimizer/mod.rs`, `src/lib.rs`, `tests/optimizer.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m03.md`](./reports/milestone-m03.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo test --all`: Passed (900 tests passed across all 27 test targets [23 active targets], 0 failed, 0 ignored)
  - `cargo build --all-targets`: Passed (code 0)
  - `cargo doc --no-deps`: Passed (code 0)
  - `cargo run --example bell` and `cargo run --example qasm`: Passed (code 0)
  - Python `openqasm3` reference parser (pinned v1.0.1): Passed (code 0)
- **Exit Gate Proof**: Optimizer pipeline is deterministic, passes equivalence verification, and produces structured pass reports (21 tests in `tests/optimizer/pipeline.rs`, 232 total optimizer integration tests, 900 total workspace tests). Composed canonical optimization pipeline (`OptimizerPipeline`) across optimization levels `O0` through `O3`, integrating identity elimination (Phase 28), inverse cancellation (Phase 29), same-axis rotation merging (Phase 30), single-qubit Euler fusion (Phases 31-32), and DAG-aware commutation reordering (Phases 33-34). Audited and hardened: (1) transactional candidate circuit execution preserving pre-pass circuit state upon graph validation or equivalence failure, (2) per-pass equivalence verification using immediate pre/post circuits with configured tolerances and symbol environment, (3) proper classification of barriers as semantically unitary identity operations eligible for equivalence checking, (4) strict distinction of fixed-point convergence (`Converged`) from iteration-limit exhaustion (`IterationLimitReached`), and (5) exact tracking of accumulated circuit global phase across multiple passes. Full test-mode unitary equivalence verified against Phase 10 checker under a single common global phase.

### Phase 36 — Canonical logical gate catalog
- **Completion Date**: 2026-11-03
- **Milestone**: Milestone M3 (`M3`) — **Milestone M3 Completed**
- **Files Created**: `src/gate_signature.rs`, `src/gate_catalog.rs`, `tests/gate_catalog.rs`.
- **Files Modified**: `src/commutation/cx.rs`, `src/commutation/pauli.rs`, `src/gate_catalog.rs`, `src/ir/operation.rs`, `src/ir/validation.rs`, `src/lib.rs`, `src/optimizer/algebra/inverses.rs`, `src/optimizer/passes/cancellation.rs`, `src/optimizer/passes/commutation_reorder.rs`, `src/optimizer/passes/identity.rs`, `src/optimizer/passes/one_qubit_fusion.rs`, `src/quantum/gate.rs`, `src/quantum/gate_matrix.rs`, `tests/gate_catalog.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m03.md`](./reports/milestone-m03.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo test --all`: Passed (933 tests passed across all 28 test binaries, 0 failed, 0 ignored)
  - `cargo build --all-targets`: Passed (code 0)
  - `cargo doc --no-deps`: Passed (code 0)
  - `cargo run --example bell` and `cargo run --example qasm`: Passed (code 0)
  - Python `openqasm3` reference parser (pinned v1.0.1 via `test_independent_openqasm3_parser_on_qasm_example_artifact` and `test_independent_parser_presence_and_golden_fixtures_conformance`): Passed (code 0)
- **Exit Gate Proof**: Catalog is stable and covered by signature tests (32 tests in `tests/gate_catalog.rs`, 933 total workspace tests across 28 test binaries). Established canonical `GateId` (16 target-independent logical gates: 9 fixed 1Q gates, 4 parameterized 1Q gates, 3 fixed 2Q gates), `GateSignature`, and `GateClassification` (`Logical`, `TargetNative`, `Unknown`), defining quantum arity, parameter count, parameter domains (`Angle4Pi` for $R_x, R_y, R_z$, `Angle2Pi` for $P$, `UnconstrainedReal`), operational category (strictly `OperationCategory::Unitary`), inverse metadata (`SelfInverse`, `Paired`, `ParameterNegation`), operand roles, and symmetry. Strictly separates target-independent logical gates from hardware-native instruction sets: vendor operations (`sx`, `sy`, `ecr`, `iswap`, `rzz`, `fsim`) return `None` from `GateCatalog::lookup` and classify as `TargetNative`, while unknown names strictly classify as `Unknown`. Proved internal catalog aliases (`cnot`, `i`, `phase`, `u1`, `sdag`) do not silently expand the accepted OpenQASM subset (`cnot`/`i`/`phase`/`sdag` reject with `E0020`, `u1`/`p` reject with `E0004`). Unitary matrix cross-checks ($U^\dagger U = I$ within $10^{-12}$, $U \cdot U_{\text{inv}} = I$), CX asymmetry ($CX(0, 1) \neq CX(1, 0)$), CZ/SWAP symmetry ($SWAP \cdot CZ \cdot SWAP = CZ$), exhaustive 16-gate matrix coverage, case-insensitive alias lookup, property-based tests for arbitrary rotation angles, complete adoption across `ir::validation`, `optimizer::algebra::inverses`, `optimizer::passes::{identity, cancellation, one_qubit_fusion, commutation_reorder}`, and `commutation::{cx, pauli}`, and explicit operation classification (`Operation::category()`, `Operation::semantic_class()`, `Operation::is_unitary()`, `GateCatalog::is_unitary()`) separating unitary gates from non-unitary operations (`Measure`, `Reset`, `Barrier`, `Classical`) are fully verified. Milestone M3 (Verified Logical Optimizer) is now 100% complete (9 / 9 phases).

### Phase 37 — Generic Target data model
- **Completion Date**: 2026-11-04
- **Milestone**: Milestone M4 (`M4`) — Initial Phase of M4
- **Files Created**: `src/target/mod.rs`, `src/target/model.rs`, `src/target/operation.rs`, `src/target/connectivity.rs`, `src/target/calibration.rs`, `src/target/error.rs`, `tests/target.rs`.
- **Files Modified**: `src/errors.rs`, `src/lib.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m04.md`](./reports/milestone-m04.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo test --all`: Passed (959 tests passed across all 29 test binaries, 0 failed, 0 ignored)
  - `cargo build --all-targets`: Passed (code 0)
  - `cargo doc --no-deps`: Passed (code 0)
  - `cargo run --example bell` and `cargo run --example qasm`: Passed (code 0)
  - Python `openqasm3` reference parser (pinned v1.0.1 via `test_independent_openqasm3_parser_on_qasm_example_artifact` and `test_independent_parser_presence_and_golden_fixtures_conformance`): Passed (code 0)
- **Exit Gate Proof**: Synthetic target fixtures validate correctly (26 tests in `tests/target.rs`, 959 total workspace tests across 29 test binaries). Established generic hardware `Target`, `PhysicalQubitId`, `TargetOpId`, `TargetOperationDescriptor`, operation-specific `OperationConnectivity` (directed vs undirected coupling, physical operand tuple validation), `CouplingGraph` topology algorithms, and `TargetCalibration` with full `Provenance` tracking (`source`, `timestamp`, `method`) adhering strictly to the Explicit Unknown Principle (missing timing/calibration modeled as `None`, never zero). Verified synthetic targets for directed CX, undirected CZ, native ECR, and mixed multi-family architectures; validated error rejection on zero qubits, out-of-bounds qubits, self-loop edges, arity mismatches, and invalid metric bounds; confirmed deterministic JSON serialization and validating deserialization; and proved complete decoupling from compiler-core logical `GateId` definitions.

### Phase 38 — Target capability queries and cost models
- **Completion Date**: 2026-11-04
- **Milestone**: Milestone M4 (`M4`)
- **Files Created**: `src/target/metrics.rs`, `src/target/query.rs`, `src/target/cost.rs`, `tests/target_capabilities.rs`, `tests/target_cost.rs`.
- **Files Modified**: `src/target/mod.rs`, `src/lib.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m04.md`](./reports/milestone-m04.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo test --all`: Passed (977 tests passed across all 31 test binaries, 0 failed, 0 ignored)
  - `cargo build --all-targets`: Passed (code 0)
  - `cargo doc --no-deps`: Passed (code 0)
  - `cargo run --example bell` and `cargo run --example qasm`: Passed (code 0)
  - Python `openqasm3` reference parser (pinned v1.0.1 via `test_independent_openqasm3_parser_on_qasm_example_artifact` and `test_independent_parser_presence_and_golden_fixtures_conformance`): Passed (code 0)
- **Exit Gate Proof**: Capability and cost queries pass fixtures with partial metadata (18 new tests: 9 in `tests/target_capabilities.rs`, 9 in `tests/target_cost.rs`, 977 total workspace tests across 31 test binaries). Established `MetricKind` (`Measured`, `Estimated`), `MetricValue<T>` (`Measured`, `Estimated`, `Absent`), `DurationCost` (`Exact`, `Incomplete`, `Unknown`), `ErrorCost` (`Exact`, `Incomplete`, `Unknown`), `LegalityError` enum, `TargetQuery` trait and inherent methods, `OperationCost`, `CircuitCost`, `CostWeights`, and `CostModel`. Strictly preserves the Explicit Unknown Principle: uncalibrated metrics remain `Absent`, never defaulted to zero. Fully calibrated operations yield exact critical path duration and error bounds; fixtures with partial calibration yield `DurationCost::Incomplete` with the exact count of uncalibrated operations and accumulated lower-bound duration; and completely absent calibrations yield `DurationCost::Unknown`. Validates native operation support, canonical `GateId` bridging with alias resolution, parameter count/finiteness/periodic domain checking, asymmetric directed coupling enforcement, duplicate operand detection, concurrent execution across disjoint wires, DAG critical path tracking with wire and barrier dependencies, and bitwise-deterministic multi-objective weighted scoring.

### Phase 39 — Fixed decomposition template library
- **Completion Date**: 2026-11-04
- **Milestone**: Milestone M4 (`M4`)
- **Files Created**: `src/synthesis/mod.rs`, `src/synthesis/templates/mod.rs`, `src/synthesis/templates/matrix.rs`, `src/synthesis/templates/swap.rs`, `src/synthesis/templates/cx_cz.rs`, `src/synthesis/templates/toffoli.rs`, `src/synthesis/templates/registry.rs`, `tests/synthesis.rs`, `tests/synthesis/templates/swap.rs`, `tests/synthesis/templates/cx_cz.rs`, `tests/synthesis/templates/toffoli.rs`, `tests/synthesis/templates/registry.rs`.
- **Files Modified**: `src/quantum/gate_matrix.rs`, `src/lib.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m04.md`](./reports/milestone-m04.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo test --all`: Passed (1010 tests passed across all 32 test binaries, 0 failed, 0 ignored)
  - `cargo build --all-targets`: Passed (code 0)
  - `cargo doc --no-deps`: Passed (code 0)
  - `cargo run --example bell` and `cargo run --example qasm`: Passed (code 0)
  - Python `openqasm3` reference parser (pinned v1.0.1 via `test_independent_openqasm3_parser_on_qasm_example_artifact` and `test_independent_parser_presence_and_golden_fixtures_conformance`): Passed (code 0)
- **Exit Gate Proof**: Template library passes full local matrix comparison; decompositions produce verified-equivalent subcircuits (33 new integration tests in `tests/synthesis.rs`, 8 unit tests in `src/synthesis/templates/`, 1010 total workspace tests across 32 test binaries). Established `DecompositionTemplate` trait, `TemplateId`, `Precondition` constraints (`DistinctOperands`, `QuantumArity`, `NoParameters`), `TemplateError` structured diagnostics, `Matrix8x8` complex matrix representation with independent single-qubit and CX embeddings and exact reference Toffoli matrix construction, and `TemplateRegistry` with strictly verified admission. Implemented exact discrete decompositions: (1) 2Q $\text{SWAP}(a, b) = CX(a, b); CX(b, a); CX(a, b)$, (2) 2Q basis transformations $CX \to CZ$ and $CZ \to CX$ via Hadamard conjugation on the target qubit, and (3) canonical 15-gate Nielsen & Chuang exact Toffoli ($CCX$) decomposition (6 $CX$, 2 $H$, 4 $T$, 3 $T^\dagger$) guaranteeing strictly zero relative phase across all basis states ($\Delta \phi = 0$). All templates verified against independent matrix models with discrepancies $< 10^{-15}$. Centralized transactional graph replacements (`replace_sequence` / `CircuitTransaction`) validated on QccIR circuits preserving dependency DAG convexity, cycle-freedom, and wire hazards. Full circuit-level unitary equivalence verified via Phase 10 checker.

### Phase 40 — Native single-qubit synthesis
- **Completion Date**: 2026-11-04
- **Milestone**: Milestone M4 (`M4`)
- **Files Created**: `src/target/synthesis_basis.rs`, `src/synthesis/single_qubit.rs`, `tests/synthesis/single_qubit.rs`.
- **Files Modified**: `src/quantum/gate_matrix.rs`, `src/simulator/operation_dispatch.rs`, `src/target/model.rs`, `src/target/mod.rs`, `src/synthesis/mod.rs`, `src/lib.rs`, `tests/synthesis.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m04.md`](./reports/milestone-m04.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo test --all`: Passed (1022 tests passed across all 32 test binaries, 0 failed, 0 ignored)
  - `cargo build --all-targets`: Passed (code 0)
  - `cargo doc --no-deps`: Passed (code 0)
  - `cargo run --example bell` and `cargo run --example qasm`: Passed (code 0)
  - Python `openqasm3` reference parser (pinned v1.0.1 via `test_independent_openqasm3_parser_on_qasm_example_artifact` and `test_independent_parser_presence_and_golden_fixtures_conformance`): Passed (code 0)
- **Exit Gate Proof**: Random unitary synthesis tests and target legality checks pass (12 new integration tests in `tests/synthesis/single_qubit.rs`, 1022 total workspace tests across 32 test binaries). Defined `SingleQubitBasis` (`Zyz`, `Zxz`, `RzSx`, `U3`), target basis capability queries (`supported_single_qubit_bases`, `preferred_single_qubit_basis`), `SingleQubitSynthesis` trait and `SingleQubitSynthesizer`. Implemented generic $Z\text{-}Y\text{-}Z$, $Z\text{-}X\text{-}Z$, $RZ\text{-}SX$, and $U3$ synthesis routines with exact global phase preservation ($U = e^{i\alpha} \prod U_k$), continuous angle normalization into $[0, 2\pi)$ with modulo $4\pi$ spinor sign tracking ($e^{i\pi} = -1$), and deterministic Euler gimbal-lock singularity resolution. All emitted operations verified via `target.check_operation_legality`. Haar-random unitary synthesis verified within $10^{-12}$ across all supported target bases, and end-to-end circuit lowering verified with statevector simulation and Phase 10 equivalence checker.

### Phase 41 — Basis translation engine
- **Completion Date**: 2026-11-04
- **Milestone**: Milestone M4 (`M4`)
- **Files Created**: `src/translation/mod.rs`, `src/translation/rules.rs`, `src/translation/engine.rs`, `src/translation/pass.rs`, `tests/translation.rs`, `tests/translation/engine.rs`.
- **Files Modified**: `src/lib.rs`, `src/simulator/kernels/controlled.rs`, `src/simulator/kernels/mod.rs`, `src/simulator/operation_dispatch.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m04.md`](./reports/milestone-m04.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo test --all`: Passed (1,039 tests passed across all 33 test binaries, 0 failed, 0 ignored)
  - `cargo build --all-targets`: Passed (code 0)
  - `cargo doc --no-deps`: Passed (code 0)
  - `cargo run --example bell` and `cargo run --example qasm`: Passed (code 0)
  - Python `openqasm3` reference parser (pinned v1.0.1 via `test_independent_openqasm3_parser_on_qasm_example_artifact` and `test_independent_parser_presence_and_golden_fixtures_conformance`): Passed (code 0)
- **Exit Gate Proof**: Translated circuits pass local unitary equivalence verification and target operation checks (17 new integration tests in `tests/translation/engine.rs`, 1,039 total workspace tests across 33 test binaries). Implemented `TranslationRule` trait, `TranslationRuleRegistry`, `BasisTranslationEngine`, `BasisTranslationPass`, and built-in rules for SWAP, CX, CZ, Toffoli, single-qubit Euler synthesis, and symbolic parameter preservation. Unsupported operations recursively decomposed with cycle protection and recursion bounds, candidate sequences selected via `CostModel`, and local matrix equivalence verified prior to candidate acceptance. Emitted operations verified against target constraints.

### Phase 42 — Two-qubit direction correction
- **Completion Date**: 2026-11-04
- **Milestone**: Milestone M4 (`M4`)
- **Files Created**: `src/target/direction.rs`, `src/translation/direction.rs`, `tests/translation/direction.rs`.
- **Files Modified**: `src/lib.rs`, `src/target/mod.rs`, `src/translation/mod.rs`, `src/translation/rules.rs`, `src/simulator/kernels/controlled.rs`, `tests/translation.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m04.md`](./reports/milestone-m04.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo test --all`: Passed (1,050 tests passed across all 33 test binaries, 0 failed, 0 ignored)
  - `cargo build --all-targets`: Passed (code 0)
  - `cargo doc --no-deps`: Passed (code 0)
  - `cargo run --example bell` and `cargo run --example qasm`: Passed (code 0)
  - Python `openqasm3` reference parser (pinned v1.0.1 via `test_independent_openqasm3_parser_on_qasm_example_artifact` and `test_independent_parser_presence_and_golden_fixtures_conformance`): Passed (code 0)
- **Exit Gate Proof**: Direction correction tests pass for both orientations. Every direction-sensitive operation is either corrected into a legal target orientation or explicitly rejected before routing/export (11 new integration tests in `tests/translation/direction.rs`, 26 total translation tests, 1,050 total workspace tests across 33 test binaries). Implemented `DirectionStatus` enum (`Legal`, `NeedsReversal`, `NoCoupling`, `UnsupportedOperation`, `ArityMismatch`), `DirectionError` enum, and target direction queries (`Target::check_direction`, `is_operation_directed`, `is_direction_sensitive`). Defined `CxDirectionCorrectionRule` executing canonical verified Hadamard-conjugated reversal ($(H \otimes H) CX_{1,0} (H \otimes H) = CX_{0,1}$), `CzDirectionCommutationRule` commuting symmetric $CZ$ operands on directed targets without inserting Hadamards, `TargetDirectionRule` trait, `DirectionCorrectionRegistry`, `TwoQubitDirectionCorrector`, and `TwoQubitDirectionPass`. Unified direction rules into default `TranslationRuleRegistry` for end-to-end basis translation with recursive single-qubit synthesis into native $RZ\text{-}SX$ bases. Strict little-endian matrix equality verified within $10^{-12}$, impossible orientations on disconnected qubits explicitly rejected with `NoViableDirection`, and final target legality verified across all emitted operations.

### Phase 43 — Final target legality validator
- **Completion Date**: 2026-11-04
- **Milestone**: Milestone M4 (`M4`) — **Milestone Complete**
- **Files Created**: `src/diagnostics/target.rs`, `src/target/legality.rs`, `tests/target/legality.rs`, `tests/target_legality.rs`.
- **Files Modified**: `src/diagnostics/mod.rs`, `src/target/mod.rs`, `src/lib.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m04.md`](./reports/milestone-m04.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo test --all`: Passed (1,064 tests passed across all 34 test binaries, 0 failed, 0 ignored)
  - `cargo build --all-targets`: Passed (code 0)
  - `cargo doc --no-deps`: Passed (code 0)
  - `cargo run --example bell` and `cargo run --example qasm`: Passed (code 0)
  - Python `openqasm3` reference parser (pinned v1.0.1 via `test_independent_openqasm3_parser_on_qasm_example_artifact` and `test_independent_parser_presence_and_golden_fixtures_conformance`): Passed (code 0)
- **Exit Gate Proof**: All intentionally illegal target fixtures fail with useful diagnostics, while valid fixtures pass (14 new integration tests in `tests/target_legality.rs`, 1,064 total workspace tests across 34 test binaries). Implemented `TargetDiagnosticCode` enum (`T0001`–`T0008`) and structured diagnostic builder `create_target_diagnostic` with sequence numbers, node IDs, and actionable hints. Implemented independent `TargetLegalityValidator` validating operation identity, quantum arity, parameter count/domain, physical qubit capacity, operand distinctness, and directed coupling topology. Implemented `TargetLegalityPass` (`PassMutation::None`) executing seamlessly inside `PassManager`. Strictly enforced "Explicit Unknown" invariant ensuring missing duration or calibration metadata does not make operations illegal. Demonstrated re-validation capabilities across translation, direction correction, and post-rewrite lowering. All tests pass with zero warnings.

### Phase 44 — Logical/physical layout model
- **Completion Date**: 2026-11-04
- **Milestone**: Milestone M5 (`M5`)
- **Files Created**: `src/routing/mod.rs`, `src/routing/layout_map.rs`, `src/routing/layout.rs`, `tests/routing/layout.rs`, `tests/routing.rs`.
- **Files Modified**: `src/lib.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m05.md`](./reports/milestone-m05.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo test --all`: Passed (1,080 tests passed across all 35 test binaries, 0 failed, 0 ignored)
  - `cargo build --all-targets`: Passed (code 0)
  - `cargo doc --no-deps`: Passed (code 0)
  - `cargo run --example bell` and `cargo run --example qasm`: Passed (code 0)
  - Python `openqasm3` reference parser (pinned v1.0.1 via `test_independent_openqasm3_parser_on_qasm_example_artifact` and `test_independent_parser_presence_and_golden_fixtures_conformance`): Passed (code 0)
- **Exit Gate Proof**: Layout invariants are validated and round-trip correctly. Logical and physical identities are distinct and cannot be accidentally interchanged (9 new integration tests in `tests/routing.rs`, 7 unit tests in `src/routing/`, 1,080 total workspace tests across 35 test binaries). Reused distinct `QubitId` and `PhysicalQubitId` types. Implemented `LayoutMap` (aliased as `Layout`) with deterministic `BTreeMap` storage, forward/reverse bidirectional lookups, injectivity validation, partial mapping support, explicit unused physical qubit tracking (`unused_physical_qubits`, `is_physical_idle` per ADR-0001), and physical SWAP mutation (`swap_physical(p1, p2)`). Implemented `CircuitLayout` encapsulating `initial`, `current`, and `final_layout` states across compiler passes. Implemented deterministic serialization and validating deserialization rejecting corrupted/duplicate mappings fail-closed. All tests pass with zero warnings.

### Phase 45 — Layout-aware equivalence
- **Completion Date**: 2026-11-04
- **Milestone**: Milestone M5 (`M5`)
- **Files Created**: `src/verification/layout_equivalence.rs`, `tests/equivalence/layout.rs`.
- **Files Modified**: `src/verification/unitary.rs`, `src/verification/mod.rs`, `src/lib.rs`, `tests/equivalence.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m05.md`](./reports/milestone-m05.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo test --all`: Passed (1,098 tests passed across all 35 test binaries, 0 failed, 0 ignored)
  - `cargo build --all-targets`: Passed (code 0)
  - `cargo doc --no-deps`: Passed (code 0)
  - `cargo run --example bell` and `cargo run --example qasm`: Passed (code 0)
  - Python `openqasm3` reference parser (pinned v1.0.1 via `test_independent_openqasm3_parser_on_qasm_example_artifact` and `test_independent_parser_presence_and_golden_fixtures_conformance`): Passed (code 0)
- **Exit Gate Proof**: Correctly routed circuits pass layout-aware semantic comparison, incorrect final permutations fail, unused physical qubits satisfy the mandatory $|0\rangle$ ancilla policy, and all router fixtures use layout-aware semantic comparison (16 integration tests in `tests/equivalence/layout.rs`, 2 unit tests in `src/verification/layout_equivalence.rs`, 1,098 total workspace tests across 35 test binaries). Compiler router pass algorithms (`BaselineRouter`, `SabreRouter`, etc.) are scheduled for Phases 47–53 and do not yet exist in the codebase; all existing routing verification fixtures and tests use `LayoutEquivalenceChecker`. Single common global phase is strictly enforced across all input probes via `GlobalPhaseEstimator::estimate_common_phase`, accepting uniform non-trivial global phases (e.g. $\phi = \pi/3$) and rejecting state-dependent relative phase differences ($Z$ vs $I$, $S$ vs $I$) across both basis-probe and randomized-probe modes. Implemented `embed_logical_state` embedding $2^m$ logical statevectors into $2^n$ physical registers respecting little-endian bit positions and zeroing unused ancillae. Implemented `LayoutEquivalenceChecker` and `check_layout_equivalence` verifying full $2^n$-dimensional statevectors against one common scalar global phase. Enforced strict ADR-0001 zero-state check detecting ancilla leakage, uncomputed operations, or residual entanglement with precise diagnostic attribution. All tests pass with zero warnings.

### Phase 46 — Initial placement algorithms
- **Completion Date**: 2026-11-04
- **Milestone**: Milestone M5 (`M5`)
- **Files Created**: `src/routing/placement/{mod,interaction_graph,distance,trivial,degree,weighted,score,strategy}.rs`, `tests/routing/placement.rs`.
- **Files Modified**: `src/routing/mod.rs`, `src/lib.rs`, `src/target/connectivity.rs`, `tests/routing.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m05.md`](./reports/milestone-m05.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo test --all`: Passed (1,117 tests passed across all 35 test binaries, 0 failed, 0 ignored)
  - `cargo build --all-targets`: Passed (code 0)
  - `cargo doc --no-deps`: Passed (code 0)
  - `cargo run --example bell` and `cargo run --example qasm`: Passed (code 0)
  - Python `openqasm3` reference parser (pinned v1.0.1 via `test_independent_openqasm3_parser_on_qasm_example_artifact` and `test_independent_parser_presence_and_golden_fixtures_conformance`): Passed (code 0)
- **Exit Gate Proof**: Placement fixtures yield reproducible, valid mappings or explicitly report impossible capacity (19 integration tests in `tests/routing/placement.rs`, 28 total routing tests in `tests/routing.rs`, 1,117 total workspace tests across 35 test binaries). Implemented `InteractionGraph` extracting two-qubit interaction frequencies, incident degrees, and weighted rankings. Implemented `TopologyDistances` computing all-pairs shortest paths and physical degrees via BFS. Implemented `IdentityPlacer` ($q_i \to p_i$) and `RandomPlacer` (strictly reproducible Fisher-Yates shuffle parameterized by an explicit 64-bit seed). Implemented `DegreePlacer` matching logical interaction hubs to physical topology hubs and adjacent physical neighbors. Implemented `WeightedPlacer` evaluating candidate physical anchor edges for the heaviest logical edge and greedily minimizing weighted distance sums. Implemented `PlacementScore` evaluating weighted/unweighted distance sums, max distance, direct interaction fraction, and disconnected penalties with deterministic ordering. Added `CouplingGraph::ring` and `CouplingGraph::star` topology constructors. Verified across Line, Ring, Grid, Star, and Irregular topologies. Verified complete logical coverage for isolated/single-qubit/measured qubits, capacity rejection across all strategies, and disconnected component penalty handling. Injective mapping and ADR-0001 idle physical ancilla tracking verified. All tests pass with zero warnings.

### Phase 47 — Baseline shortest-path router
- **Completion Date**: 2026-11-04
- **Milestone**: Milestone M5 (`M5`)
- **Files Created**: `src/routing/pathfinding.rs`, `src/routing/swap_insertion.rs`, `src/routing/greedy.rs`, `tests/routing/greedy.rs`.
- **Files Modified**: `src/routing/mod.rs`, `src/lib.rs`, `tests/routing.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m05.md`](./reports/milestone-m05.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo test --all`: Passed (1,139 tests passed across all 35 test binaries, 0 failed, 0 ignored)
  - `cargo doc --no-deps`: Passed (code 0)
  - `cargo run --example bell` and `cargo run --example qasm`: Passed (code 0)
- **Exit Gate Proof**: Baseline router passes topology and layout-aware semantic tests (16 new integration tests in `tests/routing/greedy.rs`, 6 unit tests in `src/routing/pathfinding.rs`, 44 total routing tests in `tests/routing.rs`, 1,139 total workspace tests across 35 test binaries). Implemented `find_shortest_path` executing deterministic BFS on coupling graphs with sorted neighbor expansion and explicit disconnected component detection. Implemented path-based SWAP movement strategies (`SourceToTarget`, `TargetToSource`, `Bidirectional`) with synchronous `CircuitLayout` mutation. Handled native SWAP vs decomposed CX with direction correction. Implemented `BaselineRouter` with deterministic Kahn's DAG traversal scheduling executable nodes, initial layout resolution via placement algorithms, bounded iteration/SWAP limits, target legality validation via `TargetLegalityValidator`, and layout-aware equivalence verification via `LayoutEquivalenceChecker`. Verified across Line, Ring, Grid, Star, Disconnected, and Directed topologies, with ADR-0001 strict ancilla zero-state preservation on partially occupied devices. All tests pass with zero warnings.

### Phase 48 — SWAP insertion and dependency maintenance
- **Completion Date**: 2026-11-04
- **Milestone**: Milestone M5 (`M5`)
- **Files Created**: `src/routing/provenance.rs`, `src/routing/route_state.rs`, `tests/routing/swap_rewrite.rs`.
- **Files Modified**: `src/ir/graph.rs`, `src/ir/circuit.rs`, `src/routing/swap_insertion.rs`, `src/routing/pathfinding.rs`, `src/routing/greedy.rs`, `src/routing/mod.rs`, `src/lib.rs`, `tests/routing.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m05.md`](./reports/milestone-m05.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo test --all`: Passed (1,149 tests passed across all 35 test binaries, 0 failed, 0 ignored)
  - `cargo doc --no-deps`: Passed (code 0)
  - `cargo run --example bell` and `cargo run --example qasm`: Passed (code 0)
- **Exit Gate Proof**: Inserted SWAP nodes update layout and dependencies correctly on both wires (10 new integration tests in `tests/routing/swap_rewrite.rs`, 54 total routing tests in `tests/routing.rs`, 1,149 total workspace tests across 35 test binaries). Implemented `RouteProvenanceTracker` and `RouteProvenanceRecord` tracking forward/reverse provenance mapping for logical operations, routing SWAPs, and direction corrections. Implemented `RouteState` transactional state manager encapsulating physical `Circuit`, `CircuitLayout`, `Target`, and provenance tracker with post-rewrite QccIR validation and layout-aware semantic equivalence verification. Inserted physical SWAPs correctly update both physical wires in the QccIR dependency DAG (Read-After-Write, Write-After-Read, Write-After-Write hazard synchronization) and active layout permutations. Preserved original logical operation IDs across all physical operations. Confirmed fail-closed rejection of non-adjacent physical SWAPs and duplicate operands, and confirmed inconsistent layout updates fail equivalence checks. All tests pass with zero warnings.

### Phase 49 — Routing objectives and metrics
- **Completion Date**: 2026-11-04
- **Milestone**: Milestone M5 (`M5`)
- **Files Created**: `src/routing/metrics.rs`, `src/routing/cost.rs`, `benches/routing_baseline.rs`, `tests/routing/metrics.rs`.
- **Files Modified**: `Cargo.toml`, `src/routing/greedy.rs`, `src/routing/mod.rs`, `src/lib.rs`, `tests/routing.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m05.md`](./reports/milestone-m05.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo test --all`: Passed (1,160 tests passed across all 35 test binaries, 0 failed, 0 ignored)
  - `cargo doc --no-deps`: Passed (code 0)
  - `cargo run --example bell` and `cargo run --example qasm`: Passed (code 0)
  - `cargo bench --bench routing_baseline`: Passed (code 0, 8 benchmark fixtures verified for 100% deterministic reproducibility)
- **Exit Gate Proof**: Baseline benchmark corpus is reproducible and all router results expose comparable metrics and provenance (11 new integration tests in `tests/routing/metrics.rs`, 65 total routing tests in `tests/routing.rs`, 1,160 total workspace tests across 35 test binaries, 8 reproducible benchmark fixtures in `benches/routing_baseline.rs`). Implemented `RoutingMetrics` calculating critical-path DAG depth, critical-path two-qubit depth, total/1Q/2Q/multi-qubit gate counts, logical routing SWAP counts, native entangler counts, direction corrections, gate count histograms, hardware duration under the Explicit Unknown Principle (`DurationCost::Exact`, `Incomplete`, `Unknown`), initial and final layout snapshots, random seed, wall-clock duration, and composite cost. Implemented `RoutingCostWeights` and `RoutingCostModel` providing customizable, multi-objective evaluation with validation against negative weights and optional strict timing requirements. Verified hand-calculated fixtures for depth, entanglers, duration, and costs. Benchmarked on representative topologies (linear, ring, grid, star, parallel layers, idle ancillae, and random-seeded placement) and confirmed strict reproducibility. All tests pass with zero warnings.

### Phase 50 — SABRE front-layer analysis
- **Completion Date**: 2026-11-05
- **Milestone**: Milestone M5 (`M5`)
- **Files Created**: `src/routing/sabre/mod.rs`, `src/routing/sabre/frontier.rs`, `src/routing/sabre/front_layer.rs`, `src/routing/sabre/lookahead.rs`, `tests/routing/sabre_frontier.rs`.
- **Files Modified**: `src/routing/mod.rs`, `src/lib.rs`, `tests/routing.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m05.md`](./reports/milestone-m05.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo test --all`: Passed (1,178 tests passed across all 35 test binaries, 0 failed, 0 ignored)
  - `cargo doc --no-deps`: Passed (code 0)
  - `cargo run --example bell` and `cargo run --example qasm`: Passed (code 0)
  - `cargo bench --bench routing_baseline`: Passed (code 0, 8 benchmark fixtures verified for 100% deterministic reproducibility)
- **Exit Gate Proof**: Front layer and lookahead layers correctly reflect DAG dependencies and are verified against hand-calculated DAGs (18 integration tests in `tests/routing/sabre_frontier.rs`, 83 total routing tests in `tests/routing.rs`, 1,178 total workspace tests across 35 test binaries). Implemented `SabreFrontier` tracking DAG in-degrees, completed operations, and currently executable 1Q and 2Q operations strictly obeying predecessor dependencies and QccIR wire hazards. Implemented `FrontLayerOp` and `FrontLayer` dynamically resolving physical operands through active layouts, detecting direct target adjacency/executability, and supporting dynamic layout permutations. Implemented `LookaheadConfig`, `LookaheadOp`, and `LookaheadSet` simulating forward DAG progression, transparently advancing intervening single-qubit gates, and bounding upcoming two-qubit operations by budget $W$ (`max_size`) and layer depth (`max_depth`). Implemented `SabreFrontierState` coordinating frontier, front layer, lookahead set, and layout mapping with atomic `layout_version` tracking preventing stale physical coordinates upon candidate SWAP evaluation. Verified across linear chains, independent parallel gates, diamond DAGs, interleaved single-qubit gates, candidate SWAP mutations, budget truncations, depth limits, and direct hardware executability. All tests pass with zero warnings.

### Phase 51 — SABRE heuristic, candidate scoring and decay
- **Completion Date**: 2026-11-05
- **Milestone**: Milestone M5 (`M5`)
- **Files Created**: `src/routing/sabre/candidate.rs`, `src/routing/sabre/decay.rs`, `src/routing/sabre/scoring.rs`, `src/routing/sabre/heuristic.rs`, `tests/routing/sabre_heuristic.rs`.
- **Files Modified**: `src/routing/sabre/mod.rs`, `src/routing/mod.rs`, `src/routing/pathfinding.rs`, `src/routing/sabre/frontier.rs`, `src/lib.rs`, `tests/routing.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m05.md`](./reports/milestone-m05.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo test --all`: Passed (1,196 tests passed across all 35 test binaries, 0 failed, 0 ignored)
  - `cargo doc --no-deps`: Passed (code 0)
  - `cargo run --example bell` and `cargo run --example qasm`: Passed (code 0)
  - `cargo bench --bench routing_baseline`: Passed (code 0, 8 benchmark fixtures verified for 100% deterministic reproducibility)
- **Exit Gate Proof**: Heuristic fixture rankings and repeatability tests pass (18 integration tests in `tests/routing/sabre_heuristic.rs`, 101 total routing tests in `tests/routing.rs`, 1,196 total workspace tests across 35 test binaries). Implemented `CandidateSwap` canonical undirected physical pairs ($u < v$) and `CandidateGenerator` extracting unique candidate SWAPs on coupling edges adjacent to unresolved front-layer operands. Implemented `DecayTable` managing dynamic per-qubit decay multipliers ($\text{decay}(p) \ge 1.0$) with configurable increment $\delta$, transactional bounds checking, and reset upon forward front-layer progress. Implemented `ScoreComponents` with explainable breakdowns ($H_F, H_E, W, decay\_factor, total\_score$) and strict transitive 5-tier deterministic total order hierarchy using IEEE 754-2008 `total_cmp`. Implemented `SabreHeuristicConfig` and `SabreHeuristic` evaluating candidates against hypothetical layout clones without mutating active compiler state, computing normalized front-layer and lookahead distance sums, decay multipliers, and deterministic candidate rankings. Handled disconnected physical coupling graphs with mathematically justified penalty ($\max(N, 1) \times 1000 \gg N - 1$) and fast-fail error handling (`RoutingError::DisconnectedTopology`). Verified on hand-calculated 5-qubit line fixtures, varying lookahead weights ($W=0.0, 0.5, 2.0$), decay updates, symmetric star tie-breaking, disconnected topologies, state immutability, and 100% deterministic repeatability across runs. All tests pass with zero warnings.

### Phase 52 — Bidirectional SABRE and layout refinement
- **Completion Date**: 2026-11-05
- **Milestone**: Milestone M5 (`M5`)
- **Files Created**: `src/routing/sabre/bidirectional.rs`, `src/routing/sabre/layout_refinement.rs`, `tests/routing/sabre_bidirectional.rs`.
- **Files Modified**: `src/routing/pathfinding.rs`, `src/routing/sabre/mod.rs`, `src/routing/sabre/heuristic.rs`, `src/routing/sabre/layout_refinement.rs`, `src/routing/sabre/bidirectional.rs`, `src/routing/mod.rs`, `src/lib.rs`, `tests/routing.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m05.md`](./reports/milestone-m05.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo test --all`: Passed (1,214 tests passed across all 35 test binaries, 0 failed, 0 ignored)
  - `cargo doc --no-deps`: Passed (code 0)
  - `cargo run --example bell` and `cargo run --example qasm`: Passed (code 0)
  - `cargo bench --bench routing_baseline`: Passed (code 0, 8 benchmark fixtures verified for 100% deterministic reproducibility)
- **Exit Gate Proof**: Bidirectional routing is validated and its layout transformations are correct (18 integration tests in `tests/routing/sabre_bidirectional.rs`, 119 total routing tests in `tests/routing.rs`, 1,214 total workspace tests across 35 test binaries). Implemented `reverse_circuit` inverting DAG dependency edges, operation order, and explicit circuit global phase ($\phi_{\text{rev}} = -\phi$) while preserving original circuit immutability. Applied exact mathematical unitary inversion ($U^\dagger$) to every quantum gate: self-inverses ($H, X, Y, Z, CX, CZ, SWAP$), discrete paired gates ($S \leftrightarrow S^\dagger, T \leftrightarrow T^\dagger$), continuous rotations ($Rx, Ry, Rz, P$) with parameter negation ($\theta \to -\theta$), and barrier preservation; proved $C_{\text{rev}} \cdot C = I$ via statevector simulation. Replaced silent non-unitary pass-through with explicit error handling (`RoutingError::NonUnitaryReverseTraversal`) for measurements, resets, and classical operations. Rigorously verified full unitary inversion across all 28 computational basis states for 2-qubit (4 states), 3-qubit (8 states), and 4-qubit (16 states) circuits, 25 independent pseudo-random normalized complex states via `SplitMix64`, and operator-level column reconstruction confirming Frobenius norm difference $\|U_{\text{composed}} - I\|_F < 10^{-12}$ under one single common global phase ($0.0$). Verified symbolic parameter inversion and continuous rotations with signed angles. Implemented `emit_non_2q_operation` executing ready 1Q gates, measurements, resets, barriers, and classical operations with full provenance tracking. Implemented `RefinementRoundRecord`, `RefinementSummary`, and `is_refinement_improvement` comparing candidate metrics against best-seen metrics under a hierarchical decision rule strictly dominated by composite weighted cost with deterministic 3-tier tie-breakers (SWAP count, critical depth, 2Q depth), explicit $10^{-12}$ float tolerance boundaries, and non-finite rejection (NaN and $\pm\infty$). Proven that rejected rounds never mutate winning outputs. Implemented `SabreRouterConfig`, `SabreRouterReport`, and `SabreBidirectionalRouter` coordinating multi-round forward and reverse routing passes. Enforced layout permutation invariant ($L_{\text{initial}}^{\text{candidate}} = L_{\text{rev\_final}}$) without invalid inverse transpositions ($L \neq L^{-1}$), verified on hand-calculated 4-cycle asymmetric layouts. Enforced ADR-0001 strict ancilla policy on partially occupied devices, verified using `LayoutEquivalenceChecker` across full $2^n$-dimensional statevectors. Hand-calculated 3-qubit line fixture verified reverse traversal derivation reducing SWAPs from 1 to 0. Fast-fail disconnected topology handling, capacity bounds checks, telemetry separation of forward vs reverse metrics, and 5-run bit-for-bit repeatability confirmed. All tests pass with zero warnings.
### Phase 54 — Target timing and resource model
- **Completion Date**: 2026-11-05
- **Milestone**: Milestone M6 (`M6`)
- **Files Created**: `src/target/timing.rs`, `src/target/resources.rs`, `tests/target/timing.rs`, `tests/target_timing.rs`.
- **Files Modified**: `.gitignore`, `src/target/calibration.rs`, `src/target/error.rs`, `src/target/model.rs`, `src/target/mod.rs`, `src/lib.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m06.md`](./reports/milestone-m06.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo test --test target_timing`: Passed (code 0, 21 integration tests passed)
  - `cargo test --all`: Passed (1,250 tests passed across all 36 test targets, 0 failed, 0 ignored)
  - `cargo doc --no-deps`: Passed (code 0)
- **Exit Gate Proof**: Timing and resource fixtures validate and preserve unknown data (21 new integration tests in `tests/target_timing.rs`, 1,250 total workspace tests across 36 test targets). Implemented `DurationUnit` (`Picoseconds`, `Nanoseconds`, `Microseconds`, `Milliseconds`, `Seconds`, `Cycles`) with safe exact unit conversions, clock period scaling, and case-insensitive string parsing. Enforced the Explicit Unknown Principle via `OperationDuration` (`Known`, `Estimated`, `Unknown`): `Unknown` is explicitly preserved and never defaulted or coerced to zero. Implemented multi-stage readout timing (`ReadoutTiming`: pulse, acquisition, depletion, total) and reset timing (`ResetTiming`: pulse, settling, total) with internal consistency cross-validation. Implemented hardware resource modeling (`ResourceModel`, `ResourceId`, `ResourceRequirement`, `ResourceUsageMode`, `ResourceCapacityEntry`): prevented assuming disconnected gates can run concurrently without hardware verification by checking shared drive lines and multiplexed feedlines. Implemented mutual exclusion rules (`MutualExclusionRule`): supported operation-pair cross-talk exclusions, global exclusive operations, and simultaneous readout exclusion groups. Extended `Provenance` with expiration timestamps (`valid_until`), zero-dependency ISO 8601 / RFC 3339 parsing to epoch seconds via Howard Hinnant's civil day algorithm, and staleness validation (`validate_freshness`, `is_stale`) rejecting expired or stale calibrations. Verified complete Serde JSON round-trip fidelity. All tests pass with zero warnings. Milestone M6 Phase 55 is unblocked.

### Phase 55 — ASAP scheduler
- **Completion Date**: 2026-11-05
- **Milestone**: Milestone M6 (`M6`)
- **Files Created**: `src/scheduler/mod.rs`, `src/scheduler/asap.rs`, `src/scheduler/schedule.rs`, `src/scheduler/validator.rs`, `tests/scheduler/asap.rs`, `tests/scheduler_asap.rs`.
- **Files Modified**: `src/lib.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m06.md`](./reports/milestone-m06.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo test --test scheduler_asap`: Passed (code 0, 23 integration tests passed)
  - `cargo test --all`: Passed (1,273 tests passed across all 37 test targets, 0 failed, 0 ignored)
  - `cargo doc --no-deps`: Passed (code 0)
- **Exit Gate Proof**: ASAP schedule obeys all predecessor and resource constraints and passes independent validation (23 new integration tests in `tests/scheduler_asap.rs`, 1,273 total workspace tests across 37 test targets). Implemented `ScheduledOperation` and `Schedule` tracking start/end times in nanoseconds, hardware resource requirements, classical bit effects, and makespan with full Serde JSON round-trip fidelity. Implemented `AsapScheduler` traversing deterministic topological order via Kahn's algorithm with min-priority tie-breaking, calculating earliest start time $T_{\text{pred}}$, and scanning release events for conflict-free placement obeying qubit/coupler single-occupancy, shared drive lines, multiplexed feedline capacity limits, and target mutual exclusion rules. Enforced the Explicit Unknown Principle by rejecting unknown durations and unmodeled resources. Implemented decoupled `ScheduleValidator` independently verifying DAG node coverage, predecessor dependencies, duration matching against calibration, qubit collisions, coupler collisions, exclusive resource collisions, capacity limits, and mutual exclusion rules. All tests pass with zero warnings. Milestone M6 Phase 56 is unblocked.

### Phase 56 — ALAP scheduler
- **Completion Date**: 2026-11-05
- **Milestone**: Milestone M6 (`M6`)
- **Files Created**: `src/scheduler/alap.rs`, `tests/scheduler/alap.rs`, `tests/scheduler_alap.rs`.
- **Files Modified**: `src/scheduler/mod.rs`, `src/scheduler/asap.rs`, `src/scheduler/schedule.rs`, `src/scheduler/validator.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m06.md`](./reports/milestone-m06.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo test --test scheduler_alap`: Passed (code 0, 36 integration tests passed)
  - `cargo test --all`: Passed (1,328 tests passed across all 38 test targets, 0 failed, 0 ignored)
  - `cargo doc --no-deps`: Passed (code 0)
- **Exit Gate Proof**: ALAP schedule passes timing and dependency validation (36 integration tests in `tests/scheduler_alap.rs`, 1,328 total workspace tests across 38 test targets). Implemented `AlapScheduler` and `AlapMakespanPolicy` (`DerivedFromAsap` and `Explicit`) with RC-CPM (Resource-Constrained Critical Path Method) resource precedence preservation, eliminating artificial negative slack and heuristic resource reordering artifacts. Enforced mathematically exact half-open interval ordering (`Ordering::Less` / `Ordering::Equal`) and canonicalized floating-point timing values (signed-zero normalization and finite slack checks), eliminating cycle formation and proving strict acyclicity for arbitrarily small positive durations. Reverse traversal order sorted descending by `(asap_end, asap_start, seq_num, op_id)` guarantees all DAG and resource successors are placed before an operation. Evaluated candidate end times in descending chronological order under exact half-open interval semantics (`is_interval_feasible`), placing operations at the latest feasible conflict-free start time. Accurately calculated operation slack ($\text{Slack} = \text{start}_{\text{ALAP}} - \text{start}_{\text{ASAP}}$), identified critical path operations ($\text{Slack} = 0$), and distinguished mathematical makespan infeasibility (`InfeasibleMakespan`) from heuristic search starvation (`AlgorithmicPlacementFailure`). Decoupled physical schedule validation from independent ALAP slack verification in `ScheduleValidator`, detecting missing slack (`MissingSlack`), slack discrepancies (`SlackMismatch`), non-finite slack, and forged positive or negative slack. All tests pass with zero warnings. Milestone M6 Phase 57 is unblocked.

### Phase 57 — Resource-constrained scheduling
- **Completion Date**: 2026-11-05
- **Milestone**: Milestone M6 (`M6`)
- **Files Created**: `src/scheduler/resource_calendar.rs`, `src/scheduler/resource_constraints.rs`, `tests/scheduler/resources.rs`, `tests/scheduler_resources.rs`.
- **Files Modified**: `src/scheduler/mod.rs`, `src/lib.rs`, `docs/project-state/progress.md`, `README.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m06.md`](./reports/milestone-m06.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo test --test scheduler_resources`: Passed (code 0, 20 integration tests passed)
  - `cargo test --all`: Passed (1,348 tests passed across all 39 test targets, 0 failed, 0 ignored)
  - `cargo doc --no-deps`: Passed (code 0)
- **Exit Gate Proof**: Synthetic resource-conflict schedules pass validator (20 new integration tests in `tests/scheduler_resources.rs`, 1,348 total workspace tests across 39 test targets). Implemented `ResourceReservation` and `ResourceCalendar` tracking exact half-open execution intervals $[t_{\text{start}}, t_{\text{end}})$ across dedicated qubits, coupler channels, shared control lines, multiplexed feedlines, and custom hardware channels with aggregate concurrent capacity enforcement ($U(R, t) \le \text{capacity}(R)$). Implemented structured `ResourceConflictReport` and `ResourceConflictReason` (`QubitOccupied`, `CouplerOccupied`, `ExclusiveCollision`, `CapacityExceeded`, `MutualExclusion`, `ReadoutExclusion`, `MissingMetadata`). Implemented `find_earliest_feasible_time` forward interval search and `find_latest_feasible_time` backward search. Implemented `ReadoutGroup` with configurable synchronization policies (`Independent`, `SimultaneousOnly`, `StrictlySerialized`) and `SharedControlGroup`. Implemented `ResourceConstraintManager` with comprehensive pairwise explainability (`analyze_concurrency`) and candidate blocker diagnostics (`explain_placement_blockers`). Implemented `ResourceConstrainedScheduler` recording explainable `SchedulingTraceEntry` diagnostics for delayed operations. Verified complex synthetic circuits with shared drive lines, feedline capacities, and mutual exclusions passing `ScheduleValidator::validate` and `ResourceCalendar::from_schedule`. All tests pass with zero warnings. Milestone M6 Phase 58 is unblocked.

### Phase 58 — Schedule serialization and visualization data
- **Completion Date**: 2026-11-05
- **Milestone**: Milestone M6 (`M6`)
- **Files Created**: `src/scheduler/output.rs`, `src/scheduler/timeline.rs`, `tests/scheduler/output.rs`, `tests/scheduler_output.rs`.
- **Files Modified**: `src/scheduler/mod.rs`, `src/scheduler/schedule.rs`, `src/lib.rs`, `docs/project-state/progress.md`, `README.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m06.md`](./reports/milestone-m06.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo test --test scheduler_output`: Passed (code 0, 13 integration tests passed)
  - `cargo test --all`: Passed (1,361 tests passed across all 40 test targets, 0 failed, 0 ignored)
  - `cargo doc --no-deps`: Passed (code 0)
- **Exit Gate Proof**: Schedule output round-trips to JSON with 100% fidelity and reconstructed schedules pass independent validator (13 new integration tests in `tests/scheduler_output.rs`, 1,361 total workspace tests across 40 test targets). Implemented `ScheduleOutput`, `ScheduledOperationOutput`, and `ScheduleSummary` preserving stable semantic `OperationId`, physical operand identities (`PhysicalQubitId`), classical hazard effects (`classical_reads`, `classical_writes`), start and end timestamps in nanoseconds, hardware resource requirements, ALAP slacks, and critical path operation IDs. Enforced deterministic chronological ordering sorted by `(start_time, end_time, sequence_number, id)` with canonical IEEE 754 float normalization. Enforced the Explicit Unknown Principle via `OperationTiming` (`Known`, `Estimated`, `Unknown`) ensuring unknown durations are never converted into zero or fabricated numeric values and rejecting incomplete execution reconstructions with structured errors. Implemented structured, machine-readable `TimelineData`, parallel execution lanes `TimelineLane` (`TimelineLaneKind`: `Qubit`, `Coupler`, `ReadoutLine`, `DriveLine`, `AcquisitionUnit`, `ClassicalBit`, `Custom`), discrete execution intervals `TimelineBlock` with instantaneous virtual gate handling, dependency links `TimelineDependencyLink`, active block queries `blocks_at(t)`, and built-in human-readable ASCII summary visualization `to_ascii_timeline()`. Extended `Schedule` with `to_output` and `generate_timeline` convenience methods. Proved complete round-trip fidelity: `Schedule -> ScheduleOutput -> JSON -> ScheduleOutput -> Schedule -> ScheduleValidator::validate`. All tests pass with zero warnings. Milestone M6 Phase 59 is unblocked.

### Phase 59 — Integrated compilation pipeline
- **Completion Date**: 2026-11-05
- **Milestone**: Milestone M6 (`M6`)
- **Files Created**: `src/compiler/mod.rs`, `src/compiler/config.rs`, `src/compiler/result.rs`, `src/compiler/pipeline.rs`, `tests/compiler/end_to_end.rs`, `tests/compiler_end_to_end.rs`.
- **Files Modified**: `src/lib.rs`, `docs/project-state/progress.md`, `README.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m06.md`](./reports/milestone-m06.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo test --test compiler_end_to_end`: Passed (code 0, 14 integration tests passed)
  - `cargo test --all`: Passed (1,375 tests passed across all 41 test targets, 0 failed, 0 ignored)
  - `cargo doc --no-deps`: Passed (code 0)
- **Exit Gate Proof**: End-to-end compilation output is legal, semantically verified and optionally scheduled (14 new integration tests in `tests/compiler_end_to_end.rs`, 1,375 total workspace tests across 41 test targets). Implemented `CompilerConfig` supporting reproducible preset levels (`o0`, `o1`, `o2`, `o3`), router choice (`Sabre`, `Baseline`), scheduler choice (`Disabled`, `Asap`, `Alap`, `ResourceConstrained`), translation configuration, and verification options. Implemented `CompilationResult` and `CompilationReport` capturing comprehensive per-stage provenance with 100% JSON round-trip fidelity. Implemented `CompilerPipeline::compile` executing the 8 ordered stages: (0) Pre-flight input and target capacity validation; (1) Logical optimization via `OptimizerPipeline`; (2) Pre-routing target basis translation via `BasisTranslationEngine` with relaxed all-to-all connectivity; (3) Physical placement and routing along coupling edges with layout tracking via `SabreBidirectionalRouter` or `BaselineRouter`; (4) Post-routing direction correction via `TwoQubitDirectionCorrector` with Hadamard conjugation ($CX(0, 1) = (H_0 \otimes H_1) CX(1, 0) (H_0 \otimes H_1)$) and in-place basis lowering; (5) Fail-closed target legality validation via `TargetLegalityValidator`; (6) Optional post-routing scheduling and independent schedule validation via `ScheduleValidator`; (7) Layout-aware semantic verification via `LayoutEquivalenceChecker` strictly verifying ADR-0001 ancilla zero-state initialization and return-to-zero. Verified Bell circuits, line/ring coupling topologies, directed target topologies, impossible topologies failing fast, timing targets with scheduling, multi-level optimization, and deterministic bit-for-bit reproducibility. All tests pass with zero warnings. Milestone M6 is complete. *(Historical note from 2026-11-05: the old Phases 60–105 were superseded on 2026-11-12 by **Roadmap v3.1** Phases 60–85, continuing from this Phase 59 checkpoint with M7 Session 1.)*

### M7 Session 1 — Contract and manifest-first Rust work (Phases 60 & 63 manifest)
- **Completion Date**: 2026-11-12
- **Milestone**: Milestone M7 (`M7` / v0.2)
- **Files Created**: `docs/decisions/ADR-0003-independent-oracle-and-manifest-contract.md`, `tools/independent_oracle/schema/compile_manifest.schema.json`, `tools/independent_oracle/README.md`, `src/compiler/manifest.rs`, `tests/compiler/manifest.rs`.
- **Files Modified**: `src/compiler/result.rs`, `src/compiler/pipeline.rs`, `src/compiler/mod.rs`, `src/lib.rs`, `src/cli/compile.rs`, `tests/compiler_end_to_end.rs`, `tests/cli.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m07.md`](./reports/milestone-m07.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo doc --no-deps`: Passed (code 0)
  - `PATH="/home/ronanki_jitendra/rust/QCC/.venv/bin:$PATH" cargo test --no-fail-fast -- --quiet`: Passed (1,401 tests passed across 37 test targets, 0 failed, 0 ignored)
  - `jsonschema.validate` on `target_compiled` and `frontend_only` manifests against `tools/independent_oracle/schema/compile_manifest.schema.json`: Passed (code 0)
- **Exit Gate Proof**: Established ADR-0003 oracle contract and versioned `qcc.compile_manifest` (`1.0.0`) JSON schema; implemented `CompilationManifest` built directly from `CompilationResult` (and `Circuit` in frontend-only mode) and additive `qcc compile --emit-manifest <FILE>` CLI flag with explicit `logical_to_physical` layouts, `little_endian_q0_lsb` convention, ADR-0001 unused ancilla lists, numeric/symbolic global phase tracking, unambiguous SWAP counts, SHA-256 artifact identity, `null` representation for genuinely absent fields, and bit-for-bit deterministic JSON output. Next unit: **M7 Session 2**.

### M7 Session 2 — Pinned Python/Qiskit environment & real-QCC-QASM compatibility (Phase 61 & Phase 63 QASM import)
- **Completion Date**: 2026-11-12
- **Milestone**: Milestone M7 (`M7` / v0.2)
- **Files Created**: `tools/independent_oracle/requirements.txt`, `tools/independent_oracle/qasm3_compat.py`, `tools/independent_oracle/tests/test_qasm3_compatibility.py`, `tools/independent_oracle/fixtures/session2/*`, `docs/decisions/ADR-0004-qasm3-importer-register-collision-fallback.md`.
- **Files Modified**: `tools/independent_oracle/README.md`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m07.md`](./reports/milestone-m07.md)
- **Verification Commands Executed**:
  - `.venv/bin/pip check`: Passed (`No broken requirements found.`, code 0)
  - `.venv/bin/python3 tools/independent_oracle/qasm3_compat.py`: Passed (5 real unmodified QCC fixtures + manifest consistency, code 0)
  - `.venv/bin/python3 -m unittest discover -s tools/independent_oracle/tests -v`: Passed (20 tests passed, code 0)
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo doc --no-deps`: Passed (code 0)
  - `cargo test --lib --test cli --test compiler_end_to_end -- --quiet`: Passed (172 tests passed, code 0)
  - `PATH="/home/ronanki_jitendra/rust/QCC/.venv/bin:$PATH" cargo test --no-fail-fast -- --quiet`: Passed (1,401 tests passed across 41 test output entries, 0 failed, 0 ignored)
- **Exit Gate Proof**: Established strictly pinned Python `3.12.3` / `qiskit==2.6.2` / `qiskit-qasm3-import==0.6.0` / `openqasm3==1.0.1` environment isolated under `tools/independent_oracle/`. Proved raw `qiskit.qasm3.loads()` rejects QCC physical `qubit[N] p;` when `include "stdgates.inc";` is present (`Symbol 'p' already inserted in Scope.GLOBAL`), and implemented ADR-0004 AST-level register alpha-renaming (`p -> qcc_reg_p`) preserving exact gate/gphase/register semantics. Verified construct-level semantics (`rz`, `sx`, `cx`, `gphase`, parameter expressions, scalar/multi-register) and fail-closed classification (`PARSE_ERROR`, `UNSUPPORTED_NON_UNITARY`, `UNSUPPORTED_UNBOUND_PARAM`, `UNSUPPORTED_CONSTRUCT`) across 20 automated Python tests and 5 real unmodified QCC fixtures (`showcase_linear`, `showcase_ring`, `routing_linear`, `rotations_linear`, `global_phase_linear`). Next unit: **M7 Session 3**.

### M7 Session 3 — Canonical cases, independent runners & core semantic comparator (Phases 62–66)
- **Completion Date**: 2026-11-12
- **Milestone**: Milestone M7 (`M7` / v0.2)
- **Files Created**: `tools/independent_oracle/schema/canonical_case.schema.json`, `tools/independent_oracle/schema/comparison_result.schema.json`, `tools/independent_oracle/cases/*.json` (10 canonical cases), `tools/independent_oracle/cases_loader.py`, `tools/independent_oracle/runners/{__init__,qiskit_reference,qcc_runner}.py`, `tools/independent_oracle/equivalence/{__init__,layout,comparator,artifacts}.py`, `tools/independent_oracle/verify_case.py`, `tools/independent_oracle/tests/test_oracle_session3.py`.
- **Files Modified**: `tools/independent_oracle/qasm3_compat.py`, `tools/independent_oracle/README.md`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m07.md`](./reports/milestone-m07.md)
- **Verification Commands Executed**:
  - `.venv/bin/python3 tools/independent_oracle/verify_case.py`: Passed (10/10 canonical cases match expected oracle status, max amplitude error $\le 5.98 \times 10^{-16}$, code 0)
  - `.venv/bin/python3 -m unittest discover -s tools/independent_oracle/tests -v`: Passed (34 tests passed across Session 2 + Session 3 suites, code 0)
  - `Draft202012Validator` schema checks across `canonical_case.schema.json`, `comparison_result.schema.json`, and 10 canonical cases: Passed (code 0)
  - `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo doc --no-deps`: Passed (code 0)
  - `cargo test --lib --test cli --test compiler_end_to_end -- --quiet`: Passed (172 tests passed, code 0)
  - `PATH="/home/ronanki_jitendra/rust/QCC/.venv/bin:$PATH" cargo test --no-fail-fast -- --quiet`: Passed (1,401 passed across 41 test output entries, 0 failed, 0 ignored)
- **Exit Gate Proof**: Built neutral canonical case schema + 10 cases, strictly separated Qiskit logical-reference and black-box QCC physical runners, little-endian $2^n \to 2^m$ initial/final layout embedding, joint single-common-phase semantic comparison across full physical space (exhaustive unitary & seeded sampled statevector modes), strict ADR-0001 clean-ancilla population & entanglement detection, informational `strict_phase_accounting` (`PASS`/`MISMATCH`/`UNVERIFIED`), deterministic comparison result serialization, and complete failure-artifact bundle preservation. Next unit: **M7 Session 4**.

### M7 Session 4 — Difficult corpus, systematic fault injection & fair Qiskit baseline (Phases 67, 68, 70 baseline)
- **Completion Date**: 2026-11-12
- **Milestone**: Milestone M7 (`M7` / v0.2)
- **Files Created**: `tools/independent_oracle/schema/{corpus_summary,fault_campaign_summary,benchmark_trial,benchmark_aggregate}.schema.json`, `tools/independent_oracle/corpus/{__init__,generate_corpus,run_corpus}.py`, `tools/independent_oracle/corpus/{corpus_v1.jsonl,corpus_generation_summary.json}`, `tools/independent_oracle/fault_injection/{__init__,run_campaign}.py`, `tools/independent_oracle/benchmark/{__init__,run_baseline}.py`, `tools/independent_oracle/reports/{corpus_execution_summary,fault_campaign_summary,benchmark_aggregate}.json`, `tools/independent_oracle/reports/benchmark_trials.jsonl`, `tools/independent_oracle/tests/test_oracle_session4.py`.
- **Files Modified**: `tools/independent_oracle/schema/canonical_case.schema.json`, `tools/independent_oracle/cases_loader.py`, `tools/independent_oracle/README.md`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m07.md`](./reports/milestone-m07.md)
- **Verification Commands Executed**:
  - `.venv/bin/python3 tools/independent_oracle/corpus/run_corpus.py`: Passed (`1,080/1,080 PASS`: `836` exhaustive + `244` explicitly labeled sampled, `max_amp_err=2.29e-15`, `0` duplicates, exit code `0`)
  - `.venv/bin/python3 tools/independent_oracle/fault_injection/run_campaign.py`: Passed (`40/40` detected across 17 families, `0` misclassified, `0` undetected semantic defects, exit code `0`)
  - `.venv/bin/python3 tools/independent_oracle/benchmark/run_baseline.py --trials 5`: Passed (`18` workloads $\times$ `5` trials, `90/90` QCC + `90/90` Qiskit semantic PASS; Median CX W/T/L `0/5/13`, Depth `1/2/15`, internal 20-trial Qiskit budget disclosed, exit code `0`)
  - `.venv/bin/python3 -m unittest discover -s tools/independent_oracle/tests -v`: Passed (41 tests passed across Sessions 2–4, exit code `0`)
  - Schema validations across all Session 4 schemas and report JSON/JSONL files: Passed (exit code `0`)
  - `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo doc --no-deps`, Python-free `cargo test --lib --test cli --test compiler_end_to_end`, and full `PATH="/home/ronanki_jitendra/rust/QCC/.venv/bin:$PATH" cargo test --no-fail-fast -- --quiet` (`1,401` passed): Passed (exit code `0`)
- **Exit Gate Proof**: Generated & verified 1,080 distinct deterministic canonical cases across 8 circuit families, 4 QCC targets (`linear`, `ring`, `linear-generic`, `ring-generic`), widths `1..7`, and explicit exhaustive vs sampled modes; proved oracle sensitivity across 17 injected fault families (`40/40`); and completed semantically verified, fairness-disclosed QCC-vs-Qiskit benchmark baseline identifying concrete optimization/routing gaps for M9–M10. Next unit: **M7 Session 5**.

### M7 Session 5 — Required CI oracle integration & M7 (v0.2) final acceptance (Phases 69 & 70)
- **Completion Date**: 2026-11-12
- **Milestone**: Milestone M7 (`M7` / v0.2) — **ACCEPTED**
- **Files Created**: `.github/workflows/independent-oracle.yml`, `tools/independent_oracle/ci_check.py`, `tools/independent_oracle/tests/test_oracle_session5.py`.
- **Files Modified**: `tools/independent_oracle/README.md`, `README.md`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m07.md`](./reports/milestone-m07.md)
- **Verification Commands Executed**:
  - `.venv/bin/python3 tools/independent_oracle/ci_check.py --stage all --benchmark-trials 2`: Passed (`core` + `campaign`, `1,080/1,080` corpus PASS, `40/40` faults caught, `18` workloads $\times$ `2` trials benchmark PASS, exit code `0`)
  - `.venv/bin/python3 -m unittest discover -s tools/independent_oracle/tests -v`: Passed (**45 tests passed**, 0 failed, exit code `0`)
  - `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo doc --no-deps`, Python-free `cargo test --lib --test cli --test compiler_end_to_end` (`172` passed), and full `PATH="/home/ronanki_jitendra/rust/QCC/.venv/bin:$PATH" cargo test --no-fail-fast -- --quiet` (`1,401` passed): Passed (exit code `0`)
- **Exit Gate Proof**: Integrated isolated two-stage `.github/workflows/independent-oracle.yml` (`oracle-core-gate` and `oracle-campaign-and-baseline`) preserving existing Python-free Rust CI cleanly, enforcing pinned dependencies, 7 Draft 2020-12 schemas, QASM3 compat checks, 10 canonical cases, 1,080-case corpus regeneration & execution, 17-family fault injection, benchmark schema/semantic validation, and 30-day failure diagnostic artifacts; published consolidated M7 v0.2 acceptance report and README benchmark summary. Next authorized unit: **Milestone M8 (Phase 71)** (stopped at M7 acceptance).

### Phase 71 — Per-pass diagnostic and report schema
- **Completion Date**: 2026-11-13
- **Milestone**: Milestone M8 (`M8`)
- **Files Created**: `src/compiler/pass_diagnostic.rs`, `tools/independent_oracle/schema/pass_diagnostic.schema.json`, `tools/independent_oracle/tests/test_pass_diagnostic_schema.py`, `tests/compiler/pass_diagnostic.rs`, `docs/pass-report-schema.md`.
- **Files Modified**: `src/compiler/mod.rs`, `src/lib.rs`, `tests/compiler_end_to_end.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m08.md`](./reports/milestone-m08.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo doc --no-deps`: Passed (code 0)
  - `cargo test --test compiler_end_to_end pass_diagnostic`: Passed (13/13 passed, code 0)
  - `.venv/bin/python3 -m unittest discover -s tools/independent_oracle/tests -v`: Passed (57 tests passed, code 0)
- **Exit Gate Proof**: Versioned diagnostic report schema `qcc.pass_diagnostic` (v1.0.0, Draft 2020-12) and strongly typed Rust data structures implemented. Established deterministic representation fingerprints via SHA-256 with explicit invariant `semantic_equivalence_guaranteed == false`. Enforced truthful 4-state verification semantics (`passed`, `failed`, `not_run`, `unsupported`) with provenance separation (`internal` vs `independent_oracle`) and explicit measurement availability classification (`available`, `not_measured`, `unavailable`, `not_applicable`) without fabricating zero defaults. All schema invariant validations, serialization tests, and Python jsonschema unit tests pass with zero warnings. Milestone M8 Phase 72 is unblocked.

### Phase 72 — Pass-manager instrumentation and verification hooks
- **Completion Date**: 2026-11-13
- **Milestone**: Milestone M8 (`M8`)
- **Files Created**: `tests/compiler/pass_instrumentation.rs`.
- **Files Modified**: `src/compiler/pass_diagnostic.rs`, `src/compiler/mod.rs`, `src/compiler/config.rs`, `src/compiler/result.rs`, `src/compiler/pipeline.rs`, `src/opt/context.rs`, `src/opt/pass.rs`, `src/opt/pass_manager.rs`, `src/opt/statistics.rs`, `src/optimizer/config.rs`, `src/optimizer/report.rs`, `src/optimizer/pipeline.rs`, `src/optimizer/passes/*`, `tests/compiler_end_to_end.rs`, `docs/pass-report-schema.md`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m08.md`](./reports/milestone-m08.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo doc --no-deps`: Passed (code 0)
  - `cargo test --test compiler_end_to_end pass_instrumentation`: Passed (13/13 passed, code 0)
  - `PATH="/home/ronanki_jitendra/rust/QCC/.venv/bin:$PATH" cargo test --no-fail-fast`: Passed (1,427 workspace tests passed across all 41 test targets, 0 failed, 0 ignored, code 0)
  - `.venv/bin/python3 -m unittest discover -s tools/independent_oracle/tests -v`: Passed (61 tests passed, code 0)
- **Exit Gate Proof**: Instrumented `PassManager` and `OptimizerPipeline` execution boundaries with truthful `PassDiagnosticReport` emission matching schema v1.0.0. Implemented independently configurable controls (`basic()`, `standard()`, `full()`, `with_metrics()`, `with_fingerprints()`, `with_verification()`). Implemented opt-in `PassVerificationHookConfig` executing in-tree `EquivalenceChecker` with bounded statevector simulation (`max_qubits`) and `Internal` provenance without altering compiler semantics or swallowing pass errors. Transformation accounting captures exact node `OperationId` additions, removals, in-place rewrites, and scalar global phase delta. Preserved prior successful diagnostic records upon pass failure. Truthfully recorded `Skipped` status for disabled passes and O0 execution with `not_applicable` post-measurements and `not_run` verification. Measured instrumentation overhead across all 6 configurations: basic records (+3.1%), basic + metrics (+5.5%), fingerprints (+84.9%), standard (+89.9%), verification (+526.8%). Explicitly documented uncovered monolithic whole-circuit stage engines in `CompilerPipeline::compile`. Reconciled all 1,427 Rust tests and 61 Python tests. Phase 72 refinement complete, awaiting user acceptance review before starting Phase 73.

### Phase 73 — Diagnostic CLI flags and inspect/explain tooling
- **Completion Date**: 2026-11-13
- **Milestone**: Milestone M8 (`M8`) — **ACCEPTED & COMPLETED**
- **Files Created**: None (integrated CLI flags and inspect tooling into existing modules).
- **Files Modified**: `src/cli/compile.rs`, `src/compiler/pass_diagnostic.rs`, `src/compiler/mod.rs`, `src/ir/serialize.rs`, `src/lib.rs`, `tests/cli.rs`, `docs/pass-report-schema.md`, `README.md`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m08.md`](./reports/milestone-m08.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo doc --no-deps`: Passed (code 0)
  - `cargo test --test cli`: Passed (45/45 passed, including 15 new Phase 73 CLI integration tests, code 0)
  - `PATH="/home/ronanki_jitendra/rust/QCC/.venv/bin:$PATH" cargo test --no-fail-fast`: Passed (1,442 workspace tests passed across all 41 test targets, 0 failed, 0 ignored, code 0)
  - `.venv/bin/python3 -m unittest discover -s tools/independent_oracle/tests -v`: Passed (61 Python tests passed, code 0)
  - `Draft202012Validator.validate(pass_report)`: Passed (100% adherence to `pass_diagnostic.schema.json` across `basic`, `standard`, `full`, and `O0` modes)
- **Exit Gate Proof**: Successfully integrated Phase 71/72 per-pass diagnostics into the QCC command-line interface. Added `--pass-report <FILE>` exporting structured JSON arrays conforming to `qcc.pass_diagnostic` v1.0.0; `--inspect-pass <ID>` displaying comprehensive human-readable inspection records with execution order, configuration, before/after metrics, transformation accounting, fingerprints, and verification evidence (gracefully listing available IDs upon missing passes and reporting all executions sequentially for multi-iteration passes); `--pass-summary` printing concise formatted terminal ASCII execution summary tables to `stderr`; `--pass-diagnostics <MODE>` presets (`basic`, `metrics`, `fingerprints`, `standard`, `full`) defaulting to lightweight `basic` mode when diagnostics are requested; additive toggles (`--pass-metrics`, `--pass-fingerprints`, `--pass-verify`); and `-O, --opt-level <0|1|2|3>`. Enforced strict Unix stream separation with clean `stdout` for compiled circuits and diagnostic telemetry directed to `stderr`. Replaced randomized `HashMap` metadata with sorted `BTreeMap` in `SerializedCircuit` ensuring bit-for-bit repeatable SHA-256 circuit fingerprints across separate process invocations. Reconciled 1,442 Rust tests and 61 Python tests. Milestone M8 (Phases 71–73) is complete. Milestone M9 (Phase 74) is unblocked.

### Phase 74 — Multi-candidate routing configuration and objectives
- **Completion Date**: 2026-11-13
- **Milestone**: Milestone M9 (`M9`)
- **Files Created**: `src/routing/search/mod.rs`, `src/routing/search/error.rs`, `src/routing/search/objective.rs`, `src/routing/search/candidate.rs`, `src/routing/search/config.rs`, `tests/routing/search_config.rs`, `docs/routing-search.md`.
- **Files Modified**: `src/routing/mod.rs`, `src/routing/pathfinding.rs`, `src/compiler/config.rs`, `src/compiler/pipeline.rs`, `src/lib.rs`, `tests/routing.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m09.md`](./reports/milestone-m09.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo doc --no-deps`: Passed (code 0)
  - `cargo test --test routing`: Passed (148/148 passed, including 14 Phase 74 tests, code 0)
  - `PATH="/home/ronanki_jitendra/rust/QCC/.venv/bin:$PATH" cargo test --no-fail-fast`: Passed (1,458 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out across 40 test targets, code 0)
  - `.venv/bin/python3 -m unittest discover -s tools/independent_oracle/tests -v`: Passed (61 Python tests passed, code 0)
- **Exit Gate Proof**: Established strongly typed, bounded configuration contracts for multi-candidate routing search over SABRE seeds and initial layouts. Defined evaluation objectives (`Single`, `Lexicographic`, `Weighted`) over measurable circuit properties (`SwapCount`, `CxCount`, `TwoQubitGateCount`, `TotalGateCount`, `CircuitDepth`, `EstimatedDuration`) with fail-closed validation for uncalibrated hardware timing models adhering to the Explicit Unknown Principle. Decoupled hard feasibility constraints (`TargetLegality`, `SemanticEquivalence`, `AncillaZeroState`) from soft ranking scores and enforced all three as strictly mandatory. Validated explicit layouts against target physical capacity fail-closed during configuration validation. Bounded combinatorial search with `HARD_MAX_CANDIDATE_LIMIT = 256` and configurable timeout/swap budgets. Provided deterministic candidate identity tracking via `CandidateIdentity` and `CandidateDescriptor` directly embedding full 64-hex SHA-256 router options hash and target hash in candidate IDs. Integrated `RouterChoice::MultiCandidate` into `CompilerPipeline` maintaining 100% backward compatibility with single-candidate baseline routing. All 148 routing integration tests, 1,458 workspace Rust tests, and 61 Python oracle tests passed with zero errors and zero warnings. Phase 74 is complete and accepted.

### Phase 75 — Seeded multi-run SABRE candidate generation
- **Completion Date**: 2026-11-13
- **Milestone**: Milestone M9 (`M9`)
- **Files Created**: `src/routing/search/runner.rs`, `tests/routing/multi_seed.rs`.
- **Files Modified**: `src/routing/sabre/bidirectional.rs`, `src/routing/pathfinding.rs`, `src/routing/greedy.rs`, `src/routing/search/candidate.rs`, `src/routing/search/config.rs`, `src/routing/search/runner.rs`, `src/routing/search/error.rs`, `src/routing/search/mod.rs`, `src/routing/mod.rs`, `src/verification/layout_equivalence.rs`, `src/verification/mod.rs`, `src/compiler/pipeline.rs`, `src/lib.rs`, `tests/routing.rs`, `docs/routing-search.md`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m09.md`](./reports/milestone-m09.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo doc --no-deps`: Passed (code 0)
  - `cargo test --test routing`: Passed (170/170 passed, including 22 new Phase 75 tests, code 0)
  - `PATH="/home/ronanki_jitendra/rust/QCC/.venv/bin:$PATH" cargo test --no-fail-fast`: Passed (1,480 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out across 40 test targets + 1 doc test, code 0)
  - `.venv/bin/python3 -m unittest discover -s tools/independent_oracle/tests -v`: Passed (61 Python tests passed, code 0)
- **Exit Gate Proof**: Implemented bounded multi-run SABRE candidate generation and execution engine (`MultiCandidateSearchRunner`) over derived seeds and layout heuristics. Enforced candidate isolation through cloning inputs and keeping target references immutable. Extended SABRE reporting with exact cumulative iterations and SWAPs across forward, reverse, and refinement passes, clamping candidate budgets dynamically before each run. Implemented cooperative timeout evaluation (`budget.timeout_ms`) between candidate runs. Preserved partial resource consumption on routing failures. Implemented independent three-property validation records (`TargetLegality`, `SemanticEquivalence`, `AncillaZeroState`) truthfully reporting `CheckStatus::Unexecuted` and `is_fully_validated() == false` for $> 16$ qubits without fabricating proofs. Preserved full execution reports in `RoutingSearchExecutionError` across all failure modes (`Aborted`, `InvalidBaselineFallback`, `AllCandidatesFailed`, `NoValidCandidates`). Implemented provisional candidate selection API (`select_provisional_candidate()`) returning selections embedding stable 64-hex SHA-256 router and target hashes in `candidate_id`. Maintained 100% backward-compatible fast path for single-candidate configurations in `CompilerPipeline`. All 170 routing integration tests, 1,480 workspace Rust tests, and 61 Python oracle tests passed with zero errors and zero warnings. Phase 75 is complete and accepted.

### Phase 76 — Deterministic candidate ranking and selection
- **Completion Date**: 2026-11-13
- **Milestone**: Milestone M9 (`M9`)
- **Files Created**: `src/routing/search/evaluator.rs`, `src/routing/search/ranking.rs`, `tests/routing/candidate_selection.rs`.
- **Files Modified**: `src/routing/search/mod.rs`, `src/routing/search/error.rs`, `src/routing/search/candidate.rs`, `src/routing/search/config.rs`, `src/routing/search/runner.rs`, `src/compiler/pipeline.rs`, `tests/routing.rs`, `docs/routing-search.md`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m09.md`](./reports/milestone-m09.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo doc --no-deps`: Passed (code 0)
  - `cargo test --test routing`: Passed (198/198 passed, including 28 Phase 76 candidate selection tests, code 0)
  - `PATH="/home/ronanki_jitendra/rust/QCC/.venv/bin:$PATH" cargo test --no-fail-fast`: Passed (1,508 passed; 0 failed; 0 ignored across 40 test targets + 1 doc test, code 0)
  - `.venv/bin/python3 -m unittest discover -s tools/independent_oracle/tests -v`: Passed (61 Python tests passed, code 0)
- **Exit Gate Proof**: Implemented mathematically rigorous, fully explainable candidate evaluation and ranking engine (`ObjectiveEvaluator`, `RankingEngine`). Evaluated declared objectives (`Single`, `Lexicographic`, `Weighted`) over 6 circuit metrics directly extracted via `CandidateMetricsSnapshot` (swaps, CX, 2Q gates, total gates, depth, estimated duration). Duration computation enforces the Explicit Unknown Principle, failing closed when target timing is absent. Evaluated weighted scores as raw linear combinations with validated weights and IEEE-754 overflow safeguards. Partitioned eligible candidates into Pareto fronts using Deb's fast non-dominated sorting algorithm. Established an immutable 5-tier deterministic tie-breaking hierarchy (hard constraint eligibility, Pareto front index, objective score, designated baseline preference, canonical candidate ID). Preserved full explainability table in `RankingReport` and wired `BestValidSoFar` fallback to select rank #1 candidate. All 198 routing tests, 1,508 workspace tests, and 61 Python tests passed with zero errors and zero warnings. Phase 76 is complete and accepted.

### Phase 77 — Routing search validation and comparative benchmark
- **Completion Date**: 2026-11-13
- **Milestone**: Milestone M9 (`M9`) — **ACCEPTED & COMPLETED (MILESTONE M9 CLOSEOUT)**
- **Files Created**: `tests/routing/regressions/mod.rs`, `docs/routing-search-results.md`.
- **Files Modified**: `src/routing/sabre/scoring.rs`, `src/routing/sabre/heuristic.rs`, `src/routing/sabre/bidirectional.rs`, `src/routing/search/config.rs`, `src/cli/compile.rs`, `src/routing/search/objective.rs`, `tools/independent_oracle/runners/qcc_runner.py`, `tools/independent_oracle/benchmarks/routing_search.py`, `tools/independent_oracle/schema/routing_search_benchmark.schema.json`, `tools/independent_oracle/reports/routing_search_results.json`, `tests/cli.rs`, `tests/routing.rs`, `tests/routing/multi_seed.rs`, `tests/routing/sabre_heuristic.rs`, `README.md`, `docs/routing-search.md`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m09.md`](./reports/milestone-m09.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo doc --no-deps`: Passed (code 0, zero warnings)
  - `cargo test --test routing`: Passed (213/213 passed, including seeded tie-breaking and regression suites, code 0)
  - `cargo test --test cli`: Passed (51/51 passed, including 6 Phase 77 CLI tests, code 0)
  - `PATH="/home/ronanki_jitendra/rust/QCC/.venv/bin:$PATH" cargo test --no-fail-fast`: Passed (1,523 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out across 41 test targets, code 0)
  - `.venv/bin/python3 -m unittest discover -s tools/independent_oracle/tests -v`: Passed (61 Python tests passed, code 0)
  - `.venv/bin/python3 tools/independent_oracle/benchmarks/routing_search.py --cases-count 24 --trials 3`: Passed (96/96 physical circuits verified with Qiskit v2.6.2 oracle, 0 mismatches, 0 unsupported, code 0)
  - `jsonschema.validate(report, schema)`: Passed (100% adherence to `routing_search_benchmark.schema.json`)
- **Exit Gate Proof**: Successfully validated multi-candidate routing search engine (Phases 74–76) against single-candidate deterministic baseline ($B=1$) across 24 stratified corpus cases ($1\text{q}$–$7\text{q}$, linear/ring topologies, all circuit families) with 3 repeated trials per budget ($B \in \{1, 4, 8, 16\}$; 288 total compilations; 96 unique physical circuits evaluated). Implemented seeded deterministic candidate diversification via SplitMix64 64-bit hashing in `ScoreComponents::cmp_deterministic_with_seed` while preserving unseeded baseline behavior on Candidate 0. Proved on symmetric ring topologies that seeded candidates produce distinct routing trajectories. Every physical circuit passed independent Qiskit v2.6.2 oracle verification (96/96 PASS, 0 mismatches, 0 unsupported). Non-regression guarantee strictly verified: multi-candidate mode never selects a candidate strictly worse than baseline under identical criteria. Documented runtime scaling ($\approx 8.7\times$ at $B=16$), establishing the authoritative policy decision to keep deterministic single-candidate routing ($B=1$) as the universal default and multi-candidate search strictly opt-in. Milestone M9 is complete and accepted.

### Phase 78 — Benchmark-gap analysis and optimizer work selection
- **Completion Date**: 2026-11-13
- **Milestone**: Milestone M10 (`M10`)
- **Files Created**: `docs/research/optimizer-gap-analysis.md`, `docs/decisions/ADR-0005-evidence-selected-optimizer-priority.md`, `tools/independent_oracle/benchmarks/audit_two_qubit_cancellation.py`, `tools/independent_oracle/tests/test_cancellation_scanner.py`.
- **Files Modified**: `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m10.md`](./reports/milestone-m10.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo doc --no-deps`: Passed (code 0)
  - `cargo test --test routing`: Passed (213/213 passed, code 0)
  - `cargo test --test cli`: Passed (51/51 passed, code 0)
  - `PATH="/home/ronanki_jitendra/rust/QCC/.venv/bin:$PATH" cargo test --no-fail-fast`: Passed (1,523 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out across 41 test targets, code 0)
  - `.venv/bin/python3 -m unittest tools/independent_oracle/tests/test_cancellation_scanner.py -v`: Passed (7/7 Python tests passed, code 0)
  - `.venv/bin/python3 -m unittest discover -s tools/independent_oracle/tests -v`: Passed (68 Python tests passed, code 0)
  - `.venv/bin/python3 tools/independent_oracle/benchmarks/audit_two_qubit_cancellation.py`: Passed (1,080 cases audited, 165 logical cancellation pairs / 330 operations potentially removed, code 0)
- **Exit Gate Proof**: Conducted structured evidence-based gap analysis across the canonical 1,080-case verified corpus and Phase 70 Qiskit baseline (0 CX wins vs 13 Qiskit wins). Established that QCC's primary deficit is two-qubit gate count and that standard logical optimizer `O2` misses cancellations across commuting single-qubit/two-qubit gates, while `O3` topological reordering is unstable and exhibits measured regressions. Evaluated 6 candidate improvements. Audited cancellation opportunities via dedicated fail-closed read-only tool `audit_two_qubit_cancellation.py` backed by unit tests (`test_cancellation_scanner.py`), proving exactly 165 logical cancellation pairs across 82 cases (163 CX, 2 CZ; zero overlapping conflicts), representing 330 logical two-qubit operations potentially removed (326 logical CX operations and 4 logical CZ operations). Physical gate reductions after downstream basis translation and routing remain unmeasured. 49.5 microseconds is aggregate pulse-duration arithmetic under the stated 150 ns assumption, not measured makespan reduction; scheduled critical-path makespan benefit remains unverified. Reconciled preliminary 278-pair figure (identified as exploratory regex artifact). Formally documented gate identity contracts: $CX(c, t)$ requires ordered operand identity, $CZ(a, b)$ is symmetric ($CZ(a, b) \equiv CZ(b, a)$), and reversed CX operands are not identical. In `c0037`, separated measured O2-to-O3 regression (55 to 58 operations) from causal explanation (Euler single-qubit fusion synthesizing 3 rotations for isolated gates after single-qubit windows were separated by commutation reordering), and demonstrated that repeated `modified: true` reports after structural fixed point were repeated no-op/reordering reports with zero true circuit-state oscillation. Defined comprehensive commutation rules distinguishing CX from CZ. Documented ADR-0005 and a 3-phase implementation roadmap for Phases 79–81. No optimizer code was modified. All 1,523 workspace tests, 213 routing tests, 51 cli tests, and 68 Python oracle tests passed with zero errors and zero warnings. Phase 78 is complete and accepted.

### Phase 79 — Selected optimizer rule specification and local proof obligations
- **Completion Date**: 2026-11-13
- **Milestone**: Milestone M10 (`M10`)
- **Files Created**: `docs/optimizer/commutative-cancellation-spec.md`, `tests/optimizer/commutative_cancellation_spec.rs`.
- **Files Modified**: `tests/optimizer.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m10.md`](./reports/milestone-m10.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo doc --no-deps`: Passed (code 0)
  - `cargo test --test optimizer commutative_cancellation_spec`: Passed (24/24 automated algebraic rule tests passed in 0.01s, code 0)
  - `cargo test --test optimizer`: Passed (256/256 optimizer tests passed, code 0)
  - `cargo test --test routing`: Passed (213/213 passed, code 0)
  - `cargo test --test cli`: Passed (51/51 passed, code 0)
  - `.venv/bin/python3 -m unittest tools/independent_oracle/tests/test_cancellation_scanner.py -v`: Passed (7/7 Python tests passed, code 0)
- **Exit Gate Proof**: Formulated the comprehensive formal specification for Commutative Two-Qubit (CX/CZ) Cancellation (`docs/optimizer/commutative-cancellation-spec.md`) under ADR-0005. Specified the cancellation theorem as a sufficient-condition implication ($(\forall k, [G, O_k] = 0) \implies G \cdot (\prod O_k) \cdot G = \prod O_k$) applied separately to CX and CZ, explicitly documenting that individual commutation is a conservative sufficient condition, not a necessary condition for cancellation. Documented $CX(c, t)$ ordered operand identity vs $CZ(a, b)$ symmetric operand identity, complete commutation preconditions along control/target wires, impenetrable non-unitary boundaries (`Barrier`, `Measure`, `Reset`), classical hazard isolation (RAW, WAR, WAW), exact global phase preservation ($\Delta \phi = 0$), and pass diagnostic schema. Implemented 24 automated algebraic rule tests establishing executable proof obligations (`tests/optimizer/commutative_cancellation_spec.rs`), distinguishing concrete numerical matrix tests and parameter sweeps from genuinely symbolic parameter reasoning. These executable proof obligations validate the mathematical contracts and preconditions under test, but do not constitute a formal machine-checked proof of the full optimizer. Demonstrated through automated algebraic rule tests and numerical matrix checks that cancelling non-commuting gates ($R_y$, $H$, target $R_z$, control $R_x$, reversed $CX$, cross-type $CX/CZ$, $SWAP$, chained $CX$) strictly violates unitary equivalence. Calculated that reversed CX operands have Frobenius distance $\|CX(c, t) \cdot CX(t, c) - I\|_F = \sqrt{6} \approx 2.4495 > 2.0$, and verified that symmetric CZ operands satisfy $CZ(a, b) \cdot CZ(b, a) = I$. All 256 optimizer tests, 213 routing tests, 51 cli tests, and 7 Python tests passed with zero errors and zero warnings. No compiler passes or QccIR mutations were implemented in Phase 79. Phase 79 is complete and accepted.

### Phase 80 — Implement one evidence-selected optimizer improvement
- **Completion Date**: 2026-11-13
- **Status**: Completed & Accepted (Checkpoints: `789cb17`, `9cc0e11`, `6a6dc97`)
- **Milestone**: Milestone M10 (`M10`)
- **Files Created**: `src/optimizer/passes/commutative_cancellation.rs`, `tests/optimizer/commutative_cancellation.rs`.
- **Files Modified**: `src/optimizer/passes/mod.rs`, `src/optimizer/config.rs`, `src/optimizer/pipeline.rs`, `src/lib.rs`, `tests/optimizer.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m10.md`](./reports/milestone-m10.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo doc --no-deps`: Passed (code 0)
  - `cargo test --test optimizer`: Passed (288/288 optimizer tests passed in 0.34s, code 0)
  - `cargo test --test optimizer commutative_cancellation::`: Passed (32/32 integration tests passed, code 0)
  - `cargo test --test optimizer commutative_cancellation_spec::`: Passed (24/24 Phase 79 rule tests passed, code 0)
  - `cargo test --test routing`: Passed (213/213 passed, code 0)
  - `cargo test --test cli`: Passed (51/51 passed, code 0)
  - `PATH="/home/ronanki_jitendra/rust/QCC/.venv/bin:$PATH" cargo test`: Passed (1,583 passed across 41 test binaries; 0 failed; 0 ignored; code 0)
  - `.venv/bin/python3 -m unittest discover tools/independent_oracle/tests -v`: Passed (68/68 Python tests passed, code 0)
- **Exit Gate Proof**: Implemented `CommutativeTwoQubitCancellationPass` in `src/optimizer/passes/commutative_cancellation.rs` in accordance with the Phase 79 specification and ADR-0005. Pass implements forward topological DAG reachability, greedy non-overlapping pair consumption, exact ordered operand matching for $CX(c, t)$, symmetric normalized operand matching for $CZ(a, b)$, and fail-closed termination on non-unitary boundaries (`Barrier`, `Measure`, `Reset`), classical hazards (`Classical`), uncatalogued gates, and non-commuting operations. Integrated the pass into `src/optimizer/config.rs` under an explicit opt-in flag `enable_commutative_cancellation: bool` defaulting to `false`, guaranteeing zero behavioral drift in existing compiler optimization levels (`O1`, `O2`, `O3`) pending Phase 81 independent oracle benchmark validation. Authored 32 automated integration tests in `tests/optimizer/commutative_cancellation.rs`, verifying positive cancellations (adjacent, separated across commuting rotations, disjoint wires, shared-control, shared-target, symmetric CZ), negative rejections (reversed CX, cross-type, non-commuting rotations, barriers, measurements, resets), chain parity (odd chains leave 1 gate, even chains leave 0 gates), idempotence (second pass run reports `modified == false` with 0 operations removed), bit-for-bit unitary equivalence ($\Delta \phi = 0.0, atol < 10^{-12}$), pipeline integration, multiple independent cancellation opportunities, post-mutation DAG validity (`circuit.validate()`), execution determinism across repeated runs, explicit global phase preservation, transactional rollback on mid-flight failure, classical hazards (RAW, WAR, WAW), and uncatalogued gate fail-closed blocking. Preserved all 24 Phase 79 automated rule tests in `tests/optimizer/commutative_cancellation_spec.rs` bit-for-bit. All workspace quality gates passed with zero warnings and zero errors. Phase 80 is complete and accepted.

### Phase 81 — Independent optimizer validation and release decision
- **Completion Date**: 2026-11-13
- **Status**: Completed & Accepted (Release Decision: Keep Opt-In)
- **Milestone**: Milestone M10 (`M10`) — **MILESTONE M10 COMPLETED & ACCEPTED**
- **Files Created**: `tools/independent_oracle/benchmarks/optimizer_validation.py`, `tools/independent_oracle/benchmarks/verify_control_a.py`, `tools/independent_oracle/schema/optimizer_validation.schema.json`, `tools/independent_oracle/tests/test_optimizer_validation_benchmark.py`, `tools/independent_oracle/reports/optimizer_validation_aggregate.json`, `tools/independent_oracle/reports/optimizer_validation_trials.jsonl`, `tools/independent_oracle/reports/control_a_verification_results.json`.
- **Files Modified**: `src/cli/compile.rs`, `tests/cli.rs`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m10.md`](./reports/milestone-m10.md)
- **Verification Commands Executed**:
  - `cargo fmt --check`: Passed (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed (code 0)
  - `cargo doc --no-deps`: Passed (code 0)
  - `cargo test --test cli -- test_cli_compile_enable_commutative_cancellation`: Passed (2/2 CLI tests passed, code 0)
  - `cargo test --test cli`: Passed (53/53 passed, code 0)
  - `cargo test --test optimizer`: Passed (288/288 passed, code 0)
  - `PATH="/home/ronanki_jitendra/rust/QCC/.venv/bin:$PATH" cargo test`: Passed (1,585 passed across 41 test binaries; 0 failed; 0 ignored; code 0)
  - `.venv/bin/python3 -m unittest discover tools/independent_oracle/tests -v`: Passed (76/76 Python tests passed in 44.987s, code 0)
  - `PYTHONPATH=tools/independent_oracle .venv/bin/python3 tools/independent_oracle/benchmarks/optimizer_validation.py`: Passed (130 circuits evaluated with 3 repeated trials each, 130/130 independent oracle PASS, schema validated, code 0)
  - `PYTHONPATH=tools/independent_oracle .venv/bin/python3 tools/independent_oracle/benchmarks/verify_control_a.py`: Passed (130/130 Control A representative physical circuits verified via Qiskit oracle in 42.90s, 100% ADR-0001 compliance, code 0)
- **Exit Gate Proof**: Successfully executed independent comparative benchmark evaluating `CommutativeTwoQubitCancellationPass` (Phase 80) against the control baseline across 130 canonical circuits (all 82 positive cancellation opportunity cases across 4 families + 48 stratified controls across 4 zero-opportunity families, covering 1q–7q and both linear and ring topologies) with 3 repeated timing trials per configuration. Wired `--enable-commutative-cancellation` CLI flag in `src/cli/compile.rs` (default `false`) with full end-to-end integration tests. Level A evaluation confirmed 126 logical operations (63 pairs) removed across 60 circuits, zero operations removed on control circuits (0 false positives), and conservative fail-closed rejection on 22 potential pattern cases. Level B evaluation proved 538 net physical gates saved and 160 net two-qubit gates saved across 59 improved circuits, with 10 circuits reducing router SWAPs (up to 5 SWAPs saved) and 3 circuits exhibiting minor routing regressions (+1 to +4 SWAPs) due to front-layer DAG perturbation on dense ring topologies. The 378 non-two-qubit reduction is classified as an "Observed aggregate reduction; exact stage-level causal attribution unavailable" (with qualitative drivers identified as unblocked downstream rotation merges, Euler single-qubit fusions, and eliminated router SWAP decomposition pulses). Level C evaluation verified 100% semantic equivalence and 100% ADR-0001 clean-ancilla compliance across all physical outputs via the independent Qiskit oracle (260/260 PASS: 130 Treatment B + 130 Control A, zero failures, zero mismatches, zero unsupported). Compilation overhead was measured at 1.00x runtime multiplier (mean pass duration: 0.15 ms). In strict compliance with evidence-based governance, the outcome is formally classified as `C_MIXED_RESULT`, and the authoritative release decision is to retain `enable_commutative_cancellation` as an opt-in capability (default `false`) pending future routing/optimizer co-design or topology-aware thresholding. Milestone M10 is complete and accepted.

### Phase 82–84 (Milestone M11) — Bounded Hardware Profiles (SKIPPED)
- **Status**: Explicitly SKIPPED per documented project governance decision.
- **Milestone**: Milestone M11 (`M11`)
- **Note**: Milestone M11 was optional subject to post-M10 go/no-go evaluation. Project governance formally decided to skip Milestone M11 and proceed directly to Milestone M12 (Phase 85).

### Phase 85 — Integrated upgrade acceptance and roadmap closeout
- **Completion Date**: 2026-11-13
- **Status**: Completed & Accepted (Roadmap v3.1 Closeout Complete)
- **Milestone**: Milestone M12 (`M12`) — **MILESTONES M7–M10 & M12 COMPLETED & ACCEPTED**
- **Files Created**: `tests/compiler/acceptance.rs`, `examples/commutative_cancellation.qasm`.
- **Files Modified**: `tests/compiler_end_to_end.rs`, `README.md`, `docs/roadmap/phases-060-085.md`, `docs/roadmap/phase-index.md`, `docs/project-state/progress.md`.
- **Milestone Report**: [`docs/project-state/reports/milestone-m12.md`](./reports/milestone-m12.md)
- **Verification Commands Executed**:
  - `cargo clean`: Purged 20,210 files (7.0 GiB) cleanly (code 0)
  - `cargo build --all-targets`: Built from scratch offline in 57.88s with zero warnings (code 0)
  - `cargo run --bin qcc -- --version`: Emitted `qcc 0.1.0` (code 0)
  - `cargo fmt --check`: Passed with zero diffs (code 0)
  - `cargo clippy --all-targets -- -D warnings`: Passed with zero warnings (code 0)
  - `cargo doc --no-deps`: Generated rustdoc in 11.04s with zero warnings (code 0)
  - `cargo run --example bell` & `cargo run --example qasm`: Executed cleanly (code 0)
  - `PATH="/home/ronanki_jitendra/rust/QCC/.venv/bin:$PATH" cargo test --all-targets`: Passed (1,589 passed across 42 test binaries; 0 failed; 0 ignored; 0 filtered out; code 0)
  - `.venv/bin/python3 tools/independent_oracle/ci_check.py --stage core --artifact-dir target/oracle_core_artifacts`: Passed in 41.431s (code 0; 10/10 canonical cases, 10 schemas, 5 QASM fixtures, 77 Python oracle unit tests)
  - `.venv/bin/python3 tools/independent_oracle/ci_check.py --stage campaign --benchmark-trials 2 --artifact-dir target/oracle_campaign_artifacts`: Passed (code 0; 1,080/1,080 corpus cases, 40/40 fault injection mutations caught across 17 families, 18 baseline smoke workloads)
  - End-to-end integration examples EX-1 to EX-6 executed cleanly, with independent Qiskit statevector verification (`compare_logical_vs_physical`) confirming PASS (max amplitude error: $3.40 \times 10^{-16}$, 100% ADR-0001 clean-ancilla compliance)
- **Exit Gate Proof**: Successfully executed all ten acceptance work packages (WP-A through WP-J) defining the Phase 85 integrated upgrade milestone. Revalidated cleaned-artifact offline compilation, full Rust lint/format/doc/test gates (1,589 Rust tests, 77 Python tests, zero errors, zero warnings), independent oracle core gate (100% schema and canonical case compliance), full campaign gate (1,080/1,080 cases, 40/40 fault injection mutations), CI failure-artifact retention (30 days retention, verified Frobenius error $\sqrt{6} \approx 2.4495$ on reversed-CX mutation), pass diagnostics (EX-1), multi-candidate routing search (EX-2), evidence-selected optimizer integration (EX-3, EX-4, EX-5, EX-6), and comprehensive README documentation refresh. Classified all evidence into Category A (historical preserved), Category B (revalidated), and Category C (known limitations). Formally stated anti-overclaim boundaries and deferred features. Milestone M12 is complete and accepted, concluding Roadmap v3.1.

---

## Post-v0.2.0 Focused Optimization Work Packages (WP0–WP4)

### WP0 — Read-Only CX Gap Diagnosis & Baseline Freeze
- **Completion Date**: 2026-11-14
- **Status**: Completed & Frozen
- **Scope**: Diagnostic analysis of the +117 excess CX gates (+44.8%) emitted by QCC vs. Qiskit O2 across the 18 Phase 70 matched-basis workloads.
- **Key Findings**:
  - Exact 4-bucket decomposition: Bucket A (intrinsic CX/CZ) = 159 CX (42.06%); Bucket B (logical SWAPs synthesized to 3 CX) = 66 CX (17.46%); Bucket C (router SWAPs synthesized to 3 CX) = 153 CX (40.48%); Bucket D (direction/residual) = 0 CX.
  - 56.4% of excess CX (+66 CX) came from decomposing explicit logical `swap` gates into 3 CX instead of eliding them into the layout permutation.
  - Frozen baseline: 378 QCC CX vs 261 Qiskit CX (Win/Tie/Loss: 0 / 5 / 13).

### WP1 — Logical SWAP Elision (`--elide-swaps`, ADR-0006)
- **Completion Date**: 2026-11-14
- **Status**: Completed & Accepted (Committed locally at `b8f5a6a`)
- **Scope**: Architectural specification (ADR-0006), Rust implementation (`src/optimizer/passes/logical_swap_elision.rs`), and pipeline integration.
- **Key Deliverables**:
  - Removes explicit `Gate::Swap` gates and tracks virtual wire permutation $\pi_{\text{elided}}$.
  - Composes final compilation layout as $L_{\text{final}} = L_{\text{router}}(\pi_{\text{elided}})$.
  - Preserves 100% ADR-0001 clean-ancilla zero-state compliance on unused physical qubits.
  - Comprehensive unit, property (`proptest`), and negative fault-injection tests.

### WP2 — Multi-Candidate SABRE Diversification
- **Completion Date**: 2026-11-14
- **Status**: Completed & Accepted (Committed locally at `845e23e`)
- **Scope**: Diversified Candidate $i \ge 1$ exploration using identity and SplitMix64-seeded random initial layouts with scheduled lookahead sizes, weights, and decay factors, while preserving Candidate 0 as the bit-for-bit identical deterministic baseline.
- **Key Deliverables**:
  - Diversified schedules in `src/routing/search/config.rs`.
  - Invariant preserved: $B=1$ bit-for-bit identical to baseline.
  - On dense workloads (`c0069`), $B=16$ router SWAPs dropped from 14 to 12 (-14.3%, -6 CX).

### WP3 — Matched-Basis Re-Benchmark & Oracle Verification
- **Completion Date**: 2026-11-14
- **Status**: Completed & Accepted
- **Scope**: Re-benchmarked all 18 Phase 70 workloads × 5 trials against Qiskit O2 across Config A (`elide`, $B=1$), Config B (`elide`, $B=4$), and Config C (`elide`, $B=16$).
- **Key Deliverables**:
  - Config A ($B=1$): Emitted 330 CX (-48 CX vs WP0, closing 41.0% of the entire QCC deficit) with 0 regressions and 100% independent oracle pass (90/90 trials).
  - Config B ($B=4$): Emitted 321 CX (-57 CX vs WP0, closing 48.7% of deficit).
  - Config C ($B=16$): Emitted 318 CX (-60 CX vs WP0, closing 51.3% of deficit).
  - Pre-registered adoption rules evaluated: `elide_swaps` promoted to default `true`; $B=1$ retained as default (`--routing-candidates` remains opt-in).

### WP4 — Apply Pre-Registered Defaults, Documentation Refresh & Tag `v0.3.0`
- **Completion Date**: 2026-11-14
- **Status**: Completed & Accepted (Release `v0.3.0`)
- **Scope**: Promoted `elide_swaps` to default `true` across `CompilerConfig`, `OptimizerConfig`, and CLI; added `--no-elide-swaps` for explicit opt-out; refreshed `README.md` and documentation; validated all Rust and Oracle CI gates; tagged `v0.3.0` locally.

---

## Post-v0.3.0 KAK Resynthesis, Large Topologies & PyO3 Integration (WP5–WP8 / `v0.4.0`)

### WP5a — Read-Only Post-v0.3.0 Re-Entry & KAK 2Q Block Audit
- **Completion Date**: 2026-12-17
- **Status**: Completed (Read-Only Audit)
- **Key Findings**:
  - Post-routing Stage 4.5 (after router SWAP expansion and direction correction) yielded `81` contiguous `>= 2-CX` two-qubit blocks across 13/18 Phase 70 workloads (`240 -> 203 CX`, `-37 CX` / `-11.2%` theoretical yield vs. only `6 CX` pre-routing).
  - Verified little-endian `|q1, q0>` matrix convention in `src/quantum/gate_matrix.rs` (`kron_2x2(q1_mat, q0_mat)`).

### WP6a — Pure-Rust U(4) KAK Decomposition Core (`ADR-0007`)
- **Completion Date**: 2026-12-17
- **Status**: Completed & Committed (`2798750`)
- **Key Deliverables**:
  - Authored `docs/decisions/ADR-0007-kak-two-qubit-resynthesis.md`.
  - Extended `Matrix4x4` (`det`, `scale`, `sub`, `transpose`, `is_finite`) with zero new Cargo dependencies.
  - Implemented `src/synthesis/kak.rs` (`KakSynthesizer`) with $U(4) \to SU(4)$ normalization, Magic-basis $4 \times 4$ Jacobi joint diagonalization (handling degenerate eigenspaces cleanly), Weyl chamber canonicalization, `0/1/2/3-CX` directed synthesis (`C0T1`/`C1T0`), and fail-closed `4x4` verification (`<= 1e-11`).
  - Verified all boundary gate classes (`I`, `CX`, `CZ`, `iSWAP`, `SWAP`, `sqrt(SWAP)`, `02_cx_both_directions`) and `>= 500` `proptest` $U(4)$ circuits (worst max-element error `1.000376e-14`) across `1,624` Rust tests.

### WP6b — Stage 4.5 Post-Routing KAK 2Q Block Consolidation (`--kak-resynthesis`)
- **Completion Date**: 2026-12-17
- **Status**: Completed & Committed (`43212bc`)
- **Key Deliverables**:
  - Implemented `KakResynthesisPass` (`src/optimizer/passes/kak_resynthesis.rs`) collecting maximal convex 2Q blocks (fail-closed on hazards, non-unitaries, and third-qubit dependencies) and wired Stage 4.5 in `src/compiler/pipeline.rs` (`--kak-resynthesis`, initially opt-in `false`).
  - Verified full 1,080-circuit Qiskit oracle sweep with `--kak-resynthesis`: `1,080 / 1,080 PASS`, `-2,010 CX` total saved (`0` regressions), 100% ADR-0001 clean ancillas.

### WP7a — Grid & Heavy-Hex `27q`/`65q`/`127q` Presets + >16q Verification Handling
- **Completion Date**: 2026-12-17
- **Status**: Completed & Committed (`7c3dc81`)
- **Key Deliverables**:
  - Added deterministic graph-verified topology builders (`grid_coupling`, `heavy_hex_27`, `heavy_hex_65`, `heavy_hex_127`) in `src/target/topologies.rs` and CLI presets (`grid:<R>x<C>`, `heavy_hex_27`, `heavy_hex_65`, `heavy_hex_127`) with unknown calibration/timing kept `None`.
  - Fixed `> 16` qubit verification handling (`skipped_exceeds_qubit_limit` rather than `Passed`, panic, or OOM) while keeping `TargetLegalityValidator` mandatory, plus batched KAK and SABRE speedups.

### WP7b — Isolated PyO3 FFI Crate & Qiskit 2.6 `PassManagerStagePlugin` (`ADR-0008`)
- **Completion Date**: 2026-12-17
- **Status**: Completed & Committed (`3b8f4f6`)
- **Key Deliverables**:
  - Authored `docs/decisions/ADR-0008-pyo3-qiskit-plugin.md`.
  - Created standalone `crates/qcc-python/` (`[workspace]` isolated `cdylib` crate + `qcc_py` Python package) exposing `compile_circuit`, `compile_qasm`, `CompiledCircuitResult`, `QccTranspilePass`, `compile_with_qcc`, and `QccRoutingStagePlugin` (`routing_method="qcc"`), leaving root `qcc` 100% pure Rust.
  - Verified all 18 Phase 70 workloads (`max_err < 1e-12`), `routing_method="qcc"`, fail-closed guards, and 27q/65q in-process compilation.

### WP8a — Apples-to-Apples In-Process Benchmarks & Full Oracle Campaign
- **Completion Date**: 2026-12-17
- **Status**: Completed & Verified
- **Key Findings**:
  - **Phase 70 Matched-Basis (`18` workloads × `5` trials, in-process `{rz, sx, cx}`)**:
    - `v0.3.0` (`B=1`, `kak=False`): `330 CX`, depth `690`, `4.20 ms` med rust (`4.74 ms` full Python), W/T/L `0/7/11`, `100%` oracle pass.
    - `v0.4.0` (`B=1`, `kak=True`): `293 CX` (`-37 CX`, `-11.2%`, `0` regressions), depth `774`, `4.39 ms` med rust (`4.98 ms` full Python, `1.05x` baseline; `2.74x` / `2.42x` faster than Qiskit O2 `12.04 ms`), W/T/L `0/10/8`, `100%` oracle pass.
    - Opt-in `KAK B=4`: `278 CX` (`-52 CX`), depth `730`, `11.28 ms` med rust (`11.91 ms` Python), W/T/L `0/12/6`, `100%` oracle pass.
  - **Heavy-Hex `27q` / `65q` / `127q` In-Process Scaling (`3` trials each)**:
    - `heavy_hex_27` (`200` in CX): QCC KAK `1,451 CX` / `248.5 ms` Python (`239.1 ms` rust) vs. Qiskit O2 `1,386 CX` / `59.9 ms` (`+4.7%` CX).
    - `heavy_hex_65` (`500` in CX): QCC KAK `6,409 CX` / `1,713.0 ms` Python (`1,655.0 ms` rust) vs. Qiskit O2 `6,379 CX` / `160.4 ms` (`+0.47%` CX).
    - `heavy_hex_127` (`1,000` in CX): QCC KAK `20,004 CX` / `12,477.8 ms` Python (`12,355.3 ms` rust) vs. Qiskit O2 `19,634 CX` / `560.3 ms` (`+1.88%` CX).
  - Pre-registered ADR-0007 promotion rule satisfied on all 4 criteria.

### WP8b — Default Promotion (`kak_resynthesis = true`), Version Alignment (`0.4.0`) & Tag `v0.4.0`
- **Completion Date**: 2026-12-17
- **Status**: Completed & Accepted (Release `v0.4.0`)
- **Scope**: Promoted `kak_resynthesis` to default `true` (`false` at `-O0` / `O0` unless requested; `--no-kak-resynthesis` opt-out); aligned root `qcc` and `crates/qcc-python` versions to `0.4.0`; updated `ADR-0007`, `README.md`, and `progress.md`; passed all 6 verification gates; committed (`1fafedb`) and tagged `v0.4.0` locally.

---

## Post-v0.4.0 Large-Circuit Performance Overhaul (WP9–WP12 / `v0.5.0`)

### WP9 — Read-Only Stage & Inner-Loop Latency Profiling (`27q` / `65q` / `127q`)
- **Completion Date**: 2026-12-17
- **Status**: Completed (Read-Only Profiling)
- **Key Findings**:
  - Identified that Stage 3 (`Placement + SABRE`) consumed `85.05%` (`12,172 ms`) of `heavy_hex_127` compile time (`WeightedPlacer`: `7,597.59 ms` / `53.09%`; 6-pass SABRE loop: `5,003.77 ms` / `34.96%` due to per-SWAP `target.combined_coupling_graph()`, `StableDiGraph` mutation inside discarded rounds, per-gate `SabreFrontier` cloning in `LookaheadSet::build`, and `BTreeMap`/`BTreeSet` inner loops).
  - Identified Stage 1 `O2` (`1,874.74 ms`) and Stage 4.5 `cleanup_consecutive_rotations` (`RotationMergePass` + `OneQubitFusionPass` per-window `StableDiGraph` rebuilds) as the remaining post-routing bottleneck.

### WP10 & WP10b — Flat-Array Placement, Zero-Clone SABRE & Audit Fixes
- **Completion Date**: 2026-12-18
- **Status**: Completed & Committed (`7e661fb`)
- **Key Deliverables**:
  - Rewrote `WeightedPlacer` (`src/routing/placement/weighted.rs`) using reusable dense `Vec` buffers (`PlacementScratch`) and incremental `logical_affinity` updates without inner-loop `BTreeMap`/`BTreeSet` allocations.
  - Added `src/routing/sabre/fast.rs` (`FastTargetCache`, `FastIndexedCircuit`, `fast_route_single_pass`, `evaluate_metrics_from_events`, `materialize_routed_circuit`) with flat-array frontiers, epoch-stamped zero-clone `LookaheadSet` traversal, in-place dense layout tracking, and deferred DAG materialization exclusively for the winning forward pass; removed `target.combined_coupling_graph()` from `src/routing/swap_insertion.rs`.
  - Resolved WP10-Audit items: fixed trailing 0-qubit `Operation::Classical` depth in `evaluate_metrics_from_events`, documented dual-implementation parity in `src/routing/sabre/mod.rs`, added differential parity + hazard + strictly directed target tests (`tests/routing/fast_sabre.rs`), and verified `36/36` byte-identical QASM/layout outputs on Phase 70 (`1,640` Rust tests, `82` Python oracle tests).
  - Reduced `heavy_hex_127` total CLI compile time from `v0.4.0` to `3,022.27 ms` (`Stage 3 = 465.07 ms`, `Stage 1 = 1,874.74 ms`, `Stage 4.5 = 395.45 ms`).

### WP11 — Batched Stage 1/2/4/4.5 DAG Rewrites & Zero-Clone Scans
- **Completion Date**: 2026-12-18
- **Status**: Completed & Committed (`907a1ef`)
- **Key Deliverables**:
  - Batched disjoint rewrites into single `CircuitTransaction::replace_sequences_batch` rebuilds with lazy transaction creation across `RotationMergePass`, `OneQubitFusionPass`, `IdentityEliminationPass`, `InverseCancellationPass`, and `KakResynthesisPass`.
  - Threaded `CircuitMetrics` across `OptimizerPipeline` steps, skipping redundant `validate()` / `CircuitMetrics::compute` / cloning when passes are unmodified.
  - Optimized `CircuitGraph` (`deterministic_topological_order` via dense `Vec` + `BinaryHeap<Reverse<OperationId>>`, zero-alloc `adjacent_quantum_successor` / `adjacent_quantum_predecessor` / `validate_wire_edges` / `critical_path_depth`, pre-sized `rebuild_from_ordered_nodes`, zero-`HashSet` `<=2q` gate checks in `validation.rs`), added fast-path skips for zero-SWAP `elide_logical_swaps` and all-legal Stage 4 `TwoQubitDirectionCorrector` / `BasisTranslationEngine` passes, and added `tests/optimizer/batched_rewrites.rs`.
  - Achieved uncontended pure-Rust release compile times of `33.18 ms` (`heavy_hex_27`), `152.75 ms` (`heavy_hex_65`), and `621.72 ms` (`heavy_hex_127`, `23x` vs WP9 `v0.4.0`), passing `1,644 / 1,644` Rust tests, `7 / 7` pytest, and `82 / 82` Python oracle unit tests.

### WP11.5 — Two-Tier Verification Policy & Post-v0.4.0 Rules Refresh
- **Completion Date**: 2026-12-18
- **Status**: Completed & Committed (`7c84b00`)
- **Scope**: Updated `.agents/workflows/qcc-phase-execution.md`, `.agents/rules/qcc-project-invariants.md`, and `AGENTS.md` to establish Tier 1 (fast iteration gate: `fmt`, `clippy`, targeted module tests) vs. Tier 2 (full milestone/release gate: full 42-binary `cargo test`, `cargo doc`, `maturin` + `pytest`, `ci_check.py --stage core`, `ci_check.py --stage campaign`) and refreshed governance rules to the `v0.4.0+` baseline.

### WP12 — Version `0.5.0`, Final In-Process Benchmarks, Tier 2 Release Gate & Tag `v0.5.0`
- **Completion Date**: 2026-12-18
- **Status**: Completed & Accepted (Release `v0.5.0`)
- **Key Deliverables & Evidence**:
  - Aligned root `qcc` and `crates/qcc-python` (`qcc-py`) package versions to `0.5.0` and rebuilt release artifacts (`qcc 0.5.0`, `qcc-py 0.5.0`).
  - **Suite 1 (Phase 70, 18 workloads × 5 trials, `qcc-py 0.5.0` vs. Qiskit `2.6.2` O2)**:
    - `QCC B=1 (KAK ON)` preserved exact `293 CX` (`18/18` PASS, worst error `8.51e-16`), achieving `2.92 ms` median pure Rust (`3.55 ms` Python; `83.45 ms` / `99.13 ms` sum) vs. `14.18 ms` median (`223.88 ms` sum) for Qiskit O2 (`4.86x` / `3.99x` faster median).
    - `QCC B=4 (KAK ON)` preserved `278 CX` (`18/18` PASS, worst error `8.85e-16`) at `6.52 ms` median rust (`7.20 ms` Python).
  - **Suite 2 (Heavy-Hex `27q` / `65q` / `127q` × 3 trials, `qcc-py 0.5.0` vs. Qiskit `2.6.2` O2)**:
    - `heavy_hex_27`: `1,451 CX`, `45.1 ms` rust / `59.7 ms` Python (`5.30x` vs `v0.4.0` `239.1 ms`, faster than Qiskit O2 `65.1 ms`), `100%` legal.
    - `heavy_hex_65`: `6,409 CX`, `186.2 ms` rust / `236.5 ms` Python (`8.89x` vs `v0.4.0` `1,655.0 ms`, faster pure-Rust than Qiskit O2 `193.1 ms`), `100%` legal.
    - `heavy_hex_127`: `20,004 CX`, `855.8 ms` rust / `1,028.6 ms` Python (`14.44x` vs `v0.4.0` `12,355.3 ms`; Qiskit O2 `792.6 ms`), `100%` legal.
  - Refreshed `README.md` and `docs/project-state/progress.md`, executed the full Tier 2 Release Gate, committed locally, and created annotated tag `v0.5.0` (`1c2600c`); CI `clippy::needless_late_init` fix pushed on `de49dad`.

### WP13 & WP14 — Compact `RzSx` Synthesis, Batched Post-KAK 1Q Fusion & `v0.5.1`
- **Completion Date**: 2026-12-18
- **Status**: Completed & Accepted (Release `v0.5.1` — WP13 committed `06c97e5`; Tier 2 verified: `fmt`, `clippy -D warnings -W clippy::needless-late-init`, `cargo doc`, `1,647 / 1,647` Rust tests, `7 / 7` pytest, `ci_check.py --stage core`, and `ci_check.py --stage campaign` `1,080/1,080` + `40/40` + `72/72`)
- **Key Deliverables & Evidence**:
  - Implemented compact `0/1/2-sx` `SingleQubitBasis::RzSx` synthesis (`src/synthesis/single_qubit.rs`) with zero-angle / $2\pi$-spinor `rz` elision (`[]`, `[rz]`, `[rz?, sx, rz?]`, `[sx, sx, rz?]`, and 5-gate fallback) and strict `< 1e-12` equivalence checking.
  - Extended `OneQubitFusionPass` (`src/optimizer/passes/one_qubit_fusion.rs`) with native target basis mode (`with_native_basis`, `with_target`), strict `(gate_count, sx_count)` reduction checks, and `sx`/`sxdg`/`u`/`u3` extraction; wired Stage 4.5 `cleanup_native_single_qubit_chains` right after `KakResynthesisPass` in `src/compiler/pipeline.rs`.
  - Updated `docs/decisions/ADR-0007-kak-two-qubit-resynthesis.md` and aligned versions to `0.5.1` (`qcc 0.5.1`, `qcc-py 0.5.1`).
  - **WP14 Uncontended In-Process Benchmarks (`wp14_inprocess_results.json`)**:
    - **Phase 70 (`18` workloads × `5` trials)**: `KAK ON B=1` kept `293 CX` while dropping depth `774 -> 601` (`-22.4%`) at `2.64 ms` med rust / `3.25 ms` Python (`4.98x` / `4.05x` faster than Qiskit `2.6.2` O2 `13.16 ms`, worst error `9.23e-16`, `18/18` PASS); `B=4` kept `278 CX` while dropping depth `730 -> 575`; `KAK OFF` dropped `690 -> 565`.
    - **Heavy-Hex (`3` trials each)**: `27q` depth `665 -> 592` (`37.7 ms` rust / `51.0 ms` Python, `1,451 CX`, legal); `65q` depth `1,406 -> 1,298` (`211.2 ms` rust / `258.9 ms` Python, `6,409 CX`, legal); `127q` depth `3,425 -> 3,237` (`802.9 ms` rust / `902.3 ms` Python, `20,004 CX`, legal).

---

## Roadmap v4.0 — Stage `V4-S01` (`Phases 86–91`, Release `v0.6.0`)

- **Completion Date**: 2026-12-19
- **Status**: Completed & Verified Locally (Annotated tag `v0.6.0`)
- **Commit Ledger**:
  - Planning Docs: `72ad302` (`docs/roadmap/roadmap-v4.0.md`, `docs/roadmap/v4/S01_tasks.md`)
  - **Phase 86 (`ac347ee`)**: Zero-dependency offline `harness = false` microbenchmark & allocation baseline (`benches/v4_s01_baseline.rs`, `docs/benchmarks/v4_s01_baseline.md`)
  - **Phase 87 (`38ad71c`)**: Threshold-gated `Rayon` parallelism (`parallel` feature default-on, `--no-default-features` clean) in `WeightedPlacer` (`6.54×` on `127q`: `52.21 → 7.99 ms`) and `MultiCandidateSearchRunner` (`2.1×–2.9×` at `B=4` across `12q–127q`), `--threads <N>`, `run_in_thread_pool`, and byte-identical determinism tests (`tests/routing/parallel_determinism.rs`)
  - **Phase 88 (`bc319dd`)**: Pure-safe-Rust bounded deterministic `VF2Layout` & `VF2PostLayout` (`src/routing/placement/{vf2.rs,vf2_post.rs}`, `tests/routing/vf2_layout.rs`), `0`-SWAP embeddable subgraphs, `< 5 ms` degree-sequence pre-pruning abort on dense `127q`/`K_5`, calibration-scored remapping updating ops + `initial`/`final` layouts, explicit `None` for uncalibrated targets
  - **Phase 89 (`631c448`)**: Opt-in top-K post-KAK candidate scoring (`--score-after-kak`, `--post-kak-top-k <K>`, `PostKakCandidateScore`, zero duplicate Stage 4/4.5 work on winner, `tests/compiler/post_kak_scoring.rs`)
  - **Phase 90 (`a66163a`)**: Batched `u16` opcode PyO3 FFI (`crates/qcc-python/src/ffi_buffer.rs`, `compile_circuit_batched`), GIL release via PyO3 `0.29.0` `py.detach(...)`, singleton Qiskit gate reconstruction, V4-S01 kwargs, and GIL concurrency proof (`10/10` pytest)
  - **Phase 91 (`v0.6.0`)**: Version bump (`qcc 0.6.0`, `qcc-py 0.6.0`), uncontended Suite 1 & Suite 2 benchmarks, docs refresh, full Tier 2 Release Gate, local commit & annotated tag `v0.6.0`
- **Uncontended `v0.6.0` Benchmark Evidence (`target/v4_s01_v060_bench/v060_inprocess_results.json`)**:
  - **Suite 1 — Phase 70 (`18` workloads × `5` trials, `{rz, sx, cx}`, `18/18` Qiskit `Statevector` `< 1e-12` + ADR-0001)**:
    - `B=1 (KAK OFF)`: `330 CX`, depth `565`, `2.59 ms` med rust / `3.16 ms` Py, W/T/L `0/7/11`, worst err `5.01e-16`
    - `B=1 (KAK ON, default)`: `293 CX`, depth `601`, `2.72 ms` med rust / `3.38 ms` Py (`5.79×` / `4.66×` faster than Qiskit O2 `15.75 ms`), W/T/L `0/10/8`, worst err `9.23e-16`
    - `B=4 (KAK ON)`: `278 CX`, depth `575`, `5.83 ms` med rust / `6.51 ms` Py, W/T/L `0/12/6`, worst err `6.41e-16`
    - `B=4 (KAK ON + score_after_kak=True)`: **`266 CX`** (`+5 CX` vs Qiskit O2 `261`), depth `597`, `7.25 ms` med rust / `8.04 ms` Py (`212.71 ms` / `227.25 ms` sum vs `252.62 ms` Qiskit O2), W/T/L **`3/10/5`** (`c0034`, `c0036`, `c0074` wins), worst err `6.41e-16`
  - **Suite 2 — Heavy-Hex (`3` trials each, `{rz, sx, cx}`, `100%` legal, `skipped_exceeds_qubit_limit`)**:
    - `heavy_hex_27`: `B=1` `1,451 CX / d 592` (`43.4 / 53.2 / 9.7 ms`); `B=4` **`1,441 CX / d 521`** (`50.7 / 59.0 / 8.4 ms`); Qiskit O2 `1,386 CX / d 523` (`64.4 ms`)
    - `heavy_hex_65`: `B=1` `6,409 CX / d 1,298` (`231.5 / 265.4 / 34.0 ms`); `B=4` **`6,383 CX / d 1,309`** (`261.1 / 298.1 / 31.0 ms`); Qiskit O2 `6,379 CX / d 1,246` (`199.6 ms`)
    - `heavy_hex_127`: `B=1` `20,004 CX / d 3,237` (`849.3 / 919.2 / 69.8 ms`, marshaling `-29.8%` vs `v0.5.1` `99.4 ms`); `B=4` **`19,995 CX / d 2,680`** (`1,184.9 / 1,263.1 / 78.7 ms`); Qiskit O2 `19,634 CX / d 2,480` (`839.8 ms`)

---

## Roadmap v4.0 — Stage `V4-S02` (`Phases 92–97`, Release `v0.6.5`)

- **Completion Date**: 2026-12-19
- **Status**: Completed & Verified Locally (Annotated tag `v0.6.5`)
- **Commit Ledger**:
  - **Phase 92 (`c634f68`)**: `ADR-0009` (`docs/decisions/ADR-0009-fractional-native-kak.md`), `docs/roadmap/v4/S02_tasks.md` (`36` tasks / `144` checks), `ParameterDomain::Interval` fail-closed legality (`T0008`), `matrix_rzz`/dispatch (`GateCatalog::lookup("rzz").is_none()` preserved), and Heron `heavy_hex_133` (`133q`, `150` edges), `heavy_hex_156` (`156q`, `176` edges), `*_fractional`, and `heron_line_5_fractional` presets (`None` timing/error)
  - **Phase 93 (`507a5e0`)**: Pure-Rust `CZ`-native KAK lowering (`0/1/2/3-CZ`, `1,000`-case $U(4)$ worst err `2.291643e-15`, `-46` 1Q gates) and direct `CZ`-only SWAP routing in `src/routing/sabre/fast.rs` & `swap_insertion.rs`
  - **Phase 94 (`d01b0da`)**: Fractional `RZZ(θ)` Weyl-chamber synthesis (`src/synthesis/fractional.rs`, `TwoQubitNativeBasis::CzRzz`, `1,000`-case $U(4)$ worst err `2.047903e-15`, `500`-case 1-entangler optimal worst err `1.360023e-15`) and strict `(0, π/2]` domain folding
  - **Phase 95 (`1b1a56c`)**: Native `SingleQubitBasis::RzSxRx` compact 1Q lowering (`500`-case $U(2)$ worst err `1.265849e-15`, optional `[0, π]` folding), pulse-aware Stage 4.5 fusion, and automatic `rzz` OpenQASM 3 preamble emission
  - **Phase 96 (`a6ce408`)**: Heron `CZ`/`RZZ`/`RX` PyO3 bridge (`crates/qcc-python/`, `12/12` `pytest`), `invert_operation` `"rzz"` fix, CLI `"heron_line_5_fractional"`, and independent Qiskit `2.6.2` fractional oracle (`tools/independent_oracle/tests/test_fractional_oracle.py`, `5/5` / `18/18` subtests, worst err `1.524e-15`, ancilla `0.0`)
  - **Phase 97 (`v0.6.5`)**: Version bump (`qcc 0.6.5`, `qcc-py 0.6.5`), uncontended matched-basis Heron & Phase 70 benchmarks, docs refresh, full Tier 2 Release Gate, local commit & annotated tag `v0.6.5`
- **Uncontended `v0.6.5` Benchmark Evidence (`target/v4_s02_v065_bench/heron_v065_results.json`)**:
  - **Suite A — `heron_line_5_fractional` (`3` trials, `< 1e-12` + `ADR-0001`, `0` QCC OOD)**: `qaoa_4q_on_5q` `18 cz / d 78 → 9 rzz / d 22` (`5.03 / 5.82 ms` vs Qiskit O2 `9 rzz / d 23`, `9.19 ms`, `9` OOD); `ising_mixed_5q` `7 cz / d 37 → 4 (1+3) / d 12` (`3.96 / 4.46 ms` vs Qiskit O2 `4 / d 15`, `7.50 ms`, `4` OOD); `qft4_on_5q` `24 cz / d 95 → 18 (12+6) / d 51` (`6.23 / 7.28 ms` vs Qiskit O2 `14 (6+8) / d 37`, `14.24 ms`, `7` OOD); worst QCC err `2.30e-15`.
  - **Suite B — Heron `133q`/`156q` (`3` trials, `100%` legal, `0` QCC OOD, `skipped_exceeds_qubit_limit`)**: `hh133_native_ising_2p` `600 cz / d 400 → 300 rzz / d 105` (`70.7 / 80.1 ms`); `hh156_native_ising_2p` `704 cz / d 454 → 352 rzz / d 112` (`88.2 / 100.9 ms`); `hh133_routed_ising_200` `2,657 → 2,491 (2,304+187) / d 1,345` (`458.1 / 511.5 ms` vs Qiskit O2 `2,072 / d 461`, `111.4 ms`, `237` OOD / O3 `2,026`, `145.9 ms`, `247` OOD); `hh156_routed_ising_200` `2,620 → 2,456 (2,265+191) / d 1,285` (`476.2 / 540.1 ms` vs Qiskit O2 `2,172 / d 468`, `131.1 ms`, `246` OOD / O3 `1,928`, `149.5 ms`, `228` OOD).
  - **Suite C — Phase 70 Regression (`{rz, sx, cx}`, `18/18` `< 1e-12`)**: `B=1 (KAK ON)` **`293 CX / d 601`** (`2.36 ms` med rust, worst err `1.02e-15`); `B=4 + score_after_kak=True` **`266 CX / d 597`** (`6.09 ms` med rust, worst err `1.09e-15`).
- **Tier 2 Release Gate Evidence (All 10 Checks Passed)**:
  - `cargo fmt --check` (root + `crates/qcc-python/`), `cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init` (root + `crates/qcc-python/`), `cargo check --offline --no-default-features`, and `RUSTDOCFLAGS="-D warnings" cargo doc --offline --no-deps`: **PASS** (zero warnings/errors)
  - `cargo test --offline`: **1,688 passed / 0 failed / 0 ignored** across **43** entries (42 test binaries + doc-tests)
  - `pytest crates/qcc-python/tests/test_qiskit_plugin.py -v`: **12 / 12 passed**
  - `test_fractional_oracle.py -v`: **5 / 5 passed** (`18/18` subtests, `total_rzz=59`, worst diff `1.524e-15`, worst ancilla `0.000e+00`)
  - `ci_check.py --stage core`: **PASS** (5 Session 2 fixtures, 10/10 canonical, corpus regen `f865990ea401f717...`, full Python oracle unittest suite)
  - `ci_check.py --stage campaign --benchmark-trials 2`: **PASS** (`1,080` corpus: `836` exhaustive / `244` sampled; `40/40` fault injection; `72` benchmark records)
  - `grep -rn "unsafe" src/ crates/qcc-python/src/`: **0 matches**; `./target/release/qcc --version`: **`qcc 0.6.5`**

---

## Roadmap v4.0 — Stage `V4-S03` (`Phases 98–103`, Release `v0.7.0`)

- **Completion Date**: 2026-12-19
- **Status**: Completed & Verified Locally (Annotated tag `v0.7.0`)
- **Commit Ledger**:
  - **Phase 98 (`2453717`)**: `ADR-0010` (`docs/decisions/ADR-0010-calibration-fidelity-dd.md`), `docs/roadmap/v4/S03_tasks.md` (`36` tasks / `144` checks), `MetricKind`/`MetricValue<T>` provenance accessors + sparse canonical `zz_crosstalk_hz` on `TargetCalibration`, and strict `Operation::BoxBoundary` IR annotations (`src/ir/annotation.rs`) opaque to all optimizer passes
  - **Phase 99 (`3c79261`)**: All-pairs log-infidelity Dijkstra (`src/routing/placement/distance.rs`, sparse FIFO fast path `0.554 ms` min / `0.571 ms` med on `heavy_hex_156`) and analytical `AnalyticalFidelityEstimator` (`src/routing/fidelity.rs`, explicitly an independent-error proxy, not density-matrix simulation)
  - **Phase 100 (`0985bcf`)**: Calibration-aware `WeightedPlacer`, `VF2PostLayout`, and SABRE (`--routing-objective max-fidelity`, `fast.rs` ↔ reference `SabreHeuristic` parity on `noisy_ring_{6,10,12}q`, `--threads 1 == --threads 4` byte-identical SHA-256 on `27q`, fail-closed on uncalibrated targets)
  - **Phase 101 (`8b6794f`)**: Isolated `crates/qcc-python/` Qiskit `BackendV2.target` calibration bridge (`target_bridge.py`, `calibration_bridge.rs`, exact `s → µs` / `s → ns` / `Hz → GHz` conversions, strict `None` preservation, faulty/disabled qubit exclusion, `estimated_fidelity` exposure, `18/18` `pytest` pass)
  - **Phase 102 (`a77e16b`)**: Post-scheduling idle-window dynamical decoupling pass (`src/scheduler/dynamical_decoupling.rs`, `XX` & `XY4`/`DD-4`, global-phase `+π` compensation, zero virtual-Z frame drift, `BoxBoundary`/`Measure`/`Reset`/`Barrier`/unknown-timing guards, CLI `--dd-sequence`, Python `dd_sequence`)
  - **Phase 103 (`v0.7.0`)**: Normalized `swap_edge_weight` + `stagnant_swaps >= num_physical.min(12)` cut-escape fix in `fast.rs`/`heuristic.rs`, $O(1)$/`O(n log n)` `AsapScheduler` + `Schedule::extend_operations` + sweep-line `ScheduleValidator` fast paths, version bump (`qcc 0.7.0`, `qcc-py 0.7.0`), calibrated `12q`–`133q` & Phase 70 benchmarks, docs refresh, full Tier 2 Release Gate, local commit & annotated tag `v0.7.0`
- **Calibrated `v0.7.0` Benchmark Evidence (`target/v4_s03_v070_bench/run_calibrated_bench.py`, synthetic `Estimated` targets, 3 trials each)**:
  - **Suite A — `12q` Ring (exact `Statevector < 1e-12` + `ADR-0001`, worst err `≤ 9.04e-16`)**: `ghz_6q` `min-swaps 0.650 → max-fid 0.940` (Qiskit O2 `0.940`); `qaoa_6q` `0.168 → 0.826` (Qiskit O2 `0.784`, `XY4 95.3%`); `qft_6q` `0.017 → 0.688` (Qiskit O2 `0.671`, `XY4 97.6%`); `rand_layered_6q` `0.010 → 0.591` (Qiskit O2 `0.697`, `XY4 99.7%`).
  - **Suite B — Heavy-Hex `27q`/`65q`/`127q`/`133q` (`100%` legal)**: `hh27_island_12q` `1.42e-5 → 5.19e-2` (`11.4 ms`, `XY4 99.8%`, Qiskit O3 `3.17e-1`); `hh27_layered_27q` `1.03e-14 → 2.06e-18` (honest swap overhead `906 vs 782`, `XY4 99.8%`, Qiskit O2 `7.07e-14`); `hh65_layered_65q` `5.32e-70 → 4.57e-67` (`195.7 ms`, `XY4 99.9%`, Qiskit O2 `1.96e-52`); `hh127_layered_127q` `5.20e-259 → 2.18e-215` (`941.2 ms` B=4, `XY4 99.9% / 24,848 pulses`, Qiskit O2 `1.04e-156`); `hh133_heron_ising_133q` `1.23e-120 → 1.84e-110` (`XY4 99.9% / 6,164 pulses`, Qiskit O3 `3.71e-76`).
  - **Suite C — Phase 70 Regression (`18/18` `< 1e-12`, all `estimated_fidelity is None`)**: `B=1 (KAK ON)` **`293 CX / d 601`** (`2.17 ms` med rust, worst err `9.23e-16`); `B=4 + score_after_kak=True` **`266 CX / d 597`** (`5.69 ms` med rust, worst err `6.41e-16`).
- **Tier 2 Release Gate Evidence (All 10 Checks Passed)**:
  - `cargo fmt --check` (root + `crates/qcc-python/`), `cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init` (root + `crates/qcc-python/`), `cargo check --offline --no-default-features`, and `RUSTDOCFLAGS="-D warnings" cargo doc --offline --no-deps`: **PASS** (zero warnings/errors)
  - `cargo test --offline`: **1,715 passed / 0 failed / 0 ignored** across **45** entries (test binaries + doc-tests)
  - `pytest crates/qcc-python/tests/ -v`: **19 / 19 passed** (`11.63s`)
  - `test_fractional_oracle.py -v`: **5 / 5 passed** (`18/18` subtests, `total_rzz=59`, worst diff `1.524e-15`, worst ancilla `0.000e+00`)
  - `ci_check.py --stage core`: **PASS** (5 Session 2 fixtures, 10/10 canonical, corpus regen `f865990ea401f717...`, full Python oracle unittest suite)
  - `ci_check.py --stage campaign --benchmark-trials 2`: **PASS** (`1,080` corpus: `836` exhaustive / `244` sampled; `40/40` fault injection; `72` benchmark records)
  - `grep -rn "unsafe" src/ crates/qcc-python/src/`: **0 matches**; `./target/release/qcc --version`: **`qcc 0.7.0`**

---

## Roadmap v4.0 — Stage `V4-S04` (`Phases 104–109`, Release `v0.7.5`)

- **Completion Date**: 2026-12-19
- **Status**: Completed & Verified Locally (Annotated tag `v0.7.5`)
- **Commit Ledger**:
  - **Phase 104 (`f31d6f2`)**: `ADR-0011` (`docs/decisions/ADR-0011-nonlocal-phasepoly-zx.md`), `docs/roadmap/v4/S04_tasks.md` (`36` tasks / `144` checks), convex `{CX, RZ, Z, S, Sdg, T, Tdg, X}` `PhasePolynomial` IR extraction & round-trip (`500`-case worst error `1.546e-15`)
  - **Phase 105 (`38bee9b`)**: `PMH` linear CNOT synthesis (`16q`: `160.0 → 101.7 CX`, `-36.5%`), Amy–Azimzadeh–Mosca recursive `GraySynth`, cost-gated `PhasePolynomialPass` (`500`-case `CX: 1103 → 989`, `-10.3%`, worst error `1.399e-15`), and `stage_replace_sequence` parallel-branch partition fix
  - **Phase 106 (`df9696d`)**: Symplectic `PauliString` conjugation (11 Cliffords, 608 exact matrix checks + 256 commutation pairs), `PauliNetworkPass` (`Hamiltonian 2Q: 16 → 6`, `QAOA RZZ+2π: 3 → 1`, `500`-case `2Q: 2081 → 2014`, `-3.2%`, worst error `8.400e-16`)
  - **Phase 107 (`657107b`)**: Deterministic pure-safe-Rust `ZxGraph`, `lcomp`/`pivot`/`gadget_fuse` exact scalar-phase rules (`<= 2.001e-16`), Backens et al. GF(2) frontier extraction, and `ZxSimplifyPass` (`H-CX-H-CZ: 2 → 0`, `3Q: 4 → 0`, `500`-case `2Q: 1440 → 1233`, `-14.4%`, `aborted=0`, worst error `9.092e-16`)
  - **Phase 108 (`800b4c7`)**: `OptimizationLevel::O3` non-local orchestration (`PhasePolynomial -> PauliNetwork -> ZxSimplify -> TrailingPeephole`), byte-identical `O0`–`O2`, CLI `--[no-]phase-poly`/`--[no-]pauli-network`/`--[no-]zx-opt`, Python `enable_*` kwargs (`opt_level=2` default preserved), and `heavy_hex_127` bounded smoke
  - **Phase 109 (`v0.7.5`)**: Independent Qiskit `2.6.2` `O3` oracle (`tools/independent_oracle/tests/test_o3_nonlocal_oracle.py`), version bump (`qcc 0.7.5`, `qcc-py 0.7.5`), doc-link fixes (`pauli_gadget.rs`, `zx_simplify.rs`), docs refresh, full Tier 2 Release Gate, local commit & annotated tag `v0.7.5`
- **Uncontended `v0.7.5` Benchmark Evidence (`target/v4_s04_v075_bench/v075_results.json`)**:
  - **Phase 70 (`18` workloads × `3` trials, `{rz, sx, cx}`, `18/18` Qiskit `Statevector < 1e-12`)**: `qcc_o2_b1` `293 CX / d 601` (`2.18 / 2.82 ms`, `0/10/8`); `qcc_o3_b1` `295 CX / d 623` (`3.41 / 3.94 ms`, `2/9/7`); `qcc_o2_b4_skak` **`266 CX / d 597`** (`7.97 / 8.90 ms`, `4/9/5`); `qcc_o3_b4_skak` `270 CX / d 633` (`7.72 / 8.48 ms`, **`5/9/4`** vs Qiskit `O2`/`O3`); `qiskit_o2`/`o3` `267 / d 553 (14.46 ms)` & `267 / d 551 (15.86 ms)`. Honest trade-off: `O3` wins sharply on `05_nontrivial_routing` (`6 → 2`) and `c0036` (`12 → 9` / `10 → 7`), while topology-blind pre-routing ZX regresses `c0076` (`22 → 35` / `22 → 33`), keeping `O2` default.
  - **`hh133_routed_ising_200` (`heavy_hex_133_fractional`)**: `O2: 2Q=2491 (rzz=187, cz=2304), d=1345, 624.30 ms` vs `O3: 2Q=2609 (rzz=185, cz=2424), d=1059 (-21.3%), 843.26 ms`.
- **Tier 2 Release Gate Evidence (All 10 Checks Passed)**:
  - `cargo fmt --check` (root + `crates/qcc-python/`), `cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init` (root + `crates/qcc-python/`), `cargo check --offline --no-default-features`, and `RUSTDOCFLAGS="-D warnings" cargo doc --offline --no-deps`: **PASS** (zero warnings/errors)
  - `cargo test --offline`: **1,739 passed / 0 failed / 0 ignored** across **45** entries (test binaries + doc-tests)
  - `pytest crates/qcc-python/tests/ -v`: **20 / 20 passed** (`22.52s`)
  - `test_fractional_oracle.py` + `test_o3_nonlocal_oracle.py`: **8 / 8 passed** (`23.12s`; fractional `18/18` worst `1.524e-15`, ancilla `0.000e+00`; `O3` Phase 70 `18/18` `O2` & `O3` `B=1`/`B=4+skak` worst `O2=9.560e-16`, `O3=1.412e-15`, ancilla `0.000e+00`; stress `parity_cascade_3q 20→7`, `hamiltonian_pauli_3q 12→6`, `zx_hadamard_cancel_3q 4→0`; `3/3` non-local fault probes detected)
  - `ci_check.py --stage core`: **PASS** (5 Session 2 fixtures, 10/10 canonical, corpus regen `f865990ea401f717...`, full Python oracle unittest suite)
  - `ci_check.py --stage campaign --benchmark-trials 2`: **PASS** (`1,080` corpus: `836` exhaustive / `244` sampled; `40/40` fault injection; `72` benchmark records)
  - `grep -rn "unsafe" src/ crates/qcc-python/src/`: **0 matches**; `./target/release/qcc --version`: **`qcc 0.7.5`**

---

## Roadmap v4.0 — Stage `V4-S05` (`Phases 110–115`, Release `v0.8.0`)

- **Completion Date**: 2026-12-20
- **Status**: Completed & Verified Locally (Annotated tag `v0.8.0`)
- **Commit Ledger**:
  - **Phase 110 (`4a22f67`)**: `ADR-0012` (`docs/decisions/ADR-0012-dynamic-circuits-control-flow.md`), `docs/roadmap/v4/S05_tasks.md` (`36` tasks / `144` checks), structured `ControlFlow` IR (`IfElse`, `WhileLoop`, `SwitchCase`, `ClassicalExpr`) with opaque barrier guards across all static optimizer passes
  - **Phase 111 (`d35d153`)**: `DynamicCapabilities`, recursive target legality, OpenQASM 3 dynamic control-flow parsing & emission (Qiskit `2.6.2` `qasm3.loads` verified for `IfElseOp`/`WhileLoopOp`; `SwitchCaseOp` bridged structurally)
  - **Phase 112 (`ab1770e`)**: `reconcile_layout_swaps`, `DynamicCircuitRouter`, recursive Stage 2/4/4.5 dynamic compilation (`linear_6`/`ring_6`/`heavy_hex_27` 100-perm reconciliation stress; physical register renamed `"p" -> "q"` to avoid `stdgates.inc` `gate p(λ)` collision)
  - **Phase 113 (`e6b6c21`)**: Causal-cone `McmrQubitReusePass` (`--mcmr-reuse`, default `false`; BV `5q->2q`, `10q->2q`, `16q->2q` with acyclic cycle rejection)
  - **Phase 114 (`a177738`)**: Seeded pure-Rust dynamic trajectory simulator, exact tiny-circuit branch enumerator (`src/simulator/dynamic.rs`), isolated Qiskit `ControlFlowOp` bridge (`crates/qcc-python/`), and independent `1 - TVD` oracle (`tools/independent_oracle/tests/test_dynamic_oracle.py`, `4/4` fault injections caught)
  - **Phase 115 (`v0.8.0`)**: Version bump (`qcc 0.8.0`, `qcc-py 0.8.0`), uncontended dynamic/MCMR/static benchmarks, docs refresh, `src/frontend/adapter.rs` header error-recovery fix (`skip_unsupported_block_or_statement` for invalid `if`/`while` headers) + `tests/frontend_adapter.rs` update caught by Tier 2, full Tier 2 Release Gate, local commit & annotated tag `v0.8.0`
- **Uncontended `v0.8.0` Benchmark Evidence (`target/v4_s05_v080_bench/v080_results.json`, 3 trials each)**:
  - **Suite A — Dynamic Control-Flow (`eagle_5` & `heron_5_fractional`, all `legal=True`, `1-TVD=1.0000`)**:
    - `eagle_5`: `teleport_1` `2Q=2, sw=0, 2.41/2.81 ms` (QK O2 `7.58 ms` / O3 `11.20 ms`); `rus_while` `2Q=1, sw=0, 2.00/2.43 ms` (QK O2 `6.46` / O3 `7.74 ms`); `if_else_2branch` `2Q=2, sw=0, 0.82/1.23 ms` (QK O2 `7.34` / O3 `7.36 ms`); `switch_3arm_def` `2Q=1, sw=0, 1.73/2.19 ms` (QK O2 `15.82` / O3 `18.86 ms`)
    - `heron_5`: `teleport_1` `2Q=2, sw=0, 4.52/5.16 ms` (QK O2 `6.72` / O3 `16.49 ms`); `rus_while` `2Q=1, sw=0, 3.55/4.02 ms` (QK O2 `6.03` / O3 `6.16 ms`); `if_else_2branch` `2Q=2, sw=0, 3.24/4.18 ms` (QK O2 `10.55` / O3 `10.28 ms`); `switch_3arm_def` `2Q=1, sw=0, 2.80/3.43 ms` (QK O2 `10.79` / O3 `13.45 ms`)
  - **Suite B — MCMR Qubit Reuse & Dynamic `heavy_hex_27` (`legal=True`)**: `BV 5q` `[5, 2, 3, 1]` `CX: 6->3` (`0.57->0.47 ms`, `1-TVD=1.0`); `BV 10q` `[10, 2, 8, 1]` `CX: 24->6` (`0.95->1.02 ms`); `BV 16q` `[16, 2, 14, 1]` `CX: 70->10 (-85.7%)` (`1.79->2.04 ms`); `heavy_hex_27` dynamic `2Q=5, sw=0, 1.04/1.96 ms`
  - **Suite C — Static Phase 70 Regression (`18/18` Qiskit `Statevector < 1e-12`)**: `o2_b1` `CX=293, d=601` (worst err `9.233e-16`); `o2_b4_sak` `CX=266, d=597` (worst err `6.408e-16`); `o3_b4_sak` `CX=270, d=633` (worst err `8.951e-16`)
- **Tier 2 Release Gate Evidence (All 10 Checks Passed)**:
  - `cargo fmt --check` (root + `crates/qcc-python/`), `cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init` (root + `crates/qcc-python/`), `cargo check --offline --no-default-features`, and `RUSTDOCFLAGS="-D warnings" cargo doc --offline --no-deps`: **PASS** (zero warnings/errors)
  - `cargo test --offline`: **1,769 passed / 0 failed / 0 ignored** across **48** entries (47 test binaries + doc-tests)
  - `pytest crates/qcc-python/tests/ -v`: **27 / 27 passed** (`13.32s`)
  - Independent oracles (`test_fractional_oracle.py`, `test_o3_nonlocal_oracle.py`, `test_dynamic_oracle.py`): **13 / 13 passed** (`48.421s`; fractional `18/18` worst `1.524e-15`, `4/4` faults; `O3` Phase 70 `18/18` worst `O2=9.560e-16`/`O3=1.412e-15`, `3/3` faults; dynamic `4/4` faults, `teleport 1-TVD=0.9850–1.0000`, `rus_while`/`if_else`/`switch`/`mcmr_bv 1-TVD=1.0000`)
  - `ci_check.py --stage core`: **PASS** (5 Session 2 fixtures, 10/10 canonical, corpus regen `f865990ea401f717...`, full Python oracle unittest suite)
  - `ci_check.py --stage campaign --benchmark-trials 2`: **PASS** (`1,080` corpus: `836` exhaustive / `244` sampled; `40/40` fault injection; `72` benchmark records)
  - `grep -rn "unsafe" src/ crates/qcc-python/src/`: **0 matches**; `./target/release/qcc --version`: **`qcc 0.8.0`**; root `Cargo.toml`: pure Rust (`ROOT_PURE_RUST`)

---

## Roadmap v4.0 — Stage `V4-S06` (`Phases 116–121`, Release `v0.8.5`)

- **Completion Date**: 2026-12-20
- **Status**: Completed & Verified Locally (Annotated tag `v0.8.5`)
- **Commit Ledger**:
  - **Phase 116 (`b9aa226`)**: `ADR-0013` (`docs/decisions/ADR-0013-modular-multicore-neutral-atom.md`), `docs/roadmap/v4/S06_tasks.md` (`36` tasks / `144` checks), optional `Target::modular_topology` (`ModularTopology`, `CoreDescriptor`, `InterCoreLink`) and `Target::zoned_architecture` (`ZonedArchitecture`, `ZoneDescriptor`, `AodConstraints`)
  - **Phase 117 (`04adafb`)**: Pure-Rust `O(k^3)` fixed-point `i64` Kuhn–Munkres solver (`240/240` `i64`, `220/220` `f64`, scales to `128×128`) and latency-aware `HQA` multi-core slice partitioner
  - **Phase 118 (`6548bb0`)**: `FGP-rOEE` lookahead partitioner and intra-core `FastTargetCache`/SABRE modular co-router (`20/20` small modular chips verified `< 1e-12` full-$2^{n_{\text{phys}}}$ equivalence, `worst_err = 3.511e-16`, `ancilla_clean = true`)
  - **Phase 119 (`d23beb2`)**: `ResourceId::InterCoreLink(u32)` resource-constrained EPR link-contention scheduler, sweep-line validator (`4/4` faults caught), and explicit `ScheduleError::UnknownDuration` refusal on `latency_ns == None`
  - **Phase 120 (`93eb199`)**: Provider-neutral `ReconfigurableMapper` and `AtomShuttlingPlanner` traits, zoned shuttling planner, and strict AOD non-crossing row/column validator (`10/10` adversarial fault injections caught; `20/20` random plans valid)
  - **Phase 121 (`v0.8.5`)**: Version bump (`qcc 0.8.5`, `qcc-py 0.8.5`), uncontended `2`/`4`/`8`-core modular + zoned + Phase 70 benchmarks, docs refresh (`ADR-0013`, `README.md`, `S06_tasks.md`, `progress.md`), 2 rustdoc intra-doc link fixes in `src/routing/modular/co_router.rs`, full Tier 2 Release Gate, local commit & annotated tag `v0.8.5`
- **Uncontended `v0.8.5` Benchmark Evidence (`target/v4_s06_v085_bench/v085_results.json`, 3-trial medians)**:
  - **Suite A — `2`/`4`/`8`-Core Modular (12 workloads, all `cont=0.0ns`, `peak=1`, `valid=true`)**: Naive RR teledata **`2,058` EPR** | `HQA` **`689` EPR** (`-66.5%`), **`563,180 ns`** total makespan | `FGP-rOEE` **`663` EPR** (`-67.8%` vs naive, `-26` vs HQA), **`515,390 ns`** total makespan (`-8.5%` vs HQA). Honest regressions: `8c qaoa` `fgp_roee=135` vs `hqa=128` EPR; `8c rand` `fgp_roee=54` vs `hqa=53` EPR.
  - **Suite A2 — Asymmetric `4c` (`50 ns` vs `500 ns`, `qaoa12`)**: `hqa_hop` `84` EPR / `86,390 ns` (`15.78 ms`) | `hqa_lat` `88` EPR / `91,905 ns` (`17.09 ms`) | `fgp_lat` **`82` EPR / `82,255 ns` (`15.35 ms`)**.
  - **Suite A3 — Small Modular Equivalence**: **`20/20` PASS**, `worst_error = 3.511e-16`, `ancilla_clean = true`.
  - **Suite B — Zoned Neutral-Atom Shuttling (`duration_ns = None`, all `valid = true`)**: `ghz_6` `18/13/30` (`1,038.8 um`, `0.08 ms`), `qft_6` `30/51/70` (`2,297.2 um`, `0.21 ms`), `qaoa_6` `39/31/58` (`1,949.4 um`, `0.16 ms`), `rand_8` `30/50/80` (`2,839.9 um`, `0.16 ms`), `rand_16` `30/76/160` (`10,001.2 um`, `0.36 ms`).
  - **Suite C — Static Phase 70 Regression (`18/18` Qiskit `Statevector < 1e-12`)**: `o2_b1` `CX=293, d=601` (`9.233e-16`); `o2_b4_sak` `CX=266, d=597` (`6.408e-16`); `o3_b4_sak` `CX=270, d=633` (`8.951e-16`).
- **Tier 2 Release Gate Evidence (All 10 Checks Passed)**:
  - `cargo fmt --check` (root + `crates/qcc-python/`), `cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init` (root + `crates/qcc-python/`), `cargo check --offline --no-default-features`, and `RUSTDOCFLAGS="-D warnings" cargo doc --offline --no-deps`: **PASS** (zero warnings/errors)
  - `cargo test --offline`: **1,794 passed / 0 failed / 0 ignored** across **53** entries (test binaries + doc-tests)
  - `pytest crates/qcc-python/tests/ -v`: **27 / 27 passed** (`14.64s`)
  - Independent oracles (`test_fractional_oracle.py`, `test_o3_nonlocal_oracle.py`, `test_dynamic_oracle.py`): **13 / 13 passed** (`46.764s`; fractional `18/18` worst `1.524e-15`, `4/4` faults; `O3` Phase 70 `18/18` worst `O2=9.560e-16`/`O3=1.412e-15`, `3/3` faults; dynamic `4/4` faults, `teleport 1-TVD=0.9850–1.0000`, `rus_while`/`if_else`/`switch`/`mcmr_bv 1-TVD=1.0000`)
  - `ci_check.py --stage core`: **PASS** (5 Session 2 fixtures, 10/10 canonical, corpus regen `f865990ea401f717...`, full Python oracle unittest suite)
  - `ci_check.py --stage campaign --benchmark-trials 2`: **PASS** (`1,080` corpus: `836` exhaustive / `244` sampled; `40/40` fault injection; `72` benchmark records)
  - `grep -rn "unsafe" src/ crates/qcc-python/src/`: **0 matches**; `./target/release/qcc --version`: **`qcc 0.8.5`**; root `Cargo.toml`: pure Rust (`ROOT_PURE_RUST`)

---

## Roadmap v4.0 — Stage `V4-S07` (`Phases 122–127`, Release `v0.9.0`)

- **Completion Date**: 2026-12-21
- **Status**: Completed & Verified Locally (Annotated tag `v0.9.0`)
- **Commit Ledger**:
  - **Phase 122 (`cb30d70`)**: `ADR-0014` (`docs/decisions/ADR-0014-capi-mlir-qir.md`), `docs/roadmap/v4/S07_tasks.md` (`36` tasks / `144` checks), isolated `crates/qcc-capi/` (`cdylib` + `staticlib`, zero new external crates), `include/qcc.h`, `catch_unwind` FFI guards, and ASan/UBSan C99 test suite
  - **Phase 123 (`6b5f1f6`)**: Pure-Rust dual-dialect textual MLIR exporter (`src/backend/mlir/`, `!qcc.qubit` & strictly linear `!qcc.val_qubit` with `scf.if`/`scf.while`/`scf.index_switch` threading), independent verifier (`16/16` positive, `7/7` faults caught), `--emit-mlir <ref|value>`, and `qcc_circuit_to_mlir`
  - **Phase 124 (`13fd13a`)**: Pure-Rust QIR 2.0 opaque-`ptr` `.ll` emitter (`src/backend/qir/`, Base & Adaptive Profiles, `10/10` Base fail-closed), independent `.ll` verifier (`8/8` faults caught), `--emit-qir <base|adaptive>`, and `qcc_circuit_to_qir`
  - **Phase 125 (`c06403f`)**: Independent Python QIR 2.0 oracle (`tools/independent_oracle/qir_verify.py` + `tests/test_qir_oracle.py`, `qir-runner` auto-detect with explicit `python_qiskit_qir_interpreter` fallback; `6/6` Base `worst_sv_diff = 1.241e-16`, `7/7` Adaptive `1-TVD = 0.9915–1.0000`, `7/7` fault injections caught)
  - **Phase 126 (`a740bf7`)**: Standalone `examples/c_api/` (`main.c`, `bench_capi.c`, `CMakeLists.txt`, offline `Makefile`, `README.md`), `crates/qcc-capi/tests/test_ctypes_smoke.py`, and 5-trial apples-to-apples release benchmark (`target/v4_s07_bench/v090_capi_bench.json`, `46` `qcc_*` symbols verified via `nm -D`)
  - **Phase 127 (`v0.9.0`)**: Version bump across all 3 workspaces (`qcc 0.9.0`, `qcc-capi 0.9.0`, `qcc-py 0.9.0`) + hardcoded version assertions, offline release rebuilds, docs refresh (`ADR-0014`, `README.md`, `S07_tasks.md`, `progress.md`), 10-check Multi-Crate Tier 2 Release Gate, local commit & annotated tag `v0.9.0`
- **Apples-to-Apples Release Benchmark Evidence (`target/v4_s07_bench/v090_capi_bench.json`, 5 trials, `O2`, `threads=1`, 100% `cx`/`depth`/`swaps` parity)**:
  - `qft_4` (`linear:4`, `cx=17, d=42, sw=3`): Native Rust `1.80 ms` | C static `1.81 / 1.89 ms` (`+0.0064 ms`) | C shared `1.87 / 1.97 ms` (`+0.0079 ms`) | Python `qcc-py` `1.89 ms` (`+0.1122 ms`)
  - `heavy_hex_27` (`cx=1,418, d=590, sw=426`): Native Rust `44.97 ms` | C static `44.97 / 47.18 ms` (`+0.0076 ms`) | C shared `41.57 / 44.36 ms` (`+0.0097 ms`) | Python `qcc-py` `49.18 ms` (`+2.4371 ms`)
  - `heavy_hex_65` (`cx=6,541, d=1,424, sw=2,053`): Native Rust `179.77 ms` | C static `179.78 / 187.81 ms` (`+0.0126 ms`) | C shared `177.60 / 186.17 ms` (`+0.0150 ms`) | Python `qcc-py` `199.47 ms` (`+6.9277 ms`)
  - `heavy_hex_127` (`cx=19,559, d=3,488, sw=6,274`): Native Rust `669.14 ms` | C static `669.16 / 694.89 ms` (`+0.0187 ms`) | C shared `653.68 / 682.73 ms` (`+0.0323 ms`) | Python `qcc-py` `738.37 ms` (`+18.8645 ms`)
- **Multi-Crate Tier 2 Release Gate Evidence (All 10 Checks Passed)**:
  - `cargo fmt --check` & `cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init` (root, `crates/qcc-python/`, `crates/qcc-capi/`), `cargo check --offline --no-default-features`, and `RUSTDOCFLAGS="-D warnings" cargo doc --offline --no-deps`: **PASS** (zero warnings/errors)
  - Root `cargo test --offline`: **1,803 passed / 0 failed / 0 ignored** across **55** entries (test binaries + doc-tests); `qcc-capi`: **5 passed / 0 failed / 0 ignored**
  - C99 ASan/UBSan/LSan (`test_capi.c`), `examples/c_api/` (`test` + `test-shared` byte-identical diff + `nm -D` + `clean`), and `test_ctypes_smoke.py`: **PASS** (`2/2` `ctypes`, zero leaks/UB)
  - `pytest crates/qcc-python/tests/ -v`: **27 / 27 passed** (`10.81s`)
  - 4 independent oracles (`fractional`, `o3_nonlocal`, `dynamic`, `qir`): **17 / 17 passed** (`76.877s`; QIR `6/6` Base `worst_sv_diff=1.241e-16`, `7/7` Adaptive `1-TVD=0.9915–1.0000`, `7/7` faults caught)
  - `ci_check.py --stage core`: **PASS** (5 Session 2 fixtures, 10/10 canonical, corpus regen `f865990ea401f717...`, full unittest suite)
  - `ci_check.py --stage campaign --benchmark-trials 2`: **PASS** (`1,080` corpus: `836` exhaustive / `244` sampled; `40/40` fault injections; `72` benchmark records)
  - `grep -rn "unsafe" src/ crates/qcc-python/src/`: **0 matches**; `./target/release/qcc --version`: **`qcc 0.9.0`**; `qcc_version()`: **`0.9.0`**; root `Cargo.toml`: pure Rust (`ROOT_PURE_RUST`)

---

## Roadmap v4.0 — Stage `V4-S08` (`Phases 128–133`, Release `v0.9.5`)

- **Completion Date**: 2026-12-21
- **Status**: Completed & Verified Locally (Annotated tag `v0.9.5`)
- **Commit Ledger**:
  - **Phase 128 (`5d1ee03`)**: `ADR-0015` (`docs/decisions/ADR-0015-ftqc-lattice-surgery-qldpc.md`), `docs/roadmap/v4/S08_tasks.md` (`36` tasks / `144` checks), isolated `crates/qcc-ftqc/` (`qcc-ftqc -> qcc`), exact `T`-count, DAG `T`-depth, `MagicStateDemand`, and `LogicalErrorBudget` estimators (`5/5` tests)
  - **Phase 129 (`1a32835`)**: Pure-Rust `SolovayKitaevDecomposition` (Dawson–Nielsen balanced GC max residual `7.049e-16`, `24/24` Cliffords `0 T` + `24/24` `kπ/4` dihedral `<=1 T` at `2.220e-16`, monotonic `d=0..3` convergence, QFT-4 fidelity `0.99998565`; `6/6` tests)
  - **Phase 130 (`e13192e`)**: `kg24`-style linear-`T` `MCX` synthesis (`VChainClean` `8n-9 T`, `OneClean`/`TwoClean`/`OneDirty`/`TwoDirty` linear-`T`, `ADR-0001` clean/dirty restoration `worst_err = 2.220e-16`, dropped-uncompute fault caught, `NoAncilla` exact `rz(±π/2^{n-1})` note; `6/6` tests)
  - **Phase 131 (`fb9b123`)**: 2D lattice surgery compiler (`Surface`/`Color` floorplans, exact Heisenberg `PBC` `worst_err = 9.447e-16`, `VDP` Dijkstra router + movable patch option, independent validator `6/6` faults caught; `4/4` tests)
  - **Phase 132 (`236b6f1`)**: Feature-quarantined `experimental-qldpc` (OFF by default, excluded from `v1.0.0` stability): GF(2) `H_X H_Z^T = 0` & `rank_gf2` (`steane_7_1_3`, `planar_surface_9_1_3`, `hgp_rep3_rep3`, `bb_72_12_6`, `bb_144_12_12_gross`), PCS lifted-surgery accounting (`300` vs `1,435` surface qubits on 5Q `mcx3_vchain`), `4/4` faults caught (`4/4` feature tests; `0` default)
  - **Phase 133 (`v0.9.5`)**: 4-workspace bump to `0.9.5`, offline release rebuilds (`qcc`, `qcc-capi`, `qcc-ftqc` default + feature, `qcc-py`), docs refresh (`ADR-0015`, `README.md`, `S08_tasks.md`, `progress.md`), 4-Crate Tier 2 Release Gate, `cargo tree` isolation audit, local commit & annotated tag `v0.9.5`
- **4-Crate Tier 2 Release Gate Evidence (All 11 Checks Passed)**:
  - `cargo fmt --check` & `cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init` (root, `qcc-python`, `qcc-capi`, `qcc-ftqc` default + `--all-features`), `cargo check --offline --no-default-features`, and `RUSTDOCFLAGS="-D warnings" cargo doc --offline --no-deps` (root, `qcc-ftqc` default + `--features experimental-qldpc`): **PASS** (zero warnings/errors)
  - `cargo tree --offline` isolation audit: root `qcc` has zero `qcc-ftqc`/`qcc-python`/`qcc-capi`/`pyo3`; `qcc-ftqc` depends one-way on `qcc` only
  - Rust tests: root **`1,803 passed / 0 failed / 0 ignored`** (`55` entries); `qcc-capi` **`5 passed / 0 failed / 0 ignored`**; `qcc-ftqc` default **`21 passed / 0 failed / 0 ignored`** (`0` experimental); `qcc-ftqc --features experimental-qldpc` **`25 passed / 0 failed / 0 ignored`**
  - C99 ASan/UBSan/LSan (`test_capi.c`), `examples/c_api/` (`test` + `test-shared` + `nm -D` + `clean`), and `test_ctypes_smoke.py` (`2/2`): **PASS**
  - `pytest crates/qcc-python/tests/ -v`: **`27 passed`** (`15.64s`)
  - 4 independent oracles (`fractional`, `o3_nonlocal`, `dynamic`, `qir`): **`17 / 17 passed`** (`90.750s`)
  - `ci_check.py --stage core`: **PASS** (`5` fixtures, `10/10` canonical, corpus regen `f865990ea401f717...`)
  - `ci_check.py --stage campaign --benchmark-trials 2`: **PASS** (`1,080` corpus: `836` exhaustive / `244` sampled; `40/40` fault injections; `72` benchmark records)
  - `unsafe` scan (`src/`, `crates/qcc-python/src/`, `crates/qcc-ftqc/src/`): **0 matches**; `./target/release/qcc --version`: **`qcc 0.9.5`**; `qcc_version()`: **`0.9.5`**; root `Cargo.toml`: pure Rust (`ROOT_PURE_RUST_OK`)











---

## Roadmap v4.0 — Stage `V4-S09` (`Phases 134–139`, Release `v0.9.8`)

- **Completion Date**: 2026-12-22
- **Status**: Completed & Verified Locally (Annotated tag `v0.9.8`)
- **Commit Ledger**:
  - **Phase 134 (`c2894db`)**: `ADR-0016` (`docs/decisions/ADR-0016-fuzzing-pgo-benchmarking.md`), `docs/roadmap/v4/S09_tasks.md` (`36` tasks / `144` checks), differential `tests/fuzz/qdiff_runner.py` (`O0–O3` vs. Qiskit `2.6.2`) & Zeller–Hildebrandt `ddmin` shrinker
  - **Phase 135 (`d2ddfa1`)**: `MorphQ` 10-relation metamorphic mutator (`tests/fuzz/morphq_mutator.py`, incl. `>16q` `StabilizerState`) & 200-iteration `--ci-smoke` gate
  - **Phase 136 (`a541473`)**: `tests/fuzz/dynamic_fuzzer.py`, pure-Rust KAK `U(4)` (`tests/fuzz_kak_and_capi.rs`), `fuzz_lexer`/`fuzz_parser` & C99 ASan/UBSan (`crates/qcc-capi/tests/fuzz_capi.c`) — **`12,892` combined deterministic iterations**, `0` crashes/leaks/UB, `11/11` fault injections caught
  - **Phase 137 (`9e04872`)**: `benches/v4_s09_profile.rs` zero-dep bench-local counting `GlobalAlloc`, top-3 hotspot fixes (`-14.4%` to `-23.0%` wall time, up to `-594 MB` allocated bytes, `-93.3%` SABRE reallocs on `156q`), 3 non-local convexity fixes (`pauli_network.rs`, `phase_polynomial.rs`, `zx_simplify.rs`), byte-identical OpenQASM 3 SHA-256 parity across 6/6 E2E configs & CI PGO recipe (explicitly unmeasured offline)
  - **Phase 138 (`4954745`)**: `tools/independent_oracle/benchmarks/s09_suite.py` (`46` matched comparisons, `N=3`), `O3` reorder-loop convergence + strict pre-routing `2Q` guard, zero-`rz` Heron `((SX ⊗ SX) · CZ)^3 · e^{+i3π/2} = SWAP` (`~93%` `rz` reduction on `hh133_routed_ising_200`), fast-fail `VF2Layout` enabled by default at `O2`/`O3` (`0` SWAPs on `mapped_random_9q_grid3x3`), and batched disjoint swaps in `CommutationReorderPass` (`hh27 O3`: `-56.0%`, `hh65 O3`: `-57.4%`, `hh127 O3`: `-40.4%`)
  - **Phase 139 (`v0.9.8`)**: Pre-`1.0.0` triage (`0` P0/P1 blockers), 4-workspace bump to `0.9.8`, offline release rebuilds (`qcc`, `qcc-capi`, `qcc-ftqc` default + `experimental-qldpc`, `qcc-py-0.9.8`), KAK 2Q-block `Clifford.from_operator` coalescing fix in `tests/fuzz/morphq_mutator.py` (discovered by `--seed 139` iteration `196`), docs refresh (`ADR-0016`, `README.md`, `S09_tasks.md`, `progress.md`), 4-Crate Tier 2 Release Gate, local commit & annotated tag `v0.9.8`
- **4-Crate Tier 2 Release Gate Evidence (All 11 Checks Passed)**:
  - `cargo fmt --check` & `cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init` (root, `qcc-python`, `qcc-capi`, `qcc-ftqc` default + `--all-features`), `cargo check --offline --no-default-features`, and `RUSTDOCFLAGS="-D warnings" cargo doc --offline --no-deps` (root, `qcc-ftqc` default + `--features experimental-qldpc`): **PASS** (zero warnings/errors)
  - `cargo tree --offline` isolation audit: root `qcc` has zero `qcc-ftqc`/`qcc-python`/`qcc-capi`/`pyo3`; `qcc-ftqc` depends one-way on `qcc` only
  - Rust tests: root **`1,805 passed / 0 failed / 0 ignored`** (`56` entries, incl. `fuzz_kak_and_capi` `1/1`); `qcc-capi` **`5 passed / 0 failed / 0 ignored`**; `qcc-ftqc` default **`21 passed / 0 failed / 0 ignored`** (`0` experimental); `qcc-ftqc --features experimental-qldpc` **`25 passed / 0 failed / 0 ignored`**
  - C99 ASan/UBSan/LSan (`test_capi.c`), `examples/c_api/` (`test` + `test-shared` + `clean`), and `test_ctypes_smoke.py` (`2/2`): **PASS**
  - `pytest crates/qcc-python/tests/ -v`: **`27 passed`** (`11.48s`)
  - 4 independent oracles + `test_s09_benchmark_smoke.py`: **`20 / 20 passed`** (`78.684s`)
  - Fuzz unit suites (`test_qdiff_runner.py`, `test_morphq_mutator.py`, `test_dynamic_fuzzer.py`): **`9 / 9 passed`** (`16.743s`)
  - `tests/fuzz/morphq_mutator.py --seed 139 --iterations 200`: **`200 / 200 passed`** (`large_passed = 20/20`, `worst_small_err = 3.542e-11`, `2.78s`; caught & fixed oracle-side gate-by-gate `Clifford(phys_qc)` limitation on KAK `1-CX` local-factor gauge angles)
  - `ci_check.py --stage core`: **PASS** (`5` fixtures, `10/10` canonical, corpus regen `f865990ea401f717...`)
  - `ci_check.py --stage campaign --benchmark-trials 2`: **PASS** (`1,080` corpus: `836` exhaustive / `244` sampled; `40/40` fault injections; `72` benchmark records)
  - Non-comment `unsafe` scan (`src/`, `crates/qcc-python/src/`, `crates/qcc-ftqc/src/`): **0 matches (`ZERO_UNSAFE_CODE`)**; `./target/release/qcc --version`: **`qcc 0.9.8`**; `ctypes qcc_version()`: **`0.9.8`**; root `Cargo.toml`: pure Rust (`ROOT_PURE_RUST_OK`)

---

## Roadmap v4.0 — Stage `V4-S10` (`Phases 140–145`, Release `v1.0.0` — Roadmap `v4.0` Complete)

- **Completion Date**: 2026-12-22
- **Status**: Completed & Verified Locally (Annotated tag `v1.0.0`, awaiting explicit push authorization)
- **Commit Ledger**:
  - **Phase 140 (`5e57ae0`)**: `ADR-0017` (`docs/decisions/ADR-0017-v1-packaging-abi-semver.md`), `docs/roadmap/v4/S10_tasks.md` (`36` tasks / `144` checks), `abi3-py310` wheels (`crates/qcc-python/`), PEP 562 lazy Qiskit exports (`qcc_py/__init__.py`), blank-`venv` smoke test (`test_wheel_smoke.py`), and multi-OS `.github/workflows/wheels.yml`
  - **Phase 141 (`f39781b`)**: OIDC PyPI/TestPyPI Trusted Publishing (`id-token: write`, `attestations: true`, zero tokens), crates.io metadata/excludes (`qcc` & `qcc-ftqc`), feature-matrix CI (`.github/workflows/ci.yml`), `test_release_packaging.py`, and `docs/RELEASING.md`
  - **Phase 142 (`3c3db5d`)**: `src/portable_time.rs` (`MonotonicInstant` `wasm32` guards across 6 `src/` modules), isolated `crates/qcc-wasm/` (`default-features = false`, zero `rayon`, zero `unsafe`), zero-bundler/zero-CDN static `web/playground/`, and `.github/workflows/wasm.yml`
  - **Phase 143 (`245cd7d`)**: `docs/SEMVER_POLICY.md`, `qcc-py` `kak_resynthesis: Option<bool> = None` (`O0` parity), MSRV `1.80` aligned across all 5 manifests, runnable doctests (`qcc` `3`, `qcc-ftqc` `2`, `qcc-wasm` `1`), `serde 1.0.230` across all 5 lockfiles, zero missing-metadata warnings, and `46/46` `qcc.h` ↔ `libqcc_capi.so` parity
  - **Phase 144 (`34447ae`)**: Clean-checkout 5-workspace `v1.0.0` acceptance rehearsal (`git clone --local /tmp/qcc_v1_rehearsal`, `0` P0/P1 blockers; `docs/benchmarks/v1_0_0_acceptance_report.md`)
  - **Phase 145 (`v1.0.0`)**: 5-workspace bump to `1.0.0`, live-measured `README.md` hero showcase (`examples/commutative_cancellation.qasm` `linear -O2`: `Gates 4 → 2`, `Depth 4 → 1`; `examples/showcase.qasm` `heavy_hex_27 -O2`: `Original SWAPs 2 → 0`), `CHANGELOG.md`, `ADR-0017`/`S10_tasks.md`/`roadmap-v4.0.md`/`progress.md` closeout, Final 5-Workspace Tier 2 Release Gate, local commit & annotated tag `v1.0.0`
- **Final 5-Workspace Tier 2 Release Gate Evidence (All 10 Gates Passed)**:
  - Gate 1 `cargo fmt --check` (all 5 workspaces): **PASS (`GATE_1_FMT_OK`)**
  - Gate 2 `cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init` (root `--no-default-features` / default / `--all-features`, `qcc-python` `abi3-py310`, `qcc-capi`, `qcc-ftqc` default / `--all-features`, `qcc-wasm`): **PASS (`GATE_2_CLIPPY_OK`)**
  - Gate 3 `RUSTDOCFLAGS="-D warnings" cargo doc --offline --no-deps` (root, `qcc-ftqc` default + `experimental-qldpc`, `qcc-wasm`): **PASS (`0` warnings, `GATE_3_RUSTDOC_OK`)**
  - Gate 4 `cargo tree --offline` isolation audit (root pure Rust, root `--no-default-features` zero `rayon`, `qcc-ftqc` one-way -> `qcc`, `qcc-wasm` one-way -> `qcc` & zero `rayon`): **PASS (`GATE_4_TREE_OK`)**
  - Gate 5 Full Rust test & doctest suites: root **`1,808 passed / 0 failed / 0 ignored`** (`56` entries: `1,805` tests + `3` doctests); root `--no-default-features` targeted **`321 / 321`** (`backend_mlir` `4`, `backend_qir` `5`, `compiler_end_to_end` `63`, `routing` `249`); `qcc-capi` **`5 passed`**; `qcc-ftqc` default **`21` + `2` doctests = `23`** (`0` experimental); `qcc-ftqc --features experimental-qldpc` **`25` + `2` doctests = `27`** (`4` experimental); `qcc-wasm` **`3` + `1` doctest = `4`** (`GATE_5_RUST_TESTS_OK`)
  - Gate 6 C99 ABI `1.0.0`: `qcc.h` ↔ `libqcc_capi.so` **`46/46` symbols** (`diff_hdr=[]`, `diff_so=[]`), `test_capi.c` ASan/UBSan **PASS**, `examples/c_api/` (`test`, `test-shared`, `clean`) **PASS**, `test_ctypes_smoke.py` **`2/2 OK`** (`GATE_6_CAPI_OK`)
  - Gate 7 Packaging, `1.0.0` `abi3` wheel/`sdist` & `pytest`: root `cargo package --offline --allow-dirty` **`459` files (`6.2 MiB` / `1.2 MiB`)**, `0` yanked-`serde` warnings; `qcc-ftqc --list` **`33` files**; `test_wheel_smoke` + `test_release_packaging` + `test_playground_assets` **`8 / 8 OK`** (`0.308s`); `pytest crates/qcc-python/tests/ -v` **`34 passed`** (`13.88s`) (`GATE_7_PACKAGING_PYTEST_OK`)
  - Gate 8 Independent oracles, fuzz suites & 200-iter `morphq --seed 145`: `fractional`/`o3_nonlocal`/`dynamic`/`qir`/`s09_benchmark_smoke` **`20 / 20 OK`** (`72.951s`); `test_qdiff_runner`/`test_morphq_mutator`/`test_dynamic_fuzzer` **`9 / 9 OK`** (`18.482s`); `morphq_mutator.py --seed 145 --iterations 200` **`200 / 200`** (`20/20` `>16q`, `worst=4.349e-11`, `3.18s`) (`GATE_8_ORACLES_FUZZ_OK`)
  - Gate 9 `ci_check.py`: `--stage core` **PASS** (`f865990ea401f717...`); `--stage campaign --benchmark-trials 2` **PASS** (`1,080` corpus, `40/40` faults, `72` bench records) (`GATE_9_CI_OK`)
  - Gate 10 Safety, versions, doc links & root isolation: **`ZERO_UNSAFE_CODE`**, `./target/release/qcc --version` == **`qcc 1.0.0`**, `ctypes qcc_version` == **`1.0.0`**, `qcc-py` metadata == **`1.0.0`**, **`ROOT_PURE_RUST_OK`**, **`DOCS_LINKS_OK (9 files checked)`** (`GATE_10_SAFETY_VERSIONS_DOCS_OK`)

---

## Track 3 — `v1.1.0` Release Cut (5-Workspace SemVer Release)

- **Completion Date**: 2026-12-24
- **Status**: Completed & Verified Locally (Annotated tag `v1.1.0`, awaiting explicit push authorization)
- **Commit Ledger (`v1.0.0..v1.1.0`)**:
  - **Workstream A (`0df3217`, `211a34d`)**: On-demand `.github/workflows/external-verify.yml` (real LLVM 20.1.8 `llvm-as` + `qir-runner 0.9.7` + LLVM PGO)
  - **Workstream B (`86aa99c`)**: On-demand `.github/workflows/external-benchmarks.yml` (`mqt-bench 2.4.0` + `Qiskit/benchpress` frozen `v1.0.0` baseline)
  - **Sprint 1 (`aef89cc`)**: 8 standard 2Q lowerings (`cy`, `cs`, `csdg`, `csx`, `dcx`, `iswap`, `rxx`, `ryy`), `split_terminal_measures` in bidirectional SABRE + `qcc-py` `effective_num_physical` layout chaining, `mqt-bench 2.4.0` suite names (`vqe_real_amp`, `vqe_su2`), Cargo 1.100 `redundant_homepage` fix
  - **Sprint 2 (`2b5d12c`)**: Eliminated SABRE hot-loop allocations (`-86.7%` to `-88.5%` on `127q`/`156q`), depth-aware parallel multi-trial routing (`t=1 == t=4` bit-identical SHA-256), `VF2` Candidate 0 anchoring (`ghz_50_heron` stays `0` SWAPs)
  - **Sprint 3 (`c9e5fbb`)**: Zero-clone fast paths in `direction` (`-94.8%` on `156q`) & `translation`, selective dirty-qubit eviction in `kak_resynthesis` (`-84.9%` on `156q`), `>= 25%` wide-slice `O3` `PhasePolynomialPass` locality gate (`qft_20 O3` `1,089 -> 860` 2Q)
  - **Sprint 4 (`9e4c786`)**: Zero-overhead `has_non_uniform_calibration_error()` guard, calibration-aware initial `VF2` + error-weighted SABRE + Stage 4.6 `VF2PostLayout` with exact log-infidelity scoring (`0` extra SWAPs, `SV err < 1e-12`, up to `134.9×` ESP improvement on heterogeneous noisy `heavy_hex_27`)
  - **CI & Soundness Fixes (`db30fab`)**: `PhasePolynomialPass` `find_safe_anchor` contracted batch-anchor ordering fix (`PROPTEST_CASES=2000`: `0` failures), `test_kak_resynthesis.py` non-regression/aggregate update (`150 -> 131` CX), `.github/workflows/wheels.yml` + `pyproject.toml` non-recursive `maturin sdist` fix
  - **`v1.1.0` Release Cut**: 5-workspace bump to `1.1.0`, offline release rebuilds (`qcc`, `qcc-capi`, `qcc-ftqc`, `qcc-wasm`, `qcc-py` `abi3` wheel `2.4M` & `sdist` `1.3M` with `0` `dist/`/`.tmp*` entries), `CHANGELOG.md` / `README.md` / `progress.md` refresh, Final 5-Workspace Tier 2 Release Gate, local commit & annotated tag `v1.1.0`
- **Final 5-Workspace Tier 2 Release Gate Evidence (All 10 Gates Passed)**:
  - Gate 1 `cargo fmt --check` (all 5 workspaces): **PASS (`GATE_1_FMT_OK`)**
  - Gate 2 `cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init -W clippy::needless-range-loop` (root `--no-default-features`/default/`--all-features`, `qcc-python`, `qcc-capi`, `qcc-ftqc` default/`--all-features`, `qcc-wasm`): **PASS (`GATE_2_CLIPPY_OK`)**
  - Gate 3 `RUSTDOCFLAGS="-D warnings" cargo doc --offline --no-deps` (root, `qcc-ftqc` default + `experimental-qldpc`, `qcc-wasm`): **PASS (`0` warnings, `GATE_3_RUSTDOC_OK`)**
  - Gate 4 `cargo tree --offline` isolation audit (`root_py_in_tree=0`, `root_no_default_rayon=0`, `ftqc_deps_on_qcc=1`, `wasm_rayon=0`): **PASS (`GATE_4_TREE_OK`)**
  - Gate 5 Full Rust test & doctest suites: root **`1,824 passed / 0 failed / 0 ignored`** across **`56`** entries; root `--no-default-features` targeted **`336`** (`backend_mlir` `4`, `backend_qir` `5`, `compiler_end_to_end` `78`, `routing` `249`); `qcc-capi` **`5 passed`**; `qcc-ftqc` default **`23`** (`21 + 2 doctests`) & `--features experimental-qldpc` **`27`** (`25 + 2 doctests`); `qcc-wasm` **`4`** (`3 + 1 doctest`) (`GATE_5_RUST_TESTS_OK`)
  - Gate 6 C99 ABI `1.1.0`: `qcc.h` ↔ `libqcc_capi.so` **`46/46` symbols**, `test_capi.c` ASan/UBSan **PASS**, `examples/c_api/` (`test`, `test-shared`, `clean`) **PASS**, `test_ctypes_smoke.py` **`2/2 OK`** (`1.1.0`, `GATE_6_CAPI_OK`)
  - Gate 7 Packaging, `1.1.0` `abi3` wheel/`sdist` & `pytest`: root `cargo package --offline --allow-dirty` **`463` files (`6.3MiB` / `1.2MiB` compressed)**, `yanked_hits=0`; `qcc-ftqc --list` **`33` files**; `test_wheel_smoke` + `test_release_packaging` + `test_playground_assets` **PASS**; `pytest crates/qcc-python/tests/ -v` **`39 passed`** (`17.13s`) (`GATE_7_PACKAGING_PYTEST_OK`)
  - Gate 8 Independent oracles, fuzz suites & 200-iter `morphq --seed 149`: 6 oracle suites **`21/21 OK`** (`112.786s`); 3 fuzz unit suites **`9/9 OK`** (`21.807s`); `morphq_mutator.py --seed 149 --iterations 200` **`200/200`** (`20/20` `>16q`, `worst=6.879e-11`, `4.0763s`) (`GATE_8_ORACLES_FUZZ_OK`)
  - Gate 9 `ci_check.py`: `--stage core` **PASS** (`f865990ea401f717...`); `--stage campaign --benchmark-trials 2` **PASS** (`1,080` corpus `exhaustive=836, sampled=244`, `40/40` faults, `72` bench records) (`GATE_9_CI_OK`)
  - Gate 10 Safety, versions, doc links & root isolation: **`ZERO_UNSAFE_CODE`**, `./target/release/qcc --version` == **`qcc 1.1.0`**, `ctypes qcc_version` == **`1.1.0`**, `qcc-py` metadata == **`1.1.0`**, **`ROOT_PURE_RUST_OK`**, **`DOCS_LINKS_OK`**, `target/external_benchmarks_v1_0_0/` untouched (`GATE_10_SAFETY_VERSIONS_DOCS_OK`)

