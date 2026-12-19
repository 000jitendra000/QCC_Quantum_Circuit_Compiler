# Stage `V4-S04` Atomic Backlog (`Phases 104–109` → `v0.7.5`)

**Stage Goal**: Add non-local quantum circuit optimization behind strict convexity and cost gates — extracting value-semantic `PhasePolynomial`, `PauliNetwork`, and bounded `ZxGraph` IRs from imperative `QccIR` basic-block DAGs (`ADR-0011`), implementing `GraySynth` + Patel–Markov–Hayes (`PMH`) CNOT synthesis, Pauli-gadget commutation/resynthesis, cost-gated local ZX rewriting with gFlow-preserving extraction, `OptimizationLevel::O3` orchestration targeting the remaining Phase 70 CX gap (`≤ 261`), and full Tier 2 + 1,080-corpus oracle validation for `v0.7.5`.

**Audited Baseline Paths (`v0.7.0`, Commit `e3404bf`)**:
- `QccIR` & transactional rewrites: `src/ir/{graph.rs,operation.rs,circuit.rs,annotation.rs,parameter.rs,validation.rs,node.rs}`, `src/ir/rewrite/{mod.rs,fuse.rs,replace.rs,insert.rs,remove.rs,expand.rs,swap.rs}` (`CircuitTransaction::replace_sequence`, `replace_sequences_batch`, `check_convexity`).
- Optimizer subsystem: `src/optimizer/{mod.rs,config.rs,pipeline.rs,report.rs}`, `src/optimizer/algebra/`, `src/optimizer/passes/{mod.rs,identity.rs,cancellation.rs,rotation_merge.rs,one_qubit_fusion.rs,commutation_reorder.rs,commutative_cancellation.rs,kak_resynthesis.rs,logical_swap_elision.rs}`.
- Compiler & CLI: `src/compiler/{config.rs,pipeline.rs,result.rs}`, `src/cli/compile.rs`.
- Verification & oracle: `tests/optimizer.rs`, `tests/optimizer/`, `tools/independent_oracle/ci_check.py`, `crates/qcc-python/tests/`.

---

## Phase 104 — `ADR-0011` & Convex Phase-Polynomial IR Extraction (`V4-S04.P104`)

### `V4-S04.P104.T01` — Author `ADR-0011` Non-Local Dual-IR & Phase-Polynomial Contract
- **Prerequisites**: `v0.7.0` (`e3404bf`) complete.
- **Target Files / Crates**: `docs/decisions/ADR-0011-nonlocal-phasepoly-zx.md`.
- **API / Invariant Contract**: Freeze dual-representation boundary (`QccIR` DAG vs. value-semantic `PhasePolynomial`/`PauliNetwork`/`ZxGraph`), exact gate alphabet `{cx, rz, z, s, sdg, t, tdg, x}`, affine parity convention $|x\rangle \mapsto |Ax \oplus b\rangle$ with `u64` bitmasks (`max_slice_qubits = 64`), exact global-phase rules (`Z`, `S`, `Sdg`, `T`, `Tdg`, `RZ(2π)` spinor sign), convexity rule, and hard cost-acceptance gates for Phases 105–107.
- **Tier 1 Command**: `git diff --stat docs/decisions/ADR-0011-nonlocal-phasepoly-zx.md`
- **Rollback / Fallback**: Revert doc if any mathematical convention conflicts with `src/quantum/gate_matrix.rs`.
- **Verifiable Checks**:
  - `V4-S04.P104.T01.C01`: Matches `src/quantum/gate_matrix.rs` exact matrices for `RZ`, `Z`, `S`, `Sdg`, `T`, `Tdg`, `X`, `CX`.
  - `V4-S04.P104.T01.C02`: Documents row/column $\mathbb{F}_2$ parity convention $|x\rangle \mapsto |Ax \oplus b\rangle$.
  - `V4-S04.P104.T01.C03`: Specifies `max_slice_qubits = 64` cap and overflow refusal.
  - `V4-S04.P104.T01.C04`: Records hard non-increasing cost gates for Phases 105–107.

### `V4-S04.P104.T02` — Scaffold `src/optimizer/nonlocal/` & Reusable `is_slice_convex` Checker
- **Prerequisites**: `V4-S04.P104.T01`.
- **Target Files / Crates**: `src/optimizer/nonlocal/mod.rs`, `src/optimizer/mod.rs`.
- **API / Invariant Contract**: Expose `is_slice_convex(circuit, op_ids) -> bool` reusing `crate::ir::rewrite::fuse::check_convexity` so Phases 104–107 share one authoritative convexity check without touching raw `petgraph` internals.
- **Tier 1 Command**: `cargo check --offline --all-targets`
- **Rollback / Fallback**: Keep `nonlocal` module purely additive (zero changes to default `O0–O2` behavior).
- **Verifiable Checks**:
  - `V4-S04.P104.T02.C01`: Reuses `check_convexity` without duplicating `petgraph` traversal.
  - `V4-S04.P104.T02.C02`: Rejects empty lists, duplicate IDs, and diamond non-convex sets.
  - `V4-S04.P104.T02.C03`: Returns `true` for singleton and contiguous convex slices.
  - `V4-S04.P104.T02.C04`: Compiles cleanly with `--no-default-features`.

### `V4-S04.P104.T03` — Implement `PhasePolynomial` Representation & Forward Parity Simulation
- **Prerequisites**: `V4-S04.P104.T01`, `V4-S04.P104.T02`.
- **Target Files / Crates**: `src/optimizer/nonlocal/phase_poly.rs`.
- **API / Invariant Contract**: Define `PhasePolynomial { num_qubits, parity_matrix: Vec<u64>, flip_mask: u64, terms: BTreeMap<u64, f64>, global_phase: f64 }` with `from_slice`, `eval_diagonal_phase`, `eval_output_basis`, and $\det(A) = 1 \pmod 2$ invertibility check; track exact `X` flip conjugation ($X R_Z(\theta) X = R_Z(-\theta)$), `Z/S/Sdg/T/Tdg` global phases, and `RZ(±2π)` spinor sign (`+π`).
- **Tier 1 Command**: `cargo test --offline --test optimizer phase_poly`
- **Rollback / Fallback**: Return structured `NonLocalError` on unsupported gates, symbolic params, or `> 64` qubits.
- **Verifiable Checks**:
  - `V4-S04.P104.T03.C01`: Exact $\det(A) = 1 \pmod 2$ verification over $\mathbb{F}_2$.
  - `V4-S04.P104.T03.C02`: Merges non-adjacent `RZ` terms sharing identical parity mask modulo $4\pi$ with exact spinor sign.
  - `V4-S04.P104.T03.C03`: Rejects unresolved symbolic parameters cleanly.
  - `V4-S04.P104.T03.C04`: Zero `unsafe` code and zero new external crates.

