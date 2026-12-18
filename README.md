# QCC — Quantum Circuit Compiler

Compiles OpenQASM 3 circuits for a target device: optimizes, translates to
native gates, routes around limited connectivity, and exports verified QASM.

```bash
cargo run -- compile --target linear --stats examples/routing.qasm
```

| | Before | After |
|---|---|---|
| Gates | 6 | 9 |
| Depth | 6 | 9 |
| Router SWAPs inserted | 0 | 1 |

Every optimization pass is checked for unitary equivalence (up to global phase)
by the built-in simulator, and physical outputs can be independently verified
against Qiskit via the independent verification oracle.

---

## Project Status

- **Current Release**: **`v0.5.1`** (`qcc 0.5.1` Rust crate & CLI + isolated `qcc-py 0.5.1` PyO3/Qiskit plugin)
- **What's New in `v0.5.1` (WP13–WP14 Compact `RzSx` & Post-KAK 1Q Fusion)**:
  - **Minimal `0/1/2-SX` `RzSx` Lowering (`src/synthesis/single_qubit.rs`)**: Exact minimal-gate single-qubit synthesis in `{rz, sx}` (`0` gates for scalar identity, `1 rz` for diagonal $Z$-rotations, `<= 3` gates / `1 sx` for $|\theta - \pi/2| \le \epsilon$, `[sx, sx]` / `<= 3` gates for $\theta \approx \pi$ flips, and outer/zero-angle `rz` elision for general $U(2)$) with spinor-tracked global phase (`< 1e-12`).
  - **Stage 4.5 Batched Native-`RzSx` 1Q Fusion (`src/optimizer/passes/one_qubit_fusion.rs`, `src/compiler/pipeline.rs`)**: Collapses colliding 1Q tails/heads across neighboring KAK blocks into one minimal `0/1/2-sx` sequence via `replace_sequences_batch`, eliminating the `690 -> 774` `v0.5.0` KAK depth overhead (`774 -> 601` aggregate depth on Phase 70 `B=1`, `3,425 -> 3,237` on `heavy_hex_127`) with zero CX regressions and faster pure-Rust compilation (`2.64 ms` Phase 70 median, `802.9 ms` on `heavy_hex_127`).
