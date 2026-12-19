# Stage `V4-S01` Atomic Backlog (`Phases 86–91` → `v0.6.0` COMPLETED)

> **Stage Status: COMPLETED (`v0.6.0`)**
> - `P086` (`ac347ee`): Zero-dep offline `harness = false` microbenchmark & allocation baseline (`benches/v4_s01_baseline.rs`, `docs/benchmarks/v4_s01_baseline.md`).
> - `P087` (`38ad71c`): Threshold-gated `Rayon` parallelism in `WeightedPlacer` (`6.54×` on `127q`) and `MultiCandidateSearchRunner` (`2.1×–2.9×` on `12q–127q`) with `--threads` and bit-identical determinism (`--no-default-features` preserved).
> - `P088` (`bc319dd`): Bounded deterministic `VF2Layout` & `VF2PostLayout` subgraph isomorphism placement (`< 5 ms` pre-pruning abort on dense `127q` & `K_5`, `0` SWAPs on embeddable subgraphs, full op + layout remapping).
> - `P089` (`631c448`): Opt-in top-K post-KAK candidate scoring (`--score-after-kak`, zero duplicate Stage 4/4.5 work on winner; Phase 70 `B=4`: `278 → 266 CX`, `3/10/5` W/T/L vs. Qiskit O2).
> - `P090` (`a66163a`): Batched `u16` opcode PyO3 FFI (`compile_circuit_batched`), GIL release via `py.detach(...)`, singleton Qiskit gate reconstruction (`heavy_hex_127` marshaling `99.4 → 69.8 ms`), and V4-S01 kwargs.
> - `P091`: Version bump to `0.6.0`, uncontended `v0.6.0` benchmarks (`target/v4_s01_v060_bench/`), docs refresh, Tier 2 Release Gate, and local annotated tag `v0.6.0`.

**Stage Goal**: Eliminate remaining single-thread CPU latency on `27q`–`127q` circuits, eliminate Python↔Rust per-gate marshaling overhead, add deterministic 0-SWAP `VF2Layout` / `VF2PostLayout`, and support resynthesis-aware candidate ranking (`--score-after-kak`), targeting `heavy_hex_127 < 600 ms` pure Rust / `< 700 ms` Python with 100% deterministic output. *(Honest closeout note: `v0.6.0` achieved `849.3 ms` rust / `919.2 ms` Python on `B=1` `heavy_hex_127`, marshaling `-29.8%`, `6.54×` `WeightedPlacer` speedup, and `2.1×–2.9×` `B=4` speedup; further single-candidate `B=1` `SABRE`/`KAK` optimization remains optional future work.)*

**Audited Baseline Paths (`v0.5.1`, Commit `16033c2`)**:
- Root crate: `Cargo.toml` (`num-complex 0.4`, `petgraph 0.7`, `serde 1.0`, `serde_json 1.0`, `thiserror 2.0`, `proptest 1.6`). `rayon 1.12.0` + `rayon-core 1.13.0` are cached in `~/.cargo/registry/cache`; Phase 86 uses a zero-dependency offline `harness = false` release benchmark (`benches/v4_s01_baseline.rs`) with a bench-local atomic counting `GlobalAlloc` (no `criterion`/`dhat` network fetch required).
- Multi-candidate search: `src/routing/search/runner.rs` (`MultiCandidateSearchRunner`), `src/routing/search/config.rs` (`MultiCandidateRoutingConfig`), `src/routing/search/objective.rs` (`ObjectiveMetric`, `RoutingObjective`), `src/routing/search/ranking.rs` (`RankingEngine`).
- Placement & SABRE: `src/routing/placement/{mod.rs,weighted.rs,interaction_graph.rs,distance.rs}` (`WeightedPlacer::place`, `place_with_anchor_dense`), `src/routing/sabre/{bidirectional.rs,fast.rs}` (`SabreBidirectionalRouter`, `FastTargetCache`, `FastIndexedCircuit`, `fast_route_single_pass`, `materialize_routed_circuit`).
- Isolated PyO3 crate: `crates/qcc-python/{Cargo.toml,pyproject.toml,src/lib.rs,python/qcc_py/qiskit_plugin.py,tests/test_qiskit_plugin.py}`.

**Counts**: `6` Phases · `36` Atomic Tasks (`T01–T06` per phase) · `144` Verifiable Checks (`C01–C04` per task).

---

## Phase 86 — Offline `harness = false` Microbenchmarks & Allocation Profiling Baseline (`V4-S01.P086`)

### `V4-S01.P086.T01` — Register Zero-Dep Offline Benchmark Harness (`v4_s01_baseline`)
- **Prerequisites**: Local `v0.5.1` (`16033c2`). Zero new Cargo dependencies (bench-local atomic counting `GlobalAlloc` wrapping `std::alloc::System`).
- **Target Files / Crates**: `Cargo.toml`, `benches/v4_s01_baseline.rs`.
- **API / Invariant Contract**: Register `[[bench]] name = "v4_s01_baseline" harness = false` in root `Cargo.toml` with zero changes to `[dependencies]` or `[dev-dependencies]`; keep the counting `GlobalAlloc` strictly inside `benches/v4_s01_baseline.rs` (zero `unsafe` in `src/`).
- **Tier 1 Command**: `cargo bench --offline --bench v4_s01_baseline --no-run`
- **Rollback / Fallback**: Revert `[[bench]]` entry in `Cargo.toml` and remove `benches/v4_s01_baseline.rs`.
- **Verifiable Checks**:
  - `V4-S01.P086.T01.C01`: `cargo tree -e normal` shows identical runtime deps to `v0.5.1`.
  - `V4-S01.P086.T01.C02`: `Cargo.toml` registers `[[bench]] name = "v4_s01_baseline" harness = false`.
  - `V4-S01.P086.T01.C03`: `cargo fmt --check` passes.
  - `V4-S01.P086.T01.C04`: `cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init` passes with zero warnings.

### `V4-S01.P086.T02` — Benchmark Harness for `WeightedPlacer` (`4q`–`127q`)
- **Prerequisites**: `V4-S01.P086.T01`, `src/routing/placement/weighted.rs` (`WeightedPlacer::place`).
- **Target Files / Crates**: `benches/v4_s01_micro.rs`.
- **API / Invariant Contract**: Measure `WeightedPlacer::place(&interactions, &distances)` deterministically over fixed seeded circuits across widths `4, 8, 12, 16, 20, 27, 65, 127` (`linear`, `ring`, `grid:5x5`, `heavy_hex_27`, `heavy_hex_65`, `heavy_hex_127`) reusing precomputed `InteractionGraph` and `TopologyDistances`.
- **Tier 1 Command**: `cargo bench --bench v4_s01_micro -- --test`
- **Rollback / Fallback**: Revert benchmark group edits in `benches/v4_s01_micro.rs`.
- **Verifiable Checks**:
  - `V4-S01.P086.T02.C01`: All 8 width fixtures execute without panic or `InsufficientCapacity` errors.
  - `V4-S01.P086.T02.C02`: Benchmark reports median, p95, and anchor count per fixture.
  - `V4-S01.P086.T02.C03`: `FastTargetCache` distance lookup is not conflated inside `WeightedPlacer` measurement.
  - `V4-S01.P086.T02.C04`: `cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init` passes.