### `V4-S04.P104.T04` — Implement Maximal Strictly Convex Slice Extraction
- **Prerequisites**: `V4-S04.P104.T03`.
- **Target Files / Crates**: `src/optimizer/nonlocal/phase_poly.rs`.
- **API / Invariant Contract**: Implement `extract_convex_phase_poly_slices(circuit, config) -> Vec<PhasePolySlice>` using topological-order taint propagation across ineligible boundaries (`Measure`, `Reset`, `Barrier`, `Operation::BoxBoundary`, non-slice gates, symbolic params) and enforcing `max_slice_qubits <= 64` and `is_slice_convex == true` on every emitted slice.
- **Tier 1 Command**: `cargo test --offline --test optimizer phase_poly`
- **Rollback / Fallback**: Fall back to smaller convex sub-slices whenever a slice exceeds `max_slice_qubits`.
- **Verifiable Checks**:
  - `V4-S04.P104.T04.C01`: Never crosses `Measure`, `Reset`, `Barrier`, or `Operation::BoxBoundary`.
  - `V4-S04.P104.T04.C02`: Diamond pattern `CX(0,1)->H(1)->CX(1,2)->CX(0,2)` never produces a non-convex slice.
  - `V4-S04.P104.T04.C03`: All emitted slices are mutually disjoint and deterministic.
  - `V4-S04.P104.T04.C04`: `max_slice_qubits` cap respected without bit-shift overflow.

### `V4-S04.P104.T05` — Implement Lossless Baseline Reconstruction (`to_reference_ops`)
- **Prerequisites**: `V4-S04.P104.T03`.
- **Target Files / Crates**: `src/optimizer/nonlocal/phase_poly.rs`.
- **API / Invariant Contract**: Implement `PhasePolynomial::to_reference_ops(&self, qubits: &[QubitId]) -> Result<(Vec<Operation>, f64), NonLocalError>` synthesizing each parity term via compute/uncompute CNOT ladder + `rz(theta)`, synthesizing residual $A \in GL(k, \mathbb{F}_2)$ via reversed Gauss-Jordan elimination over $\mathbb{F}_2$, and emitting trailing `x` flips for `flip_mask`.
- **Tier 1 Command**: `cargo test --offline --test optimizer phase_poly`
- **Rollback / Fallback**: Fail closed if `parity_matrix` is singular or `qubits.len() != num_qubits`.
- **Verifiable Checks**:
  - `V4-S04.P104.T05.C01`: Exact round-trip reconstruction preserves output basis state $|Ax \oplus b\rangle$.
  - `V4-S04.P104.T05.C02`: Exact global-phase-inclusive statevector equivalence `< 1e-12` across 500 random circuits.
  - `V4-S04.P104.T05.C03`: Transactional reinsertion via `CircuitTransaction::replace_sequence` yields acyclic validated DAG.
  - `V4-S04.P104.T05.C04`: Handles zero-term pure-CNOT/X slices and empty/identity slices cleanly.

### `V4-S04.P104.T06` — Add `phase_poly_extract.rs` Tests & Run Phase 104 Tier 1 Gate
- **Prerequisites**: `V4-S04.P104.T01`–`T05`.
- **Target Files / Crates**: `tests/optimizer/phase_poly_extract.rs`, `tests/optimizer.rs`.
- **API / Invariant Contract**: Verify 500-case `proptest` (2q–6q mixing `{cx, rz, z, s, sdg, t, tdg, x}`, negative angles, `±2π` wraps), diamond convexity isolation, barrier/`BoxBoundary`/symbolic rejection, parity merging, and transactional reinsertion dry-run.
- **Tier 1 Command**: `cargo fmt --check && cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init && cargo check --offline --no-default-features && cargo check --offline --manifest-path crates/qcc-python/Cargo.toml && PATH="$(pwd)/.venv/bin:$PATH" cargo test --offline --test optimizer`
- **Rollback / Fallback**: Fix any global-phase or convexity defect before starting Phase 105.
- **Verifiable Checks**:
  - `V4-S04.P104.T06.C01`: 500-case `proptest` worst statevector error `< 1e-12` (including global phase).
  - `V4-S04.P104.T06.C02`: Diamond non-convexity and barrier/`BoxBoundary` guards pass.
  - `V4-S04.P104.T06.C03`: `fmt`, `clippy -D warnings`, `--no-default-features`, and `qcc-python` check pass.
  - `V4-S04.P104.T06.C04`: Zero `unsafe` in `src/`.

---

## Phase 105 — `GraySynth` & Patel–Markov–Hayes (`PMH`) CNOT Synthesis (`V4-S04.P105`)

### `V4-S04.P105.T01` — Implement Patel–Markov–Hayes (`PMH`) Block-Elimination CNOT Synthesizer
- **Prerequisites**: `V4-S04.P104` complete.
- **Target Files / Crates**: `src/optimizer/nonlocal/pmh.rs`, `src/optimizer/nonlocal/mod.rs`.
- **API / Invariant Contract**: Synthesize invertible $A \in GL(k, \mathbb{F}_2)$ into `Vec<(usize, usize)>` CX gates with section width $m = \max(1, \lfloor \log_2 k / 2 \rfloor)$ (and configurable sweep over $m \in [1, 4]$ picking min CX), verifying simulated output matrix equals $A$ identically.
- **Tier 1 Command**: `cargo test --offline --test optimizer pmh`
- **Rollback / Fallback**: Reject singular matrices and fall back to original CX slice if synthesized CX count exceeds original.
- **Verifiable Checks**:
  - `V4-S04.P105.T01.C01`: Verified exact $A$ reconstruction across 1,000 random $GL(k, \mathbb{F}_2)$ matrices (`k=2..16`).
  - `V4-S04.P105.T01.C02`: Strictly reduces CX count vs. naive Gaussian elimination on dense `8q–16q` matrices.
  - `V4-S04.P105.T01.C03`: Deterministic tie-breaking across repeated runs.
  - `V4-S04.P105.T01.C04`: Handles $I_k$ with `0` CX gates.

