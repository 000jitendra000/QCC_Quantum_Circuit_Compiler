# QCC Roadmap v4.0 — Stage `V4-S06` Atomic Execution Backlog (`v0.8.5`, Phases `116–121`)

- **Parent Roadmap**: [`docs/roadmap/roadmap-v4.0.md`](../roadmap-v4.0.md)
- **Architecture Decision**: [`docs/decisions/ADR-0013-modular-multicore-neutral-atom.md`](../../decisions/ADR-0013-modular-multicore-neutral-atom.md)
- **Baseline**: `main` at `87a9ef2` (`tag: v0.8.0`, Stage `V4-S05` complete, `1,769` Rust tests, `27` `pytest`, `0` `unsafe`)
- **Structure**: `6` phases × `6` atomic tasks = **`36` tasks** × `4` verifiable checks = **`144` checks**
- **Two-Tier Verification Policy**: Phases `116–120` use **Tier 1 Fast Iteration Gate** only; Phase `121` runs the full **Tier 2 Release Gate** once prior to tagging `v0.8.5`.

---

## Phase 116 — `ADR-0013`, `ModularTopology` & `ZonedArchitecture` Target Hooks (`V4-S06.P116`)

### `V4-S06.P116.T01` — Author `ADR-0013` & Expand Stage `V4-S06` Backlog
- **Prerequisites**: `V4-S05` complete (`v0.8.0` / `87a9ef2`).
- **Target Files / Crates**: `docs/decisions/ADR-0013-modular-multicore-neutral-atom.md`, `docs/roadmap/v4/S06_tasks.md`.
- **API / Invariant Contract**: Freeze optional `ModularTopology` (disjoint core partition, `Compute`/`Communication` roles, `Telegate`/`Teledata`/`EprPair` links with explicit `capacity >= 1` and optional `latency_ns`/`error_estimate`), optional `ZonedArchitecture` (`Storage`/`Entangling`/`Readout`/`Reservoir` zones, `ZoneRect`, `SiteCoordinate`, `AodConstraints`), `HQA`/`FGP-rOEE` partitioning contracts, EPR link-contention scheduling contract, and `ReconfigurableMapper`/`AtomShuttlingPlanner` AOD non-crossing contracts.
- **Tier 1 Command**: `test -f docs/decisions/ADR-0013-modular-multicore-neutral-atom.md && test -f docs/roadmap/v4/S06_tasks.md`
- **Rollback / Fallback**: Resolve contract ambiguities in `ADR-0013` before modifying `src/target/`.
- **Verifiable Checks**:
  - `V4-S06.P116.T01.C01`: `ADR-0013` specifies exact `ModularTopology`, `ZonedArchitecture`, and Explicit Unknown (`None`) rules.
  - `V4-S06.P116.T01.C02`: `ADR-0013` defines `HQA`, `FGP-rOEE`, EPR scheduling, and AOD non-crossing invariants.
  - `V4-S06.P116.T01.C03`: `S06_tasks.md` contains exactly 36 atomic tasks and 144 verifiable checks anchored to live paths.
  - `V4-S06.P116.T01.C04`: Zero invented scope outside `V4-S06` Phases 116–121.

### `V4-S06.P116.T02` — Implement `ModularTopology` Data Model & Fail-Closed Validator
- **Prerequisites**: `V4-S06.P116.T01`.
- **Target Files / Crates**: `src/target/modular.rs`, `src/target/error.rs`.
- **API / Invariant Contract**: Define `CoreId`, `CoreQubitRole`, `LinkId`, `InterCoreLinkKind`, `CoreDescriptor`, `InterCoreLink`, and `ModularTopology` (using `BTreeMap`/`BTreeSet` for deterministic ordering & JSON `serde`). Add `TargetError::InvalidModularTopology`. `ModularTopology::validate(num_qubits)` enforces: non-empty cores, matching map keys, complete disjoint qubit partition of `0..num_qubits`, no qubit in both `compute` and `communication`, non-empty cores, distinct existing link endpoints restricted to `communication_qubits`, `capacity >= 1`, finite non-negative optional `latency_ns`, and finite `[0.0, 1.0]` optional `error_estimate`.
- **Tier 1 Command**: `cargo test --offline --test target_modular`
- **Rollback / Fallback**: Reject invalid modular descriptors with `TargetError::InvalidModularTopology` before target creation.
- **Verifiable Checks**:
  - `V4-S06.P116.T02.C01`: Disjoint complete core partition and `compute`/`communication` separation enforced.
  - `V4-S06.P116.T02.C02`: Self-links, zero-capacity links, and compute-qubit link endpoints rejected fail-closed.
  - `V4-S06.P116.T02.C03`: Missing `latency_ns` and `error_estimate` stay `None` (never defaulted to `0.0`).
  - `V4-S06.P116.T02.C04`: Deterministic JSON `serde` round-trip preserves exact fields and ordering.

### `V4-S06.P116.T03` — Implement `ZonedArchitecture` Data Model & Fail-Closed Validator
- **Prerequisites**: `V4-S06.P116.T01`.
- **Target Files / Crates**: `src/target/zoned.rs`, `src/target/error.rs`.
- **API / Invariant Contract**: Define `ZoneId`, `ZoneKind`, `ZoneRect`, `ZoneDescriptor`, `SiteCoordinate`, `AodConstraints`, and `ZonedArchitecture` (deterministic `BTreeMap`/`BTreeSet`, `serde`). Add `TargetError::InvalidZonedArchitecture`. `ZonedArchitecture::validate(num_qubits)` enforces: non-empty zones, matching map keys, in-bounds disjoint home-zone site assignments, `capacity >= 1` and `sites.len() <= capacity` when `Some`, finite non-overlapping `ZoneRect` bounds (`x_min < x_max`, `y_min < y_max`), finite `SiteCoordinate`s inside declared home-zone bounds, valid positive finite optional AOD spacing/speed, and finite non-negative optional durations.
- **Tier 1 Command**: `cargo test --offline --test target_zoned`
- **Rollback / Fallback**: Reject invalid zoned descriptors with `TargetError::InvalidZonedArchitecture`.
- **Verifiable Checks**:
  - `V4-S06.P116.T03.C01`: Overlapping zone rectangles and duplicate home-zone site ownership rejected fail-closed.
  - `V4-S06.P116.T03.C02`: Out-of-bounds coordinates, zero AOD dimensions, and over-capacity zones rejected fail-closed.
  - `V4-S06.P116.T03.C03`: Optional bounds, capacities, spacing, speed, and durations remain `None` when unknown.
  - `V4-S06.P116.T03.C04`: Deterministic JSON `serde` round-trip preserves exact fields and ordering.