### `V4-S01.P086.T03` — Benchmark Harness for `FastTargetCache` & `fast_route_single_pass`
- **Prerequisites**: `V4-S01.P086.T01`, `src/routing/sabre/{fast.rs,bidirectional.rs}`.
- **Target Files / Crates**: `benches/v4_s01_micro.rs`, `src/routing/sabre/bidirectional.rs` (public benchmark helper if needed, or bench via `SabreBidirectionalRouter::route_circuit`).
- **API / Invariant Contract**: Separately time: `(a)` `SabreBidirectionalRouter::with_config(cfg_1round).route_circuit(...)` (1 forward pass) and `(b)` 3-round bidirectional routing + `MultiCandidateSearchRunner::run` at `B=4, 8, 16` across `6q, 16q, 27q, 65q, 127q`.
- **Tier 1 Command**: `cargo bench --bench v4_s01_micro -- routing --test`
- **Rollback / Fallback**: Keep `fast.rs` `pub(crate)` visibility intact and expose timing strictly through `SabreRouterConfig`.
- **Verifiable Checks**:
  - `V4-S01.P086.T03.C01`: Single-pass vs 3-round bidirectional times match `v0.5.1` expectations within measurement tolerance.
  - `V4-S01.P086.T03.C02`: `B=4` and `B=8` multi-candidate batch runs complete cleanly on `4q, 16q, 27q`.
  - `V4-S01.P086.T03.C03`: Deterministic output layout verified identical across benchmark iterations.
  - `V4-S01.P086.T03.C04`: `cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init` passes.

### `V4-S01.P086.T04` — Benchmark Harness for Stage 4.5 KAK + Compact `RzSx` 1Q Fusion
- **Prerequisites**: `V4-S01.P086.T01`, `src/optimizer/passes/{kak_resynthesis.rs,one_qubit_fusion.rs}`.
- **Target Files / Crates**: `benches/v4_s01_micro.rs`.
- **API / Invariant Contract**: Benchmark `KakResynthesisPass::run` + native-`RzSx` `OneQubitFusionPass` + `RotationMergePass` isolated from routing on pre-routed `27q/65q/127q` Heavy-Hex physical circuits and Phase 70 QFT/dense fixtures.
- **Tier 1 Command**: `cargo bench --bench v4_s01_micro -- post_kak --test`
- **Rollback / Fallback**: Simplify fixture builder to use `CompilerPipeline` Stage 0..4 outputs cached in memory.
- **Verifiable Checks**:
  - `V4-S01.P086.T04.C01`: Pre-routed fixtures are constructed once outside timed closure.
  - `V4-S01.P086.T04.C02`: Both `KAK` pass time and `OneQubitFusionPass` native-`RzSx` time are reported separately.
  - `V4-S01.P086.T04.C03`: Block resynthesis count (`blocks_resynthesized > 0`) confirmed on `heavy_hex_127` fixture.
  - `V4-S01.P086.T04.C04`: `cargo fmt --check` and `cargo clippy` pass.

### `V4-S01.P086.T05` — OpenQASM 3 Lexer/Parser Microbenchmark & Allocation Counter
- **Prerequisites**: `V4-S01.P086.T01`, `src/frontend/`.
- **Target Files / Crates**: `benches/v4_s01_micro.rs`, optional `examples/profile_allocs.rs` (only if `dhat` enabled; keep no test deps leaked).
- **API / Invariant Contract**: Benchmark `OpenQasmFrontend::lower` on small (`30` lines), medium (`500` lines), and large (`3,000+` lines, `127q` emitted QASM) strings; if `dhat` feature enabled, record peak heap bytes & allocation counts for `route_circuit` (`heavy_hex_127`) and `KakResynthesisPass`.
- **Tier 1 Command**: `cargo bench --bench v4_s01_micro -- qasm_parse --test`
- **Rollback / Fallback**: If `dhat` unavailable offline, log structured `CircuitMetrics` and `FastIndexedCircuit` buffer capacities only.
- **Verifiable Checks**:
  - `V4-S01.P086.T05.C01`: Small, medium, and 3,000-line QASM strings all parse without error.
  - `V4-S01.P086.T05.C02`: Allocation/byte telemetry collected on uncontended `heavy_hex_127`.
  - `V4-S01.P086.T05.C03`: Default build (`--no-default-features` / default) compiles without `dhat`.
  - `V4-S01.P086.T05.C04`: `cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init` passes.

### `V4-S01.P086.T06` — Record Single-Thread `v0.5.1` Baseline Document
- **Prerequisites**: `V4-S01.P086.T02`–`T05`.
- **Target Files / Crates**: `docs/benchmarks/v4_s01_baseline.md`.
- **API / Invariant Contract**: Document exact CPU model, `rustc --version`, git commit hash, p50/p95 timings across `4q`–`127q`, and exact crossover hypothesis (`qubits >= 20`, `candidates >= 2`) for Phase 87 Rayon gating.
- **Tier 1 Command**: `cargo fmt --check && cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init`
- **Rollback / Fallback**: N/A (documentation artifact).
- **Verifiable Checks**:
  - `V4-S01.P086.T06.C01`: `docs/benchmarks/v4_s01_baseline.md` contains verbatim command invocations.
  - `V4-S01.P086.T06.C02`: Every latency row lists hardware specs and sample sizes.
  - `V4-S01.P086.T06.C03`: Explicit `WeightedPlacer` anchor count and `FastSabre` candidate crossover threshold recorded.
  - `V4-S01.P086.T06.C04`: Working tree passes `fmt` and `clippy`.

---

## Phase 87 — Threshold-Gated Rayon Parallelism in `WeightedPlacer` & Multi-Candidate SABRE (`V4-S01.P087`)

### `V4-S01.P087.T01` — Add `rayon` Behind Default-On `parallel` Feature Flag
- **Prerequisites**: `V4-S01.P086.T06`; `rayon-1.12.0.crate` verified present in offline Cargo cache.
- **Target Files / Crates**: `Cargo.toml`, `Cargo.lock`.
- **API / Invariant Contract**: Add `[features] default = ["parallel"]`, `parallel = ["dep:rayon"]` and `rayon = { version = "1.12", optional = true }` in root `Cargo.toml`. Zero `unsafe` code added; `--no-default-features` (future `wasm32`) MUST compile cleanly via sequential fallback shims.
- **Tier 1 Command**: `cargo check --offline --no-default-features && cargo check --offline --all-targets`
- **Rollback / Fallback**: Guard every Rayon import behind `#[cfg(feature = "parallel")]`; disabling `parallel` reverts cleanly to single-thread `v0.5.1`.
- **Verifiable Checks**:
  - `V4-S01.P087.T01.C01`: `cargo check --offline --no-default-features` succeeds with zero warnings.
  - `V4-S01.P087.T01.C02`: `cargo check --offline --features parallel --all-targets` succeeds with zero warnings.
  - `V4-S01.P087.T01.C03`: `crates/qcc-python` compiles offline with `parallel` enabled.
  - `V4-S01.P087.T01.C04`: `grep -rn "unsafe" src/` remains zero hits (strict `#![forbid(unsafe_code)]`).