### `V4-S04.P105.T02` — Implement `GraySynth` Phase-Polynomial Synthesis Core
- **Prerequisites**: `V4-S04.P105.T01`.
- **Target Files / Crates**: `src/optimizer/nonlocal/gray_synth.rs`, `src/optimizer/nonlocal/mod.rs`.
- **API / Invariant Contract**: Recursively split active parity columns using the Amy–Azimzadeh–Mosca `GraySynth` heuristic (choosing cofactor pivot maximizing balanced ones/zeros), synthesize phase rotations + residual linear matrix $A_{\text{res}} = A \cdot C_{\text{synthesized}}^{-1}$ via `PMH`, and emit trailing `x` flips for `flip_mask`.
- **Tier 1 Command**: `cargo test --offline --test optimizer gray_synth`
- **Rollback / Fallback**: Verify algebraic equivalence via `PhasePolynomial::from_slice` before accepting output.
- **Verifiable Checks**:
  - `V4-S04.P105.T02.C01`: Exact statevector equivalence `< 1e-12` (including global phase) on random phase polynomials.
  - `V4-S04.P105.T02.C02`: Merges duplicate parities and cancels zero/4π angles cleanly.
  - `V4-S04.P105.T02.C03`: Handles single-qubit-only terms with `0` CX gates.
  - `V4-S04.P105.T02.C04`: Preserves `flip_mask` bit-flips accurately.

### `V4-S04.P105.T03` — Implement Cost-Gated `PhasePolynomialPass`
- **Prerequisites**: `V4-S04.P105.T02`.
- **Target Files / Crates**: `src/optimizer/passes/phase_polynomial.rs`, `src/optimizer/passes/mod.rs`, `src/optimizer/mod.rs`.
- **API / Invariant Contract**: Implement `CompilerPass` running `extract_convex_phase_poly_slices` + `GraySynth`/`PMH`, committing each slice via `CircuitTransaction::replace_sequences_batch` ONLY when `(new_cx < old_cx) || (new_cx == old_cx && new_rz < old_rz)` (strict non-increasing cost gate) and checking convexity.
- **Tier 1 Command**: `cargo test --offline --test optimizer phase_polynomial`
- **Rollback / Fallback**: Skip any slice where cost does not improve or validation fails.
- **Verifiable Checks**:
  - `V4-S04.P105.T03.C01`: Never increases CX count on any tested circuit.
  - `V4-S04.P105.T03.C02`: Leaves `Barrier`, `Measure`, `Reset`, and `BoxBoundary` untouched.
  - `V4-S04.P105.T03.C03`: Single-rebuild batched transaction preserves DAG acyclicity.
  - `V4-S04.P105.T03.C04`: Updates circuit `global_phase` atomically only for accepted slices.

### `V4-S04.P105.T04` — Integrate `T`-Count & Non-Local Slice Telemetry
- **Prerequisites**: `V4-S04.P105.T03`.
- **Target Files / Crates**: `src/optimizer/passes/phase_polynomial.rs`, `src/optimizer/report.rs`.
- **API / Invariant Contract**: Record `slices_examined`, `slices_replaced`, `cx_before`, `cx_after`, `rz_before`, `rz_after`, and `slices_rejected_cost` in `PhasePolynomialStats` and `PassDiagnosticReport`.
- **Tier 1 Command**: `cargo test --offline --test optimizer phase_polynomial`
- **Rollback / Fallback**: Keep diagnostic metadata additive.
- **Verifiable Checks**:
  - `V4-S04.P105.T04.C01`: Truthfully distinguishes skipped-no-gain vs. replaced slices.
  - `V4-S04.P105.T04.C02`: Reports exact `cx_before`/`cx_after` delta.
  - `V4-S04.P105.T04.C03`: Zero diagnostics overhead when diagnostics are disabled.
  - `V4-S04.P105.T04.C04`: Matches `CircuitMetrics` post-pass counts.

### `V4-S04.P105.T05` — Add `phase_poly_synth.rs` Benchmarks & Property Tests
- **Prerequisites**: `V4-S04.P105.T03`–`T04`.
- **Target Files / Crates**: `tests/optimizer/phase_poly_synth.rs`, `tests/optimizer.rs`.
- **API / Invariant Contract**: Verify `GraySynth`/`PMH` on QFT parity blocks, CNOT-heavy random linear circuits, and `proptest` mixed phase-polynomial slices (`< 1e-12` full statevector + global phase).
- **Tier 1 Command**: `cargo test --offline --test optimizer phase_poly_synth`
- **Rollback / Fallback**: Tighten acceptance heuristic if any workload regresses depth excessively.
- **Verifiable Checks**:
  - `V4-S04.P105.T05.C01`: `100%` `< 1e-12` equivalence across 500 random `proptest` slices.
  - `V4-S04.P105.T05.C02`: Strict CX reduction verified on redundant CNOT-ladder fixtures.
  - `V4-S04.P105.T05.C03`: Zero CX increase across all cases.
  - `V4-S04.P105.T05.C04`: `BoxBoundary` diamond circuits remain acyclic and equivalent.

### `V4-S04.P105.T06` — Phase 105 Tier 1 Verification Gate
- **Prerequisites**: `V4-S04.P105.T01`–`T05`.
- **Target Files / Crates**: `src/optimizer/`, `tests/optimizer/`.
- **API / Invariant Contract**: Pass `fmt`, `clippy`, `--no-default-features`, and `--test optimizer`.
- **Tier 1 Command**: `cargo fmt --check && cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init && cargo check --offline --no-default-features && PATH="$(pwd)/.venv/bin:$PATH" cargo test --offline --test optimizer`
- **Rollback / Fallback**: Fix before starting Phase 106.
- **Verifiable Checks**:
  - `V4-S04.P105.T06.C01`: All `optimizer` tests pass.
  - `V4-S04.P105.T06.C02`: `fmt` and `clippy -D warnings` clean.
  - `V4-S04.P105.T06.C03`: `--no-default-features` clean.
  - `V4-S04.P105.T06.C04`: Zero `unsafe` in `src/`.

---

## Phase 106 — Pauli-Gadget Network Simplification & Clifford Commutation (`V4-S04.P106`)

