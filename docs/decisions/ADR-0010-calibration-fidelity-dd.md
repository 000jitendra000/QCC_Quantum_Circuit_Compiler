# ADR-0010: Calibration Provenance, Pairwise Crosstalk, Fidelity Routing & `BoxOp`/Stretch DD Semantics

- **Status**: Accepted & Implemented (`v0.7.0`, Stage `V4-S03`, Phases 98–103)
- **Date**: 2026-12-19
- **Deciders**: QCC Core Engineering
- **Extends**: Extends existing `TargetCalibration` (`src/target/calibration.rs`), `MetricValue<T>` (`src/target/metrics.rs`), `ADR-0001` (clean ancillas), and `QccIR` basic-block DAGs (`src/ir/`).

---

## 1. Context

Through `v0.6.5` (Stages `V4-S01` and `V4-S02`), QCC models calibration records via `Option<f64>` fields on `QubitCalibration` and `TupleCalibration`, and already ships `target::metrics::MetricValue<T>` (`Measured`, `Estimated`, `Absent`). However:

1. **No Pairwise Static `ZZ` / Exchange Crosstalk Model**: `TargetCalibration` has no storage for sparse pairwise coupling crosstalk (`zz_crosstalk_hz`), making crosstalk-aware diagnostics and post-routing subgraph scoring impossible.
2. **Missing Provenance Tagging on `Option<f64>` Records**: Callers cannot distinguish whether a populated `t1`, `t2`, `readout_error`, `duration`, or `error_estimate` came from an empirical measurement (`Measured`) or a nominal/datasheet estimate (`Estimated`) without inspecting free-form `Provenance::method` strings.
3. **No First-Class Timing-Region / Stretch-Delay Boundaries in `QccIR`**: Future Dynamical Decoupling (`DD-4` / `XY4`) and timing-constrained pulse sections require immutable opaque boundaries carrying explicit duration units (`ns` vs `dt`) or symbolic stretch specs (`Stretch { id, weight }`). Without strict equality semantics across unit, duration, and attribute fields, compilers risk reproducing the classic Qiskit 2.1 `BoxOp` equality bug or accidentally merging/cancelling gates across protected timing regions.

---

## 2. Decisions

### 2.1 Reuse & Extend `target::metrics::MetricValue<T>` (Explicit Unknown Principle)

QCC **reuses** its existing tri-state `crate::target::metrics::MetricValue<T>` (`Measured { value, provenance }`, `Estimated { value, provenance }`, `Absent`) rather than introducing a duplicate enum:

- `Absent` is the authoritative representation of unknown/uncalibrated data (synonymous with `MetricValue::Unknown` in design prose).
- Adds `pub const fn is_known(&self) -> bool { !self.is_absent() }` alongside existing `is_absent()`, `is_measured()`, `is_estimated()`, `value()`, `provenance()`, and `kind()`.
- **Backward Compatibility**: Existing `Option<f64>` fields on `QubitCalibration` and `TupleCalibration` are preserved verbatim so all current callers and JSON schemas continue working unchanged. Optional `metric_kind: Option<MetricKind>` tags (defaulting to `None`, skipped when absent in serde) and `MetricValue<f64>` accessor helpers (`t1_metric()`, `t2_metric()`, `readout_error_metric()`, `duration_metric()`, `error_metric()`) expose typed provenance without breaking existing APIs.
- **Strict `None` / `Absent` Propagation**: Missing `T1`, `T2`, `readout_error`, gate error, duration, or crosstalk **always** remains `None` / `MetricValue::Absent`, never coerced to `0.0`. Freshness validation continues using `Provenance::validate_freshness(reference_timestamp, max_age_seconds, context)`.

### 2.2 Sparse Pairwise `zz_crosstalk_hz` Storage

`TargetCalibration` is extended additively with:

```rust
pub zz_crosstalk_hz: BTreeMap<(PhysicalQubitId, PhysicalQubitId), MetricValue<f64>>
```

- **Canonical Undirected Keys**: Every entry is normalized to `(min(a, b), max(a, b))` so `(p0, p1)` and `(p1, p0)` refer to the same physical crosstalk entry deterministically.
- **Deterministic Serialization**: Serialized in sorted canonical key order as an array of `{ qubit_a, qubit_b, value }` entries (via custom serde helpers) so JSON serialization is 100% deterministic and avoids non-string JSON object key limitations.
- **Fail-Closed Validation**:
  - Rejects self-pairs (`qubit_a == qubit_b`).
  - Rejects out-of-bounds physical qubit IDs (`>= capacity`).
  - Rejects non-finite (`NaN`, `±Inf`) `zz_crosstalk_hz` values.
  - Continues rejecting negative/non-finite `T1`/`T2`/`duration`, non-positive/non-finite `frequency`, and error rates outside `[0.0, 1.0]`.
