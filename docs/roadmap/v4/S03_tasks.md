# Stage `V4-S03` Atomic Backlog (`Phases 98–103` → `v0.7.0`)

> **Status**: **COMPLETED** (`v0.7.0` — `P098` `2453717`, `P099` `3c79261`, `P100` `0985bcf`, `P101` `8b6794f`, `P102` `a77e16b`, `P103` `v0.7.0` release commit). All 6 phases and 36 tasks verified locally.

**Stage Goal**: Upgrade QCC with calibration-aware, noise-informed compilation and scheduled idle-window Dynamical Decoupling (`XX` & `DD-4` / `XY4`) — extending `TargetCalibration` with `MetricValue<T>` provenance and sparse pairwise `zz_crosstalk_hz`, adding `BoxAnnotation` / `DurationSpec` (`Fixed` / `Stretch`) timing boundaries to `QccIR`, building all-pairs log-infidelity Dijkstra routing + analytical `F_est`, integrating `--routing-objective max-fidelity` across `WeightedPlacer`/`VF2PostLayout`/SABRE (`fast.rs` + reference `heuristic.rs` parity), bridging Qiskit `BackendV2.target` calibration in `crates/qcc-python/`, and verifying calibrated `27q–133q` workloads against Qiskit `2.6.2` O2/O3.

**Audited Baseline Paths (`v0.6.5`, Commit `62b0fdb`)**:
- Calibration, metrics & timing: `src/target/calibration.rs` (`Provenance`, `QubitCalibration`, `TupleCalibration`, `TargetCalibration`), `src/target/metrics.rs` (existing `MetricValue<T>` with `Measured`/`Estimated`/`Absent`, `DurationCost`, `ErrorCost`), `src/target/timing.rs` (existing `DurationUnit` with `Cycles`/`dt`), `src/target/cost.rs`, `src/target/model.rs`, `src/target/error.rs`.
- QccIR & validation: `src/ir/{operation.rs,node.rs,graph.rs,circuit.rs,validation.rs,serialize.rs,error.rs,mod.rs}`, `src/quantum/semantics.rs` (`SemanticClass`, `OperationCategory`).
- Optimizer passes (barrier-preserving): `src/optimizer/passes/{identity.rs,cancellation.rs,commutative_cancellation.rs,commutation_reorder.rs,rotation_merge.rs,one_qubit_fusion.rs,kak_resynthesis.rs,logical_swap_elision.rs}`, `src/optimizer/algebra/inverses.rs`, `src/optimizer/pipeline.rs`, `src/optimizer/report.rs`.
- Placement, routing & search: `src/routing/placement/{distance.rs,weighted.rs,vf2_post.rs}`, `src/routing/sabre/{fast.rs,heuristic.rs,bidirectional.rs,scoring.rs}`, `src/routing/search/{config.rs,objective.rs,runner.rs,ranking.rs}`, `src/routing/{greedy.rs,route_state.rs}`.
- Scheduling & backend: `src/scheduler/{asap.rs,alap.rs,schedule.rs,timeline.rs,output.rs,validator.rs,resource_calendar.rs,resource_constraints.rs}`, `src/backend/openqasm/emitter.rs`, `src/simulator/executor.rs`, `src/verification/unitary.rs`.
- CLI & Python FFI: `src/cli/{compile.rs,inspect.rs}`, `crates/qcc-python/src/{lib.rs,ffi_buffer.rs}`, `crates/qcc-python/python/qcc_py/qiskit_plugin.py`.

**Counts**: `6` Phases · `36` Atomic Tasks (`T01–T06` per phase) · `144` Verifiable Checks (`C01–C04` per task).

---

## Phase 98 — `ADR-0010`, Calibration Provenance/Crosstalk & `BoxOp`/Stretch IR Annotations (`V4-S03.P098`)

### `V4-S03.P098.T01` — Author `ADR-0010` Calibration, Fidelity & DD Specification
- **Prerequisites**: Local `v0.6.5` (`62b0fdb`), `docs/decisions/ADR-0001-ancilla-zero-state-policy.md`.
- **Target Files / Crates**: `docs/decisions/ADR-0010-calibration-fidelity-dd.md`.
- **API / Invariant Contract**: Freeze reuse of `target::metrics::MetricValue<T>` (`Measured`/`Estimated`/`Absent`) with freshness provenance, sparse pairwise `zz_crosstalk_hz` keyed by canonical `(min(a,b), max(a,b))`, analytical $F_{\text{est}} = \prod_g (1 - \epsilon_g) \cdot \prod_m (1 - \epsilon_{\text{ro}}(m)) \cdot \prod_q \exp(-t_{\text{idle}}(q)/T_2(q))$ (with explicit disclaimer that it is an analytical proxy, not density-matrix simulation), log-infidelity edge weight $w(u,v) = -3 \ln(1 - \epsilon_{\text{2Q}}(u,v))$, strict `BoxAnnotation`/`DurationSpec` equality, and `DD-4` (`XY4`) frame-phase semantics.
- **Tier 1 Command**: `test -f docs/decisions/ADR-0010-calibration-fidelity-dd.md && grep -q "F_{\\\\text{est}}" docs/decisions/ADR-0010-calibration-fidelity-dd.md`
- **Rollback / Fallback**: Remove `docs/decisions/ADR-0010-calibration-fidelity-dd.md`.
- **Verifiable Checks**:
  - `V4-S03.P098.T01.C01`: Documents reuse of existing `target::metrics::MetricValue<T>` (`Absent`, never coerced to `0.0`).
  - `V4-S03.P098.T01.C02`: Canonical undirected key contract for `zz_crosstalk_hz` specified.
  - `V4-S03.P098.T01.C03`: Analytical `F_est` formula, missing-input `None` propagation, and non-simulation disclaimer frozen.
  - `V4-S03.P098.T01.C04`: Log-infidelity weight `w(u,v) = -3 ln(1 - eps_2Q)` and `DD-4` (`XY4`) frame-phase rules frozen.

### `V4-S03.P098.T02` — Add `MetricValue::is_known` & Optional Provenance Helpers
- **Prerequisites**: `V4-S03.P098.T01`, `src/target/metrics.rs`.
- **Target Files / Crates**: `src/target/metrics.rs`, `src/target/calibration.rs`.
- **API / Invariant Contract**: Extend existing `target::metrics::MetricValue<T>` with `pub const fn is_known(&self) -> bool { !self.is_absent() }` and add backward-compatible `QubitCalibration` / `TupleCalibration` `MetricValue<f64>` provenance-aware accessors (`t1_metric()`, `t2_metric()`, `readout_error_metric()`, `duration_metric()`, `error_metric()`, plus optional `metric_kind: Option<MetricKind>` tags defaulting to `None`) without breaking any existing `Option<f64>` field or JSON format.
- **Tier 1 Command**: `cargo test --offline --test target`
- **Rollback / Fallback**: Revert additive helpers on `metrics.rs` and `calibration.rs`.
- **Verifiable Checks**:
  - `V4-S03.P098.T02.C01`: `is_known()` returns `true` for `Measured`/`Estimated` and `false` for `Absent`.
  - `V4-S03.P098.T02.C02`: Existing `Option<f64>` getters and JSON payloads remain 100% backward-compatible.
  - `V4-S03.P098.T02.C03`: `None` metrics always map to `MetricValue::Absent` (never `0.0`).
  - `V4-S03.P098.T02.C04`: `Measured` vs `Estimated` distinction preserved when `provenance`/`metric_kind` is provided.