### `V4-S06.P116.T04` — Extend `Target` & `TargetBuilder` Backward-Compatibly
- **Prerequisites**: `V4-S06.P116.T02`, `V4-S06.P116.T03`.
- **Target Files / Crates**: `src/target/model.rs`, `src/target/mod.rs`, `src/lib.rs`.
- **API / Invariant Contract**: Add `modular_topology: Option<ModularTopology>` and `zoned_architecture: Option<ZonedArchitecture>` with `#[serde(default, skip_serializing_if = "Option::is_none")]`, fluent `Target`/`TargetBuilder` methods (`with_modular_topology`, `modular_topology()`, `is_modular()`, `with_zoned_architecture`, `zoned_architecture()`, `is_zoned()`), validation inside `Target::validate()`, and re-exports in `src/target/mod.rs` and `src/lib.rs`.
- **Tier 1 Command**: `cargo test --offline --test target --test target_modular --test target_zoned`
- **Rollback / Fallback**: Keep both fields `Option::None` by default so monolithic targets remain byte-identical.
- **Verifiable Checks**:
  - `V4-S06.P116.T04.C01`: Monolithic target JSON omits `modular_topology` and `zoned_architecture`.
  - `V4-S06.P116.T04.C02`: `Target::validate()` and `Target::from_json()` reject invalid modular/zoned payloads.
  - `V4-S06.P116.T04.C03`: Zero regressions across existing `tests/target*.rs` suites.
  - `V4-S06.P116.T04.C04`: Root `qcc` remains pure safe Rust with zero Python/PyO3 deps.

### `V4-S06.P116.T05` — Add Deterministic Modular & Zoned Topology Presets + Targeted Tests
- **Prerequisites**: `V4-S06.P116.T04`.
- **Target Files / Crates**: `src/target/topologies.rs`, `src/target/mod.rs`, `src/lib.rs`, `tests/target_modular.rs`, `tests/target_zoned.rs`.
- **API / Invariant Contract**: Add `modular_multi_core_target(num_cores, compute_per_core, comm_per_core, link_capacity)` (ring/line of disconnected intra-core clusters joined only by explicit inter-core `EprPair` links, `{rz, sx, cx, measure, reset}`, all uncalibrated durations/errors `None`) and `zoned_neutral_atom_target(storage_qubits, entangling_qubits, readout_qubits)` (`Storage`/`Entangling`/`Readout` zones with `ZoneRect`, `SiteCoordinate`, `AodConstraints`, `{rz, sx, cz, measure, reset}`, all uncalibrated durations/errors `None`). Leave all existing monolithic presets untouched.
- **Tier 1 Command**: `cargo test --offline --test target_modular --test target_zoned --test target_topologies`
- **Rollback / Fallback**: Revert preset additions if any invariant fails; keep `Target` schema intact.
- **Verifiable Checks**:
  - `V4-S06.P116.T05.C01`: `modular_multi_core_target` builds valid `2`, `4`, and `8`-core targets with zero cross-core native edges.
  - `V4-S06.P116.T05.C02`: `zoned_neutral_atom_target` validates disjoint non-overlapping zones and in-bounds coordinates.
  - `V4-S06.P116.T05.C03`: All existing `heavy_hex_*` and `grid_*` presets remain unchanged and pass.
  - `V4-S06.P116.T05.C04`: Comprehensive positive, edge-case, serde, and fail-closed rejection tests pass.

### `V4-S06.P116.T06` — Phase 116 Tier 1 Verification Gate
- **Prerequisites**: `V4-S06.P116.T01`–`T05`.
- **Target Files / Crates**: `src/target/`, `src/lib.rs`, `tests/target_modular.rs`, `tests/target_zoned.rs`.
- **API / Invariant Contract**: Pass `fmt`, `clippy -D warnings -W clippy::needless-late-init` (root + `crates/qcc-python/`), `--no-default-features`, targeted `target*` suites, and `0` `unsafe` check.
- **Tier 1 Command**: `cargo fmt --check && cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init && cargo check --offline --no-default-features && cargo test --offline --test target --test target_modular --test target_zoned --test target_topologies --test target_dynamic_capabilities`
- **Rollback / Fallback**: Fix any warning, formatting diff, or regression before starting Phase 117.
- **Verifiable Checks**:
  - `V4-S06.P116.T06.C01`: `fmt` and `clippy` clean on root and `crates/qcc-python/`.
  - `V4-S06.P116.T06.C02`: `--no-default-features` compiles cleanly.
  - `V4-S06.P116.T06.C03`: All targeted `target*` test suites pass with zero failures.
  - `V4-S06.P116.T06.C04`: Zero `unsafe` in `src/` and `crates/qcc-python/src/`.

---

## Phase 117 — Pure-Rust `HQA` (`O(k^3)` Kuhn–Munkres) & Latency-Aware Slice Partitioning (`V4-S06.P117`)

### `V4-S06.P117.T01` — Create `src/routing/modular/` Module & Time-Slice Representation
- **Prerequisites**: `V4-S06.P116` complete.
- **Target Files / Crates**: `src/routing/modular/mod.rs`, `src/routing/modular/slicer.rs`, `src/routing/mod.rs`, `src/lib.rs`.
- **API / Invariant Contract**: Define `CircuitSlice` (deterministic topological ASAP layers of `OperationId`s preserving quantum/classical/barrier/control-flow ordering) and `ModularPartitionPlan` (`initial_assignment: BTreeMap<LogicalQubitId, CoreId>`, `slices: Vec<SliceAssignment>`, `inter_core_communications: Vec<InterCoreTransfer>`). Fail closed on non-modular targets or circuits with `ControlFlow`.
- **Tier 1 Command**: `cargo test --offline --test routing_modular slicer`
- **Rollback / Fallback**: Return structured `ModularRoutingError::NotModularTarget` or `UnsupportedControlFlow`.
- **Verifiable Checks**:
  - `V4-S06.P117.T01.C01`: Every 2Q gate lies within a single slice without violating DAG dependencies.
  - `V4-S06.P117.T01.C02`: Slice ordering is deterministic across runs.
  - `V4-S06.P117.T01.C03`: Monolithic targets fail closed with explicit error.
  - `V4-S06.P117.T01.C04`: Zero `unsafe` and zero new external crates.