### `V4-S01.P087.T02` — Threshold-Gated Parallel `WeightedPlacer` (`src/routing/placement/weighted.rs`)
- **Prerequisites**: `V4-S01.P087.T01`.
- **Target Files / Crates**: `src/routing/placement/weighted.rs`.
- **API / Invariant Contract**: Parallelize `candidate_anchors` evaluation in `WeightedPlacer::place` via Rayon `par_iter().map_init(|| PlacementScratch::new(m, n), ...)` ONLY when `n >= parallel_qubit_threshold && candidate_anchors.len() >= 32` (threshold tuned from Phase 86, e.g. `n >= 20`). Reduce results deterministically comparing `(score, anchor_idx)` (`then_with` lower `anchor_idx` wins on exact `PlacementScore` ties!) so parallel output is **bit-for-bit identical** to sequential execution.
- **Tier 1 Command**: `cargo test --offline --test routing placement`
- **Rollback / Fallback**: Raise `parallel_qubit_threshold` or fall back to sequential loop in `WeightedPlacer::place` if small/medium benchmarks regress.
- **Verifiable Checks**:
  - `V4-S01.P087.T02.C01`: `PlacementScratch` is thread-local via `map_init` with zero lock contention.
  - `V4-S01.P087.T02.C02`: Exact tie-breaking `(score, anchor_idx)` selects the exact same `anchor` and `log_to_phys` as sequential order on all ties.
  - `V4-S01.P087.T02.C03`: Circuits with `n < threshold` (e.g. Phase 70 `2q`–`6q`) execute on the fast sequential path with zero thread wakeup cost.
  - `V4-S01.P087.T02.C04`: `WeightedPlacer::place` shows measurable wall-clock speedup on `heavy_hex_127`.

### `V4-S01.P087.T03` — Thread-Count Configuration & Scoped ThreadPool Helper
- **Prerequisites**: `V4-S01.P087.T01`.
- **Target Files / Crates**: `src/compiler/config.rs`, `src/cli/compile.rs`, `src/routing/search/config.rs`.
- **API / Invariant Contract**: Add `parallel_threads: Option<usize>` (`default: None`, meaning Rayon global default / auto) to `CompilerConfig` + `MultiCandidateRoutingConfig`, plus `--threads <N>` CLI flag (`N >= 1`). `N == 1` executes directly without building a Rayon thread pool; `N > 1` runs inside a local or configured `ThreadPool` cleanly without mutating global Rayon state across concurrent callers.
- **Tier 1 Command**: `cargo test --offline --test cli`
- **Rollback / Fallback**: Ignore `--threads` cleanly when `parallel` feature is disabled with explicit configuration note.
- **Verifiable Checks**:
  - `V4-S01.P087.T03.C01`: `--threads 0` fails closed with structured `InvalidInput` / CLI exit code != 0.
  - `V4-S01.P087.T03.C02`: `CompilerConfig::default().parallel_threads` defaults to `None`.
  - `V4-S01.P087.T03.C03`: Running `--threads 1` triggers zero Rayon pool spawns.
  - `V4-S01.P087.T03.C04`: Help text in `src/cli/compile.rs` documents `--threads <N>`.

### `V4-S01.P087.T04` — Threshold-Gated Parallel `MultiCandidateSearchRunner` (`src/routing/search/runner.rs`)
- **Prerequisites**: `V4-S01.P087.T02`, `V4-S01.P087.T03`.
- **Target Files / Crates**: `src/routing/search/runner.rs`, `src/routing/placement/mod.rs`.
- **API / Invariant Contract**: In `MultiCandidateSearchRunner::run_with_descriptors`: precompute shared `TopologyDistances` & `InteractionGraph` once (instead of recomputing per candidate when possible); when `!has_cumulative_budget_caps && descriptors.len() >= 2 && ops >= threshold` (`parallel_threads != Some(1)`), execute independent `(route_circuit, validate_candidate)` pairs in parallel via Rayon `par_iter()` preserving descriptor index order (`candidates[0..k]` strictly in descriptor order). Fall back automatically to sequential loop whenever `max_total_swaps`, `max_total_iterations`, or `timeout_ms` requires strict inter-candidate cumulative budget early abort.
- **Tier 1 Command**: `cargo test --offline --test routing multi_seed`
- **Rollback / Fallback**: Run sequentially if `timeout_ms` / `max_total_swaps` is set or thread count is 1.
- **Verifiable Checks**:
  - `V4-S01.P087.T04.C01`: Output `MultiCandidateExecutionReport::candidates` order matches `descriptors` order deterministically.
  - `V4-S01.P087.T04.C02`: `Candidate 1` duplicate-weighted check (`Identity` -> `Random`) remains deterministic across `--threads 1` and `--threads 4`.
  - `V4-S01.P087.T04.C03`: Budgeted runs (`max_total_swaps.is_some()` / `timeout_ms.is_some()`) honor strict sequential cumulative budget caps.
  - `V4-S01.P087.T04.C04`: `B=4` speedup verified on `27q` and `6q` dense circuits via `benches/v4_s01_micro.rs`.

### `V4-S01.P087.T05` — Determinism Property & Byte-Identity Test Suite (`--threads 1` vs. `--threads N`)
- **Prerequisites**: `V4-S01.P087.T02`, `V4-S01.P087.T04`.
- **Target Files / Crates**: `tests/routing.rs`, `tests/routing/parallel_determinism.rs`.
- **API / Invariant Contract**: Assert bit-for-bit identical OpenQASM 3 output, `initial_layout`, `final_layout`, and `global_phase` between `parallel_threads = Some(1)`, `Some(2)`, `Some(4)`, and `Some(8)` across all `B=1` / `B=4` fixtures and `heavy_hex_27`/`65`/`127`.
- **Tier 1 Command**: `cargo test --offline --test routing parallel_determinism`
- **Rollback / Fallback**: Pinpoint any non-deterministic `HashMap` iteration order or floating-point reduction and replace with index-ordered `Vec` reduction.
- **Verifiable Checks**:
  - `V4-S01.P087.T05.C01`: Identical QASM SHA-256 across thread counts `1, 2, 4, 8` on 10+ multi-qubit fixtures.
  - `V4-S01.P087.T05.C02`: Identical `initial_layout` and `final_layout` vectors on `heavy_hex_27`/`65`/`127`.
  - `V4-S01.P087.T05.C03`: Layout-aware `Statevector` equivalence `< 1e-12` holds on all `<= 16q` parallel runs.
  - `V4-S01.P087.T05.C04`: `cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init` passes.

### `V4-S01.P087.T06` — Measure Threshold Crossover & Verify Zero Phase 70 Regression
- **Prerequisites**: `V4-S01.P087.T05`.
- **Target Files / Crates**: `benches/v4_s01_micro.rs`, `src/routing/placement/weighted.rs`, `src/routing/search/runner.rs` (threshold tune if needed).
- **API / Invariant Contract**: Verify Phase 70 (`2q`–`6q`) single-candidate latency does not regress vs. `v0.5.1` (`<= 2.7 ms` median) while `heavy_hex_127` and `B=4` multi-candidate runs accelerate materially.
- **Tier 1 Command**: `cargo bench --bench v4_s01_micro -- --test && cargo test --offline --test routing`
- **Rollback / Fallback**: Raise `parallel_qubit_threshold` / op threshold until small-circuit slowdown is strictly `0%`.
- **Verifiable Checks**:
  - `V4-S01.P087.T06.C01`: `heavy_hex_127` pure-Rust routing time improves over `v0.5.1` baseline.
  - `V4-S01.P087.T06.C02`: `4q`–`6q` single-candidate runs incur zero thread-pool overhead.
  - `V4-S01.P087.T06.C03`: All existing routing tests pass (`0` failures).
  - `V4-S01.P087.T06.C04`: `cargo fmt --check` passes.

---

## Phase 88 — Deterministic `VF2Layout` & `VF2PostLayout` Subgraph Isomorphism Placement (`V4-S01.P088`)