### `V4-S03.P098.T03` — Add Sparse Pairwise `zz_crosstalk_hz` & Validation on `TargetCalibration`
- **Prerequisites**: `V4-S03.P098.T02`.
- **Target Files / Crates**: `src/target/calibration.rs`, `src/target/mod.rs`.
- **API / Invariant Contract**: Add `zz_crosstalk_hz: BTreeMap<(PhysicalQubitId, PhysicalQubitId), MetricValue<f64>>` (with custom deterministic serde adapter or `Vec`-serialized sorted pair entries so JSON keys work cleanly!) using canonical `(min(a,b), max(a,b))` keys; add `set_zz_crosstalk`, `zz_crosstalk`, `zz_crosstalk_hz_value`, and validation rejecting self-pairs, out-of-bounds physical qubits, `NaN`/`Inf` crosstalk, negative `T1`/`T2`/`duration`, `T1 == 0.0` / `T2 == 0.0` (Wait: check existing `tests/target.rs` whether `t1 == 0.0` is tested; enforce `<= 0.0` via new validation helper or confirm), and error rates outside `[0.0, 1.0]`. Confirm all uncalibrated presets keep `calibration == None`.
- **Tier 1 Command**: `cargo test --offline --test target_calibration_model`
- **Rollback / Fallback**: Revert `zz_crosstalk_hz` field and serde helpers.
- **Verifiable Checks**:
  - `V4-S03.P098.T03.C01`: Canonical pair ordering `(p_a, p_b)` == `(p_b, p_a)` for reads/writes.
  - `V4-S03.P098.T03.C02`: Deterministic JSON round-trip preserves `Measured`/`Estimated`/`Absent` crosstalk.
  - `V4-S03.P098.T03.C03`: Rejects `NaN`, `Inf`, self-loops, out-of-bounds qubits, `error < 0.0`, `error > 1.0`.
  - `V4-S03.P098.T03.C04`: Uncalibrated `heavy_hex_27/65/127/133/156` report `calibration == None`.

### `V4-S03.P098.T04` — Add `IrDurationUnit`, `DurationSpec` & `BoxAnnotation` to `QccIR`
- **Prerequisites**: `V4-S03.P098.T01`, `src/ir/mod.rs`.
- **Target Files / Crates**: `src/ir/annotation.rs`, `src/ir/mod.rs`, `src/lib.rs`, `src/ir/error.rs`.
- **API / Invariant Contract**: Define `IrDurationUnit` (`Ns`, `Dt`), `DurationSpec` (`Fixed { value: f64, unit: IrDurationUnit }`, `Stretch { id: String, weight: f64 }`), and `BoxAnnotation { label: String, duration: Option<DurationSpec>, attributes: BTreeMap<String, String> }` with strict `PartialEq` comparing `label`, `duration` (numeric value AND unit, or `Stretch` `id` + `weight`), and every `attributes` entry (avoiding Qiskit 2.1 `BoxOp` equality bug). Validate finite positive fixed durations (`> 0.0`) and positive finite stretch weights (`> 0.0`, non-empty `id`). Name `IrDurationUnit` to avoid collision with `target::timing::DurationUnit` at crate root.
- **Tier 1 Command**: `cargo test --offline --test ir`
- **Rollback / Fallback**: Remove `src/ir/annotation.rs` and re-exports.
- **Verifiable Checks**:
  - `V4-S03.P098.T04.C01`: `Fixed(100.0, Ns) != Fixed(100.0, Dt)` and `Fixed != Stretch`.
  - `V4-S03.P098.T04.C02`: Differing `label` or `attributes` entries compare unequal.
  - `V4-S03.P098.T04.C03`: Rejects `NaN`, `Inf`, `<= 0.0` fixed duration, or empty stretch `id`.
  - `V4-S03.P098.T04.C04`: Deterministic `serde_json` round-trip preserves every field exactly.

### `V4-S03.P098.T05` — Add `Operation::BoxBoundary` & Propagate Opaque Barrier Semantics
- **Prerequisites**: `V4-S03.P098.T04`.
- **Target Files / Crates**: `src/ir/operation.rs`, `src/ir/validation.rs`, `src/ir/graph.rs`, `src/quantum/semantics.rs`, `src/optimizer/`, `src/routing/`, `src/backend/openqasm/emitter.rs`, `src/simulator/executor.rs`, `src/verification/unitary.rs`, `src/cli/inspect.rs`, `src/compiler/pass_diagnostic.rs`, `src/target/cost.rs`, `crates/qcc-python/src/lib.rs`.
- **API / Invariant Contract**: Add `Operation::BoxBoundary { qubits: Vec<QubitId>, annotation: BoxAnnotation }` with `wire_effects()` setting `is_barrier: true` across `qubits`, `is_unitary() == false`, and `SemanticClass::Barrier` (or dedicated barrier-like class returning `is_barrier() == true` and `category() == NonUnitary`). Validate non-empty distinct in-bounds qubits and valid `annotation` in `validate_circuit`. Treat as opaque boundary across every optimizer pass (`identity`, `cancellation`, `commutative_cancellation`, `commutation_reorder`, `rotation_merge`, `one_qubit_fusion`, `kak_resynthesis`, `logical_swap_elision`) and fail closed in unitary equivalence/simulation rather than silently dropping timing regions.
- **Tier 1 Command**: `cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init`
- **Rollback / Fallback**: Revert `Operation::BoxBoundary` and match arms.
- **Verifiable Checks**:
  - `V4-S03.P098.T05.C01`: Exhaustive `Operation` matches compile cleanly across root + `crates/qcc-python`.
  - `V4-S03.P098.T05.C02`: `validate_circuit` rejects empty qubits, duplicate qubits, out-of-bounds qubits, and invalid durations.
  - `V4-S03.P098.T05.C03`: `H -> BoxBoundary -> H` is NOT cancelled/fused/commuted across `InverseCancellation`, `OneQubitFusion`, or `KakResynthesis`.
  - `V4-S03.P098.T05.C04`: Simulator/verifier refuses silent dropping of timing boundaries.

