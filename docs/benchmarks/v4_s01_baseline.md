# Stage `V4-S01` Single-Threaded Latency & Allocation Baseline (`v0.5.1`)

**Phase**: `V4-S01.P086` (Offline `harness = false` Microbenchmarks + Bench-Local Atomic Counting `GlobalAlloc`)  
**Git Baseline**: `72ad302` (Roadmap v4.0 docs commit atop `v0.5.1` `16033c2`)  
**Harness**: [`benches/v4_s01_baseline.rs`](../../benches/v4_s01_baseline.rs) (zero new dependencies; raw JSON saved to untracked `target/v4_s01_baseline.json`)

---

## Host Environment & Reproducible Command

- **CPU**: `Intel(R) Core(TM) Ultra 5 125H` (`1` socket, `9` cores, `2` threads/core, `18` logical CPUs)
- **RAM**: `7.5 GiB` total (`6.3 GiB` available)
- **Toolchain**: `rustc 1.97.0 (2d8144b78 2026-07-07)` (stable, release `--bench` profile)
- **Invocation (uncontended)**:
  ```bash
  cargo bench --offline --bench v4_s01_baseline -- --json target/v4_s01_baseline.json
  ```
- **Allocator Note**: A bench-local `CountingAlloc` wrapping `std::alloc::System` with relaxed `AtomicUsize` counters runs strictly inside `benches/v4_s01_baseline.rs`. Root `src/` remains 100% pure safe Rust (zero `unsafe`).

---

## 1. Scaling Curve (`4q` – `127q`, Single-Threaded)