- **Previously Shipped in `v0.5.0` (WP9–WP12 Performance Overhaul)**:
  - **Dense Flat-Array Placement & Zero-Clone SABRE Routing (`7e661fb`)**: Rewrote `WeightedPlacer` with incremental `logical_affinity` and flat distance lookups, eliminated per-SWAP `combined_coupling_graph()` calls, introduced a dense flat-array zero-clone `LookaheadSet` and in-place layout tracking inside `src/routing/sabre/fast.rs`, and deferred `CircuitGraph` (`StableDiGraph`) materialization exclusively to the winning forward pass — cutting `heavy_hex_127` Stage 3 routing from `12,172 ms` (`v0.4.0` WP9) down to `366.31 ms` (and `465.07 ms` in WP10).
  - **Batched Single-Rebuild Optimizer & IR DAG Scans (`907a1ef`)**: Converted `RotationMergePass`, `OneQubitFusionPass`, `IdentityEliminationPass`, `InverseCancellationPass`, and `KakResynthesisPass` to lazy `CircuitTransaction::begin` and single-batch `replace_sequences_batch` DAG rebuilds per sweep; switched `deterministic_topological_order` to dense `Vec` in-degrees + `BinaryHeap<Reverse<OperationId>>`; added zero-allocation neighbor/wire/legality helpers and Stage 4 fast paths — cutting `heavy_hex_127` Stage 1 from `1,874.74 ms` to `26.89 ms` and achieving sub-second pure-Rust end-to-end compilation on `heavy_hex_127` (`621.72 ms` pure Rust CLI; `855.8 ms` pure-Rust kernel via `qcc_py`, `14.4x` faster than `v0.4.0`'s `12,355.3 ms`).
- **Previously Shipped in `v0.4.0` (WP5–WP8)**:
  - **Pure-Rust KAK $U(4)$ Two-Qubit Resynthesis Default `true` ([`ADR-0007`](./docs/decisions/ADR-0007-kak-two-qubit-resynthesis.md))**: Stage 4.5 post-routing 2Q block consolidation lowers contiguous multi-CX physical blocks to minimal `0/1/2/3-CX` synthesis using zero new crates (`--no-kak-resynthesis` to opt out).
  - **Grid & IBM-Style Heavy-Hex Topologies (`27q`, `65q`, `127q`)**: `grid:<R>x<C>`, `heavy_hex_27`, `heavy_hex_65`, and `heavy_hex_127` presets with truthful `skipped_exceeds_qubit_limit` verification reporting above 16 qubits.
  - **Isolated PyO3 FFI & Qiskit 2.6 Plugin ([`ADR-0008`](./docs/decisions/ADR-0008-pyo3-qiskit-plugin.md))**: Separate `crates/qcc-python/` workspace exposes in-memory `compile_circuit`, `compile_qasm`, `QccTranspilePass`, `compile_with_qcc`, and `PassManagerStagePlugin` (`routing_method="qcc"`), while keeping root `qcc` 100% pure Rust.
- **Preserved Historical Baseline (Checkpoint: Phase 59)**: Milestones M1–M6 (Phases 1–59) complete and verified.
- **Active Engineering Plan (Roadmap v3.1, Phases 60–85)**: Milestones M7–M10 & M12 complete and accepted; Milestone M11 skipped per governance.
- **Completed v3.1 Milestones**:
  - **Milestone M7 — Independent Verification Oracle v0.2** (Phases 60–70, Sessions 1–5 complete & accepted)
  - **Milestone M8 — Compiler Introspection and Diagnostics** (Phases 71–73 complete & accepted)
  - **Milestone M9 — Multi-Candidate Routing Improvements** (Phases 74–77 complete & accepted)
  - **Milestone M10 — Evidence-Selected Optimizer Improvements** (Phases 78–81 evaluated & accepted)
  - **Milestone M12 — Integrated Upgrade Acceptance** (Phase 85 complete & accepted)
- **Governance Exclusions**:
  - **Milestone M11 (Phases 82–84, Bounded Hardware Profiles)**: **Explicitly SKIPPED** per project governance decision.

### Preserved Baseline (Phases 1–59)
- **Milestone M1**: Bell Vertical Slice (Phases 1–11; see [Milestone M1 Report](./docs/project-state/reports/milestone-m01.md))
- **Milestone M2**: Compiler Foundations & OpenQASM 3 Frontend (Phases 12–27; see [Milestone M2 Report](./docs/project-state/reports/milestone-m02.md))
- **Milestone M3**: Verified Logical Optimizer (Phases 28–36; see [Milestone M3 Report](./docs/project-state/reports/milestone-m03.md))
- **Milestone M4**: Generic Target & Basis Translation (Phases 37–43; see [Milestone M4 Report](./docs/project-state/reports/milestone-m04.md))
- **Milestone M5**: Logical-to-Physical Mapping & Routing (Phases 44–53; see [Milestone M5 Report](./docs/project-state/reports/milestone-m05.md))
- **Milestone M6**: Scheduling & Integrated Compilation (Phases 54–59; see [Milestone M6 Report](./docs/project-state/reports/milestone-m06.md))

### Active Continuation Milestones (Roadmap v3.1: Phases 60–85)
- **Milestone M7 *(Completed — v0.2 Gate Accepted)***: Independent Verification Oracle (Phases 60–70, executed in 5 sessions; see [`tools/independent_oracle/README.md`](./tools/independent_oracle/README.md) and [Milestone M7 Report](./docs/project-state/reports/milestone-m07.md))
- **Milestone M8 *(Completed — Diagnostics Gate Accepted)***: Compiler Introspection and Diagnostics (Phases 71–73; see [Milestone M8 Report](./docs/project-state/reports/milestone-m08.md))
- **Milestone M9 *(Completed — Routing Search Gate Accepted)***: Multi-Candidate Routing Improvements (Phases 74–77; see [Milestone M9 Report](./docs/project-state/reports/milestone-m09.md))
- **Milestone M10 *(Completed — Optimizer Gate Accepted)***: Evidence-Selected Optimizer Improvements (Phases 78–81; see [Milestone M10 Report](./docs/project-state/reports/milestone-m10.md))
- **Milestone M11 *(Explicitly Skipped)***: Bounded Hardware Profiles (Phases 82–84; skipped per project governance; see [Milestone M11 Report](./docs/project-state/reports/milestone-m11.md))
- **Milestone M12 *(Completed — Integrated Acceptance)***: Integrated Upgrade Acceptance and Roadmap Closeout (Phase 85; see [Milestone M12 Report](./docs/project-state/reports/milestone-m12.md))

---

## Independent Verification Oracle v0.2 (Milestone M7)

QCC includes an isolated, CI-enforced Qiskit verification oracle under [`tools/independent_oracle/`](./tools/independent_oracle/README.md) ([`independent-oracle.yml`](./.github/workflows/independent-oracle.yml)). Python and Qiskit are never dependencies of `qcc-core` or normal Rust execution (`cargo test` / `cargo build`).

- **Semantic & Clean-Ancilla Verification**: `1,080 / 1,080` distinct deterministic corpus circuits passed (`836` exhaustive full-$2^m$ unitary comparisons + `244` explicitly labeled non-exhaustive seeded statevector checks; max amplitude error `2.29e-15`; residual ancilla population `0.0`).
- **Fault Sensitivity**: `40 / 40` injected mutations across `17` fault families detected correctly (`0` undetected semantic defects).
- **Fair Matched-Basis In-Process Qiskit Benchmark (`18` workloads × `5` trials, basis `{rz, sx, cx}`)**:
  - Measured in-process via `compile_with_qcc` (`qcc-py 0.5.1` PyO3 release wheel) vs. `qiskit.transpile(..., optimization_level=2)` (`qiskit 2.6.2`). Both compilers achieved **`100% PASS`** (`18 / 18` workloads, `90 / 90` trials; worst QCC amplitude error `9.23e-16` at $B=1$) with strict ADR-0001 clean-ancilla compliance.
  - **Fairness Disclosures**: QCC default (`B=1`) runs deterministic SABRE; `qiskit 2.6.2` (`optimization_level=2`, seeds `1000..1004`) runs **20 internal randomized SABRE layout/swap trials** per call (`equal_internal_compute_budget = false`).
  - **CX, Depth & Latency Summary (`v0.5.0` vs. `v0.5.1` vs. Qiskit O2)**:
    - KAK OFF (`B=1`, `kak=False`): **330 CX**, depth **565** (down from `690` in `v0.5.0`), median `2.57 ms` pure Rust (`3.24 ms` full Python), `5.12x` / `4.07x` faster than Qiskit O2 (`13.16 ms`), W/T/L `0 / 7 / 11`.
    - `v0.5.1` Default (`B=1`, `kak=True`): **293 CX** (**-37 CX / -11.2%** vs KAK OFF, **0 regressions**), depth **`601`** (down from **`774`** in `v0.5.0`, `-22.4%`), median **`2.64 ms`** pure Rust / **`3.25 ms`** full Python (`72.83 ms` / `88.82 ms` sum across 18 workloads vs. `83.45 ms` / `99.13 ms` in `v0.5.0` and `13.16 ms` med / `215.62 ms` sum for Qiskit O2) — **`4.98x` / `4.05x` faster median**, W/T/L **`0 / 10 / 8`**.
    - Opt-in `KAK + B=4` (`routing_objective="min-swaps"`): **278 CX** (**-52 CX / -15.8%** vs KAK OFF), depth **`575`** (down from `730` in `v0.5.0`, `-21.2%`), median `4.92 ms` pure Rust (`5.54 ms` full Python), `2.68x` / `2.38x` faster median than Qiskit O2, W/T/L **`0 / 12 / 6`**.
    - Qiskit O2 (`20` internal trials): **261 CX**, depth **568**, median `13.16 ms` (`215.62 ms` total across 18 workloads).

| Workload ID | Target | Width ($n \to m$) | KAK OFF $B=1$ CX | `v0.5.1` Default KAK $B=1$ CX | Opt-in KAK $B=4$ CX | Qiskit O2 Med CX | Depth (`v0.5.0` $\to$ `v0.5.1` / Qiskit O2) | `v0.5.0` $B=1$ Rust ms | `v0.5.1` $B=1$ Rust ms | Qiskit O2 ms | Best QCC vs Qiskit CX Delta |
|---|---|:---:|:---:|:---:|:---:|:---:|:---:|---:|---:|---:|:---:|
| `02_cx_both_directions` | linear | $2 \to 2$ | 2 | **1** | 1 | 1 | 11 $\to$ **7** / 9 | 0.58 | **0.54** | 6.51 | **0 (TIE)** |
| `03_bell_pair` | linear | $2 \to 2$ | 1 | 1 | 1 | 1 | 4 $\to$ **4** / 4 | 0.15 | 0.21 | 5.42 | **0 (TIE)** |
| `04_logical_swap` | linear | $2 \to 2$ | 0 | 0 | 0 | 0 | 5 $\to$ **3** / 3 | 0.32 | **0.28** | 5.61 | **0 (TIE)** |
| `05_nontrivial_routing` | linear | $3 \to 3$ | 6 | 6 | 6 | 4 | 9 $\to$ **9** / 14 | 0.48 | **0.43** | 9.57 | +2 |
| `06_nonzero_global_phase_spare_ancilla` | linear | $1 \to 2$ | 0 | 0 | 0 | 0 | 5 $\to$ **3** / 3 | 0.25 | 0.28 | 5.01 | **0 (TIE)** |
| `07_qft4_showcase_linear` | linear | $4 \to 4$ | 21 | **17** | 17 | 15 | 53 $\to$ **42** / 34 | 3.36 | 4.49 | 13.75 | +2 |
| `08_qft4_showcase_ring` | ring | $4 \to 4$ | 18 | **16** | 16 | 16 | 40 $\to$ **34** / 29 | 3.84 | **3.12** | 12.87 | **0 (TIE)** |
| `09_parameterized_bound` | linear | $3 \to 3$ | 2 | 2 | 2 | 2 | 6 $\to$ **6** / 6 | 0.49 | **0.33** | 6.15 | **0 (TIE)** |
| `c0011_qft_like_nonadjacent_4q_ring` | ring | $4 \to 4$ | 18 | **16** | 16 | 16 | 40 $\to$ **34** / 30 | 3.91 | 4.56 | 16.48 | **0 (TIE)** |
| `c0034_ghz_entanglement_6q_linear` | linear | $6 \to 6$ | 14 | 14 | 14 | 10 | 29 $\to$ **20** / 17 | 2.10 | 2.16 | 13.93 | +4 |
| `c0036_logical_swap_stress_6q_linear` | linear | $6 \to 6$ | 12 | 12 | 12 | 12 | 27 $\to$ **19** / 22 | 3.54 | **3.27** | 13.45 | **0 (TIE)** |
| `c0037_random_layered_dense_6q_linear` | linear | $6 \to 6$ | 60 | **54** | **48** | 48 | 111 $\to$ **91** (**78** B=4) / 81 | 12.25 | **10.77** | 18.14 | **0 (TIE at B=4)** |
| `c0066_ghz_entanglement_4q_linear` | linear | $4 \to 4$ | 3 | 3 | 3 | 3 | 12 $\to$ **10** / 10 | 1.33 | **0.95** | 7.66 | **0 (TIE)** |
| `c0068_logical_swap_stress_4q_linear` | linear | $4 \to 4$ | 25 | **23** | 23 | 20 | 56 $\to$ **45** / 47 | 4.93 | **4.82** | 17.28 | +3 |
| `c0069_random_layered_dense_4q_linear` | linear | $4 \to 4$ | 69 | **61** | **52** | 52 | 155 $\to$ **123** (**110** B=4) / 110 | 14.05 | **9.36** | 17.02 | **0 (TIE at B=4)** |
| `c0074_ghz_entanglement_5q_ring` | ring | $5 \to 5$ | 7 | 7 | 7 | 7 | 16 $\to$ **10** / 10 | 2.48 | **1.58** | 11.20 | **0 (TIE)** |
| `c0076_logical_swap_stress_5q_ring` | ring | $5 \to 5$ | 26 | **22** | 22 | 20 | 65 $\to$ **53** / 51 | 11.14 | **9.50** | 14.99 | +2 |
| `c0077_random_layered_dense_5q_ring` | ring | $5 \to 5$ | 46 | **38** | 38 | 34 | 130 $\to$ **88** / 88 | 18.25 | **16.18** | 20.59 | +4 |
| **Aggregate Total / Median** | — | — | **330** (depth 565) | **293** (-37, depth **601**) | **278** (-52, depth **575**) | **261** (depth 568) | **774 $\to$ 601** / 568 | **2.92 ms med** (83.45 sum) | **2.64 ms med** (**72.83 sum**) | **13.16 ms med** (215.62 sum) | **+17 CX (B=4)** / **+32 CX (B=1)** |

### Heavy-Hex `27q` / `65q` / `127q` In-Process Scaling (`v0.5.0` vs. `v0.5.1` vs. Qiskit O2, 3 Trials Each)

Deterministic layered random 2Q circuits compiled on uncalibrated `{rz, sx, cx}` Heavy-Hex coupling maps (`O2`, `elide_swaps=True`, `kak_resynthesis=True`, `B=1`) vs. `qiskit 2.6.2` `O2`:

| Topology | Input CX | QCC KAK $B=1$ CX | Depth (`v0.5.0` $\to$ `v0.5.1`) | `v0.5.0` Latency (Rust / Python ms) | `v0.5.1` Latency (Rust / Python ms) | Qiskit O2 (CX / Depth) | Qiskit O2 ms | QCC vs Qiskit CX Delta | Target Legality |
|---|---:|---:|:---:|---:|---:|---|---:|---:|:---:|
| `heavy_hex_27` ($27$q) | 200 | **1,451** | 665 $\to$ **592** | 45.1 / 59.7 ms | **37.7 / 51.0 ms** | 1,386 / 523 | 52.7 ms | +65 (+4.7%) | 100% Legal |
| `heavy_hex_65` ($65$q) | 500 | **6,409** | 1,406 $\to$ **1,298** | 186.2 / 236.5 ms | **211.2 / 258.9 ms** | 6,379 / 1,246 | 160.8 ms | +30 (+0.47%) | 100% Legal |
| `heavy_hex_127` ($127$q) | 1,000 | **20,004** | 3,425 $\to$ **3,237** | 855.8 / 1,028.6 ms | **802.9 / 902.3 ms** | 19,634 / 2,480 | 633.4 ms | +370 (+1.88%) | 100% Legal |

- **Honest Scaling Assessment**: `v0.5.1` cuts circuit depth by **`5.5%–11.0%`** across Heavy-Hex topologies (`665 -> 592` on `27q`, `1,406 -> 1,298` on `65q`, `3,425 -> 3,237` on `127q`) while keeping exact `v0.5.0` CX counts (`+0.47%` to `+4.7%` vs. Qiskit O2), `100%` `TargetLegalityValidator` pass, and truthful `verification_status="skipped_exceeds_qubit_limit"`. End-to-end Python+Rust `compile_with_qcc` now completes under 1 second even at `127q` (`802.9 ms` pure Rust / `902.3 ms` full Python vs. `633.4 ms` for Qiskit O2), while running faster than Qiskit O2 at `27q` (`37.7 / 51.0 ms` vs. `52.7 ms`). Remaining depth gap on `heavy_hex_127` (`3,237` vs `2,480`) reflects Qiskit's lower SWAP count (`+370` CX) and `O2` commutation/scheduling differences rather than 1Q lowering bloat.

### Why QCC Closed Most of the Gap — and Where Losses Remain

1. **Logical SWAP Elision ([`ADR-0006`](./docs/decisions/ADR-0006-logical-swap-elision.md), `v0.3.0`)**: Eliminated `-48 CX` by composing explicit logical SWAPs into layout permutations.
2. **Stage 4.5 Post-Routing KAK $U(4)$ Resynthesis ([`ADR-0007`](./docs/decisions/ADR-0007-kak-two-qubit-resynthesis.md), `v0.4.0` Default)**: Eliminated another `-37 CX` at $B=1$ (`-2,010 CX` across the 1,080-circuit corpus) by re-synthesizing post-routing multi-CX two-qubit blocks into optimal `0/1/2/3-CX` Cartan decompositions, raising Phase 70 ties from 7 to **10 workloads** (`12` at $B=4$).
3. **Compact `RzSx` & Post-KAK Native 1Q Fusion (`v0.5.1`)**: Cut Phase 70 `B=1` aggregate depth from `774 -> 601` (`-22.4%`, within `+5.8%` of Qiskit O2's `568`; `B=4` at `575`) and `heavy_hex_127` depth from `3,425 -> 3,237`, removing the 1Q depth penalty from KAK resynthesis.
4. **Remaining Honest Losses**:
   - **Entanglement Tree Restructuring (`c0034`)**: QCC still emits +4 CX on `c0034` where Qiskit restructures the logical GHZ star graph into a linear cascade.
   - **SABRE Search Gap**: On dense workloads without $B=4$ (`c0068`, `c0076`, `c0077`, `05_nontrivial_routing`), Qiskit's 20 internal randomized trials still find fewer router SWAPs (`equal_internal_compute_budget = false`).

---

## Python & Qiskit 2.6 Integration (`crates/qcc-python`)

`crates/qcc-python/` is a standalone `cdylib` PyO3 crate (`qcc-py 0.5.1`) that links against root `qcc` without adding any Python/Qiskit dependency to the Rust library or CLI:

```python
from qiskit import QuantumCircuit, transpile
from qiskit.transpiler import CouplingMap
from qcc_py import compile_with_qcc

qc = QuantumCircuit(4)
qc.h(0)
qc.cx(0, 3)

# Direct in-memory compilation with QCC (Stage 4.5 KAK enabled by default)
cm = CouplingMap.from_line(4, bidirectional=True)
phys_qc = compile_with_qcc(qc, coupling_map=cm, routing_candidates=4)

# Or use QCC inside Qiskit's PassManager via the registered routing stage plugin
qiskit_qc = transpile(qc, coupling_map=cm, basis_gates=["rz", "sx", "cx"], routing_method="qcc")
```

---

## Multi-Candidate Routing Search (Milestone M9)

Milestone M9 introduces opt-in multi-candidate routing search (`--routing-candidates <N>`, `--routing-objective <OBJ>`), exploring diverse placement and routing trajectories while preserving strict target legality and baseline non-regression:

- **Candidate Evaluation & Ranking**: Evaluates candidates under a strict lexicographic comparator: `valid_target > objective_cost > total_swaps > total_depth > candidate_id`.
- **Baseline Provenance & Fallback Guarantee**: Candidate 0 is always generated by the deterministic baseline configuration and marked `is_baseline: true`. Candidate 0 is retained as a fallback; tie-breaking strictly favors lower candidate ID.
- **Benchmark Performance ($B \in \{1, 4, 8, 16\}$, 288 compilations, 96 unique physical circuits)**:
  - **Verification**: `96 / 96 PASS` independent Qiskit oracle verification with 100% ADR-0001 clean-ancilla compliance.
  - **Trajectory Diversification**: On non-trivial topologies (e.g. ring), multi-candidate search explores distinct routing trajectories and reduces SWAP counts.
  - **Default Policy**: Because multi-candidate search increases compilation time roughly linearly with candidate count ($\approx 8.7\times$ at $B=16$), single-candidate routing ($B=1$) remains the universal default. Multi-candidate routing is opt-in for users prioritizing physical circuit quality over compile latency.

---

## Evidence-Selected Optimizer Improvements (Milestone M10)

Milestone M10 introduces the `CommutativeTwoQubitCancellationPass` (`--enable-commutative-cancellation`), addressing the two-qubit gate count deficit identified in the Phase 70 Qiskit baseline:

- **Mathematical Foundations**: Implements forward topological DAG reachability to cancel identical adjacent or commuting two-qubit gates ($CX(c, t) \cdot CX(c, t) = I$, $CZ(a, b) \cdot CZ(b, a) = I$). Commutation checks along control/target wires isolate classical hazards (RAW, WAR, WAW) and non-unitary barriers (`Barrier`, `Measure`, `Reset`).
- **Comparative Benchmark Results (130 circuits × 3 trials, Treatment B vs Control A)**:
  - **Net Physical Reductions**: **538 net physical gates saved** (across 59 improved circuits), **160 net two-qubit gates saved** (63 cancelled logical pairs), **14 router SWAPs saved** (across 10 circuits), and **286 circuit depth reduction**.
  - **Independent Oracle Verification**: **`260 / 260 PASS`** (130/130 Control A + 130/130 Treatment B; max amplitude error $< 10^{-15}$; 100% ADR-0001 clean ancilla zero-state compliance).
- **Mandatory Empirical Qualifications**:
  - *Stage Attribution Unavailable*: For the 378 non-two-qubit eliminated gates: "Observed aggregate reduction; exact stage-level causal attribution unavailable." (160 gates are directly eliminated 2Q gates).
  - *Wall-Clock Timing*: Timing overhead is preliminary and modest (mean pass duration: 0.15 ms; overall runtime multiplier $\approx 1.00\times$).
  - *Routing Interactions*: In 3 dense ring-topology cases, commutative reordering altered the front-layer DAG and slightly increased router SWAPs (+1 to +4 SWAPs).
  - *Release Decision*: In accordance with evidence-based governance, `enable_commutative_cancellation` remains **opt-in** (default `false`) pending future topology-aware thresholding.

---

## Prerequisites & Installation

QCC requires a **stable Rust toolchain** (1.80 or newer). Nightly features are strictly prohibited.

To install stable Rust via `rustup`:
```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
rustup default stable
rustup component add rustfmt clippy
```

---

## Clean-Build Quickstart

After cloning the repository, build, test, and run the CLI version command without manual configuration:

```bash
# 1. Clone repository
git clone https://github.com/000jitendra000/QCC_Quantum_Circuit_Compiler.git
cd QCC_Quantum_Circuit_Compiler

# 2. Build the project
cargo build

# 3. Verify the CLI binary
cargo run -- --version
# Output: qcc 0.5.1

# 4. Run the automated test suite (including golden & proptest property tests)
PATH="$PWD/.venv/bin:$PATH" cargo test

# 5. Run formatting and linting validation
cargo fmt --check
cargo clippy --all-targets -- -D warnings

# 6. Compile an OpenQASM 3 file with pass diagnostics or large topologies
cargo run -- compile examples/routing.qasm --target linear --pass-summary
cargo run -- compile examples/routing.qasm --target grid:3x3 --stats
cargo run -- compile examples/routing.qasm --target heavy_hex_27 --stats
cargo run -- compile examples/routing.qasm --target linear --no-kak-resynthesis --stats

# 7. Compile with multi-candidate routing search
cargo run -- compile examples/routing.qasm --target ring --routing-candidates 4 --routing-objective min-swaps

# 8. Compile with evidence-selected commutative two-qubit cancellation
cargo run -- compile examples/commutative_cancellation.qasm --target linear --enable-commutative-cancellation --stats
```

---

## Compiler CLI & Diagnostic Tooling (Milestones M8–M10)

The `qcc compile` subcommand provides comprehensive per-pass diagnostic and introspection tooling conforming to the `qcc.pass_diagnostic` v1.0.0 schema, alongside configurable routing search and optimization flags:

| Option | Argument | Description | Default |
|---|---|---|---|
| `-O, --opt-level` | `<0\|1\|2\|3>` | Optimization aggressiveness level (0 = none, 1 = basic, 2 = standard, 3 = aggressive) | `2` |
| `--target` | `<TARGET>` | Target topology (`linear`, `ring`, `grid:<R>x<C>`, `heavy_hex_27`, `heavy_hex_65`, `heavy_hex_127`) | `None` (frontend only) |
| `--elide-swaps` / `--no-elide-swaps` | *(none)* | Enable or disable logical SWAP elision into layout permutations ([`ADR-0006`](./docs/decisions/ADR-0006-logical-swap-elision.md)) | `true` |
| `--kak-resynthesis` / `--no-kak-resynthesis` | *(none)* | Enable or disable post-routing KAK two-qubit block resynthesis ([`ADR-0007`](./docs/decisions/ADR-0007-kak-two-qubit-resynthesis.md)) | `true` (off at `-O0`) |
| `--pass-report` | `<FILE>` | Export `qcc.pass_diagnostic` JSON report array to `<FILE>` | `None` |
| `--inspect-pass` | `<ID>` | Print comprehensive human-readable diagnostic report for pass `<ID>` to `stderr` | `None` |
| `--pass-summary` | *(none)* | Print concise ASCII table of pass order, status, duration, deltas, and verification to `stderr` | `false` |
| `--pass-diagnostics` | `<MODE>` | Diagnostic mode preset: `'basic'`, `'metrics'`, `'fingerprints'`, `'standard'`, `'full'` | `'basic'` when diagnostics requested |
| `--pass-metrics` | *(none)* | Collect before/after circuit snapshot metrics | `false` |
| `--pass-fingerprints` | *(none)* | Compute SHA-256 circuit representation fingerprints | `false` |
| `--pass-verify` | *(none)* | Run in-tree unitary equivalence verification hooks | `false` |
| `--emit-manifest` | `<FILE>` | Write machine-readable `qcc.compile_manifest` JSON manifest | `None` |
| `--routing-candidates` | `<N>` | Number of routing candidates to explore (opt-in multi-candidate search; requires `--target`) | `1` |
| `--routing-objective` | `<OBJ>` | Candidate evaluation objective: `'min-swaps'` (default), `'min-depth'`, `'min-cx'`, `'min-gates'` | `'min-swaps'` |
| `--enable-commutative-cancellation` | *(none)* | Enable commutative two-qubit ($CX/CZ$) cancellation pass (opt-in) | `false` |
| `--stats` | *(none)* | Print compilation statistics (gates, depth, SWAPs) to `stderr` | `false` |

---

## Compilation Pipeline Overview

The compilation workflow transforms logical quantum circuits into physically executable schedules through strictly verified stages:

```mermaid
flowchart LR
    Frontend["Rust Builder /\nOpenQASM 3"] --> QccIR["QccIR\nDependency DAG"]
    QccIR --> Opt["Logical\nOptimizer"]
    Opt --> Trans["Target Basis\nTranslation"]
    Trans --> Route["Placement &\nSABRE Routing"]
    Route --> Legal["Target Legality\nValidator"]
    Legal --> Sched["Physical\nScheduler"]
    Sched --> Backend["Simulation /\nOpenQASM Export"]
```

---

## Authoritative Specification & Documentation

Active engineering direction follows **Roadmap v3.1** (`QCC_Quantum_Circuit_Compiler_Engineering_Roadmap_v3.1.docx`, 12 November 2026) for **Phases 60–85 (Milestones M7–M12)**. Phases 1–59 (Milestones M1–M6) were completed against `QCC_Quantum_Circuit_Compiler_Engineering_Roadmap(1).docx` (preserved in [`docs/source/original-roadmap.docx`](./docs/source/original-roadmap.docx), superseded beyond Phase 59 by Roadmap v3.1).

### Architectural Knowledge Base
- [**00. Project Charter**](./docs/00-project-charter.md): Product thesis, Phase 59 checkpoint, v3.1 release horizons, scope boundaries, and deferred tracks.
- [**01. Architecture Overview**](./docs/01-architecture-overview.md): Subsystems, `tools/independent_oracle/` layout, and dependency policy.
- [**02. Formal Semantics & Contracts**](./docs/02-formal-semantics-and-contracts.md): Little-endian qubit indexing ($q_0$ is LSB), column vectors, circuit multiplication order ($B \cdot A$), global phase tracking, wire effects, and QccIR data contracts.
- [**03. Compilation Pipeline**](./docs/03-compilation-pipeline.md): Pipeline ordering rules, pass manager contracts, and verification modes.
- [**04. Correctness & Verification**](./docs/04-correctness-and-verification.md): Unitary equivalence with one common global phase, numerical tolerances, and the M7 independent Qiskit oracle policy.
- [**05. Target, Routing, & Layout**](./docs/05-target-routing-and-layout.md): Generic target model, injective layouts, baseline router vs SABRE, and ADR-0001.
- [**06. Simulator Design**](./docs/06-simulator-design.md): In-place $\mathcal{O}(2^n)$ amplitude kernels, terminal sampling, and deferred dynamic/density specifications.
- [**07. Milestones & Critical Path**](./docs/07-milestones-and-critical-path.md): Active v3.1 critical path, Milestones M1–M12, and the M7 five-session plan.
- [**08. Risks & Deferred Scope**](./docs/08-risks-and-deferred-scope.md): Risk register, deferred features, and accepted v3.1 continuation decisions.
- [**09. Engineering Glossary**](./docs/09-glossary.md): Detailed terminology definitions.

### Compiler Milestone Roadmap

- [**Roadmap Overview**](./docs/roadmap/README.md)
- [**Phase Index (Phases 1–85)**](./docs/roadmap/phase-index.md)
- **Preserved Historical Baseline (Phases 1–59 / Checkpoint: Phase 59)**:
  - [Milestone M1: Bell Vertical Slice (Phases 1–11)](./docs/roadmap/phases-001-011.md)
  - [Milestone M2: Compiler Foundations & QASM Frontend (Phases 12–27)](./docs/roadmap/phases-012-027.md)
  - [Milestone M3: Verified Logical Optimizer (Phases 28–36)](./docs/roadmap/phases-028-036.md)
  - [Milestone M4: Generic Target & Basis Translation (Phases 37–43)](./docs/roadmap/phases-037-043.md)
  - [Milestone M5: Logical-to-Physical Mapping & Routing (Phases 44–53)](./docs/roadmap/phases-044-053.md)
  - [Milestone M6: Scheduling & Integrated Compiler (Phases 54–59)](./docs/roadmap/phases-054-059.md)
- **Active Continuation (Roadmap v3.1 — Phases 60–85 / Milestones M7–M12)**:
  - [Milestones M7–M12 & M7 Five-Session Plan (Phases 60–85)](./docs/roadmap/phases-060-085.md)

### Project State & Decisions
- [**Implementation Progress Ledger**](./docs/project-state/progress.md): Milestones M1–M10 & M12 completed; M11 skipped.
- [**ADR-0001: Strict Ancilla Zero-State Policy**](./docs/decisions/ADR-0001-ancilla-zero-state-policy.md): Explicit requirement that all unused physical qubits start and finish in $|0\rangle$.
- [**ADR-0003: Independent Oracle & Manifest Contract**](./docs/decisions/ADR-0003-independent-oracle-and-manifest-contract.md): Oracle isolation, domain boundary, and `qcc.compile_manifest` (`1.0.0`).
- [**ADR-0004: QASM3 Importer Register Collision Adapter**](./docs/decisions/ADR-0004-qasm3-importer-register-collision-fallback.md): Semantics-preserving AST register alpha-renaming for `qiskit-qasm3-import`.
- [**ADR-0005: Evidence-Selected Optimizer Priority**](./docs/decisions/ADR-0005-evidence-selected-optimizer-priority.md): Commutative two-qubit cancellation prioritization and proof obligations.
- [**ADR-0006: Logical SWAP Elision**](./docs/decisions/ADR-0006-logical-swap-elision.md): Zero-cost virtual permutation composition (`--elide-swaps`, default `true`).
- [**ADR-0007: Pure-Rust KAK Two-Qubit Resynthesis**](./docs/decisions/ADR-0007-kak-two-qubit-resynthesis.md): Stage 4.5 $U(4)$ Cartan resynthesis (`--kak-resynthesis`, default `true` in `v0.4.0`).
- [**ADR-0008: Isolated PyO3 FFI & Qiskit 2.6 Plugin**](./docs/decisions/ADR-0008-pyo3-qiskit-plugin.md): Zero-subprocess `crates/qcc-python/` bindings and `PassManagerStagePlugin`.

---

## Verification Scope & Limitations (Anti-Overclaim Boundaries)

1. **Finite Verification vs. Formal Proof**: The built-in unitary simulator and independent Qiskit verification oracle validate finite test suites and sampled states up to numerical tolerances ($< 10^{-12}$ / $< 10^{-14}$). These tests provide high confidence in compiler behavior across evaluated workloads, but do not constitute formal machine-checked correctness proofs for infinite circuit classes.
2. **Statevector Width Ceiling (`> 16` Qubits)**: For targets above `16` physical qubits (`heavy_hex_27`, `heavy_hex_65`, `heavy_hex_127`), `TargetLegalityValidator` remains strictly enforced on every gate and coupling edge, while full-$2^m$ statevector equivalence verification is explicitly skipped and reported as `skipped_exceeds_qubit_limit` (never claimed as verified).
3. **Empirical Benchmarks vs. Global Optimality**: Routing and optimization algorithms are heuristic. While SWAP elision, multi-candidate search, and KAK resynthesis demonstrate empirical CX reductions on tested corpora, QCC makes no claim of global optimality across arbitrary quantum circuits.
4. **Hardware Modeling & Unknown Quantities**: Calibration data, gate fidelities, and execution durations not specified in standard topology presets are modeled explicitly as unknown (`None`), never assumed to be zero.
5. **Explicitly Deferred Features**:
   - Noise simulation and density-matrix state representations.
   - Dynamic control-flow execution (mid-circuit measurement collapse and quantum trajectories).
   - Matrix product state (MPS) simulation.
   - Remote quantum cloud provider adapters and execution services.

---

## Agent Guidelines & Workflow

AI coding agents and human contributors must consult:
1. [**AGENTS.md**](./AGENTS.md): Core agent rules, M7 implementation decisions, and roadmap anti-drift governance.
2. [**Project Invariants Rule**](./.agents/rules/qcc-project-invariants.md): Non-negotiable workspace invariants.
3. [**Phase & Session Execution Workflow**](./.agents/workflows/qcc-phase-execution.md): Step-by-step execution protocol.

---

## Primary Technology Stack

- **Primary Language**: Rust (Stable toolchain)
- **Error Modeling**: `thiserror` (Typed top-level error hierarchy)
- **Property Testing**: `proptest` (Property-based invariant testing)
- **Graph Engine**: `petgraph` (`StableDiGraph` behind typed QccIR abstraction, Milestone M1)
- **Complex Arithmetic**: `num-complex` (`Complex64`, Milestone M1)
- **Random Number Generation**: `rand` (Seeded deterministic RNG, Milestone M1)
- **Text Interchange**: OpenQASM 3.0 supported subset