### `V4-S03.P098.T06` — Add Calibration & `BoxOp` Tests and Run Phase 98 Tier 1 Gate
- **Prerequisites**: `V4-S03.P098.T02`–`T05`.
- **Target Files / Crates**: `tests/target_calibration_model.rs`, `tests/target/calibration_model.rs`, `tests/ir.rs`, `tests/optimizer.rs`.
- **API / Invariant Contract**: Test `MetricValue`, canonical `zz_crosstalk_hz` JSON round-trip, fail-closed validation, uncalibrated `None` preservation, strict `BoxAnnotation`/`DurationSpec` equality, and optimizer barrier preservation.
- **Tier 1 Command**: `cargo fmt --check && cargo check --offline --no-default-features && cargo test --offline --test target && cargo test --offline --test target_calibration_model && cargo test --offline --test ir && cargo test --offline --test optimizer`
- **Rollback / Fallback**: Fix any test or invariant failure before advancing to Phase 99.
- **Verifiable Checks**:
  - `V4-S03.P098.T06.C01`: `target` + `target_calibration_model` suites pass with `0` failures.
  - `V4-S03.P098.T06.C02`: `ir` + `optimizer` suites pass with `0` failures.
  - `V4-S03.P098.T06.C03`: `fmt`, `clippy -D warnings -W clippy::needless-late-init`, and `--no-default-features` pass.
  - `V4-S03.P098.T06.C04`: `0` `unsafe` matches in `src/`.

---

## Phase 99 — All-Pairs Log-Infidelity Dijkstra & Analytical `F_est` Estimator (`V4-S03.P099`)

### `V4-S03.P099.T01` — Define `FidelityDistances` & Log-Infidelity Edge Weight Builder
- **Prerequisites**: `V4-S03.P098` complete.
- **Target Files / Crates**: `src/routing/placement/fidelity_distance.rs`, `src/routing/placement/mod.rs`.
- **API / Invariant Contract**: Build edge weights $w(u,v) = -3 \ln(1 - \epsilon_{\text{2Q}}(u,v))$ (symmetric min/best-direction or directed per `Target` op), clamp numeric stability strictly for $\epsilon_{\text{2Q}} \in [0, 1)$, mark edges with $\epsilon_{\text{2Q}} \ge 1.0$ or disabled/missing error as unreachable/unavailable (`None`, never `0.0`).
- **Tier 1 Command**: `cargo test --offline --test routing fidelity_distance`
- **Rollback / Fallback**: Fall back to hop-count `TopologyDistances` when calibration is absent.
- **Verifiable Checks**:
  - `V4-S03.P099.T01.C01`: Edge with `eps = 0.01` has weight `-3 ln(0.99)` within `1e-12`.
  - `V4-S03.P099.T01.C02`: Edge with `eps = 1.0` or missing calibration is marked unusable/`None`.
  - `V4-S03.P099.T01.C03`: Zero `0.0` fabrication for uncalibrated edges.
  - `V4-S03.P099.T01.C04`: Handles `133q`/`156q` graphs cleanly without overflow or `NaN`.

### `V4-S03.P099.T02` — Implement Deterministic All-Pairs Dijkstra Matrix
- **Prerequisites**: `V4-S03.P099.T01`.
- **Target Files / Crates**: `src/routing/placement/fidelity_distance.rs`.
- **API / Invariant Contract**: Flat `Vec<Option<f64>>` matrix (`n * n`) computed with deterministic binary-heap Dijkstra (`OrderedFloat`-free total ordering wrapper), storing both minimum log-infidelity distance and optional predecessor/hop count for tie-breaking.
- **Tier 1 Command**: `cargo test --offline --test routing fidelity_distance`
- **Rollback / Fallback**: Limit fallback to hop-count distance if graph disconnected.
- **Verifiable Checks**:
  - `V4-S03.P099.T02.C01`: Matches brute-force shortest path on 50 random small weighted graphs.
  - `V4-S03.P099.T02.C02`: Deterministic across repeated runs (bit-identical matrix entries).
  - `V4-S03.P099.T02.C03`: Prefers longer low-error detour over single high-error edge when `-3 ln(1-eps)` sum is lower.
  - `V4-S03.P099.T02.C04`: Unreachable pairs remain `None`.

### `V4-S03.P099.T03` — Optional Parallel Build Under `parallel` Feature
- **Prerequisites**: `V4-S03.P099.T02`.
- **Target Files / Crates**: `src/routing/placement/fidelity_distance.rs`.
- **API / Invariant Contract**: Parallelize per-source Dijkstra rows on `n >= 40` when `parallel` feature is enabled, preserving bit-identical output vs. sequential `--no-default-features`.
- **Tier 1 Command**: `cargo check --offline --no-default-features && cargo test --offline --test routing fidelity_distance`
- **Rollback / Fallback**: Keep sequential Dijkstra unconditionally if speedup < 1.5x.
- **Verifiable Checks**:
  - `V4-S03.P099.T03.C01`: `--no-default-features` compiles cleanly.
  - `V4-S03.P099.T03.C02`: Parallel and sequential matrices are bit-identical.
  - `V4-S03.P099.T03.C03`: `133q` all-pairs build finishes `< 25 ms` release.
  - `V4-S03.P099.T03.C04`: Zero `unsafe` code.

### `V4-S03.P099.T04` — Implement Analytical `estimate_circuit_fidelity` (`F_est`)
- **Prerequisites**: `V4-S03.P098.T03`.
- **Target Files / Crates**: `src/target/fidelity.rs`, `src/target/mod.rs`, `src/lib.rs`.
- **API / Invariant Contract**: Compute $F_{\text{est}} = \prod_g (1 - \epsilon_g) \cdot \prod_m (1 - \epsilon_{\text{ro}}(m)) \cdot \prod_q \exp(-t_{\text{idle}}(q)/T_2(q))$ returning `FidelityEstimate { score: Option<f64>, gate_fidelity: Option<f64>, readout_fidelity: Option<f64>, decoherence_factor: Option<f64>, is_measured_only: bool, missing_inputs: usize }` (returning `score: None` when required gate/readout/decoherence inputs are missing — never fabricating `1.0`).
- **Tier 1 Command**: `cargo test --offline --test target_calibration_model`
- **Rollback / Fallback**: Expose gate-only partial product clearly labeled incomplete.
- **Verifiable Checks**:
  - `V4-S03.P099.T04.C01`: Exact hand-computed match on synthetic calibrated circuit with known idle times.
  - `V4-S03.P099.T04.C02`: Missing `eps_g`, `eps_ro`, or `T2` yields `score == None` with `missing_inputs > 0`.
  - `V4-S03.P099.T04.C03`: Unit-consistent conversion between `ns` idle time and `us` `T2` documented and tested.
  - `V4-S03.P099.T04.C04`: Rustdoc explicitly disclaims analytical proxy vs. density-matrix simulation.