### `V4-S06.P117.T02` — Implement Deterministic Pure-Rust `O(k^3)` Kuhn–Munkres (Hungarian) Solver
- **Prerequisites**: `V4-S06.P117.T01`.
- **Target Files / Crates**: `src/routing/modular/hungarian.rs`, `src/routing/modular/mod.rs`.
- **API / Invariant Contract**: Implement fixed-point (`i64`) minimum-cost assignment `solve_hungarian(cost_matrix: &[i64], rows: usize, cols: usize) -> Result<Vec<usize>, ModularRoutingError>` handling rectangular `rows <= cols` matrices with exact deterministic tie-breaking and overflow guards (zero floating-point dual drift).
- **Tier 1 Command**: `cargo test --offline --test routing_modular hungarian`
- **Rollback / Fallback**: Return `ModularRoutingError::InvalidCostMatrix` on empty, `rows > cols`, or overflowing inputs.
- **Verifiable Checks**:
  - `V4-S06.P117.T02.C01`: Matches brute-force optimal assignment on 100% of random `<= 7×7` cost matrices.
  - `V4-S06.P117.T02.C02`: Handles rectangular `rows < cols`, all-equal ties, and negative costs deterministically.
  - `V4-S06.P117.T02.C03`: Solves `128×128` matrix well under `5 ms` in release mode.
  - `V4-S06.P117.T02.C04`: Rejects `rows > cols` and length mismatches fail-closed.

### `V4-S06.P117.T03` — Implement `HqaPartitioner` (Hungarian Qubit Assignment)
- **Prerequisites**: `V4-S06.P117.T02`.
- **Target Files / Crates**: `src/routing/modular/hqa.rs`, `src/routing/modular/mod.rs`.
- **API / Invariant Contract**: Implement `HqaPartitioner::partition(circuit, target, config)` computing per-slice logical-qubit-to-core assignments respecting each core's `compute_qubits.len()` capacity, tracking cross-slice migrations as `InterCoreTransfer` (`Teledata` / `EprPair`), and guaranteeing every 2Q operation executes with both qubits co-located in the same core.
- **Tier 1 Command**: `cargo test --offline --test routing_modular hqa`
- **Rollback / Fallback**: Fail closed with `ModularRoutingError::InsufficientCoreCapacity` when logical width exceeds total compute capacity.
- **Verifiable Checks**:
  - `V4-S06.P117.T03.C01`: All core capacities respected at every slice boundary.
  - `V4-S06.P117.T03.C02`: Every 2Q gate co-located on one core after inter-core transfers.
  - `V4-S06.P117.T03.C03`: Deterministic output across repeated runs.
  - `V4-S06.P117.T03.C04`: Oversized circuits rejected cleanly with explicit error.

### `V4-S06.P117.T04` — Implement Latency-Aware HQA Cost Model
- **Prerequisites**: `V4-S06.P117.T03`.
- **Target Files / Crates**: `src/routing/modular/hqa.rs`.
- **API / Invariant Contract**: Extend `HqaConfig` with `LatencyAware` mode weighting migration costs by `InterCoreLink` hop latency (shortest-path sum over `ModularTopology` links) and link congestion penalty, strictly refusing `LatencyAware` mode (`MissingLinkLatency`) if any required inter-core link has `latency_ns == None` (Explicit Unknown Principle).
- **Tier 1 Command**: `cargo test --offline --test routing_modular hqa_latency`
- **Rollback / Fallback**: Require explicit hop-count mode when link latencies are absent; never substitute `0.0`.
- **Verifiable Checks**:
  - `V4-S06.P117.T04.C01`: Prefers lower-latency inter-core links on asymmetric `4`-core topologies.
  - `V4-S06.P117.T04.C02`: Fails closed when `LatencyAware` requested with `latency_ns: None`.
  - `V4-S06.P117.T04.C03`: Hop-count mode works identically on uncalibrated modular presets.
  - `V4-S06.P117.T04.C04`: Zero non-deterministic hash iteration.

### `V4-S06.P117.T05` — Add `HQA` & Hungarian Unit, Brute-Force Oracle & Property Tests
- **Prerequisites**: `V4-S06.P117.T04`.
- **Target Files / Crates**: `tests/routing_modular.rs`, `tests/routing/modular_hqa.rs`.
- **API / Invariant Contract**: Test Hungarian exactness vs. brute force, rectangular matrices, `2`/`4`/`8`-core HQA partitioning on QFT/GHZ/random circuits, capacity failure, and missing-latency refusal.
- **Tier 1 Command**: `cargo test --offline --test routing_modular`
- **Rollback / Fallback**: Fix any capacity or transfer-tracking edge case before Phase 118.
- **Verifiable Checks**:
  - `V4-S06.P117.T05.C01`: 200+ random matrices match brute-force optimal cost.
  - `V4-S06.P117.T05.C02`: `2`/`4`/`8`-core QFT and GHZ circuits partition legally with exact transfer ledger.
  - `V4-S06.P117.T05.C03`: Uncalibrated `LatencyAware` fails closed cleanly.
  - `V4-S06.P117.T05.C04`: Existing monolithic `tests/routing.rs` untouched and green.

### `V4-S06.P117.T06` — Phase 117 Tier 1 Verification Gate
- **Prerequisites**: `V4-S06.P117.T01`–`T05`.
- **Target Files / Crates**: `src/routing/modular/`, `tests/routing_modular.rs`.
- **API / Invariant Contract**: Pass `fmt`, `clippy -D warnings -W clippy::needless-late-init`, `--no-default-features`, and `routing_modular`.
- **Tier 1 Command**: `cargo fmt --check && cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init && cargo check --offline --no-default-features && cargo test --offline --test routing_modular`
- **Rollback / Fallback**: Resolve warnings or failures before Phase 118.
- **Verifiable Checks**:
  - `V4-S06.P117.T06.C01`: `fmt` and `clippy` clean.
  - `V4-S06.P117.T06.C02`: `--no-default-features` clean.
  - `V4-S06.P117.T06.C03`: `routing_modular` passes.
  - `V4-S06.P117.T06.C04`: Zero `unsafe` in `src/`.

