# ADR-0013: Multi-Core Modular Topology, Link-Contention Scheduling & Zoned Neutral-Atom Architecture Hooks

- **Status**: Accepted (Stage `V4-S06`, `v0.8.5` — Phase 116 contract frozen; Phases 117–121 scheduled)
- **Date**: 2026-12-20
- **Deciders**: QCC Core Engineering
- **Extends**: Hardware target model (`src/target/`), routing (`src/routing/`), and resource-constrained scheduling (`src/scheduler/`). Preserves `ADR-0001` (clean ancillas) and Explicit Unknown Principle (`None` != `0.0`).

---

## 1. Context

Through `v0.8.0` (`Stage V4-S05`), QCC's [`Target`](../../src/target/model.rs) models monolithic single-chip devices with optional calibration, timing, resource constraints, and dynamic control-flow capabilities. Two emerging hardware paradigms require first-class architectural descriptions without perturbing monolithic targets or breaking established compilation paths:

1. **Modular Multi-Core Quantum Processors** (distributed superconducting/trapped-ion/photonic chips): Multiple disjoint cores connected by limited-capacity inter-core links (`telegate`, `teledata`, or EPR-pair distribution) accessed exclusively through designated communication qubits, requiring partitioning (`HQA`, `FGP-rOEE`) and explicit link-contention scheduling.
2. **Zoned Neutral-Atom Architectures** (reconfigurable tweezer arrays): Physical qubit sites partitioned into functional zones (`Storage`, `Entangling`, `Readout`, `Reservoir`) with acousto-optic deflector (`AOD`) row/column non-crossing movement constraints.

---

## 2. Decisions

### 2.1 Strictly Additive Optional Fields on `Target` (Zero Monolithic Impact)

We extend `Target` (`src/target/model.rs`) with two optional fields:

```rust
#[serde(default, skip_serializing_if = "Option::is_none")]
pub modular_topology: Option<ModularTopology>,

#[serde(default, skip_serializing_if = "Option::is_none")]
pub zoned_architecture: Option<ZonedArchitecture>,
```

- **Monolithic Invariant**: Existing monolithic targets leave both fields `None`, omit them completely during JSON serialization (byte-identical JSON), and experience zero behavioral or latency changes across static (`O0`–`O3`), calibrated (`max-fidelity`, `DD`), fractional Heron, MCMR, and dynamic pipelines.
- **Deterministic Collections**: All maps/sets use `BTreeMap`/`BTreeSet` (never `HashMap`/`HashSet`).
- **Explicit Unknown Principle**: Every optional duration, latency, error estimate, bound, capacity, spacing, and shuttling speed stays `Option<f64>` / `Option<usize>` (`None` = unknown, **never** coerced to `0.0`).

### 2.2 Frozen `ModularTopology` Contract (`src/target/modular.rs`)

- **Identifiers & Roles**:
  - `CoreId(pub u32)`: strongly typed core identifier.
  - `LinkId(pub u32)`: strongly typed inter-core link identifier.
  - `CoreQubitRole::{Compute, Communication}`: explicit role separation.
  - `InterCoreLinkKind::{Telegate, Teledata, EprPair}`: link communication primitive.
- **Structs**:
  - `CoreDescriptor { id: CoreId, name: String, compute_qubits: BTreeSet<PhysicalQubitId>, communication_qubits: BTreeSet<PhysicalQubitId> }`
  - `InterCoreLink { id: LinkId, core_a: CoreId, core_b: CoreId, endpoints_a: BTreeSet<PhysicalQubitId>, endpoints_b: BTreeSet<PhysicalQubitId>, kind: InterCoreLinkKind, capacity: usize, latency_ns: Option<f64>, error_estimate: Option<f64>, provenance: Option<Provenance> }`
  - `ModularTopology { cores: BTreeMap<CoreId, CoreDescriptor>, links: BTreeMap<LinkId, InterCoreLink> }`
- **Fail-Closed Validation (`ModularTopology::validate(num_qubits)`)**:
  1. `cores` must be non-empty.
  2. Map keys must match `core.id` and `link.id`.
  3. Every core must contain at least one qubit (`compute_qubits ∪ communication_qubits != ∅`).
  4. Every physical qubit index in every core must satisfy `< num_qubits`.
  5. Within each core, `compute_qubits ∩ communication_qubits == ∅`.
  6. Across all cores, ownership forms a **disjoint complete partition** of `0..num_qubits` (every physical qubit belongs to exactly one core).
  7. Every `InterCoreLink` must:
     - Connect two distinct declared cores (`core_a != core_b`).
     - Have `capacity >= 1`.
     - Have non-empty `endpoints_a` and `endpoints_b`.
     - Restrict `endpoints_a ⊆ cores[core_a].communication_qubits` and `endpoints_b ⊆ cores[core_b].communication_qubits`.
     - If `latency_ns: Some(v)`, enforce `v.is_finite() && v >= 0.0`.
     - If `error_estimate: Some(e)`, enforce `e.is_finite() && (0.0..=1.0).contains(&e)`.
- **Coupling Isolation Helper**: `validate_coupling_isolation(&self, coupling: &CouplingGraph)` reports any native coupling edge connecting qubits in distinct cores (used by modular presets and Phases 117–119).