### `V4-S03.P099.T05` — Integrate Optional `zz_crosstalk_hz` Diagnostic Summary
- **Prerequisites**: `V4-S03.P099.T04`.
- **Target Files / Crates**: `src/target/fidelity.rs`.
- **API / Invariant Contract**: Report aggregate active-edge static `ZZ` crosstalk exposure (`Option<f64>` Hz, `None` when uncalibrated) without mixing incomparable units into the dimensionless `F_est` product.
- **Tier 1 Command**: `cargo test --offline --test target_calibration_model`
- **Rollback / Fallback**: Leave crosstalk purely in `TargetCalibration`.
- **Verifiable Checks**:
  - `V4-S03.P099.T05.C01`: Returns `None` when `zz_crosstalk_hz` is absent for all active pairs.
  - `V4-S03.P099.T05.C02`: Sums/reports exact Hz values for active adjacent spectator pairs.
  - `V4-S03.P099.T05.C03`: Never alters `F_est` with uncalibrated units.
  - `V4-S03.P099.T05.C04`: Deterministic ordering over physical pairs.

### `V4-S03.P099.T06` — Property Tests & Phase 99 Tier 1 Gate
- **Prerequisites**: `V4-S03.P099.T01`–`T05`.
- **Target Files / Crates**: `tests/routing/fidelity_distance.rs`, `tests/routing.rs`, `tests/target/calibration_model.rs`.
- **API / Invariant Contract**: Cover triangle inequality, zero-error degenerate weights, disconnected components, `F_est ∈ [0, 1]`, and uncalibrated `None` propagation.
- **Tier 1 Command**: `cargo fmt --check && cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init && cargo test --offline --test routing && cargo test --offline --test target_calibration_model`
- **Rollback / Fallback**: Fix any discrepancy before Phase 100.
- **Verifiable Checks**:
  - `V4-S03.P099.T06.C01`: All `routing` and `target_calibration_model` tests pass.
  - `V4-S03.P099.T06.C02`: Triangle inequality verified on random calibrated graphs.
  - `V4-S03.P099.T06.C03`: `fmt` and `clippy -D warnings` pass.
  - `V4-S03.P099.T06.C04`: Zero `unsafe` in `src/`.

---

## Phase 100 — Calibration-Aware `WeightedPlacer`, `VF2PostLayout` & SABRE (`V4-S03.P100`)

### `V4-S03.P100.T01` — Add `MaxFidelity` Objective & `--routing-objective max-fidelity`
- **Prerequisites**: `V4-S03.P099` complete.
- **Target Files / Crates**: `src/routing/search/objective.rs`, `src/routing/search/config.rs`, `src/routing/search/ranking.rs`, `src/cli/compile.rs`.
- **API / Invariant Contract**: Add `ObjectiveMetric::EstimatedFidelity` and `--routing-objective max-fidelity`, failing closed with a clear error when requested on a target lacking calibration error data (Explicit Unknown Principle).
- **Tier 1 Command**: `cargo test --offline --test cli`
- **Rollback / Fallback**: Reject `max-fidelity` on uncalibrated targets cleanly.
- **Verifiable Checks**:
  - `V4-S03.P100.T01.C01`: Uncalibrated target + `max-fidelity` returns structured error (never falls back silently to `0.0`).
  - `V4-S03.P100.T01.C02`: Calibrated target ranks higher `F_est` ahead of lower `F_est` after hard legality filter.
  - `V4-S03.P100.T01.C03`: Illegal candidates can never win regardless of `F_est`.
  - `V4-S03.P100.T01.C04`: Existing `min-swaps` / `min-cx` / `min-depth` behavior unchanged.

### `V4-S03.P100.T02` — Calibration-Weighted `WeightedPlacer` Mode
- **Prerequisites**: `V4-S03.P100.T01`.
- **Target Files / Crates**: `src/routing/placement/weighted.rs`.
- **API / Invariant Contract**: Accept optional `&FidelityDistances` in `WeightedPlacer`; when `max-fidelity` is selected, score anchor placements via log-infidelity distances while keeping default hop-count mode byte-identical.
- **Tier 1 Command**: `cargo test --offline --test routing`
- **Rollback / Fallback**: Preserve exact hop-count code path when `fidelity_distances` is `None`.
- **Verifiable Checks**:
  - `V4-S03.P100.T02.C01`: Places heavily interacting pair on low-error cluster rather than noisy equal-hop cluster.
  - `V4-S03.P100.T02.C02`: Default hop-count placement produces byte-identical layouts.
  - `V4-S03.P100.T02.C03`: Determinism holds across `--threads 1` and `--threads N`.
  - `V4-S03.P100.T02.C04`: Incremental affinity optimization preserved.

### `V4-S03.P100.T03` — Upgrade `VF2PostLayout` Scoring with `readout_error` & `zz_crosstalk_hz`
- **Prerequisites**: `V4-S03.P100.T01`.
- **Target Files / Crates**: `src/routing/placement/vf2_post.rs`.
- **API / Invariant Contract**: Extend `SubgraphScore` to include optional `readout_error`, `gate_error`, and `zz_crosstalk_hz` components (keeping `None` explicit on uncalibrated targets), ensuring accepted remapping updates ops + `initial`/`current`/`final` layouts.
- **Tier 1 Command**: `cargo test --offline --test routing vf2_layout`
- **Rollback / Fallback**: Gate crosstalk tie-break behind explicit config flag default-off if needed.
- **Verifiable Checks**:
  - `V4-S03.P100.T03.C01`: Picks isomorphic low-readout/low-error subgraph over noisy identical-topology subgraph.
  - `V4-S03.P100.T03.C02`: Preserves `None` scores on uncalibrated targets (no layout churn).
  - `V4-S03.P100.T03.C03`: Remapped circuit passes `TargetLegalityValidator` and ADR-0001 equivalence.
  - `V4-S03.P100.T03.C04`: Handles `Operation::BoxBoundary` safely during physical remapping.

### `V4-S03.P100.T04` — Fidelity-Weighted SABRE (`fast.rs` + `heuristic.rs` Parity)
- **Prerequisites**: `V4-S03.P099.T02`, `V4-S03.P100.T01`.
- **Target Files / Crates**: `src/routing/sabre/fast.rs`, `src/routing/sabre/heuristic.rs`, `src/routing/sabre/bidirectional.rs`, `src/routing/sabre/scoring.rs`.
- **API / Invariant Contract**: Support optional weighted `f64` distance table (`FidelityDistances`) in BOTH `fast_route_single_pass` and reference `SabreHeuristic` so candidate SWAP scoring uses log-infidelity distances identically, maintaining strict architectural parity and byte-identical hop-count behavior when disabled.
- **Tier 1 Command**: `cargo test --offline --test routing fast_sabre`
- **Rollback / Fallback**: Guard weighted mode behind explicit flag leaving default hop-count untouched.
- **Verifiable Checks**:
  - `V4-S03.P100.T04.C01`: Differential test confirms `fast.rs` and `heuristic.rs` pick identical SWAPs on calibrated graphs.
  - `V4-S03.P100.T04.C02`: Router detours around a `50%`-error bridge edge when a clean detour exists.
  - `V4-S03.P100.T04.C03`: Default Phase 70 hop-count routing remains byte-identical.
  - `V4-S03.P100.T04.C04`: Zero regression in `fast.rs` allocation count when uncalibrated.