---

## Phase 118 — `FGP-rOEE` Lookahead Partitioning & Intra-Core SABRE Co-Routing (`V4-S06.P118`)

### `V4-S06.P118.T01` — Implement `FgpRoeePartitioner` Lookahead Core Partitioning
- **Prerequisites**: `V4-S06.P117` complete.
- **Target Files / Crates**: `src/routing/modular/fgp_roee.rs`, `src/routing/modular/mod.rs`.
- **API / Invariant Contract**: Implement `FgpRoeePartitioner` using exponentially decayed lookahead interaction weights across future time slices (iteratively swapping qubit pairs between cores to minimize weighted cross-core edge cuts and migration count) with bounded iteration limit and deterministic tie-breaking.
- **Tier 1 Command**: `cargo test --offline --test routing_modular fgp_roee`
- **Rollback / Fallback**: Fall back to initial slice partition if no swap improves lookahead objective.
- **Verifiable Checks**:
  - `V4-S06.P118.T01.C01`: Matches or beats baseline HQA transfer count on structured QFT/QAOA/GHZ benchmarks.
  - `V4-S06.P118.T01.C02`: Respects per-core compute qubit capacities at every step.
  - `V4-S06.P118.T01.C03`: Deterministic under repeated execution.
  - `V4-S06.P118.T01.C04`: Respects configured decay factor and lookahead window.

### `V4-S06.P118.T02` — Implement Communication-Qubit Assignment & Inter-Core Transfer Lowering
- **Prerequisites**: `V4-S06.P118.T01`.
- **Target Files / Crates**: `src/routing/modular/co_router.rs`, `src/routing/modular/mod.rs`.
- **API / Invariant Contract**: Assign each `InterCoreTransfer` to a concrete `LinkId` and `(comm_src, comm_dst)` endpoint pair in `core_a.communication_qubits` / `core_b.communication_qubits`, emitting explicit tracked `IntraCoreSwap` + `InterCoreLinkTransfer` records with provenance.
- **Tier 1 Command**: `cargo test --offline --test routing_modular co_router`
- **Rollback / Fallback**: Fail closed with `ModularRoutingError::NoConnectingLink` on disconnected core graphs.
- **Verifiable Checks**:
  - `V4-S06.P118.T02.C01`: Every transfer references valid `communication_qubits` of its declared `LinkId`.
  - `V4-S06.P118.T02.C02`: Disconnected multi-core topology rejected fail-closed.
  - `V4-S06.P118.T02.C03`: Zero compute-qubit endpoint violations.
  - `V4-S06.P118.T02.C04`: Deterministic link/endpoint tie-breaking.

### `V4-S06.P118.T03` — Wire Intra-Core `FastTargetCache` / SABRE Co-Routing
- **Prerequisites**: `V4-S06.P118.T02`.
- **Target Files / Crates**: `src/routing/modular/co_router.rs`, `src/routing/sabre/fast.rs`.
- **API / Invariant Contract**: Extract per-core sub-`Target` views and route each slice's intra-core operations via existing `SabreBidirectionalRouter` / `FastTargetCache` while preserving full `initial_layout`, `final_layout`, intra-core SWAPs, and global phase across slice boundaries.
- **Tier 1 Command**: `cargo test --offline --test routing_modular intra_core`
- **Rollback / Fallback**: Keep `src/routing/sabre/fast.rs` monolithic path 100% byte-identical.
- **Verifiable Checks**:
  - `V4-S06.P118.T03.C01`: Every routed intra-core 2Q gate lies on a legal intra-core coupling edge.
  - `V4-S06.P118.T03.C02`: Exact injective `initial_layout` and `final_layout` maintained across all slices.
  - `V4-S06.P118.T03.C03`: Reuses existing `FastTargetCache` without duplicating SABRE heuristics.
  - `V4-S06.P118.T03.C04`: Zero regression on monolithic Phase 70 routing outputs.

### `V4-S06.P118.T04` — Implement Logical-Equivalent Modular Reconstruction & `< 1e-12` Verification Helper
- **Prerequisites**: `V4-S06.P118.T03`.
- **Target Files / Crates**: `src/routing/modular/co_router.rs`, `tests/routing/modular_co_routing.rs`.
- **API / Invariant Contract**: Lower verified inter-core `Teledata` transfers into exact logical state-transfer semantics (swap across `(comm_src, comm_dst)` virtual link or teleportation equivalence) and verify full $2^n$ statevector equivalence `< 1e-12` (including global phase and ADR-0001 clean ancillas) on small `2`/`3`-core modular chips.
- **Tier 1 Command**: `cargo test --offline --test routing_modular equiv`
- **Rollback / Fallback**: Fail verification if any layout mismatch or ancilla residual population appears.
- **Verifiable Checks**:
  - `V4-S06.P118.T04.C01`: `2`-core `4q`–`8q` QFT, GHZ, and random circuits verify `< 1e-12` with common global phase.
  - `V4-S06.P118.T04.C02`: Clean ancillas verified on full physical statevector (ADR-0001).
  - `V4-S06.P118.T04.C03`: Corrupted transfer endpoint fails equivalence check cleanly.
  - `V4-S06.P118.T04.C04`: Both `HQA` and `FGP-rOEE` pass exact equivalence.

### `V4-S06.P118.T05` — Add CLI Opt-In Flag & Modular Routing Report
- **Prerequisites**: `V4-S06.P118.T04`.
- **Target Files / Crates**: `src/routing/modular/co_router.rs`, `src/routing/mod.rs`, `src/lib.rs`.
- **API / Invariant Contract**: Expose `ModularRoutingConfig`, `ModularRoutingReport` (`partitioner`, `num_slices`, `intra_core_swaps`, `inter_core_transfers`, `epr_pairs_consumed`, `per_link_counts`), and `ModularRouter::route(circuit, target, config)` cleanly from `qcc::routing`.
- **Tier 1 Command**: `cargo test --offline --test routing_modular`
- **Rollback / Fallback**: Keep monolithic `CompilerPipeline` defaults untouched.
- **Verifiable Checks**:
  - `V4-S06.P118.T05.C01`: Report counts match emitted operations exactly.
  - `V4-S06.P118.T05.C02`: Deterministic report serialization via `serde_json`.
  - `V4-S06.P118.T05.C03`: Root `qcc` remains pure safe Rust.
  - `V4-S06.P118.T05.C04`: Public APIs carry rustdoc comments.

