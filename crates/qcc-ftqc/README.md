# `qcc-ftqc` — Fault-Tolerant Quantum Computing Crate for QCC

Isolated one-way companion crate (`qcc-ftqc -> qcc`, `ADR-0015`) providing pure-safe-Rust
(`0` `unsafe`, zero extra external crates, deterministic `BTreeMap`/`Vec`) fault-tolerant
compilation, synthesis, and resource estimation:

- **Exact Resource Accounting (`resources`, `error_budget`, `magic_state`)**: exact `T`-count,
  causal DAG `T`-depth, `MagicStateDemand`, `LogicalErrorBudget`, and explicit-unknown
  runtime/footprint semantics.
- **Litinski Factory Catalog (`magic_state`)**: literature-parameterized presets
  (`Litinski15To1Compact`, `Litinski15To1Standard`, `Litinski20To4Batch`, `Litinski15To1High`,
  `Litinski15To1TwoLevel`) with analytical `output_error_rate(p)` models and cycle/footprint specs.
- **Joint Surface-Code Estimator (`estimator`)**: co-optimizes rotated surface-code distance `d`,
  factory preset, and factory parallelism `N_f` under `MinPhysicalQubits` or `MinSpacetimeVolume`
  with strict error-budget enforcement.
- **Single-Qubit Synthesis (`gridsynth`, `solovay_kitaev`)**: pure-Rust Ross–Selinger / Gridsynth
  `O(log(1/eps))` `Rz(theta)` synthesis, exact `Clifford` / `k*pi/4` / `cs` / `csdg` / `csx` fast
  paths, and Dawson–Nielsen `SolovayKitaevDecomposition`.
- **Multi-Control & Logical-AND Gadgets (`mcx`)**: `kg24`-style linear-depth/linear-`T` `MCX`
  synthesis (`ADR-0001` ancilla restoration) plus opt-in `4-T` measurement-assisted logical-AND
  Toffoli/`CCZ` gadgets.
- **`T`-Count & `T`-Depth Optimization (`t_opt`)**: `T`-par phase-polynomial partitioning,
  zero-ancilla Pauli-rotation `T`-merging (with optional `max_cnot_increase_per_t_saved` guard),
  and opt-in internal Hadamard gadgetization (OFF by default).
- **2D Lattice Surgery Compiler (`lattice_surgery`)**: Surface/Color patch floorplans, `PBC`
  extraction, commuting Pauli-rotation compression (`compress_pbc`), `VDP` Dijkstra routing,
  movable patches, multi-factory contention analysis (`analyze_schedule_factory_contention`), and
  independent schedule validation.
- **Optional `experimental-qldpc`** feature (OFF by default, **quarantined** and excluded from
  `v1.0.0` SemVer stability guarantees).

## Publish Order

Publish `qcc` to crates.io **before** `qcc-ftqc` so the versioned `qcc` dependency resolves cleanly.