### `V4-S03.P100.T05` — Wire `max-fidelity` Through `CompilerPipeline` & `CompilationManifest`
- **Prerequisites**: `V4-S03.P100.T02`–`T04`.
- **Target Files / Crates**: `src/compiler/pipeline.rs`, `src/compiler/result.rs`, `src/compiler/manifest.rs`.
- **API / Invariant Contract**: Expose optional `estimated_fidelity: Option<FidelityEstimate>` in `CompilationResult` / manifest metadata when calibrated (strictly `None` when uncalibrated), plumbing `FidelityDistances` through Stage 3 when `routing_objective == MaxFidelity`.
- **Tier 1 Command**: `cargo test --offline --test compiler_end_to_end`
- **Rollback / Fallback**: Keep manifest field `skip_serializing_if = "Option::is_none"` for schema compatibility.
- **Verifiable Checks**:
  - `V4-S03.P100.T05.C01`: End-to-end calibrated `compile()` populates `estimated_fidelity`.
  - `V4-S03.P100.T05.C02`: Uncalibrated `compile()` omits/sets `None` cleanly.
  - `V4-S03.P100.T05.C03`: Manifest JSON schema tests continue passing.
  - `V4-S03.P100.T05.C04`: `max-fidelity` selects strictly higher `F_est` than `min-swaps` on asymmetric-error fixture.

### `V4-S03.P100.T06` — Differential Calibration Routing Tests & Phase 100 Tier 1 Gate
- **Prerequisites**: `V4-S03.P100.T01`–`T05`.
- **Target Files / Crates**: `tests/routing/calibration_routing.rs`, `tests/routing.rs`, `tests/compiler_end_to_end.rs`.
- **API / Invariant Contract**: Test asymmetric-noise routing detour, `VF2PostLayout` readout avoidance, `max-fidelity` fail-closed on uncalibrated targets, and `fast.rs` vs `heuristic.rs` parity.
- **Tier 1 Command**: `cargo fmt --check && cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init && cargo test --offline --test routing && cargo test --offline --test compiler_end_to_end`
- **Rollback / Fallback**: Fix any parity mismatch before Phase 101.
- **Verifiable Checks**:
  - `V4-S03.P100.T06.C01`: All `routing` and `compiler_end_to_end` tests pass.
  - `V4-S03.P100.T06.C02`: Differential parity holds on linear, ring, and grid weighted targets.
  - `V4-S03.P100.T06.C03`: `fmt` and `clippy -D warnings` pass.
  - `V4-S03.P100.T06.C04`: Zero `unsafe` in `src/`.

---

## Phase 101 — Qiskit `BackendV2.target` Calibration Bridge (`crates/qcc-python/`, `V4-S03.P101`)

### `V4-S03.P101.T01` — Define Compact Calibration DTO in `crates/qcc-python/`
- **Prerequisites**: `V4-S03.P100` complete.
- **Target Files / Crates**: `crates/qcc-python/src/calibration_bridge.rs`, `crates/qcc-python/src/lib.rs`.
- **API / Invariant Contract**: Accept structured qubit (`t1`, `t2`, `readout_error`, `readout_duration`, `frequency`), tuple (`op`, `qubits`, `duration_ns`, `error`), and optional sparse `zz_crosstalk_hz` payloads without adding any Python dependency to root `qcc`; reject `NaN`/`Inf`/out-of-range values with `PyValueError` and preserve missing values as `None`/`MetricValue::Absent`.
- **Tier 1 Command**: `cargo check --offline --manifest-path crates/qcc-python/Cargo.toml`
- **Rollback / Fallback**: Keep calibration kwargs optional (`None` default) preserving backward compatibility.
- **Verifiable Checks**:
  - `V4-S03.P101.T01.C01`: Root `Cargo.toml` stays 100% Python/PyO3-free.
  - `V4-S03.P101.T01.C02`: Invalid error `> 1.0` or `NaN` raises `ValueError`.
  - `V4-S03.P101.T01.C03`: Missing `T1`/`T2`/error maps to `None`/`Absent`.
  - `V4-S03.P101.T01.C04`: Canonical `zz_crosstalk_hz` pairs round-trip cleanly.

### `V4-S03.P101.T02` — Extract `Qiskit BackendV2.target` Properties in Python
- **Prerequisites**: `V4-S03.P101.T01`.
- **Target Files / Crates**: `crates/qcc-python/python/qcc_py/calibration.py`, `crates/qcc-python/python/qcc_py/__init__.py`.
- **API / Invariant Contract**: Implement `extract_qiskit_calibration(target_or_backend) -> dict` reading `InstructionProperties(duration, error)` (converting seconds → nanoseconds) and `qubit_properties(t1, t2, frequency)` strictly preserving `None` for every absent field.
- **Tier 1 Command**: `PYTHONPATH="$(pwd)/crates/qcc-python/python:$(pwd)/.venv/lib/python3.12/site-packages" /home/ronanki_jitendra/.local/bin/pytest crates/qcc-python/tests/test_calibration_bridge.py -v`
- **Rollback / Fallback**: Return `None` when a `BackendV2` lacks `target`.
- **Verifiable Checks**:
  - `V4-S03.P101.T02.C01`: Converts Qiskit `duration` (seconds) to QCC nanoseconds accurately.
  - `V4-S03.P101.T02.C02`: Leaves missing `t1`, `t2`, `error`, `duration` strictly `None`.
  - `V4-S03.P101.T02.C03`: Handles asymmetric directional gate errors `(u, v) != (v, u)`.
  - `V4-S03.P101.T02.C04`: Attaches `"qiskit_target"` provenance tag.

