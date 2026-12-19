# ADR-0011: Dual-IR Non-Local Optimization Boundary, Phase Polynomials, Pauli Networks & Bounded ZX Rewriting

- **Status**: Accepted (Stage `V4-S04`, Phase 104)
- **Date**: 2026-12-19
- **Deciders**: QCC Core Engineering
- **Extends**: `QccIR` basic-block DAGs (`src/ir/`), transactional rewriting (`src/ir/rewrite/`), `ADR-0001` (clean ancillas), `ADR-0007` (KAK 2Q resynthesis), and `ADR-0010` (`Operation::BoxBoundary`).

---

## 1. Context

Through `v0.7.0` (`Stage V4-S03`), QCC's logical optimizer (`O2`) operates purely via local peephole passes (`identity`, `cancellation`, `rotation_merge`, `one_qubit_fusion`, `commutation_reorder`) plus post-routing Stage 4.5 KAK consolidation. Non-local algebraic structures—such as separated `RZ` rotations acting on the same parity across `CNOT` networks, commuting Pauli gadgets in QAOA/Trotter blocks, or Clifford+phase identities requiring spider fusion—cannot be simplified by fixed-window peepholes alone.

At the same time, non-local graph rewrites introduce three classic compiler hazards:
1. **DAG Cycles**: Replacing a non-convex subset of `QccIR` nodes can re-introduce directed dependency cycles across external intervening operations.
2. **Global-Phase & Spinor-Sign Drift**: Converting diagonal Clifford/$T$ gates or wrapping `RZ(θ)` modulo $2\pi$ silently drops scalar phases unless tracked explicitly.
3. **Extraction Cost Blowup**: Naive ZX-calculus extraction or linear CNOT synthesis can emit *more* two-qubit gates than the input slice.

---

## 2. Decisions

### 2.1 Dual-Representation Boundary (Imperative `QccIR` vs. Algebraic IRs)

- **`QccIR` (`Circuit` / `CircuitGraph`)** remains the single authoritative imperative basic-block DAG preserving hardware constraints, classical RAW/WAR/WAW hazards, `Measure`, `Reset`, `Barrier`, and `Operation::BoxBoundary`.
- **Extracted Value-Semantic Algebraic IRs** live in `src/optimizer/nonlocal/` as isolated, pure-safe-Rust data structures (zero new crates, zero direct `petgraph` mutation):
  1. **`PhasePolynomial`** (Phase 104–105): Affine parity transformation + diagonal parity phase terms.
  2. **`PauliNetwork`** (Phase 106): Symplectic Pauli-rotation sequence + trailing Clifford frame.
  3. **Bounded `ZxGraph`** (Phase 107): Graph-like spider diagram with explicit node/qubit caps and gFlow-preserving extraction.
- Every accepted rewrite MUST re-enter `QccIR` strictly through `CircuitTransaction::replace_sequence` or `replace_sequences_batch` and pass `validate_circuit` (acyclicity + wire bounds).

### 2.2 Frozen `PhasePolynomial` Gate Alphabet & Global-Phase Contract

The core `PhasePolynomial` gate alphabet is:
- **Entangling**: `cx(c, t)` (operand 0 = control, operand 1 = target)
- **Diagonal rotations / Clifford+$T$**: `rz(θ)`, `z`, `s`, `sdg`, `t`, `tdg`
- **Bit-flip (affine parity extension)**: `x` (controlled by `PhasePolyExtractConfig::include_x`, default `true`)

Matching `src/quantum/gate_matrix.rs` verbatim (`RZ(θ) = diag(e^{-iθ/2}, e^{+iθ/2})`):

| Gate | Matrix | Exact `RZ` Decomposition | Global-Phase Contribution |
|---|---|---|---|
| `z` | `diag(1, -1)` | $e^{+i\pi/2} R_Z(\pi)$ | $+\pi / 2$ |
| `s` | `diag(1, i)` | $e^{+i\pi/4} R_Z(\pi/2)$ | $+\pi / 4$ |
| `sdg` | `diag(1, -i)` | $e^{-i\pi/4} R_Z(-\pi/2)$ | $-\pi / 4$ |
| `t` | `diag(1, e^{i\pi/4})` | $e^{+i\pi/8} R_Z(\pi/4)$ | $+\pi / 8$ |
| `tdg` | `diag(1, e^{-i\pi/4})` | $e^{-i\pi/8} R_Z(-\pi/4)$ | $-\pi / 8$ |
| `x` | `[[0, 1], [1, 0]]` | flip parity bit ($b_i \leftarrow b_i \oplus 1$) | `0` |
| `cx(c, t)` | `|c, t ⊕ c⟩` | `row[t] ^= row[c]`, `b_t ^= b_c` | `0` |