### `V4-S04.P106.T01` — Define `PauliString` & `PauliRotation` Bit-Tableau IR
- **Prerequisites**: `V4-S04.P105` complete.
- **Target Files / Crates**: `src/optimizer/nonlocal/pauli_network.rs`, `src/optimizer/nonlocal/mod.rs`.
- **API / Invariant Contract**: Represent $n$-qubit Pauli operators $(x_{\text{mask}}, z_{\text{mask}}, \text{sign} \in \{+1, -1\})$ using compact `u64` masks (`max_slice_qubits = 64`) with exact symplectic commutation check (`popcount((x1 & z2) ^ (z1 & x2)) % 2 == 0`), exact Pauli product/phase rule, and Clifford conjugation (`H`, `S`, `Sdg`, `X`, `Y`, `Z`, `CX`, `CZ`).
- **Tier 1 Command**: `cargo test --offline --test optimizer pauli_network`
- **Rollback / Fallback**: Fail closed on `> 64`-qubit slices.
- **Verifiable Checks**:
  - `V4-S04.P106.T01.C01`: Symplectic commutation verified against $4\times 4$ matrix commutator on all 256 Pauli pairs.
  - `V4-S04.P106.T01.C02`: Clifford conjugation table verified against exact gate matrices (`< 1e-12`).
  - `V4-S04.P106.T01.C03`: `exp(-i (θ/2) (-P)) = exp(-i (-θ/2) P)` sign folding exact.
  - `V4-S04.P106.T01.C04`: Zero `unsafe` and zero new crates.

### `V4-S04.P106.T02` — Extract Convex Pauli-Rotation + Clifford Frames
- **Prerequisites**: `V4-S04.P106.T01`.
- **Target Files / Crates**: `src/optimizer/nonlocal/pauli_network.rs`.
- **API / Invariant Contract**: Extract convex slices of `{rx, ry, rz, rzz, h, s, sdg, t, tdg, x, y, z, cx, cz}` (respecting `is_slice_convex` and barrier/`BoxBoundary`/`Measure`/`Reset` guards) by commuting the trailing Clifford frame to the end of the slice while accumulating `PauliRotation { pauli, angle }` terms.
- **Tier 1 Command**: `cargo test --offline --test optimizer pauli_network`
- **Rollback / Fallback**: Skip symbolic or non-unitary nodes cleanly.
- **Verifiable Checks**:
  - `V4-S04.P106.T02.C01`: Commuted rotation sequence + trailing Clifford frame equals original unitary `< 1e-12`.
  - `V4-S04.P106.T02.C02`: Reuses `is_slice_convex` shared guard.
  - `V4-S04.P106.T02.C03`: Stops strictly at `BoxBoundary` and `Barrier`.
  - `V4-S04.P106.T02.C04`: Preserves exact global phase on `S/T/Z/RZZ` extraction.

### `V4-S04.P106.T03` — Commute & Merge Compatible Pauli Gadgets
- **Prerequisites**: `V4-S04.P106.T02`.
- **Target Files / Crates**: `src/optimizer/nonlocal/pauli_network.rs`.
- **API / Invariant Contract**: Merge any pair of rotations sharing identical Pauli axis when every intervening rotation commutes symplectically, eliminating canceled `0`/`±4π` terms and folding `±2π` spinor signs into `global_phase`.
- **Tier 1 Command**: `cargo test --offline --test optimizer pauli_network`
- **Rollback / Fallback**: Only commit merged sequence if total non-Clifford rotation count or 2Q synthesis cost decreases.
- **Verifiable Checks**:
  - `V4-S04.P106.T03.C01`: Cancels separated `RZZ(θ) ... RZZ(-θ)` across commuting gates.
  - `V4-S04.P106.T03.C02`: Never merges across anti-commuting Pauli gadget.
  - `V4-S04.P106.T03.C03`: Preserves exact spinor `π` global phase on `2π` cancellations.
  - `V4-S04.P106.T03.C04`: Handles QAOA/Trotter commuting layers cleanly.

### `V4-S04.P106.T04` — Balanced-Tree Pauli-Gadget Lowering & `PauliNetworkPass`
- **Prerequisites**: `V4-S04.P106.T03`.
- **Target Files / Crates**: `src/optimizer/passes/pauli_network.rs`, `src/optimizer/passes/mod.rs`, `src/optimizer/mod.rs`.
- **API / Invariant Contract**: Lower `exp(-i (θ/2) P)` into basis-change Cliffords + balanced-depth CNOT parity tree + `RZ(θ)` + uncompute, re-emitting the trailing Clifford frame, behind a hard non-increasing `(cx_count, rotation_count, depth)` gate via `CircuitTransaction::replace_sequences_batch`.
- **Tier 1 Command**: `cargo test --offline --test optimizer pauli_network`
- **Rollback / Fallback**: Keep original slice whenever synthesized cost does not strictly improve.
- **Verifiable Checks**:
  - `V4-S04.P106.T04.C01`: Balanced CNOT tree achieves $O(\log w)$ depth for weight-$w$ Pauli strings.
  - `V4-S04.P106.T04.C02`: Never increases CX count on any accepted slice.
  - `V4-S04.P106.T04.C03`: Atomic batch rewrite keeps DAG acyclic.
  - `V4-S04.P106.T04.C04`: Full statevector equivalence `< 1e-12` including global phase.

### `V4-S04.P106.T05` — Add Pauli-Network Property & Trotter Cancellation Tests
- **Prerequisites**: `V4-S04.P106.T04`.
- **Target Files / Crates**: `tests/optimizer/pauli_network.rs`, `tests/optimizer.rs`.
- **API / Invariant Contract**: Test 300-case `proptest` mixed Clifford+Pauli-rotation slices, 1D/2D Ising Trotter cancellation, commuting `RZZ` gadgets, and `BoxBoundary` isolation.
- **Tier 1 Command**: `cargo test --offline --test optimizer pauli_network`
- **Rollback / Fallback**: Fix any Clifford sign/phase edge case before Phase 107.
- **Verifiable Checks**:
  - `V4-S04.P106.T05.C01`: 300-case `proptest` worst statevector error `< 1e-12`.
  - `V4-S04.P106.T05.C02`: Trotter double-layer cancellation removes redundant 2Q entanglers.
  - `V4-S04.P106.T05.C03`: Non-commuting layers never reordered.
  - `V4-S04.P106.T05.C04`: Zero CX regression on already-optimal circuits.