### `V4-S01.P088.T01` — Pure-Rust Bounded VF2 Subgraph Isomorphism Core (`src/routing/placement/vf2.rs`)
- **Prerequisites**: Phase 87, `src/routing/placement/{interaction_graph.rs,distance.rs}`.
- **Target Files / Crates**: `src/routing/placement/vf2.rs`, `src/routing/placement/mod.rs`.
- **API / Invariant Contract**: Implement `Vf2SolverConfig { max_calls: usize, undirected: bool }` (default `max_calls = 50_000`) and `find_vf2_layout(interactions: &InteractionGraph, distances: &TopologyDistances, directed_edges: Option<&[bool]>, config: &Vf2SolverConfig) -> Vf2Outcome`. Enforce deterministic vertex ordering (highest logical degree descending, lowest `QubitId` tie-break) and candidate physical order (lowest degree/ID), returning `Found(Layout)`, `NotEmbeddable`, or `CallLimitReached`.
- **Tier 1 Command**: `cargo test --offline --test routing vf2`
- **Rollback / Fallback**: On `CallLimitReached` or `NotEmbeddable`, fall back seamlessly to `WeightedPlacer`.
- **Verifiable Checks**:
  - `V4-S01.P088.T01.C01`: Finds exact 0-SWAP embedding for lines, rings, grids, stars, and binary trees inside `heavy_hex_27`/`127`.
  - `V4-S01.P088.T01.C02`: Aborts cleanly in `< 5 ms` when `max_calls` hits on unembeddable dense cliques (no exponential hang).
  - `V4-S01.P088.T01.C03`: Respects strictly directed edges when `directed_edges` is supplied vs. undirected when `None`.
  - `V4-S01.P088.T01.C04`: Deterministic across repeated calls (identical `Hash`-free ordering).

### `V4-S01.P088.T02` — Integrate `PlacementStrategy::Vf2` & Pre-SABRE Exact Embedding Fast Path
- **Prerequisites**: `V4-S01.P088.T01`.
- **Target Files / Crates**: `src/routing/placement/{strategy.rs,mod.rs}`, `src/routing/sabre/bidirectional.rs`, `src/compiler/config.rs`, `src/cli/compile.rs`.
- **API / Invariant Contract**: Add `PlacementStrategy::Vf2 { call_limit: usize }` (and optional CLI `--placement vf2|weighted|auto`). When `auto` (or `Vf2`) finds an exact undirected 0-SWAP embedding: bypass SABRE SWAP search on trivial 0-SWAP layouts (or validate all 2Q edges already adjacent with 0 SWAPs inserted), letting Stage 4 direction correction handle directed CX if needed.
- **Tier 1 Command**: `cargo test --offline --test routing vf2 && cargo test --offline --test compiler`
- **Rollback / Fallback**: Keep `PlacementStrategy::Weighted` unchanged if VF2 returns `NotEmbeddable`/`CallLimitReached`.
- **Verifiable Checks**:
  - `V4-S01.P088.T02.C01`: GHZ / linear-NN / ring-NN circuits on `linear`, `ring`, `grid`, and `heavy_hex_*` route with `router_swaps_inserted == 0`.
  - `V4-S01.P088.T02.C02`: `1Q`-only circuits (`0` 2Q edges) assign deterministic injective mapping cleanly without spurious SWAPs.
  - `V4-S01.P088.T02.C03`: `TargetLegalityValidator` and `LayoutEquivalenceChecker` (`< 1e-12`, ADR-0001 ancillas) pass on all VF2 outputs.
  - `V4-S01.P088.T02.C04`: Sparse target occupancy (`m < n`) leaves unused physical qubits in `|0>` (`initial_layout` + `final_layout` aligned).

### `V4-S01.P088.T03` — Implement `VF2PostLayout` Subgraph Remapping (`src/routing/placement/vf2_post.rs`)
- **Prerequisites**: `V4-S01.P088.T02`.
- **Target Files / Crates**: `src/routing/placement/vf2_post.rs`, `src/routing/placement/mod.rs`.
- **API / Invariant Contract**: Given a post-routing physical circuit (or routed event stream) using active physical subset $P_{\text{used}}$, build its post-routing physical 2Q interaction graph and search bounded VF2 for an alternate isomorphic physical qubit subset $P'_{\text{used}}$ on `Target` with strictly better objective score (default: minimum total physical degree / ties deterministic lowest index; prepares direct hook for Stage `V4-S03` calibration error scoring).
- **Tier 1 Command**: `cargo test --offline --test routing vf2`
- **Rollback / Fallback**: Keep original physical mapping if no strictly better isomorphic embedding exists within `call_limit`.
- **Verifiable Checks**:
  - `V4-S01.P088.T03.C01`: Every post-routing 2Q gate edge `(u', v')` under the new embedding is checked against `Target` legality (including directionality).
  - `V4-S01.P088.T03.C02`: Remaps `Measure`, `Reset`, `Barrier`, and 1Q/2Q gate operands uniformly without missing any operation.
  - `V4-S01.P088.T03.C03`: Updates **both** `CircuitLayout::initial` and `CircuitLayout::final_layout` consistently so `LayoutEquivalenceChecker` remains valid.
  - `V4-S01.P088.T03.C04`: Passes `LayoutEquivalenceChecker` (`< 1e-12`) + ADR-0001 clean ancillas when `n_phys > n_used`.

### `V4-S01.P088.T04` — Wire `VF2PostLayout` Into `CompilerPipeline` & Guard Classic Pitfalls
- **Prerequisites**: `V4-S01.P088.T03`.
- **Target Files / Crates**: `src/compiler/{config.rs,pipeline.rs}`, `src/cli/compile.rs`, `tests/routing/vf2_layout.rs`.
- **API / Invariant Contract**: Add `enable_vf2_post_layout: bool` (`default: false` or auto when `opt_level >= 2 && m < n`) in `CompilerConfig`; run after Stage 4.5 and strictly before Stage 5 `TargetLegalityValidator`. Emit `PassDiagnosticReport` (`pass_id: "vf2_post_layout"`) conforming to `qcc.pass_diagnostic v1.0.0`.
- **Tier 1 Command**: `cargo test --offline --test routing vf2_layout`
- **Rollback / Fallback**: Gate `enable_vf2_post_layout` off if `m == n` and target has uniform zero calibration (already no spare qubits / identical island).
- **Verifiable Checks**:
  - `V4-S01.P088.T04.C01`: Directed asymmetric edge case (`cx(0,1)` legal, `cx(1,0)` illegal) never produces an illegal reversed edge in `VF2PostLayout`.
  - `V4-S01.P088.T04.C02`: Empty / 1Q-only circuits skip `VF2PostLayout` or remap safely preserving `global_phase`.
  - `V4-S01.P088.T04.C03`: `qcc.pass_diagnostic` schema reports `Ran` / `Skipped` accurately.
  - `V4-S01.P088.T04.C04`: `cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init` passes.

### `V4-S01.P088.T05` — Verify VF2 Determinism & Ancilla Isolation on Partially Occupied Heavy-Hex
- **Prerequisites**: `V4-S01.P088.T04`.
- **Target Files / Crates**: `tests/routing/vf2_layout.rs`.
- **API / Invariant Contract**: Test `4q`–`12q` embeddable circuits onto `heavy_hex_27` and `grid:4x4` under both `PlacementStrategy::Vf2` and `VF2PostLayout`, asserting exact `Statevector` equivalence (`< 1e-12`), zero ancilla population, and 0 SWAPs on embeddable graphs.
- **Tier 1 Command**: `cargo test --offline --test routing vf2_layout`
- **Rollback / Fallback**: Tighten VF2 node/edge compatibility predicate if any ancilla or directed-edge mismatch arises.
- **Verifiable Checks**:
  - `V4-S01.P088.T05.C01`: `12q` ring & `9q` grid embed with `0` SWAPs on `grid:4x4` and `heavy_hex_27`.
  - `V4-S01.P088.T05.C02`: `10q` GHZ on `16q` grid passes `LayoutEquivalenceChecker` (`< 1e-12`).
  - `V4-S01.P088.T05.C03`: Unused physical qubits stay strictly in `|0>` (`max_ancilla_leakage == 0.0`).
  - `V4-S01.P088.T05.C04`: Repeated runs yield byte-identical OpenQASM 3 output.