### `V4-S03.P101.T03` — Plumb Calibration & `routing_objective="max-fidelity"` Through `QccTranspilePass`
- **Prerequisites**: `V4-S03.P101.T01`, `V4-S03.P101.T02`.
- **Target Files / Crates**: `crates/qcc-python/python/qcc_py/qiskit_plugin.py`, `crates/qcc-python/src/lib.rs`.
- **API / Invariant Contract**: Allow `QccTranspilePass(target=..., routing_objective="max-fidelity")` and `compile_with_qcc` to pass extracted `TargetCalibration` into Rust with GIL released (`py.detach`) and expose `estimated_fidelity` on `CompiledCircuitResult` / `BatchedCompileResult`.
- **Tier 1 Command**: `PYTHONPATH="$(pwd)/crates/qcc-python/python:$(pwd)/.venv/lib/python3.12/site-packages" /home/ronanki_jitendra/.local/bin/pytest crates/qcc-python/tests/test_qiskit_plugin.py -v`
- **Rollback / Fallback**: Preserve existing uncalibrated `QccTranspilePass` signature.
- **Verifiable Checks**:
  - `V4-S03.P101.T03.C01`: All existing `12/12` plugin tests remain passing.
  - `V4-S03.P101.T03.C02`: `estimated_fidelity` is `float` when calibrated and `None` when uncalibrated.
  - `V4-S03.P101.T03.C03`: GIL released during calibrated Rust compilation.
  - `V4-S03.P101.T03.C04`: Zero silent coercions of `None` to `0.0`.

### `V4-S03.P101.T04` — Bridge `BoxBoundary` / Timing-Delay Metadata Safely
- **Prerequisites**: `V4-S03.P101.T03`, `V4-S03.P098.T05`.
- **Target Files / Crates**: `crates/qcc-python/src/lib.rs`, `crates/qcc-python/python/qcc_py/qiskit_plugin.py`.
- **API / Invariant Contract**: Fail closed with clear `TranspilerError` / `ValueError` on unsupported dynamic/stretch ops or preserve explicit `delay` duration units cleanly without silently dropping timing constraints.
- **Tier 1 Command**: `PYTHONPATH="$(pwd)/crates/qcc-python/python:$(pwd)/.venv/lib/python3.12/site-packages" /home/ronanki_jitendra/.local/bin/pytest crates/qcc-python/tests/test_calibration_bridge.py -v`
- **Rollback / Fallback**: Reject `BoxOp`/`stretch` cleanly at Python boundary until full QASM3 export lands.
- **Verifiable Checks**:
  - `V4-S03.P101.T04.C01`: Timing/delay operations are never silently stripped.
  - `V4-S03.P101.T04.C02`: `ns` vs `dt` units preserved or explicitly rejected.
  - `V4-S03.P101.T04.C03`: No panics on unexpected Qiskit `Target` entries.
  - `V4-S03.P101.T04.C04`: Error messages identify offending instruction/qubit.

### `V4-S03.P101.T05` — Add Synthetic Calibrated `FakeHeron` / Heavy-Hex Python Test Fixtures
- **Prerequisites**: `V4-S03.P101.T02`–`T03`.
- **Target Files / Crates**: `crates/qcc-python/tests/test_calibration_bridge.py`.
- **API / Invariant Contract**: Test synthetic calibrated `Target` (asymmetric noisy edge, high readout-error qubit, partial `None` calibration) confirming QCC picks the high-fidelity route and matches Qiskit `Statevector` equivalence `< 1e-12`.
- **Tier 1 Command**: `PYTHONPATH="$(pwd)/crates/qcc-python/python:$(pwd)/.venv/lib/python3.12/site-packages" /home/ronanki_jitendra/.local/bin/pytest crates/qcc-python/tests/test_calibration_bridge.py -v`
- **Rollback / Fallback**: Adjust fixture tolerances only if justified mathematically.
- **Verifiable Checks**:
  - `V4-S03.P101.T05.C01`: High-noise edge avoided in `max-fidelity` mode.
  - `V4-S03.P101.T05.C02`: Partial `None` calibration yields `estimated_fidelity is None`.
  - `V4-S03.P101.T05.C03`: `Statevector` equivalence `< 1e-12` + ADR-0001 clean ancillas.
  - `V4-S03.P101.T05.C04`: Validation rejects invalid `BackendV2` error rates.

### `V4-S03.P101.T06` — Rebuild Offline Wheel & Run Phase 101 Tier 1 Gate
- **Prerequisites**: `V4-S03.P101.T01`–`T05`.
- **Target Files / Crates**: `crates/qcc-python/`.
- **API / Invariant Contract**: Offline `maturin develop --release` and full `crates/qcc-python` `fmt` + `clippy` + `pytest` pass.
- **Tier 1 Command**: `cargo fmt --manifest-path crates/qcc-python/Cargo.toml --check && cargo clippy --offline --all-targets --manifest-path crates/qcc-python/Cargo.toml -- -D warnings -W clippy::needless-late-init && CARGO_NET_OFFLINE=true VIRTUAL_ENV="$(pwd)/.venv" /home/ronanki_jitendra/.local/bin/maturin develop --release --manifest-path crates/qcc-python/Cargo.toml`
- **Rollback / Fallback**: Fix any PyO3 API mismatch before Phase 102.
- **Verifiable Checks**:
  - `V4-S03.P101.T06.C01`: Release wheel builds offline cleanly.
  - `V4-S03.P101.T06.C02`: All `test_qiskit_plugin.py` + `test_calibration_bridge.py` tests pass.
  - `V4-S03.P101.T06.C03`: `fmt` + `clippy -D warnings` clean on `crates/qcc-python`.
  - `V4-S03.P101.T06.C04`: Zero `unsafe` in `crates/qcc-python/src/`.

---

## Phase 102 — Scheduled Idle-Window Dynamical Decoupling (`XX` & `DD-4` / `XY4`, `V4-S03.P102`)

### `V4-S03.P102.T01` — Define `DynamicalDecouplingConfig` & Sequence Specifications
- **Prerequisites**: `V4-S03.P098` & `V4-S03.P100` complete, `src/scheduler/schedule.rs`.
- **Target Files / Crates**: `src/scheduler/dd.rs`, `src/scheduler/mod.rs`.
- **API / Invariant Contract**: Define `DdSequence` (`Xx`, `Xy4`), `DdConfig { sequence, min_idle_ns, skip_if_missing_duration, respect_box_boundaries }`, validating `min_idle_ns > 0.0` and failing closed when target lacks single-qubit pulse durations (`UnknownDuration` / no-op with diagnostic — never defaulting pulse duration to `0.0`).
- **Tier 1 Command**: `cargo test --offline --test scheduler_dd`
- **Rollback / Fallback**: Default DD to opt-in (`default: false`) in `CompilerConfig`.
- **Verifiable Checks**:
  - `V4-S03.P102.T01.C01`: Supports `XX` (`[X, X]`) and `DD-4` / `XY4` (`[X, Y, X, Y]`) with frame-phase lowering.
  - `V4-S03.P102.T01.C02`: Refuses insertion when 1Q pulse durations are unknown (`None`).
  - `V4-S03.P102.T01.C03`: Computes exact pulse padding intervals summing strictly to `idle_ns`.
  - `V4-S03.P102.T01.C04`: `XY4` virtual-Z frame lowering preserves exact $I$ unitary up to global phase `< 1e-12`.