### `V4-S04.P106.T06` — Phase 106 Tier 1 Verification Gate
- **Prerequisites**: `V4-S04.P106.T01`–`T05`.
- **Target Files / Crates**: `src/optimizer/`, `tests/optimizer/`.
- **API / Invariant Contract**: Pass `fmt`, `clippy`, `--no-default-features`, and `--test optimizer`.
- **Tier 1 Command**: `cargo fmt --check && cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init && cargo check --offline --no-default-features && PATH="$(pwd)/.venv/bin:$PATH" cargo test --offline --test optimizer`
- **Rollback / Fallback**: Fix before starting Phase 107.
- **Verifiable Checks**:
  - `V4-S04.P106.T06.C01`: All `optimizer` tests pass.
  - `V4-S04.P106.T06.C02`: `fmt` and `clippy -D warnings` clean.
  - `V4-S04.P106.T06.C03`: `--no-default-features` clean.
  - `V4-S04.P106.T06.C04`: Zero `unsafe` in `src/`.

---

## Phase 107 — Bounded Local ZX-Calculus Rewriting & gFlow-Preserving Extraction (`V4-S04.P107`)

### `V4-S04.P107.T01` — Define Minimal Value-Semantic `ZxGraph` IR
- **Prerequisites**: `V4-S04.P106` complete.
- **Target Files / Crates**: `src/optimizer/nonlocal/zx_graph.rs`, `src/optimizer/nonlocal/mod.rs`.
- **API / Invariant Contract**: Implement compact pure-Rust `ZxGraph` (Z-spiders, X-spiders, boundary input/output nodes, regular/Hadamard edges, exact scalar phase accumulator in radians + `pow2` factor) with bounded node/qubit budget (`max_spiders = 128`, `max_slice_qubits = 12`).
- **Tier 1 Command**: `cargo test --offline --test optimizer zx_opt`
- **Rollback / Fallback**: Reject slices exceeding spider/qubit budgets cleanly (never exponential hangs).
- **Verifiable Checks**:
  - `V4-S04.P107.T01.C01`: Lossless conversion from convex `{h, s, sdg, t, tdg, x, y, z, rz, rx, cx, cz}` slice to `ZxGraph`.
  - `V4-S04.P107.T01.C02`: Tracks global phase and Hadamard-edge parity deterministically.
  - `V4-S04.P107.T01.C03`: Rejects slices above `max_spiders`/`max_slice_qubits`.
  - `V4-S04.P107.T01.C04`: Zero `unsafe` and zero new external crates.

### `V4-S04.P107.T02` — Implement Soundness-Preserving Local ZX Rewrite Rules
- **Prerequisites**: `V4-S04.P107.T01`.
- **Target Files / Crates**: `src/optimizer/nonlocal/zx_graph.rs`.
- **API / Invariant Contract**: Implement deterministic fixed-point ZX rules: spider fusion, identity removal (degree-2 phase-0 spiders), color-change (Hadamard absorption), $\pi$-copy, and bounded local complementation (`LC`) + pivoting (`P`) on graph-like Clifford interiors with strict rewrite budget.
- **Tier 1 Command**: `cargo test --offline --test optimizer zx_opt`
- **Rollback / Fallback**: Cap rewrite iterations (`max_rewrites = 256`) to guarantee linear termination.
- **Verifiable Checks**:
  - `V4-S04.P107.T02.C01`: Spider fusion and color-change verified against exact $2^k \times 2^k$ tensor contraction (`< 1e-12`).
  - `V4-S04.P107.T02.C02`: $\pi$-copy preserves exact global phase (`e^{i\alpha}`).
  - `V4-S04.P107.T02.C03`: Local complementation and pivoting preserve graph-like gFlow invariant.
  - `V4-S04.P107.T02.C04`: Guaranteed bounded termination on every input.

### `V4-S04.P107.T03` — Implement Deterministic gFlow-Preserving Circuit Extraction
- **Prerequisites**: `V4-S04.P107.T02`.
- **Target Files / Crates**: `src/optimizer/nonlocal/zx_graph.rs`.
- **API / Invariant Contract**: Extract frontier-driven graph-like `ZxGraph` back into `{h, rz, cx, cz, x, z}` operations using Gaussian elimination over $\mathbb{F}_2$ on the biadjacency matrix between frontier and interior spiders; fail closed (return `Err` leaving original slice untouched!) whenever the frontier stalls or extraction cannot complete cleanly.
- **Tier 1 Command**: `cargo test --offline --test optimizer zx_opt`
- **Rollback / Fallback**: On any extraction stall, discard ZX candidate and keep original `QccIR` slice.
- **Verifiable Checks**:
  - `V4-S04.P107.T03.C01`: Extracts exact unitary + global phase on 2q–6q test slices (`< 1e-12`).
  - `V4-S04.P107.T03.C02`: Never emits partial or invalid circuits on extraction failure.
  - `V4-S04.P107.T03.C03`: Deterministic ordering of extracted gates.
  - `V4-S04.P107.T03.C04`: Cleanly handles 0-spider identity diagrams.

### `V4-S04.P107.T04` — Wrap Hard Cost-Gated `ZxOptPass`
- **Prerequisites**: `V4-S04.P107.T03`.
- **Target Files / Crates**: `src/optimizer/passes/zx_opt.rs`, `src/optimizer/passes/mod.rs`, `src/optimizer/mod.rs`.
- **API / Invariant Contract**: Implement `CompilerPass` extracting bounded convex slices, running bounded ZX rewriting + gFlow extraction, and committing via `CircuitTransaction::replace_sequences_batch` ONLY when `(new_2q < old_2q) || (new_2q == old_2q && new_t_count < old_t_count)` AND (for `<= 8` qubits) internal verification confirms `< 1e-12` equivalence.
- **Tier 1 Command**: `cargo test --offline --test optimizer zx_opt`
- **Rollback / Fallback**: Reject any slice whose extracted 2Q count increases or fails verification.
- **Verifiable Checks**:
  - `V4-S04.P107.T04.C01`: Hard cost gate strictly rejects 2Q blowups (classic ZX extraction regression prevented).
  - `V4-S04.P107.T04.C02`: Opt-in / `O3`-only so `O0–O2` remain byte-identical.
  - `V4-S04.P107.T04.C03`: Stops strictly at `BoxBoundary`, `Barrier`, `Measure`, and `Reset`.
  - `V4-S04.P107.T04.C04`: Emits truthful `ZxOptStats` telemetry.