### `V4-S01.P088.T06` — Measure `VF2Layout` Runtime Budget vs. Phase 70 / Corpus Baseline
- **Prerequisites**: `V4-S01.P088.T05`.
- **Target Files / Crates**: `benches/v4_s01_micro.rs`, `tests/routing/vf2_layout.rs`.
- **API / Invariant Contract**: Confirm `VF2Layout` (`call_limit = 50_000`) adds `< 0.5 ms` worst-case overhead on non-embeddable dense `6q`–`127q` circuits while cutting `c0034` / `c0066` / `c0074` embeddable cases cleanly.
- **Tier 1 Command**: `cargo test --offline --test routing vf2_layout && cargo bench --bench v4_s01_micro -- --test`
- **Rollback / Fallback**: Reduce default `call_limit` to `10_000` for `n > 32` if unembeddable dense checks exceed `1 ms`.
- **Verifiable Checks**:
  - `V4-S01.P088.T06.C01`: Non-embeddable `127q` random graph hits `call_limit` / pruning in `< 2 ms`.
  - `V4-S01.P088.T06.C02`: Zero CX regressions across all 18 Phase 70 workloads (`<= 293` at `B=1`).
  - `V4-S01.P088.T06.C03`: Stage 5 `TargetLegalityValidator` passes on 100% of test fixtures.
  - `V4-S01.P088.T06.C04`: `cargo fmt --check` passes.

---

## Phase 89 — Post-Routing Resynthesis-Aware Candidate Scoring (`--score-after-kak`) (`V4-S01.P089`)

### `V4-S01.P089.T01` — Add `score_after_kak` Configuration & Top-K Filtering Option
- **Prerequisites**: Phase 87, Phase 88, `src/routing/search/{config.rs,objective.rs}`.
- **Target Files / Crates**: `src/routing/search/config.rs`, `src/compiler/config.rs`, `src/cli/compile.rs`.
- **API / Invariant Contract**: Add `score_after_kak: bool` (`default: false` initially, pending T06 gate) and `score_after_kak_top_k: usize` (`default: 4`) to `MultiCandidateRoutingConfig` & `CompilerConfig`, plus `--score-after-kak` / `--no-score-after-kak` CLI flags. Reject `score_after_kak_top_k == 0` fail-closed.
- **Tier 1 Command**: `cargo test --offline --test routing multi_seed && cargo test --offline --test cli`
- **Rollback / Fallback**: Keep `score_after_kak: false` as default if post-KAK scoring increases compile time beyond budget without improving CX.
- **Verifiable Checks**:
  - `V4-S01.P089.T01.C01`: `MultiCandidateRoutingConfig` validation rejects `top_k == 0`.
  - `V4-S01.P089.T01.C02`: CLI parses `--score-after-kak` and `--no-score-after-kak` accurately.
  - `V4-S01.P089.T01.C03`: Setting `score_after_kak = false` preserves byte-identical `v0.5.1` candidate ranking.
  - `V4-S01.P089.T01.C04`: `cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init` passes.

### `V4-S01.P089.T02` — Execute Batched Stage 4 Lowering + KAK Consolidation on Top-K Candidates
- **Prerequisites**: `V4-S01.P089.T01`, `src/routing/search/runner.rs`, `src/optimizer/passes/kak_resynthesis.rs`.
- **Target Files / Crates**: `src/routing/search/runner.rs`, `src/routing/search/candidate.rs`.
- **API / Invariant Contract**: When `score_after_kak` is true in `MultiCandidateSearchRunner`: pre-rank succeeded legal candidates by raw topological cost, select the top `min(top_k, valid.len())` (always including deterministic Baseline Candidate `0`), run Stage 4 direction/basis lowering + `KakResynthesisPass` + compact native-1Q fusion on an isolated copy of each top-$K$ candidate (in parallel when `parallel` enabled and `K >= 2`), and store post-KAK metrics `(post_kak_2q_count, post_kak_depth, post_kak_total_gates)` cleanly without mutating un-selected candidates.
- **Tier 1 Command**: `cargo test --offline --test compiler post_kak_scoring`
- **Rollback / Fallback**: Run pre-KAK topological ranking directly if `KakResynthesisPass` encounters any candidate error.
- **Verifiable Checks**:
  - `V4-S01.P089.T02.C01`: Only top-$K$ candidates incur KAK evaluation cost (keeping `B=16` latency bounded).
  - `V4-S01.P089.T02.C02`: Baseline Candidate `0` is always evaluated so deterministic fallback remains intact.
  - `V4-S01.P089.T02.C03`: Global phase accumulated by Stage 4 + Stage 4.5 per candidate is preserved identically.
  - `V4-S01.P089.T02.C04`: Parallel vs. single-thread candidate post-KAK metrics match identically.

### `V4-S01.P089.T03` — Update `RankingEngine` Comparator for Post-KAK Metrics
- **Prerequisites**: `V4-S01.P089.T02`, `src/routing/search/ranking.rs`.
- **Target Files / Crates**: `src/routing/search/ranking.rs`, `src/routing/search/evaluator.rs`.
- **API / Invariant Contract**: When post-KAK metrics are populated on `CandidateEvaluationRecord`, rank strictly lexicographically by `(is_eligible_for_target desc, post_kak_2q_count asc, post_kak_depth asc, post_kak_total_gates asc, raw_swaps asc, candidate_index asc)`. Preserve exact global phase and provenance of the winning post-KAK candidate in `CompilerPipeline`.
- **Tier 1 Command**: `cargo test --offline --test routing ranking`
- **Rollback / Fallback**: Compare raw pre-KAK metrics whenever `score_after_kak` is disabled.
- **Verifiable Checks**:
  - `V4-S01.P089.T03.C01`: Candidate with more pre-KAK SWAPs (`+1 SWAP`) that cancels cleanly to fewer post-KAK CX gates (`-2 CX`) beats a `-0 SWAP` candidate that does not cancel.
  - `V4-S01.P089.T03.C02`: Exact ties always resolve strictly to lower `candidate_index`.
  - `V4-S01.P089.T03.C03`: Hard constraint failure (`TargetLegalityValidator` / `<=16q` `LayoutEquivalenceChecker`) still disqualifies candidate regardless of CX count.
  - `V4-S01.P089.T03.C04`: Avoids double-running Stage 4 / Stage 4.5 in `CompilerPipeline` when the winning candidate already holds consolidated post-KAK circuit + updated global phase!

