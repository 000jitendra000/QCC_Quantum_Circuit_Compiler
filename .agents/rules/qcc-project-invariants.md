---
description: Non-negotiable architectural, mathematical, and implementation invariants for QCC (Quantum Circuit Compiler)
trigger: always_on
---

# QCC Non-Negotiable Project Invariants

Every agent session working on the **QCC (Quantum Circuit Compiler)** codebase must strictly enforce the following rules and invariants without exception.

---

## 1. Mathematical Conventions & Semantics

1. **Little-Endian Qubit Indexing**:
   - Logical qubit $q[0]$ is the **least-significant bit (LSB)** in the statevector integer index.
   - Computational basis states are displayed as $|q_{n-1} \, q_{n-2} \dots q_1 \, q_0\rangle$ (rightmost bit is $q[0]$).
   - Statevector index $i = \sum_{k=0}^{n-1} q_k \cdot 2^k$.
2. **Column Vectors & Execution Order**:
   - Statevectors are column vectors. Operations act by left multiplication.
   - If operation $A$ executes before operation $B$, their combined operator is $B \cdot A$.
3. **Gate Operand Order**:
   - For $CX(q_{\text{ctrl}}, q_{\text{targ}})$: **Operand 0 is control**, **Operand 1 is target**.
4. **Circuit-Level Global Phase**:
   - Preserve explicit circuit global phase: $U_{\text{circuit}} = e^{i\phi} U_{\text{operations}}$.
   - Never discard global phase during decomposition or synthesis.
   - For equivalence checking, verify against **one single common global phase** across all test states. **Never choose an independent phase per test state or basis column.**
5. **No Measurement-Distribution Equivalence**:
   - Equal measurement outcome probabilities do NOT establish unitary equivalence. Unitary equivalence requires statevector amplitude comparison up to a common global phase.

---

## 2. QccIR & Dependency Invariants

1. **QccIR Identity**:
   - QCC's internal representation is **QccIR** (a typed dependency DAG per basic block).
   - **Never refer to QccIR as Microsoft QIR**. QIR is Microsoft's LLVM-based quantum IR; interoperability with it is strictly an export target.
2. **Classical & Quantum Wire Hazards**:
   - Orderings on classical wires must model **Read-After-Write (RAW)**, **Write-After-Read (WAR)**, and **Write-After-Write (WAW)**.
   - Maintain a per-wire `WireAccessState` (last writer + outstanding readers). A single previous-node pointer is strictly insufficient.
3. **Stable Semantic Operation IDs**:
   - Use QCC-owned stable `OperationId` (e.g., `u64`).
   - **Never expose petgraph `NodeIndex` or `EdgeIndex` as permanent semantic IDs**.
4. **Transactional Rewriting**:
   - Graph transformations must use centralized transactional rewrite helpers with automatic dependency reconnection, cycle detection, and rollback. Direct petgraph mutation across passes is prohibited.
5. **Deterministic Serialization**:
   - Graph traversals, serialization, and compilation artifacts must follow deterministic topological order.

---

## 3. Target, Layout, & Ancilla Invariants (ADR-0001)

1. **Hardware-Independent Target Model**:
   - Target operations, coupling graphs, and directionalities must be dynamically resolved from `Target`. Never hardcode vendor-specific bases in compiler passes.
2. **The "Explicit Unknown" Principle**:
   - Missing hardware timing or calibration data is modeled as `None` (`Unknown`), **never assumed to be zero**.
3. **Injective Layout Tracking**:
   - Logical qubits ($Q$) and physical qubits ($P$) use distinct typed IDs.
   - The compiler must explicitly track both initial layout ($L_{\text{initial}}$) and final layout ($L_{\text{final}}$) across all $SWAP$ insertions.
4. **Strict Ancilla Zero-State Policy (ADR-0001)**:
   - Every physical qubit not occupied by a logical qubit starts in $|0\rangle$ and **must return to $|0\rangle$ at circuit termination**.
   - The layout-aware verifier verifies the complete $2^n$-dimensional physical state. Silently tracing out or ignoring unused physical qubits is strictly prohibited.
5. **Final Target Legality Check**:
   - All physical circuits must pass the final target legality validator before scheduling or backend export.

---

## 4. Simulator Invariants