### `V4-S04.P107.T05` — Add Adversarial ZX Extraction & Cost-Gate Tests
- **Prerequisites**: `V4-S04.P107.T04`.
- **Target Files / Crates**: `tests/optimizer/zx_opt.rs`, `tests/optimizer.rs`.
- **API / Invariant Contract**: Test Hadamard-wrapped CNOT cancellations (`H-CX-H`), phase-gadget fusion via pivoting, known hard extraction cases verifying cost-gate refusal, and `200`-case `proptest` (`2q–5q`, `< 1e-12` statevector + global phase).
- **Tier 1 Command**: `cargo test --offline --test optimizer zx_opt`
- **Rollback / Fallback**: Disable specific rewrite rule if any counterexample surfaces.
- **Verifiable Checks**:
  - `V4-S04.P107.T05.C01`: `200`-case `proptest` worst statevector error `< 1e-12`.
  - `V4-S04.P107.T05.C02`: Redundant Clifford+phase gadgets simplify with fewer 2Q/T gates.
  - `V4-S04.P107.T05.C03`: Cost gate blocks worse extractions cleanly.
  - `V4-S04.P107.T05.C04`: Bounds enforce `< 100 ms` worst-case on large circuits.

### `V4-S04.P107.T06` — Phase 107 Tier 1 Verification Gate
- **Prerequisites**: `V4-S04.P107.T01`–`T05`.
- **Target Files / Crates**: `src/optimizer/`, `tests/optimizer/`.
- **API / Invariant Contract**: Pass `fmt`, `clippy`, `--no-default-features`, and `--test optimizer`.
- **Tier 1 Command**: `cargo fmt --check && cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init && cargo check --offline --no-default-features && PATH="$(pwd)/.venv/bin:$PATH" cargo test --offline --test optimizer`
- **Rollback / Fallback**: Fix before starting Phase 108.
- **Verifiable Checks**:
  - `V4-S04.P107.T06.C01`: All `optimizer` tests pass.
  - `V4-S04.P107.T06.C02`: `fmt` and `clippy -D warnings` clean.
  - `V4-S04.P107.T06.C03`: `--no-default-features` clean.
  - `V4-S04.P107.T06.C04`: Zero `unsafe` in `src/`.

---

## Phase 108 — `OptimizationLevel::O3` Orchestration & Phase 70 Gap Analysis (`V4-S04.P108`)

### `V4-S04.P108.T01` — Wire Non-Local Passes into `OptimizerConfig` & `OptimizerPipeline` (`O3`)
- **Prerequisites**: `V4-S04.P107` complete.
- **Target Files / Crates**: `src/optimizer/config.rs`, `src/optimizer/pipeline.rs`, `src/compiler/config.rs`, `src/cli/compile.rs`.
- **API / Invariant Contract**: Add opt-in flags `enable_phase_polynomial`, `enable_pauli_network`, and `enable_zx_opt` (all `false` in `O0–O2`, enabled in `O3`) with CLI flags (`--phase-poly`, `--pauli-network`, `--zx-opt`) preserving byte-identical `O2` behavior.
- **Tier 1 Command**: `cargo test --offline --test compiler_end_to_end`
- **Rollback / Fallback**: Keep individual passes toggleable via config/CLI.
- **Verifiable Checks**:
  - `V4-S04.P108.T01.C01`: `O2` Phase 70 output stays byte-identical (`293 CX / d 601`).
  - `V4-S04.P108.T01.C02`: `O3` runs `PhasePolynomial -> PauliNetwork -> ZxOpt -> Peephole -> Stage 4.5 KAK` cleanly.
  - `V4-S04.P108.T01.C03`: Diagnostics truthfully record each non-local pass report.
  - `V4-S04.P108.T01.C04`: Rejects no valid circuit when a non-local pass is skipped.

### `V4-S04.P108.T02` — Plumb `opt_level=3` & Non-Local Flags Through `crates/qcc-python/`
- **Prerequisites**: `V4-S04.P108.T01`.
- **Target Files / Crates**: `crates/qcc-python/src/lib.rs`, `crates/qcc-python/python/qcc_py/qiskit_plugin.py`.
- **API / Invariant Contract**: Expose optional kwargs (`enable_phase_polynomial=None`, `enable_pauli_network=None`, `enable_zx_opt=None`) defaulting to `None` (follow `opt_level`) across `compile_circuit_batched`, `compile_circuit`, `compile_qasm`, `QccTranspilePass`, and `compile_with_qcc`.
- **Tier 1 Command**: `cargo check --offline --manifest-path crates/qcc-python/Cargo.toml`
- **Rollback / Fallback**: Preserve 100% backward compatibility with existing signatures.
- **Verifiable Checks**:
  - `V4-S04.P108.T02.C01`: `compile_with_qcc(..., opt_level=3)` invokes `O3` non-local passes cleanly.
  - `V4-S04.P108.T02.C02`: `opt_level=2` remains byte-identical.
  - `V4-S04.P108.T02.C03`: GIL released (`py.detach`) during `O3` compilation.
  - `V4-S04.P108.T02.C04`: Root `qcc` stays 100% Python/PyO3-free.

### `V4-S04.P108.T03` — Run Uncontended `O2` vs. `O3` Phase 70 & Heavy-Hex Benchmarks
- **Prerequisites**: `V4-S04.P108.T01`–`T02`.
- **Target Files / Crates**: `target/v4_s04_v075_bench/run_o3_bench.py` (untracked).
- **API / Invariant Contract**: Measure `QCC O2`, `QCC O3 (B=1)`, `QCC O3 (B=4 + score_after_kak)`, and `Qiskit 2.6.2 O2/O3` on Phase 70 (`18` workloads × `5` trials), GHZ/QAOA/QFT/Trotter suites, and Heavy-Hex `27q`/`65q`/`127q`; record exact CX, depth, T-count, compile time, and `Statevector` error (`< 1e-12`).
- **Tier 1 Command**: `.venv/bin/python3 target/v4_s04_v075_bench/run_o3_bench.py`
- **Rollback / Fallback**: Document honestly if `O3` misses the `≤ 261` Phase 70 CX target on any workload.
- **Verifiable Checks**:
  - `V4-S04.P108.T03.C01`: `18/18` Phase 70 `O3` outputs pass Qiskit `Statevector < 1e-12`.
  - `V4-S04.P108.T03.C02`: Reports exact `O3` CX vs. `O2` (`293`) and Qiskit O2 (`261`).
  - `V4-S04.P108.T03.C03`: Records `O3` latency overhead on `27q`/`65q`/`127q`.
  - `V4-S04.P108.T03.C04`: JSON output saved untracked under `target/v4_s04_v075_bench/`.