| Benchmark | Category | Qubits | Topology | In CX | min ms | p50 ms | p95 ms | allocs (p50) | reallocs (p50) | bytes (p50) | µs/unit | allocs/unit | Notes |
|---|---|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|
| `weighted_placer_4q` | WeightedPlacer | 4 | `grid_2x2` | 32 | 0.001 | 0.001 | 0.002 | 21 | 1 | 1,480 | 0.2 | 2.6 | 8 directed anchors |
| `weighted_placer_8q` | WeightedPlacer | 8 | `grid_2x4` | 64 | 0.010 | 0.010 | 0.014 | 25 | 11 | 5,280 | 0.5 | 1.2 | 20 directed anchors |
| `weighted_placer_12q` | WeightedPlacer | 12 | `grid_3x4` | 96 | 0.037 | 0.080 | 0.186 | 33 | 21 | 11,448 | 2.4 | 1.0 | 34 directed anchors |
| `weighted_placer_16q` | WeightedPlacer | 16 | `grid_4x4` | 128 | 0.095 | 0.102 | 0.109 | 37 | 31 | 16,272 | 2.1 | 0.8 | 48 directed anchors |
| `weighted_placer_20q` | WeightedPlacer | 20 | `grid_4x5` | 160 | 0.263 | 0.270 | 0.382 | 42 | 44 | 23,256 | 4.4 | 0.7 | 62 directed anchors |
| `weighted_placer_27q` | WeightedPlacer | 27 | `heavy_hex_27` | 200 | 0.447 | 0.453 | 0.472 | 51 | 56 | 31,439 | 8.1 | 0.9 | 56 directed anchors |
| `weighted_placer_65q` | WeightedPlacer | 65 | `heavy_hex_65` | 500 | 5.295 | 6.277 | 6.679 | 100 | 147 | 122,163 | 43.6 | 0.7 | 144 directed anchors |
| `weighted_placer_127q` | WeightedPlacer | 127 | `heavy_hex_127` | 1000 | 48.121 | 52.207 | 53.689 | 182 | 291 | 319,735 | 181.3 | 0.6 | 288 directed anchors |
| `sabre_b1_4q` | SABRE B=1 | 4 | `grid_2x2` | 32 | 0.268 | 0.272 | 0.289 | 4,643 | 36 | 428,899 | — | — | 9 swaps |
| `sabre_b1_8q` | SABRE B=1 | 8 | `grid_2x4` | 64 | 0.735 | 1.010 | 1.342 | 9,896 | 64 | 862,757 | — | — | 34 swaps |
| `sabre_b1_12q` | SABRE B=1 | 12 | `grid_3x4` | 96 | 1.434 | 1.628 | 2.207 | 17,916 | 96 | 1,797,978 | — | — | 60 swaps |
| `sabre_b1_16q` | SABRE B=1 | 16 | `grid_4x4` | 128 | 2.446 | 2.671 | 4.204 | 24,442 | 139 | 2,396,119 | — | — | 108 swaps |
| `sabre_b1_20q` | SABRE B=1 | 20 | `grid_4x5` | 160 | 5.031 | 5.255 | 5.910 | 35,003 | 187 | 3,792,559 | — | — | 170 swaps |
| `sabre_b1_27q` | SABRE B=1 | 27 | `heavy_hex_27` | 200 | 9.134 | 10.979 | 14.343 | 70,345 | 261 | 7,460,950 | — | — | 450 swaps |
| `sabre_b1_65q` | SABRE B=1 | 65 | `heavy_hex_65` | 500 | 77.451 | 80.343 | 83.455 | 392,248 | 537 | 47,137,460 | — | — | 2,002 swaps |
| `sabre_b1_127q` | SABRE B=1 | 127 | `heavy_hex_127` | 1000 | 395.747 | 401.549 | 402.018 | 1,992,129 | 936 | 278,334,180 | — | — | 6,617 swaps |
| `multi_cand_b4_4q` | MultiCandidate B=4 | 4 | `grid_2x2` | 32 | 7.936 | 8.852 | 10.080 | 84,071 | 880 | 8,440,812 | 2,213.1 | 21,017.8 | 4 candidates (seq, incl. `<=16q` SV verify) |
| `multi_cand_b4_8q` | MultiCandidate B=4 | 8 | `grid_2x4` | 64 | 39.109 | 40.753 | 42.056 | 215,018 | 1,320 | 21,732,557 | 10,188.2 | 53,754.5 | 4 candidates (seq, incl. `<=16q` SV verify) |
| `multi_cand_b4_12q` | MultiCandidate B=4 | 12 | `grid_3x4` | 96 | 409.370 | 424.272 | 427.911 | 342,561 | 1,530 | 54,159,163 | 106,068.0 | 85,640.2 | 4 candidates (seq, incl. `<=16q` SV verify) |
| `multi_cand_b4_16q` | MultiCandidate B=4 | 16 | `grid_4x4` | 128 | 8,818.856 | 9,054.820 | 9,273.038 | 478,544 | 1,732 | 379,119,661 | 2,263,704.9 | 119,636.0 | 4 candidates (seq, incl. `<=16q` SV verify!) |
| `multi_cand_b4_20q` | MultiCandidate B=4 | 20 | `grid_4x5` | 160 | 22.139 | 23.621 | 23.637 | 140,830 | 732 | 14,991,240 | 5,905.2 | 35,207.5 | 4 candidates (seq, SV skipped `>16q`) |
| `multi_cand_b4_27q` | MultiCandidate B=4 | 27 | `heavy_hex_27` | 200 | 48.456 | 48.646 | 50.800 | 285,223 | 1,022 | 30,823,654 | 12,161.5 | 71,305.8 | 4 candidates (seq, SV skipped `>16q`) |
| `multi_cand_b4_65q` | MultiCandidate B=4 | 65 | `heavy_hex_65` | 500 | 338.292 | 346.983 | 346.983 | 1,602,140 | 2,202 | 194,191,623 | 86,745.8 | 400,535.0 | 4 candidates (seq, SV skipped `>16q`) |
| `multi_cand_b4_127q` | MultiCandidate B=4 | 127 | `heavy_hex_127` | 1000 | 1,667.547 | 1,668.432 | 1,668.432 | 8,004,182 | 3,952 | 1,122,297,949 | 417,108.1 | 2,001,045.5 | 4 candidates (seq, SV skipped `>16q`) |

---

## 2. Core Pass Microbenchmarks (`27q` & `127q`, Net of Fixture Clone)