- Uncalibrated presets (`heavy_hex_27/65/127/133/156`, `heron_line_5_fractional`, etc.) continue reporting `calibration == None` and unavailable crosstalk.

### 2.3 Analytical Fidelity Estimation Formula ($F_{\text{est}}$, Phase 99)

For calibrated circuits with known gate errors, readout errors, idle durations, and qubit $T_2$ times, QCC defines the analytical fidelity proxy:

$$F_{\text{est}} = \prod_{g} (1 - \epsilon_g) \cdot \prod_{m} (1 - \epsilon_{\text{ro}}(m)) \cdot \prod_{q} \exp\!\left(-\frac{t_{\text{idle}}(q)}{T_2(q)}\right)$$

- **Disclaimer**: $F_{\text{est}}$ is an **analytical independent-error proxy** for ranking candidate layouts/routes — it is **NOT** density-matrix or open-system noise simulation (which remains deferred).
- **Unit Consistency**: $t_{\text{idle}}(q)$ and $T_2(q)$ must be converted to a shared time unit (nanoseconds) before exponentiation.
- **Missing Inputs**: If any required $\epsilon_g$, $\epsilon_{\text{ro}}(m)$, $T_2(q)$, or $t_{\text{idle}}(q)$ is `None` / `Absent`, the overall `F_est` **must** return `None` rather than substituting `0.0` error or `1.0` fidelity.

### 2.4 Log-Infidelity Edge Weight Formula (Phases 99–100)

Weighted placement and SABRE fidelity routing (`--routing-objective max-fidelity`) assign coupling-edge weights:

$$w(u, v) = -3 \ln\!\big(1 - \epsilon_{\text{2Q}}(u, v)\big)$$

- The factor of `3` reflects the 3-CX / 3-entangler cost of routing one physical `SWAP` across edge $(u, v)$.
- Edges with $\epsilon_{\text{2Q}}(u, v) \ge 1.0$, disabled qubits, or missing calibration (`None` / `Absent`) are marked **unusable / unreachable** (`None`), never assigned weight `0.0`.
- `max-fidelity` mode fails closed on uncalibrated targets; default hop-count routing (`min-swaps`, `min-cx`, `min-depth`) remains byte-identical when calibration is absent or `max-fidelity` is not requested.

### 2.5 `BoxOp` / Stretch-Delay IR Annotations & Strict Equality (Phase 98)

`QccIR` adds `src/ir/annotation.rs`:

- `IrDurationUnit`: `Ns`, `Dt` (distinctly named from `target::timing::DurationUnit` to avoid crate-root collision while cleanly modeling OpenQASM/Qiskit `ns` vs `dt` timing units).
- `DurationSpec`:
  - `Fixed { value: f64, unit: IrDurationUnit }` (finite, strictly `> 0.0`)
  - `Stretch { id: String, weight: f64 }` (non-empty `id`, finite positive `weight > 0.0`)
- `BoxAnnotation`: `{ label: String, duration: Option<DurationSpec>, attributes: BTreeMap<String, String> }`.
- **Strict Equality**: Derived `PartialEq` explicitly compares `label`, `duration` (both numeric `value` AND `unit` variant, or `Stretch` `id` and `weight`), and every key-value pair in `attributes`. Thus `Fixed(100.0, Ns) != Fixed(100.0, Dt)` and `Fixed(100.0, Ns) != Stretch("s0", 1.0)`.
- **Operation Representation**: `Operation::BoxBoundary { qubits: Vec<QubitId>, annotation: BoxAnnotation }` acts as a quantum ordering barrier (`wire_effects().is_barrier = true`, `is_unitary() == false`, `SemanticClass::Barrier`).
- **Opaque Optimizer Guarantee**: Every optimizer pass (`identity`, `cancellation`, `commutative_cancellation`, `commutation_reorder`, `rotation_merge`, `one_qubit_fusion`, `kak_resynthesis`, `logical_swap_elision`) strictly refuses to merge, cancel, fuse, or commute gates across a `BoxBoundary`.
- **Fail-Closed Simulation / Equivalence**: Statevector simulation and unitary equivalence explicitly reject timing/delay `BoxBoundary` nodes rather than silently ignoring them.

### 2.6 `DD-4` (`XY4`) Frame-Phase Semantics (Phase 102)

- Dynamical Decoupling inserts `XX` ($X - X = -I$ up to global phase $\pi$) or `DD-4` / `XY4` ($X - Y - X - Y = I$ exact, using virtual-Z frame tracking where $Y = e^{i\pi/2} R_Z(\pi) X$) strictly inside verified idle intervals `[t_start, t_end)` on active qubits of a validated `ALAP`/`ASAP` `Schedule`.
- DD insertion never crosses `Barrier`, `Measure`, `Reset`, or `BoxBoundary`, never touches unused ancillas (`ADR-0001`), never increases circuit makespan, and fails closed / skips cleanly when single-qubit gate durations are unknown (`None`).
- Inserted DD segments are protected by `BoxBoundary` regions so downstream optimization passes cannot cancel them.

