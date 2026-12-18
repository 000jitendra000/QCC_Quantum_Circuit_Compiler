---
description: Step-by-step workflow for implementing and verifying QCC Roadmap v3.1 sessions and phases
---

# QCC Phase & Session Execution Workflow

> [!NOTE]
> **Active Baseline (`v0.4.0+`) & Engineering Plan (Roadmap v3.1+)**:
> Phases 1–59 (M1–M6) and Roadmap v3.1 Phases 60–85 (M7–M12) up through `v0.4.0+` are complete and preserved cleanly. Current active capabilities include pure-Rust post-routing KAK resynthesis (`default: true`, ADR-0007), 27q–127q Grid/Heavy-Hex presets, the isolated `crates/qcc-python/` PyO3 + Qiskit 2.6 plugin (`ADR-0008`; root `qcc` stays 100% pure Rust), and WP10/WP11 routing and batched-rewrite optimizations. Check [`docs/project-state/progress.md`](../../docs/project-state/progress.md) and the user's explicit task prompt for the next active work package or milestone unit.

This workflow governs the execution of any implementation session or phase in the **QCC (Quantum Circuit Compiler)** project. Future agent sessions must execute these steps sequentially and adhere strictly to milestone, session, and phase boundaries.

---

## M7 Five-Session Execution Model (Phases 60–70)

For **Milestone M7 (Independent Verification Oracle v0.2)**, Phase IDs `60`–`70` are retained for traceability and acceptance checklists, but implementation and review proceed as **five practical sessions** (not 11 isolated commits):

1. **Session 1 — Contract and manifest-first Rust work** *(Phases 60 & 63 manifest deliverable)*:
   - Inspect actual Phase 59 compiler result types, CLI, layout types, targets, and CI.
   - Finalize the oracle ADR and versioned manifest schema (explicitly defining logical-to-physical mapping direction).
   - Implement versioned machine-readable compilation manifest emission as the first Rust code change, generated directly from actual compiler result data (`CompilationResult`) — never parsed from terminal output.
2. **Session 2 — Pinned environment and real-QCC-QASM compatibility** *(Phases 61 & 63 QASM-import validation)*:
   - Pin Python, `qiskit`, and `qiskit-qasm3-import` in `tools/independent_oracle/` (keeping `qcc-core` and normal Rust execution 100% Python-free).
   - Import and simulate actual QCC-emitted physical OpenQASM 3 circuits (`rz`, `sx`, `cx`, `gphase`, parameter expressions). Document exact compatibility; use documented semantics-preserving fallbacks or classify unsupported — never silently drop phase or operations.
3. **Session 3 — Canonical cases, independent runners and semantic comparator** *(Phases 62–66)*:
   - Build neutral canonical cases and separate independent Qiskit/QCC adapters.
   - Implement black-box QCC execution, endianness/layout normalization, common-global-phase semantic comparison, full physical clean-ancilla verification (ADR-0001; no tracing out spare qubits), and the separate informational strict phase-accounting diagnostic (`PASS` / `MISMATCH` / `UNVERIFIED`).
4. **Session 4 — Fault injection, difficult corpus and fair Qiskit baseline** *(Phases 67, 68, 70 baseline)*:
   - Validate the oracle against positive fixtures and injected faults (bad layouts, endian mistakes, corrupted manifest phase, wrong physical gates/CX orientation, residual ancilla population/entanglement, unsupported non-unitary features).
   - Scale to 1,000+ deterministic cases (deep circuits, non-adjacent interactions, linear/ring topologies, dense high-SWAP workloads, multiple initial layouts, reversed CX directions, logical SWAPs, spare physical qubits).
   - Run aligned multi-trial QCC vs. Qiskit comparisons with equal declared trial counts $N$, recording seeds, configs, best/median/worst, spread, wall-clock compile time, and Qiskit internal randomized trial disclosures.