### `V4-S06.P118.T06` — Phase 118 Tier 1 Verification Gate
- **Prerequisites**: `V4-S06.P118.T01`–`T05`.
- **Target Files / Crates**: `src/routing/`, `tests/routing_modular.rs`.
- **API / Invariant Contract**: Pass `fmt`, `clippy -D warnings -W clippy::needless-late-init`, `--no-default-features`, and `routing_modular` + `routing` spot checks.
- **Tier 1 Command**: `cargo fmt --check && cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init && cargo check --offline --no-default-features && cargo test --offline --test routing_modular`
- **Rollback / Fallback**: Fix any discrepancy before Phase 119.
- **Verifiable Checks**:
  - `V4-S06.P118.T06.C01`: `fmt` and `clippy` clean.
  - `V4-S06.P118.T06.C02`: `--no-default-features` clean.
  - `V4-S06.P118.T06.C03`: `routing_modular` passes.
  - `V4-S06.P118.T06.C04`: Zero `unsafe` in `src/`.

---

## Phase 119 — EPR Link-Contention Scheduler & Missing-Duration Refusal (`V4-S06.P119`)

### `V4-S06.P119.T01` — Add `ResourceId::InterCoreLink(u32)` & Propagate Exhaustive Matches
- **Prerequisites**: `V4-S06.P118` complete.
- **Target Files / Crates**: `src/target/resources.rs`, `src/scheduler/timeline.rs`, `src/scheduler/resource_calendar.rs`, `src/scheduler/resource_constraints.rs`, `src/scheduler/validator.rs`.
- **API / Invariant Contract**: Add `ResourceId::InterCoreLink(u32)` mapping 1-to-1 to `LinkId(u32)`, populate capacity limits from `ModularTopology::links`, validate link existence against `Target::modular_topology`, and propagate timeline lane rendering without altering monolithic resource behavior.
- **Tier 1 Command**: `cargo test --offline --test scheduler_resources --test target_timing`
- **Rollback / Fallback**: Keep monolithic `ResourceModel` JSON untouched when no inter-core links exist.
- **Verifiable Checks**:
  - `V4-S06.P119.T01.C01`: Zero compiler warnings on exhaustive `ResourceId` matches.
  - `V4-S06.P119.T01.C02`: Unknown `InterCoreLink` ID rejected on `ResourceModel::validate()`.
  - `V4-S06.P119.T01.C03`: Existing monolithic scheduler tests pass unchanged.
  - `V4-S06.P119.T01.C04`: `TimelineData` renders dedicated link lanes deterministically.

### `V4-S06.P119.T02` — Implement `InterCoreLinkScheduler` With Explicit Capacity Contention
- **Prerequisites**: `V4-S06.P119.T01`.
- **Target Files / Crates**: `src/scheduler/inter_core.rs`, `src/scheduler/mod.rs`, `src/lib.rs`.
- **API / Invariant Contract**: Implement `schedule_modular_transfers(plan, target)` reusing `ResourceCalendar` to reserve `InterCoreLink(link_id.0)` and both `(comm_src, comm_dst)` communication qubit intervals simultaneously, serializing/staggering concurrent transfers whenever `active == link.capacity` while preserving DAG slice dependencies.
- **Tier 1 Command**: `cargo test --offline --test scheduler_modular contention`
- **Rollback / Fallback**: Return `ScheduleError::Conflict` if manual fixed start times exceed link capacity.
- **Verifiable Checks**:
  - `V4-S06.P119.T02.C01`: `capacity = 1` strictly serializes two concurrent transfers on the same link.
  - `V4-S06.P119.T02.C02`: `capacity = 2` allows two parallel transfers on distinct comm-qubit pairs and delays the third.
  - `V4-S06.P119.T02.C03`: Shared communication qubit contention always serialized regardless of link capacity.
  - `V4-S06.P119.T02.C04`: Schedule makespan matches analytical critical path + contention delays.

### `V4-S06.P119.T03` — Enforce Explicit Unknown Missing-Duration Refusal (`None` -> Error)
- **Prerequisites**: `V4-S06.P119.T02`.
- **Target Files / Crates**: `src/scheduler/inter_core.rs`, `src/scheduler/validator.rs`.
- **API / Invariant Contract**: Refuse scheduling any inter-core transfer whose `InterCoreLink::latency_ns` is `None` (returning `ScheduleError::UnknownDuration`), and refuse scheduling intra-core gates with missing durations — **never** fabricating `0.0` or default link latency.
- **Tier 1 Command**: `cargo test --offline --test scheduler_modular unknown_duration`
- **Rollback / Fallback**: Provide separate opt-in hop/cycle abstract slot index report without masquerading as nanoseconds.
- **Verifiable Checks**:
  - `V4-S06.P119.T03.C01`: Missing `latency_ns` returns `ScheduleError::UnknownDuration`.
  - `V4-S06.P119.T03.C02`: Explicit `latency_ns: Some(0.0)` is allowed only when explicitly declared.
  - `V4-S06.P119.T03.C03`: Partial link calibration fails closed when an uncalibrated link is actually used.
  - `V4-S06.P119.T03.C04`: Unused uncalibrated links do not trigger false failures.

### `V4-S06.P119.T04` — Extend `ScheduleValidator` for Inter-Core Link & Endpoint Contention
- **Prerequisites**: `V4-S06.P119.T02`–`T03`.
- **Target Files / Crates**: `src/scheduler/validator.rs`, `src/scheduler/inter_core.rs`.
- **API / Invariant Contract**: Independently verify every scheduled modular timeline has: (1) zero overlapping reservations on the same communication qubit, (2) peak concurrent reservations on `InterCoreLink(id)` `<= link.capacity` at every timestamp, (3) positive/declared duration matching `InterCoreLink::latency_ns`, and (4) causal precedence across every transfer producer/consumer.
- **Tier 1 Command**: `cargo test --offline --test scheduler_modular validator`
- **Rollback / Fallback**: Return structured `ScheduleValidationError` pinpointing offending transfer IDs and link.
- **Verifiable Checks**:
  - `V4-S06.P119.T04.C01`: Injected over-capacity overlap caught cleanly.
  - `V4-S06.P119.T04.C02`: Injected comm-qubit collision caught cleanly.
  - `V4-S06.P119.T04.C03`: Injected dependency inversion caught cleanly.
  - `V4-S06.P119.T04.C04`: Valid schedules pass with zero errors.