### `V4-S04.P108.T04` — Run Non-Local Optimization End-to-End Tests
- **Prerequisites**: `V4-S04.P108.T01`.
- **Target Files / Crates**: `tests/compiler_end_to_end.rs`, `tests/compiler/o3_nonlocal.rs`.
- **API / Invariant Contract**: Verify `O3` end-to-end compilation on QAOA, QFT, CNOT-ladder, and `BoxBoundary` circuits under `TargetLegalityValidator` and `LayoutEquivalenceChecker` (`< 1e-12`).
- **Tier 1 Command**: `cargo test --offline --test compiler_end_to_end o3`
- **Rollback / Fallback**: Fix any pass-ordering interaction before Phase 109.
- **Verifiable Checks**:
  - `V4-S04.P108.T04.C01`: `O3` achieves `<= O2` CX on every fixture.
  - `V4-S04.P108.T04.C02`: `BoxBoundary` regions stay strictly intact in `O3`.
  - `V4-S04.P108.T04.C03`: Deterministic output across repeated `O3` runs.
  - `V4-S04.P108.T04.C04`: `--threads 1 == --threads 4` byte-identical `O3` output.

### `V4-S04.P108.T05` — Add Python `O3` Equivalence & Regression Tests
- **Prerequisites**: `V4-S04.P108.T02`.
- **Target Files / Crates**: `crates/qcc-python/tests/test_o3_nonlocal.py`.
- **API / Invariant Contract**: Verify `compile_with_qcc(..., opt_level=3)` across all 18 Phase 70 workloads (`< 1e-12` + `ADR-0001` clean ancillas) and structured Trotter/CNOT-parity circuits.
- **Tier 1 Command**: `PYTHONPATH="$(pwd)/crates/qcc-python/python:$(pwd)/.venv/lib/python3.12/site-packages" /home/ronanki_jitendra/.local/bin/pytest crates/qcc-python/tests/test_o3_nonlocal.py -v`
- **Rollback / Fallback**: Fix any PyO3/Qiskit marshaling edge case.
- **Verifiable Checks**:
  - `V4-S04.P108.T05.C01`: `18/18` Phase 70 `O3` Qiskit `Statevector < 1e-12`.
  - `V4-S04.P108.T05.C02`: `O3` improves or ties `O2` on CX count.
  - `V4-S04.P108.T05.C03`: `opt_level=2` matches `v0.7.0` (`293 CX / d 601`).
  - `V4-S04.P108.T05.C04`: Zero ancilla leakage on spare-qubit circuits.

### `V4-S04.P108.T06` — Phase 108 Tier 1 Verification Gate
- **Prerequisites**: `V4-S04.P108.T01`–`T05`.
- **Target Files / Crates**: `src/`, `crates/qcc-python/`, `tests/`.
- **API / Invariant Contract**: Pass `fmt`, `clippy`, `--no-default-features`, `compiler_end_to_end`, and offline wheel + `pytest`.
- **Tier 1 Command**: `cargo fmt --check && cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init && cargo check --offline --no-default-features && cargo test --offline --test compiler_end_to_end`
- **Rollback / Fallback**: Fix before starting Phase 109.
- **Verifiable Checks**:
  - `V4-S04.P108.T06.C01`: `compiler_end_to_end` passes cleanly.
  - `V4-S04.P108.T06.C02`: `fmt` + `clippy -D warnings` clean on root and `qcc-python`.
  - `V4-S04.P108.T06.C03`: `pytest` passes on `test_o3_nonlocal.py`.
  - `V4-S04.P108.T06.C04`: Zero `unsafe` in `src/` and `crates/qcc-python/src/`.

---

## Phase 109 — Bump to `0.7.5`, `O2`+`O3` 1,080-Corpus Oracle, Tier 2 Gate & Tag `v0.7.5` (`V4-S04.P109`)

### `V4-S04.P109.T01` — Validate `1,080`-Circuit Oracle Corpus on Both `O2` and `O3`
- **Prerequisites**: `V4-S04.P108` complete.
- **Target Files / Crates**: `tools/independent_oracle/`.
- **API / Invariant Contract**: Run full 1,080-circuit deterministic corpus against QCC `O2` AND `O3` in Qiskit `2.6.2` verifying `1,080/1,080` semantic pass (`ADR-0001` clean ancillas, `< 1e-12`).
- **Tier 1 Command**: `.venv/bin/python3 tools/independent_oracle/ci_check.py --stage campaign --benchmark-trials 2 --artifact-dir target/v4_s04_oracle_campaign`
- **Rollback / Fallback**: Hold `v0.7.5` release on any single oracle failure.
- **Verifiable Checks**:
  - `V4-S04.P109.T01.C01`: `1,080/1,080` corpus PASS on `O2`.
  - `V4-S04.P109.T01.C02`: `1,080/1,080` corpus PASS on `O3`.
  - `V4-S04.P109.T01.C03`: `40/40` fault injections detected.
  - `V4-S04.P109.T01.C04`: Zero ancilla leakage detected.

### `V4-S04.P109.T02` — Bump Versions to `0.7.5` & Rebuild Release Artifacts
- **Prerequisites**: `V4-S04.P109.T01`.
- **Target Files / Crates**: `Cargo.toml`, `Cargo.lock`, `crates/qcc-python/Cargo.toml`, `crates/qcc-python/Cargo.lock`, `crates/qcc-python/pyproject.toml`.
- **API / Invariant Contract**: Align versions to `0.7.5` and rebuild `./target/release/qcc` + `.venv` `qcc-py` wheel offline.
- **Tier 1 Command**: `cargo build --release --offline && ./target/release/qcc --version`
- **Rollback / Fallback**: Revert version bump if lockfile sync fails.
- **Verifiable Checks**:
  - `V4-S04.P109.T02.C01`: `./target/release/qcc --version` prints `qcc 0.7.5`.
  - `V4-S04.P109.T02.C02`: `qcc-py` wheel reports `0.7.5`.
  - `V4-S04.P109.T02.C03`: Offline `maturin develop --release` succeeds.
  - `V4-S04.P109.T02.C04`: Zero hardcoded `0.7.0` assertions left in code/tests.