### `V4-S01.P089.T04` — Integration Tests (`tests/compiler/post_kak_scoring.rs`)
- **Prerequisites**: `V4-S01.P089.T03`.
- **Target Files / Crates**: `tests/compiler.rs`, `tests/compiler/post_kak_scoring.rs`.
- **API / Invariant Contract**: Verify end-to-end `CompilerPipeline` with `B=4` + `score_after_kak = true` on `c0037`, `c0069`, `c0077`, `qft4`, and a synthetic SWAP+CX cancellation trap circuit; assert `< 1e-12` statevector equivalence, ADR-0001 clean ancillas, and `TargetLegalityValidator` pass.
- **Tier 1 Command**: `cargo test --offline --test compiler post_kak_scoring`
- **Rollback / Fallback**: Isolate KAK re-run guard in `CompilerPipeline` if global phase double-addition occurs.
- **Verifiable Checks**:
  - `V4-S01.P089.T04.C01`: Synthetic cancellation-trap circuit improves post-KAK CX over raw SWAP-first ranking.
  - `V4-S01.P089.T04.C02`: `0` statevector equivalence or global-phase errors (`max_diff < 1e-12`) across all tested fixtures.
  - `V4-S01.P089.T04.C03`: ADR-0001 clean ancillas verified on partially occupied targets.
  - `V4-S01.P089.T04.C04`: `cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init` passes.

### `V4-S01.P089.T05` — Expose `score_after_kak` in `crates/qcc-python/`
- **Prerequisites**: `V4-S01.P089.T04`.
- **Target Files / Crates**: `crates/qcc-python/src/lib.rs`, `crates/qcc-python/python/qcc_py/qiskit_plugin.py`, `crates/qcc-python/tests/test_qiskit_plugin.py`.
- **API / Invariant Contract**: Add optional `score_after_kak: bool = False` keyword parameter to `compile_circuit`, `compile_qasm`, `QccTranspilePass`, and `compile_with_qcc`, preserving full backward compatibility with all existing positional/keyword calls.
- **Tier 1 Command**: `maturin develop --release --manifest-path crates/qcc-python/Cargo.toml && pytest crates/qcc-python/tests/test_qiskit_plugin.py -k "score_after_kak"`
- **Rollback / Fallback**: Keep Python default `False` until T06 adoption evidence confirms benefit vs. overhead.
- **Verifiable Checks**:
  - `V4-S01.P089.T05.C01`: Existing callers omitting `score_after_kak` work identically without signature breakage.
  - `V4-S01.P089.T05.C02`: Passing `score_after_kak=True, routing_candidates=4` passes Qiskit `Statevector` equivalence `< 1e-12`.
  - `V4-S01.P089.T05.C03`: `crates/qcc-python` clippy check passes cleanly.
  - `V4-S01.P089.T05.C04`: `cargo fmt --manifest-path crates/qcc-python/Cargo.toml --check` passes.

### `V4-S01.P089.T06` — Evidence-Gated Benchmark on Phase 70 (`B=4`) & Heavy-Hex (`27q`–`127q`)
- **Prerequisites**: `V4-S01.P089.T05`.
- **Target Files / Crates**: `src/routing/search/config.rs` (promote default only if criteria met), `docs/benchmarks/v4_s01_baseline.md`.
- **API / Invariant Contract**: Measure `B=4` Phase 70 (`278` CX baseline) and Heavy-Hex `27q` (`B=4`) with `score_after_kak = false` vs. `true`; promote to default `true` ONLY when `routing_candidates > 1` achieves `<= 278` CX with zero regressions and `<= 1.35x` `B=4` wall-clock time; otherwise keep opt-in `--score-after-kak`.
- **Tier 1 Command**: `cargo test --offline --test compiler post_kak_scoring && cargo test --offline --test routing`
- **Rollback / Fallback**: Keep `score_after_kak: false` opt-in while preserving `--score-after-kak` cleanly.
- **Verifiable Checks**:
  - `V4-S01.P089.T06.C01`: Exact Phase 70 `B=4` CX, depth, and ms recorded with `score_after_kak` OFF vs ON.
  - `V4-S01.P089.T06.C02`: Zero CX regressions across all 18 workloads.
  - `V4-S01.P089.T06.C03`: Default choice matches recorded evidence in `docs/benchmarks/v4_s01_baseline.md`.
  - `V4-S01.P089.T06.C04`: `fmt` and `clippy` clean across root and `crates/qcc-python`.

---

## Phase 90 — Zero-Copy Batched PyO3 FFI & GIL-Released Execution (`V4-S01.P090`)

### `V4-S01.P090.T01` — Design Flat-Buffer Batch Protocol (`crates/qcc-python/src/ffi_buffer.rs`)
- **Prerequisites**: Phases 87–89, audited `crates/qcc-python/src/lib.rs`.
- **Target Files / Crates**: `crates/qcc-python/src/ffi_buffer.rs`, `crates/qcc-python/src/lib.rs`.
- **API / Invariant Contract**: Define numeric opcode table (`u16`: `0=id, 1=x, ..., 10=sx, 11=sxdg, 12=rx, 13=ry, 14=rz, ..., 20=cx, 21=cz, 22=swap, 30=measure, 31=reset, 32=barrier`) and flat contiguous buffers: `(op_codes: &[u16], q_flat: &[u32], q_offsets: &[u32], params: &[f64], p_offsets: &[u32])` on input AND flat returned arrays (`out_op_codes`, `out_q_flat`, `out_q_offsets`, `out_params`, `out_p_offsets`) on `CompiledCircuitResult` (retaining `physical_ops` lazy property getter for backward compatibility!).
- **Tier 1 Command**: `cargo clippy --manifest-path crates/qcc-python/Cargo.toml --offline --all-targets -- -D warnings`
- **Rollback / Fallback**: Existing `compile_circuit` tuple path remains callable alongside `compile_circuit_batched`.
- **Verifiable Checks**:
  - `V4-S01.P090.T01.C01`: Invalid opcode or out-of-bounds offset/length returns `PyValueError` fail-closed (no out-of-bounds indexing).
  - `V4-S01.P090.T01.C02`: Barrier/measure/reset chronological order preserved identically via opcode stream.
  - `V4-S01.P090.T01.C03`: Existing `CompiledCircuitResult.physical_ops` getter still returns exact `(name, qubits, params)` tuples.
  - `V4-S01.P090.T01.C04`: `cargo fmt --manifest-path crates/qcc-python/Cargo.toml --check` passes.

### `V4-S01.P090.T02` — Release Python GIL During Pure-Rust Compilation (`py.detach`)
- **Prerequisites**: `V4-S01.P090.T01`.
- **Target Files / Crates**: `crates/qcc-python/src/lib.rs`, `crates/qcc-python/src/ffi_buffer.rs`.
- **API / Invariant Contract**: Extract Rust-owned buffers from `Python<'py>` inputs while holding GIL, then invoke `CompilerPipeline::compile` & `extract_compiled_result` inside `py.detach(|| ...)` (PyO3 0.29 GIL-release API; verify exact method name in `pyo3 0.29.0` — `py.allow_threads` or `py.detach`) so Python threads and Rayon worker pools run lock-free in parallel without deadlocking the GIL.
- **Tier 1 Command**: `CARGO_NET_OFFLINE=true VIRTUAL_ENV="$(pwd)/.venv" /home/ronanki_jitendra/.local/bin/maturin develop --release --manifest-path crates/qcc-python/Cargo.toml`
- **Rollback / Fallback**: Scope GIL release strictly to `compile_circuit_batched` / `compile_circuit` after all Python objects are converted to plain Rust `Vec`s.
- **Verifiable Checks**:
  - `V4-S01.P090.T02.C01`: Zero `Py<PyAny>` references held across the detached closure (Rust borrow/Send safety).
  - `V4-S01.P090.T02.C02`: Concurrent Python `ThreadPoolExecutor` compiling 4 circuits simultaneously completes with zero GIL deadlocks.
  - `V4-S01.P090.T02.C03`: `compile_qasm` also releases the GIL during Rust compilation.
  - `V4-S01.P090.T02.C04`: Clippy clean with zero deprecation warnings on `pyo3 0.29.0`.

