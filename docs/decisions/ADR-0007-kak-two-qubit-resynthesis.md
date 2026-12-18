# ADR-0007: Pure-Rust KAK (Cartan) Two-Qubit Block Resynthesis (`--kak-resynthesis`)

## Status
Accepted; Promoted to Default `true` in `v0.4.0` (WP8); Compact `RzSx` & Post-KAK 1Q Fusion Added in `v0.5.1` (WP13–WP14)

## Context
Following the `v0.3.0` release (logical SWAP elision enabled by default, WP3), work package WP5a audited the remaining two-qubit entangling gate (`cx`) redundancy across the 18 Phase 70 matched-basis workloads (`linear` and `ring` topologies, native basis `{rz, sx, cx}`, `O2` default pipeline, `B=1`):

- **Total emitted physical `cx` gates (`v0.3.0`)**: `330` across the 18 workloads.
- **Post-routing contiguous 2-qubit blocks containing `>= 2` `cx` gates**: **`81` blocks** across **13 / 18 workloads**, containing **`240` `cx` gates** (`72.7%` of all emitted `cx` gates).
- **Theoretical KAK resynthesis yield on those 81 post-routing blocks**: `240 CX -> 203 CX` (**`-37 CX` net reduction**, `-11.2%` of total `cx` across 9 workloads; top gainers `-8 CX` on `c0069` and `c0077`, `-6 CX` on `c0037`, `-4 CX` on `07_qft4_showcase_linear` and `c0076`).
- **Pre-routing (logical) KAK yield**: Only **`6 CX`** across all 18 workloads (part of which is already eliminated by Stage 1.5 logical SWAP elision).

Almost all multi-CX resynthesis opportunities arise **post-routing**, when SABRE-inserted physical `SWAP` gates (expanded to 3 `cx` gates in Stage 4) collide with adjacent logical `cx` gates on the same physical coupling edge `{p_a, p_b}`.

At the same time, QCC enforces strict engineering invariants:
1. **Zero new heavy linear algebra dependencies**: `Cargo.toml` uses only `num-complex`, `petgraph`, `serde`, `serde_json`, and `thiserror`. Pulling in `nalgebra` or `faer` solely for $4 \times 4$ matrices is unnecessary.
2. **Little-endian basis contract**: Two-qubit statevectors use basis $\{|00\rangle, |01\rangle, |10\rangle, |11\rangle\}$ corresponding to $|q_1 q_0\rangle$ with $q_0$ as LSB and `kron_2x2(q1_mat, q0_mat)`.
3. **Strict global-phase and target-legality preservation**: Every resynthesized block must preserve exact $U(4)$ equivalence up to a single common global phase and respect directed hardware `cx` edges (`C0T1` vs `C1T0`).

---

## Decision

QCC adopts **Pure-Rust $U(4)$ KAK (Cartan) Decomposition and Optimal 0/1/2/3-CX Resynthesis** in `src/synthesis/kak.rs`:

### 1. Pure-Rust $U(4)$ Cartan Decomposition (`Matrix4x4`, Zero New Crates)
1. **$U(4) \to SU(4)$ Normalization**:
   Compute $\det(U) = e^{i\Phi}$ via exact $4 \times 4$ cofactor expansion and normalize $U_{\text{su}} = e^{-i\Phi/4} U$.
2. **Magic / Bell Basis & Joint Real-Symmetric Diagonalization**:
   Transform $M = Q^\dagger U_{\text{su}} Q$ using the standard unitary Magic basis $Q$, and form the complex symmetric unitary matrix $G = M^T M = A + iB$, where $A = \operatorname{Re}(G)$ and $B = \operatorname{Im}(G)$ are commuting $4 \times 4$ real symmetric matrices.
   Use a deterministic $4 \times 4$ **real symmetric Jacobi joint diagonalizer** to find $V \in SO(4)$ simultaneously diagonalizing $A$ and $B$ (resolving degenerate subspaces of $A$ cleanly by diagonalizing $B$ / minimizing joint off-diagonal energy, and enforcing $\det(V) = +1$).
   Extract eigenvalues $e^{i\gamma_k}$ and real orthogonal factor $K_L = (M V \operatorname{diag}(e^{-i\gamma_k})) \in SO(4)$ (enforcing $\det(K_L) = +1$ with $\pi$ phase adjustment if needed), then map $Q K_L Q^\dagger$ and $Q K_R Q^\dagger$ ($K_R = V^T$) back to $SU(2) \otimes SU(2)$ local factors via maximum-norm $2 \times 2$ block Kronecker factorization.
3. **Weyl Chamber Canonicalization**:
   Canonicalize the interaction coordinates $(c_x, c_y, c_z)$ of $N(c_x, c_y, c_z) = \exp(i(c_x X\otimes X + c_y Y\otimes Y + c_z Z\otimes Z))$ into the principal Weyl chamber:
   $$\frac{\pi}{4} \ge c_x \ge c_y \ge |c_z| \ge 0, \qquad (c_x = \frac{\pi}{4} \implies c_z \ge 0)$$
   (equivalently $\frac{\pi}{2} \ge 2 c_x \ge 2 c_y \ge |2 c_z| \ge 0$ in the half-angle convention), absorbing all $\pi/2$ shifts, coordinate swaps, and sign flips into the local $SU(2)$ pre/post factors.