5. **Session 5 — CI integration, reproducible results and v0.2 acceptance** *(Phases 69 & 70 acceptance)*:
   - Integrate deterministic PR smoke/regression checks and broader seeded main/release/scheduled CI runs with failure artifact uploads.
   - Publish reproducible machine-readable and README results (including losses honestly), complete the v0.2 acceptance report, and stop before M8 until v0.2 acceptance is signed off.

---

## Step 1: Identify Active Unit & Verify Governance Boundaries

1. Confirm the active work package or milestone unit requested by the user, inspecting [`docs/project-state/progress.md`](../../docs/project-state/progress.md) and recent commits for the current `v0.4.0+` baseline.
2. Locate the relevant specification or ADR in `docs/roadmap/` or `docs/decisions/`:
   - Roadmap v3.1 continuation reference (Phases 60–85 / M7–M12): [`docs/roadmap/phases-060-085.md`](../../docs/roadmap/phases-060-085.md)
   - Preserved historical baseline (Phases 1–59 / M1–M6):
     - Phases 1–11: [`docs/roadmap/phases-001-011.md`](../../docs/roadmap/phases-001-011.md)
     - Phases 12–27: [`docs/roadmap/phases-012-027.md`](../../docs/roadmap/phases-012-027.md)
     - Phases 28–36: [`docs/roadmap/phases-028-036.md`](../../docs/roadmap/phases-028-036.md)
     - Phases 37–43: [`docs/roadmap/phases-037-043.md`](../../docs/roadmap/phases-037-043.md)
     - Phases 44–53: [`docs/roadmap/phases-044-053.md`](../../docs/roadmap/phases-044-053.md)
     - Phases 54–59: [`docs/roadmap/phases-054-059.md`](../../docs/roadmap/phases-054-059.md)
3. Enforce roadmap governance guards:
   - Never use the superseded 105-phase roadmap (`docs/source/original-roadmap.docx` Phases 60–105).
   - Keep root `qcc` 100% pure Rust (no Python/PyO3/Qiskit runtime or build dependencies outside `crates/qcc-python/` and `tools/independent_oracle/`).
   - Keep explicitly deferred tracks (noise simulation, density-matrix simulation, dynamic CFG mid-circuit execution/trajectories, MPS, and remote provider adapters) out of scope unless explicitly requested by the user.
4. Read every field of the relevant phase/session specification: Objective, Prerequisites, Ordered Tasks, Files, Tests, Definition of Done, Failure Modes, and Exit Gate.

---

## Step 2: Validate Prerequisites & Exit Gates

1. Open [`docs/project-state/progress.md`](../../docs/project-state/progress.md).
2. Verify that all prerequisite phases and prior sessions are marked **Completed** with verified exit-gate evidence.
3. **Hard Stop Condition**: If any prerequisite has not passed its exit gate, **halt execution immediately** and report the dependency blocker to the user.

---

## Step 3: Inspect Workspace State & Existing Interfaces

1. Inspect the existing source tree (`src/`) and tests (`tests/`) directly before designing changes — never assume a CLI flag, manifest option, or API already exists.
2. Check existing `tools/` and `.github/workflows/` if applicable.
3. Verify that the working directory is clean (`git status --short`).

---

## Step 4: Prepare Bounded Implementation Plan

1. Using [`docs/templates/phase-plan.md`](../../docs/templates/phase-plan.md), outline the concrete tasks for the single active session or phase.
2. Define exact files to create/modify and tests to write.
3. Verify the plan against [`.agents/rules/qcc-project-invariants.md`](../rules/qcc-project-invariants.md) and [`AGENTS.md`](../../AGENTS.md).
4. Keep scope strictly bounded to the active session or phase.

---

## Step 5: Execute Implementation Tasks

1. Follow the ordered tasks sequentially.
2. Stop immediately if a correctness-critical issue or unresolved external dependency (such as Qiskit OpenQASM 3 importer incompatibility) is discovered; resolve or document/classify it transparently rather than hiding semantic loss.
3. Use stable Rust only (`#![feature(...)]` is prohibited).
4. Respect all mathematical, QccIR, Target/Layout/ADR-0001, Simulator, and M7 Oracle invariants.

---