### `V4-S06.P119.T05` — Add Modular Scheduling, Contention & Fault-Injection Tests
- **Prerequisites**: `V4-S06.P119.T04`.
- **Target Files / Crates**: `tests/scheduler_modular.rs`.
- **API / Invariant Contract**: Cover `capacity = 1, 2, 4`, asymmetric latencies, multi-hop transfers, partial calibration refusal, and `3` validator fault injections (over-capacity, comm-qubit clash, duration mismatch).
- **Tier 1 Command**: `cargo test --offline --test scheduler_modular`
- **Rollback / Fallback**: Resolve edge cases before Phase 120.
- **Verifiable Checks**:
  - `V4-S06.P119.T05.C01`: `100%` of generated modular schedules pass independent validator.
  - `V4-S06.P119.T05.C02`: `3/3` fault injections caught.
  - `V4-S06.P119.T05.C03`: Deterministic timelines across repeated runs.
  - `V4-S06.P119.T05.C04`: Zero regression on existing `scheduler_*` suites.

### `V4-S06.P119.T06` — Phase 119 Tier 1 Verification Gate
- **Prerequisites**: `V4-S06.P119.T01`–`T05`.
- **Target Files / Crates**: `src/scheduler/`, `src/target/resources.rs`, `tests/scheduler_modular.rs`.
- **API / Invariant Contract**: Pass `fmt`, `clippy -D warnings -W clippy::needless-late-init`, `--no-default-features`, and `scheduler_modular` + `scheduler_resources`.
- **Tier 1 Command**: `cargo fmt --check && cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init && cargo check --offline --no-default-features && cargo test --offline --test scheduler_modular --test scheduler_resources`
- **Rollback / Fallback**: Fix before starting Phase 120.
- **Verifiable Checks**:
  - `V4-S06.P119.T06.C01`: `fmt` and `clippy` clean.
  - `V4-S06.P119.T06.C02`: `--no-default-features` clean.
  - `V4-S06.P119.T06.C03`: `scheduler_modular` and `scheduler_resources` pass.
  - `V4-S06.P119.T06.C04`: Zero `unsafe` in `src/`.

---

## Phase 120 — Zoned Neutral-Atom `ReconfigurableMapper`, `AtomShuttlingPlanner` & AOD Validator (`V4-S06.P120`)

### `V4-S06.P120.T01` — Define `ReconfigurableMapper` & `AtomShuttlingPlanner` Reference Traits
- **Prerequisites**: `V4-S06.P119` complete.
- **Target Files / Crates**: `src/routing/zoned/mod.rs`, `src/routing/zoned/traits.rs`, `src/routing/mod.rs`, `src/lib.rs`.
- **API / Invariant Contract**: Define provider-neutral traits `ReconfigurableMapper` and `AtomShuttlingPlanner` along with `AtomMove`, `AodMoveBatch`, `ShuttlingStage`, `ShuttlingPlan`, and `ZonedRoutingError` using `BTreeMap`/`BTreeSet` and deterministic `serde`.
- **Tier 1 Command**: `cargo test --offline --test routing_zoned traits`
- **Rollback / Fallback**: Fail closed on non-zoned targets (`ZonedRoutingError::NotZonedTarget`).
- **Verifiable Checks**:
  - `V4-S06.P120.T01.C01`: Traits compile cleanly with rustdoc and zero external deps.
  - `V4-S06.P120.T01.C02`: `ShuttlingPlan` serializes deterministically via `serde_json`.
  - `V4-S06.P120.T01.C03`: Non-zoned targets fail closed.
  - `V4-S06.P120.T01.C04`: Zero `unsafe` in `src/`.

### `V4-S06.P120.T02` — Implement Strict AOD Non-Crossing Row/Column Validator
- **Prerequisites**: `V4-S06.P120.T01`.
- **Target Files / Crates**: `src/routing/zoned/aod_validator.rs`, `src/routing/zoned/mod.rs`.
- **API / Invariant Contract**: Implement `validate_aod_batch(batch, aod_constraints, atom_positions)` enforcing: (1) strict row-order preservation (no two AOD rows cross or merge unless allowed), (2) strict column-order preservation (no two AOD columns cross or merge), (3) minimum inter-atom spacing (`min_spacing_um`) at start/end when `Some`, (4) maximum shuttling speed (`max_shuttling_speed_um_per_us`) when both speed and duration are `Some`, and (5) no two atoms occupying the same destination coordinate.
- **Tier 1 Command**: `cargo test --offline --test routing_zoned aod_validator`
- **Rollback / Fallback**: Return structured `AodViolation` identifying offending atom pairs and axis.
- **Verifiable Checks**:
  - `V4-S06.P120.T02.C01`: Row crossing and column crossing both rejected fail-closed.
  - `V4-S06.P120.T02.C02`: Minimum spacing and destination collision violations rejected.
  - `V4-S06.P120.T02.C03`: Speed check skipped cleanly when speed or duration is `None` (no fabricated values).
  - `V4-S06.P120.T02.C04`: Valid parallel rectangular grid translations accepted.

### `V4-S06.P120.T03` — Implement Reference `GreedyZonedMapper` & `LayeredShuttlingPlanner`
- **Prerequisites**: `V4-S06.P120.T02`.
- **Target Files / Crates**: `src/routing/zoned/planner.rs`, `src/routing/zoned/mod.rs`.
- **API / Invariant Contract**: Implement deterministic reference `GreedyZonedMapper` and `LayeredShuttlingPlanner` staging active 2Q gate pairs from `Storage` -> `Entangling` (pairing adjacent entangling sites without exceeding `Entangling` zone capacity), splitting crossing moves into separate conflict-free `AodMoveBatch` layers, returning idle atoms to `Storage`, and moving measured qubits to `Readout`.
- **Tier 1 Command**: `cargo test --offline --test routing_zoned planner`
- **Rollback / Fallback**: Decompose any crossing candidate into single-row/single-column non-crossing batches so planning always terminates cleanly.
- **Verifiable Checks**:
  - `V4-S06.P120.T03.C01`: `100%` of emitted `AodMoveBatch`es pass `validate_aod_batch`.
  - `V4-S06.P120.T03.C02`: Zone capacities never exceeded during any stage.
  - `V4-S06.P120.T03.C03`: Every 2Q gate executes inside `Entangling` zone on distinct paired sites.
  - `V4-S06.P120.T03.C04`: Deterministic output across repeated executions.