4. **Minimal 0-, 1-, 2-, and 3-CX Circuit Synthesis**:
   - **0 CX**: $c_x \le \epsilon_{\text{weyl}}$ (product unitary $A_1 \otimes A_0$).
   - **1 CX**: $|c_x - \frac{\pi}{4}| \le \epsilon_{\text{weyl}}$ and $c_y \le \epsilon_{\text{weyl}}$ and $|c_z| \le \epsilon_{\text{weyl}}$ (locally equivalent to `CX`/`CZ`).
   - **2 CX**: $|c_z| \le \epsilon_{\text{weyl}}$ (locally equivalent to `iSWAP`, controlled rotations, or $XY$ interaction).
   - **3 CX**: General $SU(4)$ (`SWAP`, $\sqrt{\text{SWAP}}$, arbitrary two-qubit unitaries) via the Vatan–Williams canonical 3-CX construction.
   Both hardware `CX` directions (`C0T1` and `C1T0`) are supported natively so directed couplings never emit illegal orientations, and all local $U(2)$ factors are lowered through QCC's [`SingleQubitSynthesizer`](file:///home/ronanki_jitendra/rust/QCC/src/synthesis/single_qubit.rs) (`SingleQubitBasis::RzSx` and/or `Zyz`).

### 2. Little-Endian Basis & Global Phase Contract
- All $4 \times 4$ matrices follow QCC's little-endian basis $|q_1 q_0\rangle$ (`q0` = LSB, `kron_2x2(q1_mat, q0_mat)`).
- After lowering into native gates, the synthesizer reconstructs the full $4 \times 4$ matrix $U_{\text{rec}}$ of the emitted sequence, computes the exact common global phase:
  $$\Delta\phi = \arg\!\left(\frac{1}{4}\operatorname{Tr}(U_{\text{rec}}^\dagger U_{\text{block}})\right)$$
  and enforces a **fail-closed** equivalence check:
  $$\|U_{\text{block}} - e^{i\Delta\phi} U_{\text{rec}}\|_{\max} \le \epsilon$$
  before returning the synthesized operations and global phase adjustment.

### 3. Pipeline Integration Target & Pre-Registered Adoption Rule (WP6b / WP8)
- **Pipeline Stage (WP6b)**: Stage 4.5 in `CompilerPipeline::compile` — post-routing, immediately after Stage 4 (`TwoQubitDirectionCorrector`, `BasisTranslationEngine` expanding router `SWAP`s into 3 `cx` gates, and `cleanup_consecutive_rotations`), and strictly **before** Stage 5 (`TargetLegalityValidator`).
- **Initial Default & Promotion (WP6b -> WP8)**: Introduced opt-in behind `--kak-resynthesis` and `CompilerConfig.kak_resynthesis: bool` (`default: false`), then promoted to default `true` in `v0.4.0` (`--no-kak-resynthesis` opt-out; `OptimizationLevel::O0` keeps KAK off unless explicitly requested) after passing all four criteria of the pre-registered adoption rule:
  1. Net `cx` reduction across the 18 Phase 70 workloads (`330 CX -> 293 CX`, `-37 CX`, `-11.2%` at $B=1$; `278 CX`, `-52 CX`, `-15.8%` at $B=4$; plus `-2,010 CX` across the 1,080-circuit WP6b corpus sweep),
  2. **Zero** `cx` regressions on any individual workload (`9` improved / `9` tied on Phase 70; `0` regressions across 1,080 corpus circuits),
  3. **100%** independent Qiskit oracle pass rate (18/18 Phase 70 workloads × 5 trials in WP8a and 1,080/1,080 corpus circuits in WP6b, with strict ADR-0001 clean-ancilla compliance and single common global phase `< 1e-12`), and
  4. Median compile wall-clock time `1.05x` the `v0.3.0` baseline (`4.39 ms / 4.20 ms` pure Rust; `4.98 ms / 4.74 ms` full Python), well under the $\le 1.5\times$ threshold.

---

## Consequences
- **Positive**: Captures routing-induced two-qubit gate cancellations (`-37 CX` on Phase 70 at $B=1$, `-2,010 CX` on the 1,080-circuit corpus) without adding any external linear algebra crates or touching `qcc-core`'s minimal dependency footprint.
- **Depth Trade-Off (`v0.4.0`–`v0.5.0`) & Resolution (`v0.5.1`, WP13–WP14)**:
  - In `v0.4.0`–`v0.5.0`, aggregate circuit depth across the 18 Phase 70 workloads rose from `690` (`v0.3.0`) to `774` ($B=1$) because non-identity $SU(2)$ KAK local factors lowered uniformly to 5-gate `rz·sx·rz·sx·rz` chains and colliding boundary tails/heads between adjacent blocks only merged consecutive `rz` rotations.
  - **Resolved in `v0.5.1` (WP13–WP14)**: Compact `0/1/2-sx` `SingleQubitBasis::RzSx` lowering (`src/synthesis/single_qubit.rs`) plus Stage 4.5 batched native-`RzSx` `OneQubitFusionPass` immediately following `KakResynthesisPass` collapses colliding adjacent KAK 1Q tails/heads without altering CX counts: across the 18 Phase 70 workloads, `KAK ON` ($B=1$) drops aggregate depth from `774` to **`601`** (`-173` / `-22.4%`, vs. `565` `KAK OFF` and `568` Qiskit `2.6.2` O2) while preserving `293 CX` (`B=4` drops `730 -> 575` at `278 CX`); on `heavy_hex_127`, depth drops from `3,425` to **`3,237`** (`-188` / `-5.5%`) with `20,004 CX` and `802.9 ms` pure-Rust compile time.
- **Neutral**: Isolated synthesis math (WP6a) is verified by exhaustive boundary tests and `proptest` $U(4)$ fuzzing (`500+` cases, worst error `1.000376e-14`), while post-routing pipeline consolidation (Stage 4.5) respects convexity, hazards, directed couplings, and ADR-0001 ancillas.
- **Risk Mitigation**: Any numerical edge case in degenerate eigenspaces or near-boundary Weyl coordinates is caught fail-closed by the built-in $4 \times 4$ reconstruction check (`<= 1e-11`).