Exact `X` conjugation and spinor wrapping:
- $X \cdot R_Z(\theta) \cdot X = R_Z(-\theta)$ with **zero** extra global phase (so when wire $i$ carries parity $y_i(x) = (p \cdot x) \oplus b_i$ with $b_i = 1$, applying $R_Z(\theta)$ records term $(p, -\theta)$ directly with zero phase shift).
- $R_Z(\theta + 2\pi) = -R_Z(\theta) = e^{i\pi} R_Z(\theta)$. When merging angles for identical non-zero parity mask $p \in \mathbb{F}_2^k \setminus \{0\}$, angles are normalized into $(-\pi, \pi]$ while adding $\pi$ to `global_phase` for every odd $2\pi$ shift; near-zero terms ($|\theta| \le \epsilon$) are dropped cleanly.

### 2.3 Exact Affine Parity Matrix Convention (`u64` Bitmasks)

Over a slice's sorted active logical qubits $q_0 < q_1 < \dots < q_{k-1}$ (`k <= max_slice_qubits`, default & hard cap **`64`**):
- Computational basis state $|x\rangle$ ($x_j$ = bit $j$, little-endian inside the slice) transforms as:
  $$|x\rangle \longmapsto e^{i\phi} \left(\prod_{(p, \theta_p)} \exp\!\left(-i \frac{\theta_p}{2} (-1)^{p \cdot x}\right)\right) |A x \oplus b\rangle$$
- `parity_matrix: Vec<u64>` has length $k$ where **`parity_matrix[i]` is row $i$ of $A \in GL(k, \mathbb{F}_2)$**: bit $j$ of `parity_matrix[i]` equals $A_{i,j}$, so output wire $i$ carries parity $y_i = \bigoplus_j A_{i,j} x_j \oplus b_i$.
- `flip_mask: u64` stores bit-flip vector $b \in \mathbb{F}_2^k$ (bit $i$ = $b_i$).
- Extraction verifies $\det(A) = 1 \pmod 2$ over $\mathbb{F}_2$ fail-closed.
- `terms: BTreeMap<u64, f64>` maps each canonical non-zero parity mask $p \in \mathbb{F}_2^k \setminus \{0\}$ to its merged rotation angle $\theta_p \in (-\pi, \pi]$ (deterministic sorted key order).
- Slices wider than `max_slice_qubits` (hard maximum `64`) are never shift-overflowed; extraction closes the current slice before adding any qubit that would exceed the cap.

### 2.4 Strict DAG Convexity & Barrier Isolation

Every extracted slice $S \subseteq V$ must satisfy **strict DAG convexity** (reusing `crate::ir::rewrite::fuse::check_convexity` via `is_slice_convex`):
- No node $w \notin S$ may lie on a directed path $u \to^+ w \to^+ v$ with $u, v \in S$.
- Ineligible boundaries—`Measure`, `Reset`, `Barrier`, `Operation::BoxBoundary`, `Operation::Classical`, non-alphabet gates (`H`, `SX`, `RX`, `RY`, `CZ`, `RZZ`, `SWAP`, etc.), and gates with unresolved symbolic parameters—are never included in $S$ and taint all their descendants against joining $S$.
- Phase 104 extracts mutually disjoint slices via topological-order taint propagation and double-checks `is_slice_convex` on every emitted slice.

### 2.5 Hard Cost-Acceptance Gates (Phases 105–107)

To guarantee zero regressions when non-local passes activate in `OptimizationLevel::O3`:
- **Phase 105 (`PhasePolynomialPass` / `GraySynth` + `PMH`)**: Replace a slice ONLY if `(new_cx < old_cx) || (new_cx == old_cx && new_rz < old_rz)`.
- **Phase 106 (`PauliNetworkPass`)**: Replace a slice ONLY if `(new_cx < old_cx) || (new_cx == old_cx && new_rot < old_rot)`.
- **Phase 107 (`ZxOptPass`)**: Replace a slice ONLY if `(new_2q < old_2q) || (new_2q == old_2q && new_t < old_t)` AND gFlow extraction succeeds without stalling; bounded to `max_slice_qubits = 12`, `max_spiders = 128`, `max_rewrites = 256`.
- **`OptimizationLevel::O0–O2`**: Remain unchanged and byte-identical; non-local passes are opt-in flags defaulting to `false` in `O0–O2` and enabled in `O3`.

---

## 3. Consequences

### Positive
- Lossless, mathematically exact algebraic IRs with global-phase-inclusive round-trip verification (`< 1e-12`).
- Shared `is_slice_convex` and `PhasePolyExtractConfig` prevent DAG cycles and duplicate traversal across Phases 104–107.
- Strict opt-in cost gates eliminate the risk of non-local passes worsening `O2` or `v0.7.0` outputs.

### Trade-offs
- `u64` bitmasks cap individual phase-polynomial slices at 64 active qubits (more than sufficient for local/regional subcircuits; wider circuits split cleanly into convex slices).
- `BoxBoundary` and non-alphabet gates fragment extraction into multiple convex slices rather than spanning across opaque timing regions.
