# ADR-0011: Dual-IR Non-Local Optimization Boundary, Phase Polynomials, Pauli Networks & Bounded ZX Rewriting

- **Status**: Accepted & Implemented (`v0.7.5`, Stage `V4-S04`, Phases 104–109)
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
- **Topology-Blind Pre-Routing ZX Trade-off (`c0076`)**: Because `ZxSimplifyPass` executes logically prior to Stage 3 routing, it can occasionally convert locally adjacent gates into fewer logical `CZ`s that require extra routing `SWAP`s on constrained rings (notably `c0076_logical_swap_stress_5q_ring`: `22 -> 35` CX at `B=1`, `22 -> 33` CX at `B=4+score_after_kak`). This is why `OptimizationLevel::O2` remains the default and `O3` is opt-in; future work may gate pre-routing ZX rewrites with a topology-aware routing-cost estimate.

---

## 4. Verified `v0.7.5` Empirical Results

- **Phase 104 (`f31d6f2`) — Phase-Polynomial Extraction**: `500`-case deterministic round-trip worst error `1.546e-15`.
- **Phase 105 (`38bee9b`) — `PMH` & `GraySynth` (`PhasePolynomialPass`)**:
  - `PMH` linear CNOT scaling (`2q`–`16q`): `k=2: 8.0→1.3 (-83.8%)`, `k=4: 24.0→6.8 (-71.7%)`, `k=8: 60.0→26.4 (-56.0%)`, `k=12: 100.0→57.1 (-42.9%)`, `k=16: 160.0→101.7 (-36.5%)`.
  - `500`-case random pass sweep: `accepted=1009, rejected=325, CX: 1103 -> 989 (-10.3%), worst_err=1.399e-15`.
- **Phase 106 (`df9696d`) — Symplectic `PauliNetworkPass`**:
  - Exhaustive 11-Clifford matrix conjugation proof (608 checks) + all 256 2Q Pauli commutation pairs passed (`< 1e-12`).
  - Hamiltonian commuting fixture: `2Q: 16 -> 6 (-62.5%, err=3.554e-16)`; QAOA `RZZ+2π` spinor fixture: `2Q: 3 -> 1 (-66.7%, err=1.241e-16)`.
  - `500`-case random pass sweep: `accepted=224, rejected=782, merged=238, 2Q: 2081 -> 2014 (-3.2%), worst_err=8.400e-16`.
- **Phase 107 (`657107b`) — Bounded `ZxSimplifyPass` & gFlow Extraction**:
  - Rule-by-rule exact tensor-contraction phase diffs: `roundtrip=4.041e-16`, `lcomp_worst=1.388e-16`, `pivot_worst=2.001e-16`, `gadget_fuse=1.755e-16`.
  - Non-local fixtures: `H-CX-H-CZ` `2 -> 0`, `3Q` conjugated cancellation `4 -> 0` (`<= 1.144e-16`).
  - `500`-case random pass sweep: `accepted=323, rejected=684, aborted=0, v_removed=224, 2Q: 1440 -> 1233 (-14.4%), worst_err=9.092e-16`.
- **Phase 108–109 (`800b4c7` / `v0.7.5`) — `O3` vs. `O2` vs. Qiskit `2.6.2` (`target/v4_s04_v075_bench/v075_results.json`)**:
  - Phase 70 (`18` workloads × `3` trials, `{rz, sx, cx}`, `18/18` Qiskit `Statevector < 1e-12`):
    - `qcc_o2_b1`: `293 CX / d 601 / 2.18 ms Rust / 2.82 ms Py` (`W/T/L 0/10/8`)
    - `qcc_o3_b1`: `295 CX / d 623 / 3.41 ms Rust / 3.94 ms Py` (`W/T/L 2/9/7`; wins on `05_nontrivial_routing 6→2`, `c0036 12→9`, `c0037 54→52`, `c0068 23→21`; loss on `c0076 22→35`)
    - `qcc_o2_b4_skak`: **`266 CX / d 597 / 7.97 ms Rust / 8.90 ms Py`** (`W/T/L 4/9/5`)
    - `qcc_o3_b4_skak`: `270 CX / d 633 / 7.72 ms Rust / 8.48 ms Py` (**`W/T/L 5/9/4`** vs. Qiskit `O2`/`O3`; `c0036 10→7`, `05 6→2`, `c0076 22→33`)
    - `qiskit_o2` / `qiskit_o3`: `267 CX / d 553 (14.46 ms)` / `267 CX / d 551 (15.86 ms)`
  - `hh133_routed_ising_200` (`heavy_hex_133_fractional`): `O2: 2Q=2491 (rzz=187, cz=2304), d=1345, 624.30 ms` vs. `O3: 2Q=2609 (rzz=185, cz=2424), d=1059 (-21.3%), 843.26 ms`.
  - Independent Qiskit `2.6.2` `O3` oracle (`test_o3_nonlocal_oracle.py`): `18/18` Phase 70 (`O2` & `O3`, `B=1` & `B=4+skak`, worst `O2=9.560e-16`, `O3=1.412e-15`, ancilla `0.000e+00`); non-local stress cuts (`parity_cascade_3q: 20→7`, `hamiltonian_pauli_3q: 12→6`, `zx_hadamard_cancel_3q: 4→0`); `3/3` fault probes detected.
