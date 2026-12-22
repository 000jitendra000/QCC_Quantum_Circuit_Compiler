# `qcc-ftqc` — Fault-Tolerant Quantum Computing Crate for QCC

Isolated one-way companion crate (`qcc-ftqc -> qcc`) providing pure-safe-Rust
(`0` `unsafe`) fault-tolerant compilation, synthesis, and resource estimation:

- Exact `T`-count, causal DAG `T`-depth, `MagicStateDemand`, and `LogicalErrorBudget`
- `SolovayKitaevDecomposition` (Dawson–Nielsen balanced group commutator + exact Clifford/$k\pi/4$ fast paths)
- `kg24`-style linear-depth/linear-`T` `MCX` synthesis (`ADR-0001` ancilla restoration)
- 2D Surface/Color lattice surgery compiler (`PBC`, `VDP` Dijkstra router, independent validator)
- Optional **`experimental-qldpc`** feature (OFF by default, **quarantined** and excluded from `v1.0.0` SemVer stability guarantees)

## Publish Order

Publish `qcc` to crates.io **before** `qcc-ftqc` so the versioned `qcc` dependency resolves cleanly.