### `V4-S01.P090.T03` — Fast-Path `QccTranspilePass` Extraction & Qiskit Singleton Reconstruction
- **Prerequisites**: `V4-S01.P090.T02`.
- **Target Files / Crates**: `crates/qcc-python/python/qcc_py/qiskit_plugin.py`.
- **API / Invariant Contract**: Replace per-op `(name, q_list, p_list)` creation in `_dag_to_qcc_ops` with direct flat `list`/`array`/`bytearray` population targeting `compile_circuit_batched`, and replace per-op `_instantiate_qiskit_op` in `_qcc_result_to_dag` with module-level cached zero-param Qiskit gate singletons (`_SX_GATE = SXGate()`, `_CX_GATE = CXGate()`, `_CZ_GATE = CZGate()`, etc. shared via `_SINGLETON_GATES`) + tight loop over flat output buffers. Ensure Qiskit `DAGCircuit` never shares mutable gate instances improperly when `params` exist (`RZGate` remains fresh with float angle).
- **Tier 1 Command**: `pytest crates/qcc-python/tests/test_qiskit_plugin.py -v`
- **Rollback / Fallback**: Toggle `_instantiate_qiskit_op` if any downstream Qiskit pass mutates singleton gate metadata.
- **Verifiable Checks**:
  - `V4-S01.P090.T03.C01`: All 18 Phase 70 workloads pass Qiskit `Statevector` equivalence (`< 1e-12`).
  - `V4-S01.P090.T03.C02`: Zero regression on `Measure`, `Reset`, `Barrier`, `global_phase`, and `layout`/`final_layout`.
  - `V4-S01.P090.T03.C03`: Fail-closed `TranspilerError` still triggers on `ControlFlowOp`, classical conditions, unknown gates, and unbound `ParameterExpression`.
  - `V4-S01.P090.T03.C04`: Works identically in both standalone `compile_with_qcc` and `transpile(..., routing_method="qcc")`.

### `V4-S01.P090.T04` — Multi-Thread GIL Release & Buffer Round-Trip Tests (`test_qiskit_plugin.py`)
- **Prerequisites**: `V4-S01.P090.T03`.
- **Target Files / Crates**: `crates/qcc-python/tests/test_qiskit_plugin.py`.
- **API / Invariant Contract**: Add tests covering: `(1)` `compile_circuit_batched` equivalence vs `compile_circuit`, `(2)` 4-worker `concurrent.futures.ThreadPoolExecutor` compiling `27q` Heavy-Hex circuits concurrently in Python proving GIL release + speedup + bit-identical outputs, and `(3)` malformed flat-buffer bounds rejection (`PyValueError`).
- **Tier 1 Command**: `pytest crates/qcc-python/tests/test_qiskit_plugin.py -v`
- **Rollback / Fallback**: Fix any buffer offset boundary error discovered under concurrent stress.
- **Verifiable Checks**:
  - `V4-S01.P090.T04.C01`: Multi-threaded `ThreadPoolExecutor` test passes cleanly in `< 5 s`.
  - `V4-S01.P090.T04.C02`: Truncated `q_offsets` / mismatched `p_offsets` raise `ValueError` cleanly (no Rust panic across FFI!).
  - `V4-S01.P090.T04.C03`: Both `physical_ops` legacy accessor and flat arrays agree 100% on barriers & measurements.
  - `V4-S01.P090.T04.C04`: `heavy_hex_27` and `heavy_hex_65` plugin tests remain green.

### `V4-S01.P090.T05` — Measure Python↔Rust Marshaling Overhead Reduction on `heavy_hex_127`
- **Prerequisites**: `V4-S01.P090.T04`.
- **Target Files / Crates**: `crates/qcc-python/` (tune inner loops if > 40 ms gap remains), `docs/benchmarks/v4_s01_baseline.md`.
- **API / Invariant Contract**: Measure `(total_python_ms - compile_time_ms)` on `heavy_hex_127` (`~20,004` CX, `~50,000+` ops) comparing `v0.5.1` (`99.4 ms` FFI/DAG delta) vs. Phase 90; target `>= 60%` reduction in Rust FFI marshaling overhead (`total_py - rust < 50 ms` or verify where remaining Qiskit `apply_operation_back` time sits).
- **Tier 1 Command**: `pytest crates/qcc-python/tests/test_qiskit_plugin.py -v`
- **Rollback / Fallback**: If Qiskit Python `DAGCircuit.apply_operation_back` itself dominates post-FFI time, measure & report the split between PyO3 FFI ms vs. Qiskit Python `DAGCircuit` ms honestly.
- **Verifiable Checks**:
  - `V4-S01.P090.T05.C01`: PyO3 boundary marshaling drops measurably below `v0.5.1`.
  - `V4-S01.P090.T05.C02`: `heavy_hex_127` end-to-end `compile_with_qcc` stays well below `700 ms` total wall clock.
  - `V4-S01.P090.T05.C03`: `Phase 70` `18` workloads median `total_py_ms` improves or matches `v0.5.1` (`<= 3.25 ms`).
  - `V4-S01.P090.T05.C04`: Root `qcc` crate retains zero Python/PyO3 dependencies (`cargo tree -e normal`).

### `V4-S01.P090.T06` — Audit ABI Backwards Compatibility & Clippy Hygiene
- **Prerequisites**: `V4-S01.P090.T05`.
- **Target Files / Crates**: `crates/qcc-python/{src/lib.rs,python/qcc_py/__init__.py}`.
- **API / Invariant Contract**: Confirm all exported Python symbols (`compile_circuit`, `compile_qasm`, `CompiledCircuitResult`, `QccTranspilePass`, `compile_with_qcc`, `QccRoutingStagePlugin`, plus new `compile_circuit_batched`) have accurate docstrings, type annotations, and clean clippy passes on both root and `crates/qcc-python`.
- **Tier 1 Command**: `cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init && cargo clippy --manifest-path crates/qcc-python/Cargo.toml --offline --all-targets -- -D warnings -W clippy::needless-late-init`
- **Rollback / Fallback**: Fix any missing re-exports in `qcc_py/__init__.py`.
- **Verifiable Checks**:
  - `V4-S01.P090.T06.C01`: All `__all__` exports importable without errors.
  - `V4-S01.P090.T06.C02`: Both `cargo fmt --check` commands pass.
  - `V4-S01.P090.T06.C03`: Both `cargo clippy` commands pass with zero warnings.
  - `V4-S01.P090.T06.C04`: `qcc_py` tests pass 100%.

---

## Phase 91 — Stage `V4-S01` Integration, Uncontended Benchmarks & `v0.6.0` Release Gate (`V4-S01.P091`)

### `V4-S01.P091.T01` — Bump Versions to `0.6.0` & Sync Lockfiles
- **Prerequisites**: Phases 86–90 complete.
- **Target Files / Crates**: `Cargo.toml`, `Cargo.lock`, `crates/qcc-python/{Cargo.toml,Cargo.lock,pyproject.toml}`.
- **API / Invariant Contract**: Update crate/package version `0.5.1` → `0.6.0` uniformly across root `qcc` and `crates/qcc-python`; rebuild release CLI (`./target/release/qcc --version` → `qcc 0.6.0`) and release wheel (`qcc-py 0.6.0`).
- **Tier 1 Command**: `cargo build --release --offline && ./target/release/qcc --version`
- **Rollback / Fallback**: Keep lockfiles synchronized offline (`CARGO_NET_OFFLINE=true`).
- **Verifiable Checks**:
  - `V4-S01.P091.T01.C01`: `./target/release/qcc --version` prints `qcc 0.6.0`.
  - `V4-S01.P091.T01.C02`: `importlib.metadata.version("qcc-py")` returns `"0.6.0"`.
  - `V4-S01.P091.T01.C03`: Root `Cargo.toml` runtime deps exclude Python/PyO3.
  - `V4-S01.P091.T01.C04`: Both lockfiles updated cleanly with zero stale `0.5.1` self-refs.