### `V4-S06.P120.T04` — Integrate Optional `ZonedArchitecture` Validation & Round-Trip Tests
- **Prerequisites**: `V4-S06.P120.T03`.
- **Target Files / Crates**: `src/routing/zoned/planner.rs`, `tests/routing_zoned.rs`.
- **API / Invariant Contract**: Verify end-to-end zoned planning on `zoned_neutral_atom_target` for GHZ, QFT, and random layered circuits, checking exact logical-atom conservation (no lost or duplicated atoms), zone-capacity compliance, and optional duration propagation (`None` when target omits `shuttle_transfer_duration_ns`).
- **Tier 1 Command**: `cargo test --offline --test routing_zoned`
- **Rollback / Fallback**: Fail closed on atom conservation mismatch or missing site coordinates.
- **Verifiable Checks**:
  - `V4-S06.P120.T04.C01`: Atom bijection conserved across every stage (`Storage -> Entangling -> Storage -> Readout`).
  - `V4-S06.P120.T04.C02`: Missing shuttling duration stays `None` in `ShuttlingPlan`.
  - `V4-S06.P120.T04.C03`: Multi-layer crossing circuits cleanly split into conflict-free batches.
  - `V4-S06.P120.T04.C04`: `zoned_neutral_atom_target` JSON round-trips with full `ShuttlingPlan` compatibility.

### `V4-S06.P120.T05` — Add Adversarial AOD Fault-Injection & Property Tests
- **Prerequisites**: `V4-S06.P120.T04`.
- **Target Files / Crates**: `tests/routing_zoned.rs`.
- **API / Invariant Contract**: Test `5` AOD fault injections (row inversion, column inversion, row merge, destination collision, spacing breach) plus randomized multi-layer circuit planning confirming `0` unvalidated batches.
- **Tier 1 Command**: `cargo test --offline --test routing_zoned`
- **Rollback / Fallback**: Tighten validator predicate on any missed fault.
- **Verifiable Checks**:
  - `V4-S06.P120.T05.C01`: `5/5` AOD fault injections caught cleanly.
  - `V4-S06.P120.T05.C02`: Randomized planning produces `0` invalid batches.
  - `V4-S06.P120.T05.C03`: Zero regressions on monolithic or modular tests.
  - `V4-S06.P120.T05.C04`: Public APIs documented cleanly.

### `V4-S06.P120.T06` — Phase 120 Tier 1 Verification Gate
- **Prerequisites**: `V4-S06.P120.T01`–`T05`.
- **Target Files / Crates**: `src/routing/zoned/`, `tests/routing_zoned.rs`.
- **API / Invariant Contract**: Pass `fmt`, `clippy -D warnings -W clippy::needless-late-init`, `--no-default-features`, and `routing_zoned`.
- **Tier 1 Command**: `cargo fmt --check && cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init && cargo check --offline --no-default-features && cargo test --offline --test routing_zoned`
- **Rollback / Fallback**: Fix before Phase 121.
- **Verifiable Checks**:
  - `V4-S06.P120.T06.C01`: `fmt` and `clippy` clean.
  - `V4-S06.P120.T06.C02`: `--no-default-features` clean.
  - `V4-S06.P120.T06.C03`: `routing_zoned` passes.
  - `V4-S06.P120.T06.C04`: Zero `unsafe` in `src/`.

---

## Phase 121 — `2`/`4`/`8`-Core Benchmarks, Bump to `0.8.5`, Tier 2 Release Gate & Tag `v0.8.5` (`V4-S06.P121`)

### `V4-S06.P121.T01` — Run Uncontended `2`/`4`/`8`-Core & Neutral-Atom Benchmarks
- **Prerequisites**: `V4-S06.P120` complete.
- **Target Files / Crates**: `target/v4_s06_v085_bench/` (untracked).
- **API / Invariant Contract**: Benchmark `HQA` vs `FGP-rOEE` across `2`/`4`/`8`-core modular chips (inter-core transfers, EPR pairs, intra-core SWAPs, scheduled makespan with contention, compile ms), neutral-atom `LayeredShuttlingPlanner` (AOD batch count, move count, zone utilization), and static Phase 70 regression check.
- **Tier 1 Command**: `cargo run --release --offline --example v4_s06_bench || ./target/release/qcc --version`
- **Rollback / Fallback**: Document honest HQA vs `FGP-rOEE` trade-offs without cherry-picking.
- **Verifiable Checks**:
  - `V4-S06.P121.T01.C01`: All `2`/`4`/`8`-core schedules conflict-free and validated.
  - `V4-S06.P121.T01.C02`: All neutral-atom shuttling plans pass AOD non-crossing validation.
  - `V4-S06.P121.T01.C03`: Static Phase 70 `O2` (`293 CX / d 601`) regression clean.
  - `V4-S06.P121.T01.C04`: Benchmark JSON saved untracked under `target/v4_s06_v085_bench/`.

### `V4-S06.P121.T02` — Bump Versions to `0.8.5` & Rebuild Release Artifacts
- **Prerequisites**: `V4-S06.P121.T01`.
- **Target Files / Crates**: `Cargo.toml`, `Cargo.lock`, `crates/qcc-python/Cargo.toml`, `crates/qcc-python/Cargo.lock`, `crates/qcc-python/pyproject.toml`.
- **API / Invariant Contract**: Bump `0.8.0` → `0.8.5` and rebuild `./target/release/qcc` + `.venv` `qcc-py` offline.
- **Tier 1 Command**: `cargo build --release --offline && ./target/release/qcc --version`
- **Rollback / Fallback**: Revert bump if lockfile sync fails.
- **Verifiable Checks**:
  - `V4-S06.P121.T02.C01`: `./target/release/qcc --version` prints `qcc 0.8.5`.
  - `V4-S06.P121.T02.C02`: `qcc-py` reports `0.8.5`.
  - `V4-S06.P121.T02.C03`: Offline `maturin develop --release` succeeds.
  - `V4-S06.P121.T02.C04`: Zero hardcoded `0.8.0` assertions left.