### `V4-S03.P102.T02` — Identify Schedulable Idle Gaps From `Schedule`
- **Prerequisites**: `V4-S03.P102.T01`, `src/scheduler/alap.rs`.
- **Target Files / Crates**: `src/scheduler/dd.rs`.
- **API / Invariant Contract**: Extract per-physical-qubit idle windows `[t_start, t_end)` from a validated `ALAP`/`ASAP` `Schedule`, excluding gaps spanning `Measure`, `Reset`, `Barrier`, or `Operation::BoxBoundary`, and skipping gaps shorter than `min_idle_ns` or total pulse sequence duration.
- **Tier 1 Command**: `cargo test --offline --test scheduler_dd`
- **Rollback / Fallback**: Skip ambiguous/overlapping resource intervals conservatively.
- **Verifiable Checks**:
  - `V4-S03.P102.T02.C01`: Exact gap start/end extraction verified against known `ALAP` schedule.
  - `V4-S03.P102.T02.C02`: Never inserts DD across `BoxBoundary`, `Barrier`, `Measure`, or `Reset`.
  - `V4-S03.P102.T02.C03`: Respects `min_idle_ns` threshold.
  - `V4-S03.P102.T02.C04`: Skips qubits with no active operations (preserves ADR-0001 clean ancillas!).

### `V4-S03.P102.T03` — Insert Native `{rz, sx, x}` / `BoxBoundary` DD Pulses Atomically
- **Prerequisites**: `V4-S03.P102.T02`.
- **Target Files / Crates**: `src/scheduler/dd.rs`, `src/compiler/pipeline.rs`, `src/compiler/config.rs`, `src/cli/compile.rs`.
- **API / Invariant Contract**: Lower `XX` (`x, x` or `sx, sx, sx, sx`) and `XY4` (`x, rz(π), x, rz(-π)...` / native `Target`-checked 1Q gates) with explicit `BoxBoundary`/`Delay` padding annotations via `CircuitTransaction`, updating `global_phase` for any spinor sign and keeping inserted sequences protected from subsequent cancellation. Expose `--dd <none|xx|xy4>` (default `none`).
- **Tier 1 Command**: `cargo test --offline --test scheduler_dd`
- **Rollback / Fallback**: Roll back transaction if target legality or `ScheduleValidator` fails.
- **Verifiable Checks**:
  - `V4-S03.P102.T03.C01`: Full circuit statevector equivalence `< 1e-12` (including global phase) before and after DD.
  - `V4-S03.P102.T03.C02`: Inserted DD pulses pass `TargetLegalityValidator`.
  - `V4-S03.P102.T03.C03`: Unused ancillas stay strictly in `|0>` (`ADR-0001`).
  - `V4-S03.P102.T03.C04`: DD blocks marked/protected with `BoxBoundary` are not cancelled by optimizer.

### `V4-S03.P102.T04` — Re-Validate Schedule & Timeline After DD Insertion
- **Prerequisites**: `V4-S03.P102.T03`.
- **Target Files / Crates**: `src/scheduler/dd.rs`, `src/scheduler/validator.rs`.
- **API / Invariant Contract**: Confirm post-DD `Schedule` preserves total circuit makespan (zero makespan blowup!) and satisfies every resource constraint and dependency precedence edge.
- **Tier 1 Command**: `cargo test --offline --test scheduler_dd`
- **Rollback / Fallback**: Skip individual gap if post-insertion timing would extend makespan.
- **Verifiable Checks**:
  - `V4-S03.P102.T04.C01`: `post_makespan == pre_makespan` within `1e-9` ns.
  - `V4-S03.P102.T04.C02`: `ScheduleValidator::validate` passes with `0` errors.
  - `V4-S03.P102.T04.C03`: Zero resource-calendar conflicts introduced.
  - `V4-S03.P102.T04.C04`: Fixed-duration padding sums accurately.

### `V4-S03.P102.T05` — Add DD Unitary, Global-Phase & Boundary-Safety Tests
- **Prerequisites**: `V4-S03.P102.T03`–`T04`.
- **Target Files / Crates**: `tests/scheduler_dd.rs`, `tests/scheduler/dd.rs`.
- **API / Invariant Contract**: Test `XX` and `XY4` identity/global-phase correctness, GHZ/QFT idle-window padding, uncalibrated target refusal, `BoxBoundary` protection, and `ADR-0001` clean ancillas.
- **Tier 1 Command**: `cargo test --offline --test scheduler_dd`
- **Rollback / Fallback**: Fix any global-phase or gap-boundary edge case.
- **Verifiable Checks**:
  - `V4-S03.P102.T05.C01`: `XX` and `XY4` sequences preserve full `2^n` statevector `< 1e-12`.
  - `V4-S03.P102.T05.C02`: Uncalibrated target skips DD transparently with diagnostic.
  - `V4-S03.P102.T05.C03`: Respects `BoxBoundary` and `Barrier` regions.
  - `V4-S03.P102.T05.C04`: Zero makespan increase verified on asymmetric-depth GHZ circuit.

### `V4-S03.P102.T06` — Phase 102 Tier 1 Verification Gate
- **Prerequisites**: `V4-S03.P102.T01`–`T05`.
- **Target Files / Crates**: `src/scheduler/`, `src/compiler/`, `src/cli/`, `tests/scheduler_dd.rs`.
- **API / Invariant Contract**: Confirm `fmt`, `clippy`, `--no-default-features`, and scheduler tests pass cleanly.
- **Tier 1 Command**: `cargo fmt --check && cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init && cargo check --offline --no-default-features && cargo test --offline --test scheduler_dd && cargo test --offline --test scheduler_alap`
- **Rollback / Fallback**: Fix before Phase 103.
- **Verifiable Checks**:
  - `V4-S03.P102.T06.C01`: `scheduler_dd` and `scheduler_alap` suites pass.
  - `V4-S03.P102.T06.C02`: `fmt`, `clippy -D warnings`, and `--no-default-features` pass.
  - `V4-S03.P102.T06.C03`: Zero `unsafe` in `src/`.
  - `V4-S03.P102.T06.C04`: Default `CompilerConfig` keeps DD disabled (`none`) preserving existing outputs.

---

## Phase 103 — Calibrated `27q`–`133q` Benchmarks, Docs, Tier 2 Gate & Local Tag `v0.7.0` (`V4-S03.P103`)