### `V4-S01.P091.T02` — Uncontended Phase 70 & Heavy-Hex `v0.6.0` Benchmarks
- **Prerequisites**: `V4-S01.P091.T01`.
- **Target Files / Crates**: `target/v4_s01_benchmark/` (untracked script & JSON).
- **API / Invariant Contract**: Run exact uncontended Phase 70 (`18` workloads × `5` trials, `B=1` & `B=4`) + Heavy-Hex `27q`/`65q`/`127q` (`3` trials) comparing `v0.5.1` vs. `v0.6.0` vs. Qiskit `2.6.2` O2 (`--threads 1` and default multi-thread), confirming `18/18` `< 1e-12` equivalence and `heavy_hex_127 < 600 ms` Rust / `< 700 ms` Python target.
- **Tier 1 Command**: `.venv/bin/python3 target/v4_s01_benchmark/run_inprocess_bench.py`
- **Rollback / Fallback**: If target latency threshold is missed, profile hot stage before tagging `v0.6.0`.
- **Verifiable Checks**:
  - `V4-S01.P091.T02.C01`: Phase 70 `B=1` CX `<= 293`, depth `<= 601`, `18/18` `< 1e-12` equivalence.
  - `V4-S01.P091.T02.C02`: Phase 70 `B=4` ms improves materially via Rayon parallel search + post-KAK scoring.
  - `V4-S01.P091.T02.C03`: `heavy_hex_127` pure Rust `< 600 ms` and full Python `< 700 ms` (`legal = True`).
  - `V4-S01.P091.T02.C04`: Parallel vs `--threads 1` emits bit-identical CX and depth.

### `V4-S01.P091.T03` — Update Documentation & Benchmarks (`README.md`, `progress.md`, Roadmap)
- **Prerequisites**: `V4-S01.P091.T02`.
- **Target Files / Crates**: `README.md`, `docs/project-state/progress.md`, `docs/benchmarks/v4_s01_baseline.md`.
- **API / Invariant Contract**: Record `v0.5.1` → `v0.6.0` tables honestly (including wins, losses, thread-count hardware disclosure, VF2/post-KAK scope, and uncalibrated limits).
- **Tier 1 Command**: `cargo fmt --check`
- **Rollback / Fallback**: N/A (docs update).
- **Verifiable Checks**:
  - `V4-S01.P091.T03.C01`: Every claimed metric in `README.md` matches `target/v4_s01_benchmark/` JSON verbatim.
  - `V4-S01.P091.T03.C02`: `docs/project-state/progress.md` records Phases 86–91 commit hashes and honest caveats.
  - `V4-S01.P091.T03.C03`: Anti-overclaim disclosures remain prominent.
  - `V4-S01.P091.T03.C04`: Links to all modified files resolve properly.

### `V4-S01.P091.T04` — Tier 2 Full Release Gate (`fmt`, `clippy`, `cargo doc`, Full `cargo test`, `pytest`)
- **Prerequisites**: `V4-S01.P091.T03`.
- **Target Files / Crates**: Workspace-wide (verification only).
- **API / Invariant Contract**: Run sequentially: `cargo fmt --check` (both crates), `cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init` (both crates), `RUSTDOCFLAGS="-D warnings" cargo doc --offline --no-deps`, full `PATH="$(pwd)/.venv/bin:$PATH" cargo test --offline`, and `pytest crates/qcc-python/tests/test_qiskit_plugin.py -v`.
- **Tier 1 Command**: *(This IS the Tier 2 Rust + Python gate executed once at stage end.)*
- **Rollback / Fallback**: Fix any warning/failure cleanly and re-run Tier 2 before tagging.
- **Verifiable Checks**:
  - `V4-S01.P091.T04.C01`: Zero formatting/clippy/rustdoc warnings across root and `crates/qcc-python`.
  - `V4-S01.P091.T04.C02`: `100%` of Rust unit/integration tests pass (`0 failed; 0 ignored`).
  - `V4-S01.P091.T04.C03`: `100%` of `crates/qcc-python` pytest tests pass.
  - `V4-S01.P091.T04.C04`: Also verify `--no-default-features` build compiles cleanly (ensuring `parallel` feature remains cleanly removable for WASM).

### `V4-S01.P091.T05` — Tier 2 Independent Verification Oracle Gate (`core` + `campaign`)
- **Prerequisites**: `V4-S01.P091.T04`.
- **Target Files / Crates**: `tools/independent_oracle/` (verification run only; no scratch tracked).
- **API / Invariant Contract**: Run `.venv/bin/python3 tools/independent_oracle/ci_check.py --stage core --artifact-dir target/v4_s01_oracle_core` and `.venv/bin/python3 tools/independent_oracle/ci_check.py --stage campaign --benchmark-trials 2 --artifact-dir target/v4_s01_oracle_campaign` sequentially with zero contention.
- **Tier 1 Command**: `.venv/bin/python3 tools/independent_oracle/ci_check.py --stage core --artifact-dir target/v4_s01_oracle_core`
- **Rollback / Fallback**: Debug and fix any corpus/fault mismatch prior to `v0.6.0` commit.
- **Verifiable Checks**:
  - `V4-S01.P091.T05.C01`: `1,080 / 1,080` deterministic corpus cases pass (`< 1e-12`, ADR-0001 ancillas).
  - `V4-S01.P091.T05.C02`: `40 / 40` injected faults caught.
  - `V4-S01.P091.T05.C03`: `72 / 72` campaign benchmark records pass schema + semantic validation.
  - `V4-S01.P091.T05.C04`: Full Python oracle unittest suite passes (`0` failures).

### `V4-S01.P091.T06` — Local Release Commit, Annotated Tag `v0.6.0` & JIT Unlock for `V4-S02`
- **Prerequisites**: `V4-S01.P091.T05`.
- **Target Files / Crates**: Git repository (`HEAD` + annotated tag `v0.6.0`), `docs/roadmap/v4/S02_tasks.md` (unlocked *after* review, in next stage kickoff).
- **API / Invariant Contract**: Stage clean tracked files (zero `target/` scratch artifacts), commit `release(v0.6.0): ...`, create local annotated tag `v0.6.0`, and stop for explicit push authorization. Do NOT push unrequested.
- **Tier 1 Command**: `git status && git log -n 4 --oneline && git show v0.6.0 --no-patch`
- **Rollback / Fallback**: Do not tag if any Tier 2 gate output is stale or failing.
- **Verifiable Checks**:
  - `V4-S01.P091.T06.C01`: `git status` shows clean working tree.
  - `V4-S01.P091.T06.C02`: Annotated tag `v0.6.0` points to release commit with verified metrics summary.
  - `V4-S01.P091.T06.C03`: `origin/main` remains untouched until user authorizes `git push`.
  - `V4-S01.P091.T06.C04`: Stage `V4-S01` formally closed, unlocking JIT expansion of Stage `V4-S02` (`ADR-0009`).