### `V4-S06.P121.T03` — Update `README.md`, `ADR-0013`, `S06_tasks.md` & `progress.md`
- **Prerequisites**: `V4-S06.P121.T01`–`T02`.
- **Target Files / Crates**: `README.md`, `docs/decisions/ADR-0013-modular-multicore-neutral-atom.md`, `docs/roadmap/v4/S06_tasks.md`, `docs/project-state/progress.md`.
- **API / Invariant Contract**: Record verified `V4-S06` commit ledger, benchmark tables, honest trade-offs, and Tier 2 numbers.
- **Tier 1 Command**: `git diff --stat`
- **Rollback / Fallback**: Sync docs with final Tier 2 output before committing.
- **Verifiable Checks**:
  - `V4-S06.P121.T03.C01`: `README.md` matches benchmark JSON verbatim.
  - `V4-S06.P121.T03.C02`: `ADR-0013` records final `v0.8.5` status and evidence.
  - `V4-S06.P121.T03.C03`: `S06_tasks.md` marks `P116–P121` completed with hashes.
  - `V4-S06.P121.T03.C04`: `progress.md` updated only with verified evidence.

### `V4-S06.P121.T04` — Run Full Tier 2 Release Gate
- **Prerequisites**: `V4-S06.P121.T02`–`T03`.
- **Target Files / Crates**: Entire repository + `crates/qcc-python/` + `tools/independent_oracle/`.
- **API / Invariant Contract**: Pass `fmt`, `clippy` (root + `qcc-python`), `--no-default-features`, `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps`, full `cargo test --offline`, full `pytest`, fractional + `O3` + dynamic oracles, `ci_check.py --stage core`, `ci_check.py --stage campaign`, and `0` `unsafe`.
- **Tier 1 Command**: `cargo fmt --check && cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init && cargo test --offline`
- **Rollback / Fallback**: Hold `v0.8.5` tag on any failure.
- **Verifiable Checks**:
  - `V4-S06.P121.T04.C01`: Zero failures across all Rust test binaries + doc-tests.
  - `V4-S06.P121.T04.C02`: `cargo doc --no-deps` clean with zero warnings.
  - `V4-S06.P121.T04.C03`: `pytest`, all 3 independent oracles, and `ci_check.py` `core`/`campaign` pass.
  - `V4-S06.P121.T04.C04`: Zero `unsafe` in `src/` and `crates/qcc-python/src/`.

### `V4-S06.P121.T05` — Clean-Tree Audit & Root Pure-Rust Isolation Check
- **Prerequisites**: `V4-S06.P121.T04`.
- **Target Files / Crates**: `Cargo.toml`, `git status`.
- **API / Invariant Contract**: Confirm root `Cargo.toml` has zero Python/PyO3/Qiskit deps, zero new external crates added across `V4-S06`, and no `target/` artifacts staged.
- **Tier 1 Command**: `git status -s && (grep -nE "pyo3|python|qiskit" Cargo.toml || echo "ROOT_PURE_RUST")`
- **Rollback / Fallback**: Unstage any stray file before commit.
- **Verifiable Checks**:
  - `V4-S06.P121.T05.C01`: Root `Cargo.toml` pure Rust.
  - `V4-S06.P121.T05.C02`: Zero unauthorized external crates added.
  - `V4-S06.P121.T05.C03`: Zero `target/` artifacts tracked.
  - `V4-S06.P121.T05.C04`: Clean `git diff --check`.

### `V4-S06.P121.T06` — Local Release Commit & Annotated Tag `v0.8.5`
- **Prerequisites**: `V4-S06.P121.T05`.
- **Target Files / Crates**: Git metadata (local only; no unrequested push).
- **API / Invariant Contract**: Commit `v0.8.5` locally, create annotated tag `v0.8.5`, verify clean `git status`, and stop for review.
- **Tier 1 Command**: `git status -s && git show v0.8.5 --no-patch`
- **Rollback / Fallback**: Hold tag if any check fails.
- **Verifiable Checks**:
  - `V4-S06.P121.T06.C01`: Working tree clean after commit.
  - `V4-S06.P121.T06.C02`: Annotated tag `v0.8.5` points to release commit.
  - `V4-S06.P121.T06.C03`: Commit/tag messages accurately summarize `V4-S06`.
  - `V4-S06.P121.T06.C04`: No unrequested `git push` executed.

---

## Stage `V4-S06` Completion Ledger (`v0.8.5`)

| Phase | Commit | Summary | Status |
|:---:|:---:|---|:---:|
| `V4-S06.P116` | `b9aa226` | `ADR-0013`, `S06_tasks.md` (`36` tasks / `144` checks), `ModularTopology`, and `ZonedArchitecture` models | **Completed** |
| `V4-S06.P117` | `04adafb` | Pure-Rust `O(k^3)` Kuhn–Munkres solver (`240/240` `i64`, `220/220` `f64`) and latency-aware `HQA` partitioner | **Completed** |
| `V4-S06.P118` | `6548bb0` | `FGP-rOEE` lookahead partitioner, intra-core `FastTargetCache`/SABRE co-routing, `20/20` `< 1e-12` equivalence | **Completed** |
| `V4-S06.P119` | `d23beb2` | `ResourceId::InterCoreLink(u32)`, link-contention scheduler, sweep-line validator (`4/4` faults caught) | **Completed** |
| `V4-S06.P120` | `93eb199` | `ReconfigurableMapper`, `AtomShuttlingPlanner`, AOD non-crossing validator (`10/10` faults caught) | **Completed** |
| `V4-S06.P121` | `v0.8.5` | Release bump `0.8.5`, uncontended `2`/`4`/`8`-core + zoned + Phase 70 benchmarks, docs refresh, rustdoc link fix, Tier 2 Gate (`1,794/0/0` across `53` entries, `27/27` `pytest`, `13/13` oracles, `core`/`campaign` PASS), local tag `v0.8.5` | **Completed** |