---

## 3. Consequences

### Positive
- Reuses existing `target::metrics::MetricValue<T>` with zero breaking changes to `Option<f64>` APIs or uncalibrated target presets.
- Enables deterministic, provenance-tagged crosstalk and fidelity tracking across Rust, CLI, and Python `BackendV2.target` bridges.
- Prevents timing-region equality bugs and accidental DD/box cancellation across all optimizer passes.

### Trade-offs
- `zz_crosstalk_hz` requires a compact custom serde helper for deterministic JSON serialization of tuple keys.
- `Operation::BoxBoundary` adds one exhaustive match arm across existing `Operation` consumers and intentionally fails closed in static unitary simulation rather than pretending timing delays are no-ops.

---

## 4. `v0.7.0` Empirical Implementation Evidence (Stage `V4-S03`)

- **All-Pairs Log-Infidelity Solver (`3c79261`, Phase 99)**: Sparse FIFO label-correcting fast path for `usable_edges <= 4n` (with `BinaryHeap` Dijkstra for dense graphs) computes `heavy_hex_156` all-pairs log-infidelity distances in **`0.554 ms` min / `0.571 ms` median** (release); analytical `F_est` matches hand-computed reference to `0.000e0`.
- **Fidelity-Aware Routing & Parity (`0985bcf`, Phase 100 + `v0.7.0` cut-escape tuning)**: `fast.rs` ↔ reference `SabreHeuristic` parity verified identically on `noisy_ring_{6,10,12}q`; `--threads 1 == --threads 4` byte-identical OpenQASM 3 SHA-256 on `27q` Heavy-Hex; `max-fidelity` fails closed on uncalibrated targets. During `v0.7.0` full-width Heavy-Hex benchmarking, `swap_edge_weight` was normalized to `sw / (front_len.max(1) * 4.0)` in both `fast.rs` and `heuristic.rs` and paired with a guaranteed-progress hop-distance release escape at `stagnant_swaps >= num_physical.min(12)` to prevent oscillation across heterogeneous hot/clean cuts.
- **Qiskit `BackendV2.target` Calibration Bridge (`8b6794f`, Phase 101)**: Exact unit conversions (`t1`/`t2` `s → µs`, durations `s → ns`, `frequency` `Hz → GHz`), strict `None` preservation, faulty/disabled qubit exclusion, and `18/18` `pytest` pass (`+0.670554` `F_est` lift on noisy `12q` ring at `2.00e-16` `Statevector` error).
- **Scheduled Idle-Window DD (`a77e16b`, Phase 102 + `v0.7.0` $O(n \log n)$ scheduling fixes)**: `XX` (`native_x=true/false`, `sv_err=0.000e0`) and `XY4` / `DD-4` (`native_x=true`: `sv_err=2.776e-16`; `native_x=false`: `sv_err=3.724e-16`) preserve exact global-phase-inclusive unitary equivalence, zero virtual-Z frame drift, zero makespan blowup, and `BoxBoundary`/terminal-`Measure`/unknown-timing guards. `AsapScheduler` received an exact $O(1)$ fast path for empty-resource/no-mutex ops and `Schedule::extend_operations` bulk reindexing; `ScheduleValidator` received an exact sorted sweep-line early break.
- **Calibrated `12q`–`133q` Highlights (`v0.7.0` vs. Qiskit `2.6.2` O2/O3, analytical `F_est` proxy)**:
  - Exact-verified `12q` ring (`Statevector` worst error `<= 9.04e-16`, `ADR-0001` clean ancillas): `max-fidelity` lifts `F_est` by `1.4×–56.8×` over `min-swaps` (`qaoa_6q`: `0.168 → 0.826` beating Qiskit O2 `0.784`; `qft_6q`: `0.017 → 0.688` beating Qiskit O2 `0.671`); `XY4` covers `95.2%–99.8%` of interior idle time.
  - Heavy-Hex `27q`/`65q`/`127q`/`133q`: `max-fidelity` delivers massive `F_est` lifts over `min-swaps` on `hh27_island_12q` (`1.42e-5 → 5.19e-2`), `hh65` (`5.32e-70 → 4.57e-67`), `hh127` (`5.20e-259 → 2.18e-215`), and `hh133` Heron (`1.23e-120 → 1.84e-110`); `XY4` covers `99.8%–99.9%` of interior idle time across all sizes. Honest remaining gap: Qiskit O2/O3 still achieve fewer 2Q gates, lower depth, and higher `F_est` on full-width Heavy-Hex layered circuits (`hh27`/`hh65`/`hh127`/`hh133`).
  - Phase 70 uncalibrated regression (`18/18` `< 1e-12`, all `estimated_fidelity is None`): exact `293 CX / d 601` (`B=1`) and `266 CX / d 597` (`B=4 + score_after_kak`).