| Benchmark | Category | Qubits | Topology | In CX | min ms | p50 ms | p95 ms | allocs (p50) | reallocs (p50) | bytes (p50) | µs/unit | allocs/unit | Notes |
|---|---|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|
| `kak_resynthesis_27q` | KAK Pass | 27 | `heavy_hex_27` | 200 | 12.234 | 13.053 | 14.679 | 101,015 | 1,478 | 7,672,192 | 27.5 | 212.7 | 475 blk (32 resynth, -64 CX) |
| `kak_resynthesis_127q` | KAK Pass | 127 | `heavy_hex_127` | 1000 | 171.264 | 173.628 | 179.185 | 1,268,156 | 20,323 | 96,038,741 | 25.9 | 189.5 | 6,692 blk (136 resynth, -272 CX) |
| `one_qubit_fusion_rzsx_127q` | 1Q Fusion RzSx | 127 | `heavy_hex_127` | 1000 | 41.453 | 42.188 | 46.013 | 239,708 | 4,729 | 24,618,521 | 21,093.8 | 119,854.0 | 2 windows fused (-4 ops) |
| `qasm3_parse_27q` | QASM3 Parse | 27 | `heavy_hex_27` | 200 | 2.040 | 2.096 | 2.384 | 24,087 | 666 | 3,532,417 | 3.3 | 38.2 | 630 lines (11,402 B) |
| `qasm3_parse_127q` | QASM3 Parse | 127 | `heavy_hex_127` | 1000 | 11.131 | 12.340 | 12.499 | 119,798 | 3,176 | 14,690,261 | 3.9 | 38.3 | 3,130 lines (58,670 B) |

---

## 3. Key Bottleneck & Allocation Findings

1. **`MultiCandidateSearchRunner::validate_candidate` Dominates `12q`–`16q`**:
   - At `16q`, `multi_cand_b4_16q` takes **`9,054.8 ms` (`379 MB` allocated)** while `multi_cand_b4_20q` takes only **`23.6 ms` (`15.0 MB` allocated)** — a **`383×` cliff** caused by running full `2^16` `LayoutEquivalenceChecker` inside `validate_candidate` for all 4 candidates when `target.num_qubits() <= 16` (`src/routing/search/runner.rs:723`).
2. **Heap-Allocation Hotspots (`127q`)**:
   - `sabre_b1_127q`: **`1.99M` allocations (`278.3 MB`)** for `401.5 ms` (`6,617` swaps); `multi_cand_b4_127q`: **`8.00M` allocations (`1.12 GB`)** for `1,668.4 ms`.
   - `kak_resynthesis_127q`: **`1.27M` allocations (`96.0 MB`)** across `6,692` examined blocks (`189.5 allocs/block`), even though only **`136` blocks (`2.0%`)** are actually resynthesized — high-leverage future allocation optimization.
   - `one_qubit_fusion_rzsx_127q`: **`239.7K` allocations (`24.6 MB`)** for `42.2 ms` while fusing only `2` windows post-KAK.

---

## 4. Recommended Phase 87 Rayon Crossover Thresholds

1. **`WeightedPlacer::place` (`src/routing/placement/weighted.rs`)**:
   - Below `27q`, single-thread anchor evaluation takes `0.001–0.453 ms` (only `21–51` allocs); Rayon wakeup/reduction overhead (`~0.05–0.2 ms`) would regress or barely break even at `<= 27q`.
   - At `65q` (`144` anchors, **`6.28 ms`**) and `127q` (`288` anchors, **`52.21 ms`**), anchor evaluations are CPU-bound and nearly allocation-free (`100–182` allocs total).
   - **Recommended gate**: `n >= 40 && candidate_anchors.len() >= 80` (with deterministic `(score, anchor_idx)` reduction).
2. **`MultiCandidateSearchRunner::run_with_descriptors` (`src/routing/search/runner.rs`)**:
   - At `4q`–`8q` (`<= 64` 2Q ops, `8.85–40.75 ms` with SV validation), `B=4` is already fast on `<= 6q` Phase 70 workloads (`~4.9 ms` median in `v0.5.1`).
   - At `12q`–`16q` (`424 ms` / `9,055 ms`) and `20q`–`127q` (`23.6 ms` / `48.6 ms` / `347.0 ms` / `1,668.4 ms`), parallel candidate execution delivers massive wall-clock speedup.
   - **Recommended gate**: `descriptors.len() >= 2 && (target.num_qubits() >= 12 || total_2q_ops >= 64)` (when no strict inter-candidate cumulative budget caps are configured, preserving sequential fallback for `max_total_swaps` / `max_total_iterations` / `timeout_ms` and deterministic descriptor-order collection).