### 2.3 Frozen `ZonedArchitecture` Contract (`src/target/zoned.rs`)

- **Identifiers & Kinds**:
  - `ZoneId(pub u32)`: strongly typed zone identifier.
  - `ZoneKind::{Storage, Entangling, Readout, Reservoir}`.
- **Structs**:
  - `ZoneRect { x_min: f64, y_min: f64, x_max: f64, y_max: f64 }` (finite, strict `x_min < x_max`, `y_min < y_max`; touching boundaries allowed, overlapping interiors rejected).
  - `SiteCoordinate { x_um: f64, y_um: f64 }` (finite micrometer coordinates).
  - `ZoneDescriptor { id: ZoneId, name: String, kind: ZoneKind, bounds: Option<ZoneRect>, capacity: Option<usize>, sites: BTreeSet<PhysicalQubitId> }`.
  - `AodConstraints { num_rows: usize, num_cols: usize, min_spacing_um: Option<f64>, max_shuttling_speed_um_per_us: Option<f64>, preserve_order: bool, allow_row_crossing: bool, allow_col_crossing: bool }`.
  - `ZonedArchitecture { zones: BTreeMap<ZoneId, ZoneDescriptor>, aod: Option<AodConstraints>, site_coordinates: BTreeMap<PhysicalQubitId, SiteCoordinate>, entangling_duration_ns: Option<f64>, shuttle_transfer_duration_ns: Option<f64>, provenance: Option<Provenance> }`.
- **Fail-Closed Validation (`ZonedArchitecture::validate(num_qubits)`)**:
  1. `zones` must be non-empty; map keys must match `zone.id`.
  2. Every site qubit index must satisfy `< num_qubits`.
  3. Home-zone site assignments must be pairwise disjoint across zones.
  4. If `capacity: Some(cap)`, enforce `cap >= 1` and `sites.len() <= cap`.
  5. If `bounds: Some(rect)`, enforce finite `x_min < x_max` and `y_min < y_max`; no two distinct zones' rectangles may have strictly overlapping interiors.
  6. Every key in `site_coordinates` must satisfy `< num_qubits`, with finite `(x_um, y_um)`; if that qubit's home zone defines `bounds: Some(rect)`, the coordinate must lie inside `rect` (inclusive boundary).
  7. If `aod: Some(aod)`, enforce `num_rows >= 1`, `num_cols >= 1`, optional `min_spacing_um > 0.0` (finite), and optional `max_shuttling_speed_um_per_us > 0.0` (finite).
  8. Optional `entangling_duration_ns` and `shuttle_transfer_duration_ns`, when `Some`, must be finite and `>= 0.0`.

### 2.4 Downstream Stage `V4-S06` Contracts (Phases 117–120)

- **Phase 117 (`HQA` & Hungarian Solver)**:
  - Fixed-point `i64` `O(k^3)` Kuhn–Munkres solver (zero floating-point dual drift, deterministic tie-breaking).
  - Time-slice partitioning ensures every 2Q gate executes with both logical qubits co-located on one core without exceeding `compute_qubits.len()`.
  - `LatencyAware` mode fails closed if any required inter-core link has `latency_ns == None`.
- **Phase 118 (`FGP-rOEE` & Co-Routing)**:
  - Lookahead exponentially decayed edge-cut minimization iteratively swaps logical qubits across cores with bounded deterministic iterations.
  - Intra-core routing reuses existing `SabreBidirectionalRouter` / `FastTargetCache` per core slice without duplicating heuristics.
  - Small `2`/`3`-core modular circuits verify `< 1e-12` statevector equivalence including common global phase and `ADR-0001` clean ancillas.
- **Phase 119 (EPR Link-Contention Scheduling)**:
  - Extends `ResourceId` with `InterCoreLink(u32)` backed by `ModularTopology::links`.
  - Enforces simultaneous reservation of `InterCoreLink(id)` (up to `capacity`) and both communication qubit endpoints.
  - Missing `latency_ns` on any used link MUST fail closed with `ScheduleError::UnknownDuration` (never fabricated `0.0`).
- **Phase 120 (Neutral-Atom Shuttling & AOD Validator)**:
  - Provider-neutral traits `ReconfigurableMapper` and `AtomShuttlingPlanner`.
  - Strict `validate_aod_batch` rejects row crossings, column crossings, destination collisions, `min_spacing_um` violations, and `max_shuttling_speed_um_per_us` violations (skipping optional spacing/speed checks only when explicitly `None`).

---

## 3. Consequences

### Positive
- Zero impact on existing monolithic targets, serialization snapshots, and `v0.8.0` compilation pipelines.
- Clean pure-safe-Rust abstractions with zero new external crates and strict fail-closed validation.
- Deterministic `BTreeMap`/`BTreeSet` representation guarantees reproducible JSON and downstream partitioning/scheduling.

### Trade-offs
- Requiring a complete disjoint core partition (`0..num_qubits`) in `ModularTopology::validate` rejects targets with unowned spare qubits; callers representing unusable/faulty hardware should omit them from `num_qubits` or place them in a dedicated inactive zone/core.
- `Target::operations` remains free to describe intra-core or virtual capabilities independently; cross-core coupling isolation is verified explicitly via `validate_coupling_isolation` rather than implicitly mutating `operations`.