### `V4-S03.P103.T01` — Build Deterministic Synthetic Calibrated `27q`/`65q`/`133q` Benchmark Suite
- **Prerequisites**: `V4-S03.P102` complete.
- **Target Files / Crates**: `target/v4_s03_v070_bench/run_calibrated_bench.py` (untracked).
- **API / Invariant Contract**: Generate reproducible noisy Heavy-Hex `27q`/`65q`/`133q` `Target` profiles (with heterogeneous 1Q/2Q error, readout error, `T1`/`T2`, gate durations, and sparse `zz_crosstalk_hz`) comparing `QCC min-swaps`, `QCC max-fidelity`, `QCC max-fidelity + DD-4`, and `Qiskit 2.6.2 O2/O3` on identical targets and seeds.
- **Tier 1 Command**: `.venv/bin/python3 target/v4_s03_v070_bench/run_calibrated_bench.py --smoke`
- **Rollback / Fallback**: Disclose unequal compute budgets and synthetic calibration origin honestly.
- **Verifiable Checks**:
  - `V4-S03.P103.T01.C01`: Exact matched Qiskit `Target` and coupling maps on both sides.
  - `V4-S03.P103.T01.C02`: Records `F_est`, 2Q count, depth, DD pulses, compile time (Rust + Py), and legality.
  - `V4-S03.P103.T01.C03`: Discloses synthetic calibration provenance (`Estimated`) explicitly.
  - `V4-S03.P103.T01.C04`: Zero background CPU contention during timed runs.

### `V4-S03.P103.T02` — Bump Versions to `0.7.0` & Rebuild Release Artifacts
- **Prerequisites**: `V4-S03.P103.T01`.
- **Target Files / Crates**: `Cargo.toml`, `Cargo.lock`, `crates/qcc-python/Cargo.toml`, `crates/qcc-python/Cargo.lock`, `crates/qcc-python/pyproject.toml`.
- **API / Invariant Contract**: Align Cargo & PyPI package versions to `0.7.0` and rebuild `./target/release/qcc` + `.venv` `qcc-py` wheel offline.
- **Tier 1 Command**: `cargo build --release --offline && ./target/release/qcc --version`
- **Rollback / Fallback**: Revert version bump if lockfile sync fails.
- **Verifiable Checks**:
  - `V4-S03.P103.T02.C01`: `./target/release/qcc --version` prints `qcc 0.7.0`.
  - `V4-S03.P103.T02.C02`: Installed Python wheel reports `qcc-py 0.7.0`.
  - `V4-S03.P103.T02.C03`: Offline `maturin develop --release` succeeds.
  - `V4-S03.P103.T02.C04`: Any version assertions updated cleanly.

### `V4-S03.P103.T03` — Run Final Uncontended `v0.7.0` Calibrated & Phase 70 Regression Benchmarks
- **Prerequisites**: `V4-S03.P103.T02`.
- **Target Files / Crates**: `target/v4_s03_v070_bench/`.
- **API / Invariant Contract**: Capture final calibrated `27q`/`65q`/`133q` comparison and confirm Phase 70 `18/18` `< 1e-12` parity (`293 CX / d 601` at `B=1`, `266 CX / d 597` at `B=4 + score_after_kak`).
- **Tier 1 Command**: `.venv/bin/python3 target/v4_s03_v070_bench/run_calibrated_bench.py`
- **Rollback / Fallback**: Hold release on any correctness, legality, or uncalibrated-default regression.
- **Verifiable Checks**:
  - `V4-S03.P103.T03.C01`: `max-fidelity` improves `F_est` over `min-swaps` on noisy Heavy-Hex workloads.
  - `V4-S03.P103.T03.C02`: `DD-4` preserves legality and makespan.
  - `V4-S03.P103.T03.C03`: Phase 70 `18/18` `< 1e-12` exact parity verified.
  - `V4-S03.P103.T03.C04`: Honest comparison vs. Qiskit `2.6.2` O2/O3 saved to JSON.

### `V4-S03.P103.T04` — Update `README.md`, `ADR-0010`, `S03_tasks.md` & `progress.md`
- **Prerequisites**: `V4-S03.P103.T03`.
- **Target Files / Crates**: `README.md`, `docs/decisions/ADR-0010-calibration-fidelity-dd.md`, `docs/roadmap/v4/S03_tasks.md`, `docs/project-state/progress.md`.
- **API / Invariant Contract**: Document `v0.7.0` (`Stage V4-S03`), benchmark tables, analytical-proxy disclaimer, and exact Tier 2 verification totals.
- **Tier 1 Command**: `git diff --stat`
- **Rollback / Fallback**: Update docs if Tier 2 reveals any discrepancy.
- **Verifiable Checks**:
  - `V4-S03.P103.T04.C01`: `README.md` matches benchmark JSON verbatim.
  - `V4-S03.P103.T04.C02`: `ADR-0010` updated with empirical `v0.7.0` evidence.
  - `V4-S03.P103.T04.C03`: `S03_tasks.md` records completed phase commits.
  - `V4-S03.P103.T04.C04`: `progress.md` updated only with verified evidence.

### `V4-S03.P103.T05` — Run Full Tier 2 Milestone Release Gate
- **Prerequisites**: `V4-S03.P103.T02`–`T04`.
- **Target Files / Crates**: Entire repository + `crates/qcc-python/` + `tools/independent_oracle/`.
- **API / Invariant Contract**: Pass `cargo fmt --check`, `cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init` (root + `qcc-python`), `cargo check --offline --no-default-features`, `RUSTDOCFLAGS="-D warnings" cargo doc --offline --no-deps`, full `cargo test --offline`, `pytest`, `test_fractional_oracle.py`, `ci_check.py --stage core`, `ci_check.py --stage campaign`, and `0` `unsafe`.
- **Tier 1 Command**: `cargo fmt --check && cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init && cargo test --offline`
- **Rollback / Fallback**: Fix any failure before tagging `v0.7.0`.
- **Verifiable Checks**:
  - `V4-S03.P103.T05.C01`: All Rust test binaries pass (`0` failed).
  - `V4-S03.P103.T05.C02`: `cargo doc --no-deps` builds with zero warnings.
  - `V4-S03.P103.T05.C03`: `pytest`, fractional oracle, and both `ci_check.py` stages pass.
  - `V4-S03.P103.T05.C04`: Zero `unsafe` in `src/` and `crates/qcc-python/src/`.

### `V4-S03.P103.T06` — Commit Stage Closeout & Create Local Annotated Tag `v0.7.0`
- **Prerequisites**: `V4-S03.P103.T05` passed.
- **Target Files / Crates**: Git metadata (local only; no push unless explicitly authorized).
- **API / Invariant Contract**: Commit verified `v0.7.0` changes on `main`, create local annotated tag `v0.7.0`, verify clean `git status`, and stop for owner review.
- **Tier 1 Command**: `git status -s && git show v0.7.0 --no-patch`
- **Rollback / Fallback**: Do not tag if working tree is dirty or any Tier 2 gate fails.
- **Verifiable Checks**:
  - `V4-S03.P103.T06.C01`: Working tree clean with zero scratch files.
  - `V4-S03.P103.T06.C02`: Annotated tag `v0.7.0` points to release commit.
  - `V4-S03.P103.T06.C03`: Commit and tag messages summarize `V4-S03`.
  - `V4-S03.P103.T06.C04`: No unrequested `git push` executed.