## Step 6: Implement Required Tests

1. Add all unit, integration, property, and (in M7+) fault-injection / corpus tests required by the session or phase.
2. Assert exact mathematical semantics (full statevectors up to one common global phase, layout permutations, clean ancillas), never histogram-only checks.

---

## Step 7 & Step 8: Two-Tier Verification Policy

Verification follows a strict **Two-Tier Verification Policy** so intermediate work packages iterate rapidly without sacrificing full milestone/release rigor:

### Tier 1 — Fast Iteration Gate (Default for ALL Intermediate Phases / Work Packages)

Unless the user explicitly requests a full regression sweep, run **ONLY** formatting, strict Clippy lints, and targeted tests covering the modified modules:

```bash
# 1. Formatting check
cargo fmt --check

# 2. Linter / Clippy with zero warnings
cargo clippy --offline --all-targets -- -D warnings

# 3. Targeted Rust tests for the touched crate/module(s)
cargo test --offline --test <touched_suite>   # or cargo test --offline --lib <module>
```

- Run `pytest` (`crates/qcc-python/tests/`) **only** when `crates/qcc-python/` or its FFI contract changes (re-running `cargo fmt --manifest-path crates/qcc-python/Cargo.toml --check` and `cargo clippy --manifest-path crates/qcc-python/Cargo.toml --offline --all-targets -- -D warnings` as well).
- Do **NOT** run the full 42-binary `cargo test` suite, `cargo doc`, `ci_check.py --stage core`, or `ci_check.py --stage campaign` during intermediate phases unless explicitly requested by the user.
- If Tier 2 checks are deferred under this policy, state explicitly in your completion report which Tier 1 checks ran and that Tier 2 full-suite regression verification is deferred to milestone end / release gating.

### Tier 2 — Full Milestone / Release Gate (Run ONCE at Milestone End or Pre-Release)

Run **once** when closing a milestone or before tagging/pushing a release (or when explicitly requested):

```bash
# 1. Formatting & strict Clippy (root + Python crate)
cargo fmt --check
cargo fmt --manifest-path crates/qcc-python/Cargo.toml --check
cargo clippy --offline --all-targets -- -D warnings
cargo clippy --manifest-path crates/qcc-python/Cargo.toml --offline --all-targets -- -D warnings

# 2. Full Rust test & documentation build (must pass without requiring Python/Qiskit)
cargo test --offline
cargo doc --no-deps

# 3. Python FFI build + Qiskit plugin tests (when Python tooling is present)
maturin develop --release --manifest-path crates/qcc-python/Cargo.toml -- --offline
pytest crates/qcc-python/tests/test_qiskit_plugin.py -v

# 4. Independent Qiskit oracle core & campaign suites
python3 tools/independent_oracle/ci_check.py --stage core --artifact-dir target/release_oracle_core
python3 tools/independent_oracle/ci_check.py --stage campaign --benchmark-trials 2 --artifact-dir target/release_oracle_campaign
```

All executed commands must exit cleanly with code `0`, with zero unexplained semantic equivalence failures.

---

## Step 9: Verify Exit Gate

1. Compare actual command and test outputs directly against the **Explicit Exit Gate** of the session/phase.
2. If criteria are not 100% satisfied:
   - The session/phase is **NOT COMPLETE**.
   - Do not mark it completed or advance to the next unit.
   - Debug and resolve the failure (or stop and report blockers candidly).

---

## Step 10: Report, Update Progress Ledger & Checkpoint

1. Draft a completion report using [`docs/templates/phase-completion-report.md`](../../docs/templates/phase-completion-report.md) and save it to `docs/project-state/reports/` (e.g., `milestone-mXX.md`).
2. Update [`docs/project-state/progress.md`](../../docs/project-state/progress.md) only with verified command/test evidence.
3. Create a meaningful local Git checkpoint after the session/phase exit gate passes (do not manufacture commits for tiny sub-items; **never push unless explicitly requested by the user**).
4. Report completion honestly to the user with exact test results, exit-gate confirmation, and the next authorized unit.