1. **In-Place $\mathcal{O}(2^n)$ Kernels**:
   - Normal simulation uses `num_complex::Complex64`.
   - Single-qubit gates act on amplitude pairs ($\mathcal{O}(2^n)$).
   - Two-qubit gates act on amplitude quartets ($\mathcal{O}(2^n)$).
   - **Never allocate or construct dense $2^n \times 2^n$ global matrices during ordinary simulation.**
2. **Deterministic Sampling**:
   - Terminal measurements sample from the final probability distribution using a seeded RNG without re-simulating the circuit per shot.
3. **Resource Limits**:
   - Check state memory ($16 \cdot 2^n$ bytes) against resource limits before allocation. Refuse unsafe allocations cleanly with structured errors.

---

## 5. Engineering Governance, `v0.4.0+` Baseline & Two-Tier Verification

1. **Stable Rust Toolchain**:
   - Implement strictly in stable Rust. No nightly features, no unverified unsafe code.
2. **Authoritative Baseline (`v0.4.0+`) & Superseded History**:
   - Phases 1–59 (M1–M6) and Roadmap v3.1 baseline capabilities through `v0.4.0+` are shipped and preserved cleanly:
     - Independent Qiskit oracle (`tools/independent_oracle/`, dev/CI only), per-pass diagnostics (M8), multi-candidate routing (M9), logical SWAP elision (ADR-0006), pure-Rust post-routing KAK resynthesis (`default: true`, ADR-0007), 27q–127q Grid/Heavy-Hex presets, the isolated `crates/qcc-python/` PyO3 + Qiskit 2.6 plugin (ADR-0008), and WP10/WP11 routing/optimizer speedups.
   - The old 105-phase roadmap (`docs/source/original-roadmap.docx` Phases 60–105) remains **superseded** and must never be used to select future tasks.
   - Check `docs/project-state/progress.md` and the user's explicit request to determine the active work package or milestone unit.
3. **Strict Scope & Isolation Boundaries**:
   - Work on one defined work package/task at a time; do not invent unrelated features or parallel project directions.
   - Noise simulation, density-matrix simulation, dynamic CFG execution (mid-circuit measurement collapse/trajectories), MPS, and remote provider adapters remain deferred unless explicitly requested by the user.
   - **Pure-Rust Root Isolation**: Root `qcc` must remain 100% pure Rust with zero Python, PyO3, or Qiskit runtime/build dependencies. Python bindings belong exclusively in `crates/qcc-python/`, and verification oracle tooling belongs exclusively in `tools/independent_oracle/` (never called inside normal Rust compilation paths, and never calling QCC's internal equivalence checker to determine oracle pass/fail).
   - Do not modify established architectural contracts or historical decisions (Phases 1–59, ADR-0001..ADR-0008) without explicit review, and do not push commits unless explicitly requested.
4. **Oracle & Phase Verification Rules**:
   - Emitted manifests must be generated directly from actual compiler result data (`CompilationResult`), never reconstructed from terminal stdout.
   - Keep common-global-phase semantic equivalence authoritative, enforce ADR-0001 clean ancillas across the full $2^{n_{\text{phys}}}$ physical state, and handle unsupported QASM constructs transparently without silently dropping phases or operations.
5. **Two-Tier Verification & Exit Gates**:
   - **Tier 1 — Fast Iteration Gate (Default for all intermediate phases / work packages)**: Run `cargo fmt --check`, `cargo clippy --offline --all-targets -- -D warnings`, and **targeted tests** for touched modules (plus `pytest` only when `crates/qcc-python/` changes). Do **NOT** run the full 42-binary `cargo test` suite, `cargo doc`, `ci_check.py --stage core`, or `ci_check.py --stage campaign` during intermediate phases unless explicitly requested; note clearly when Tier 2 is deferred to milestone end.
   - **Tier 2 — Full Milestone / Release Gate (Run once at milestone end or before tagging/pushing a release)**: Run full `cargo test --offline`, `cargo doc --no-deps`, `crates/qcc-python` `maturin` + `pytest`, `ci_check.py --stage core`, and `ci_check.py --stage campaign`.
   - A work package or milestone is not complete until its applicable tier gate passes with verified command output. Update `docs/project-state/progress.md` only with verified evidence.