### `V4-S04.P109.T03` — Update `README.md`, `ADR-0011`, `S04_tasks.md` & `progress.md`
- **Prerequisites**: `V4-S04.P109.T01`–`T02`.
- **Target Files / Crates**: `README.md`, `docs/decisions/ADR-0011-nonlocal-phasepoly-zx.md`, `docs/roadmap/v4/S04_tasks.md`, `docs/project-state/progress.md`.
- **API / Invariant Contract**: Publish verified `v0.7.5` `O2` vs. `O3` vs. Qiskit `2.6.2` numbers honestly (wins AND losses) and exact Tier 2 verification counts.
- **Tier 1 Command**: `git diff --stat`
- **Rollback / Fallback**: Correct any doc metric if Tier 2 finds a mismatch.
- **Verifiable Checks**:
  - `V4-S04.P109.T03.C01`: `README.md` matches benchmark JSON verbatim.
  - `V4-S04.P109.T03.C02`: `ADR-0011` records empirical `v0.7.5` results.
  - `V4-S04.P109.T03.C03`: `S04_tasks.md` marks `P104–P109` completed with commit hashes.
  - `V4-S04.P109.T03.C04`: `progress.md` updated only with verified evidence.

### `V4-S04.P109.T04` — Run Full Tier 2 Release Gate
- **Prerequisites**: `V4-S04.P109.T02`–`T03`.
- **Target Files / Crates**: Entire repository + `crates/qcc-python/` + `tools/independent_oracle/`.
- **API / Invariant Contract**: Pass `fmt`, `clippy` (root + `qcc-python`), `--no-default-features`, `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps`, full `cargo test --offline`, full `pytest`, `test_fractional_oracle.py`, `ci_check.py --stage core`, `ci_check.py --stage campaign`, and `0` `unsafe`.
- **Tier 1 Command**: `cargo fmt --check && cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init && cargo test --offline`
- **Rollback / Fallback**: Fix any failure before tagging `v0.7.5`.
- **Verifiable Checks**:
  - `V4-S04.P109.T04.C01`: Zero failures across all Rust test binaries + doc-tests.
  - `V4-S04.P109.T04.C02`: `cargo doc --no-deps` clean with zero warnings.
  - `V4-S04.P109.T04.C03`: `pytest` + fractional oracle + `ci_check.py` `core`/`campaign` pass.
  - `V4-S04.P109.T04.C04`: Zero `unsafe` in `src/` and `crates/qcc-python/src/`.

### `V4-S04.P109.T05` — Clean-Tree Audit & Root Pure-Rust Isolation Check
- **Prerequisites**: `V4-S04.P109.T04`.
- **Target Files / Crates**: `Cargo.toml`, `git status`.
- **API / Invariant Contract**: Confirm root `Cargo.toml` has zero Python/PyO3/Qiskit deps and no scratch files under `target/` are staged.
- **Tier 1 Command**: `git status -s && grep -nE "pyo3|python|qiskit" Cargo.toml || echo "ROOT_PURE_RUST"`
- **Rollback / Fallback**: Unstage any stray file before commit.
- **Verifiable Checks**:
  - `V4-S04.P109.T05.C01`: Root `Cargo.toml` pure Rust.
  - `V4-S04.P109.T05.C02`: Zero new external crates added across `V4-S04`.
  - `V4-S04.P109.T05.C03`: Zero `target/` artifacts tracked.
  - `V4-S04.P109.T05.C04`: Clean `git diff --check`.

### `V4-S04.P109.T06` — Local Release Commit & Annotated Tag `v0.7.5`
- **Prerequisites**: `V4-S04.P109.T05`.
- **Target Files / Crates**: Git metadata (local only; no unrequested push).
- **API / Invariant Contract**: Commit `v0.7.5` release locally, create annotated tag `v0.7.5`, verify clean `git status`, and stop for review.
- **Tier 1 Command**: `git status -s && git show v0.7.5 --no-patch`
- **Rollback / Fallback**: Hold tag if any check fails.
- **Verifiable Checks**:
  - `V4-S04.P109.T06.C01`: Working tree clean after commit.
  - `V4-S04.P109.T06.C02`: Annotated tag `v0.7.5` points to release commit.
  - `V4-S04.P109.T06.C03`: Commit/tag messages accurately summarize `V4-S04`.
  - `V4-S04.P109.T06.C04`: No unrequested `git push` executed.

---

## Stage `V4-S04` Completion Ledger (`v0.7.5`)

- **Status**: **Completed & Verified Locally** (`2026-12-19`, annotated tag `v0.7.5`, unpushed)
- **Phase 104 (`f31d6f2`)**: `ADR-0011`, `S04_tasks.md`, convex `PhasePolynomial` extraction & round-trip (`500`-case worst err `1.546e-15`).
- **Phase 105 (`38bee9b`)**: `PMH` linear CNOT synthesis, `GraySynth`, `PhasePolynomialPass`, and `stage_replace_sequence` parallel-branch partition fix (`500`-case `CX: 1103 → 989`, `-10.3%`, worst err `1.399e-15`).
- **Phase 106 (`df9696d`)**: Symplectic `PauliString` conjugation (11 Cliffords, 608 matrix checks + 256 commutation pairs), `PauliNetworkPass` (`Hamiltonian 16 → 6`, `QAOA RZZ+2π 3 → 1`, `500`-case worst err `8.400e-16`).
- **Phase 107 (`657107b`)**: Deterministic pure-safe-Rust `ZxGraph`, `lcomp`/`pivot`/`gadget_fuse`, GF(2) frontier extraction, and `ZxSimplifyPass` (`500`-case `2Q: 1440 → 1233`, `-14.4%`, `aborted=0`, worst err `9.092e-16`).
- **Phase 108 (`800b4c7`)**: `OptimizationLevel::O3` non-local orchestration, CLI `--[no-]phase-poly`/`--[no-]pauli-network`/`--[no-]zx-opt`, Python `enable_*` kwargs, byte-identical `O0`–`O2`, and Phase 70 gap-closure benchmark (`O3 B=4+skak` `5/9/4` W/T/L vs. Qiskit O2/O3; honest `c0076` regression documented).
- **Phase 109 (`v0.7.5`)**: Independent Qiskit `2.6.2` `O3` oracle (`test_o3_nonlocal_oracle.py`: `18/18` Phase 70 `O2`/`O3` `B=1`/`B=4+skak`, `3/3` stress cuts, `3/3` fault probes), version bump `0.7.5`, docs refresh, and Tier 2 Release Gate.
