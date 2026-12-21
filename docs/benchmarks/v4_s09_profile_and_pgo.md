# Stage `V4-S09` Phase 137 — `127q`/`156q` Stage & Heap Profile, Top-3 Hotspot Optimizations & PGO Recipe

- **Phase**: `V4-S09.P137` (`v0.9.5` -> `0.9.8` staging)
- **Profiler**: [`benches/v4_s09_profile.rs`](../../benches/v4_s09_profile.rs) (zero new external crates, bench-local atomic `CountingAlloc` wrapping `std::alloc::System`, **`0` `unsafe` anywhere in `src/`**, `crates/qcc-python/src/`, or `crates/qcc-ftqc/src/`).
- **Machine / Toolchain**: Linux, `18` CPUs, `7.5 GiB` RAM, `rustc 1.97.0`, 100% offline.
- **Workloads** (deterministic SplitMix64 seed `0x5EED_0137_0000_0000 ^ n_qubits`):
  - `heavy_hex_127`: `127` qubits, `1,000` logical `CX` + `RZ` layers (Eagle `{rz, sx, cx}` native basis).
  - `heavy_hex_156_frac`: `156` qubits, `1,200` logical `CZ`/`RZZ(θ)` + `RZ` layers (Heron `{rz, sx, rx, cz, rzz}` fractional basis).
- **Verification**: All **6/6** end-to-end configurations (`O2 t=1`, `O2 t=4`, `O3 t=1` across both `127q` and `156q`) produced `legal=true` and **byte-identical OpenQASM 3 SHA-256**, `two_q_count`, `depth`, and `swaps` across `baseline`, `after`, and `native`.

---

## 1. End-to-End Comparison: Baseline vs. After Top-3 Fixes vs. `-C target-cpu=native`

| Workload | Level / Threads | Baseline p50 (ms) | After p50 (ms) | Δ Time | `-C target-cpu=native` p50 (ms) | Δ vs. Base | Allocs (Base → After) | Bytes Allocated (Base → After) | `2q` / `depth` / `swaps` | OpenQASM 3 SHA-256 (prefix, identical) |
|---|---|---:|---:|---:|---:|---:|---:|---:|---|---|
| `heavy_hex_127` | `O2 t=1` | 756.08 | 644.01 | **-14.8%** | 688.63 | -8.9% | 3,861,606 → 3,589,418 (**-7.0%**) | 433.3 MB → 414.0 MB (**-4.5%**) | 20,111 / 3,291 / 6,445 | `1200c4aa1d28` |
| `heavy_hex_127` | `O2 t=4` | 735.92 | 609.45 | **-17.2%** | 639.11 | -13.2% | 3,862,286 → 3,589,882 (**-7.1%**) | 433.8 MB → 414.3 MB (**-4.5%**) | 20,111 / 3,291 / 6,445 | `1200c4aa1d28` |
| `heavy_hex_127` | `O3 t=1` | 1,641.44 | 1,404.35 | **-14.4%** | 1,395.20 | -15.0% | 8,794,892 → 8,318,714 (**-5.4%**) | 957.7 MB → 918.8 MB (**-4.1%**) | 20,402 / 3,119 / 6,545 | `6fb196d3500c` |
| `heavy_hex_156_frac` | `O2 t=1` | 14,728.38 | 11,347.92 | **-23.0%** | 11,214.59 | -23.9% | 31,311,281 → 28,350,602 (**-9.5%**) | 3.53 GB → 2.93 GB (**-16.9% / -594 MB**) | 27,759 / 13,522 / 8,931 | `f92c4c807b87` |
| `heavy_hex_156_frac` | `O2 t=4` | 14,077.04 | 11,130.89 | **-20.9%** | 10,978.96 | -22.0% | 31,311,871 → 28,351,198 (**-9.5%**) | 3.53 GB → 2.93 GB (**-16.9% / -594 MB**) | 27,759 / 13,522 / 8,931 | `f92c4c807b87` |
| `heavy_hex_156_frac` | `O3 t=1` | 12,067.71 | 11,863.91 | **-1.7%** | **9,706.82** | **-19.6%** | 30,673,512 → 28,435,937 (**-7.3%**) | 3.56 GB → 3.14 GB (**-11.7% / -418 MB**) | 27,261 / 14,914 / 8,778 | `c456573297dc` |

Full SHA-256 checksums (verified identical across `baseline`, `after`, and `native`):
- `heavy_hex_127 O2 t=1,4`: `1200c4aa1d28d66d7c89a819504da44caf416c9c7d93886c171619448fa6d354`
- `heavy_hex_127 O3 t=1`: `6fb196d3500c4d250d1d6fd77ece668da19b8bcd33b5269b2d733d8db15ecee0`
- `heavy_hex_156_frac O2 t=1,4`: `f92c4c807b8758bce54965d42b65e5f6204c19701165a00dada3e86690800929`
- `heavy_hex_156_frac O3 t=1`: `c456573297dc3807c2ae87368090d2f9d5100bb28154deaefaa3bc89b89df856`

---

## 2. Per-Stage Breakdown (`O2`, Single-Shot Stage Profiler)

### `heavy_hex_127` (`O2`)

| Stage | Base (ms) | After (ms) | Native (ms) | Allocs (Base → After) | Reallocs (Base → After) | Bytes (Base → After) |
|---|---:|---:|---:|---:|---:|---:|
| `0a_emit_input_qasm` | 2.37 | 2.28 | 1.94 | 11,360 → 11,360 | 3,172 → 3,172 | 534,867 → 534,867 |
| `0b_frontend_lower` | 8.37 | 6.36 | 8.75 | 50,632 → 50,632 | 27 → 27 | 9,863,729 → 9,863,729 |
| `1_stage1_optimizer_o2` | 29.03 | 20.98 | 23.51 | 110,991 → 110,991 | 1,165 → 1,165 | 13,083,161 → 13,083,161 |
| `1.5_swap_elision` | 0.22 | 0.21 | 0.27 | 4,024 → 4,024 | 0 → 0 | 469,759 → 469,759 |
| `2_pre_routing_translate` | 8.87 | 7.50 | 8.94 | 74,951 → 74,951 | 401 → 401 | 3,688,457 → 3,688,457 |
| **`3_sabre_routing_b1` (#2)** | **522.36** | **421.05 (-19.4%)** | 446.17 | 1,912,275 → 1,863,584 (**-2.5%**) | 1,008 → 1,008 | 276.4 MB → 275.8 MB |
| **`4_post_route_direction` (#3)** | **98.85** | **65.98 (-33.3%)** | 74.76 | 572,160 → 572,160 | 4 → 4 | 31.0 MB → 31.0 MB |
| **`4.5_kak_resynthesis` (#1)** | **299.56** | **195.91 (-34.6%)** | 186.48 | 1,317,571 → 1,113,892 (**-15.5%**) | 19,685 → 19,600 | 108.1 MB → 89.5 MB (**-17.2%**) |
| `4.6_post_kak_1q_fusion` | 65.14 | 50.84 | 46.78 | 215,061 → 215,061 | 3,704 → 3,704 | 26.0 MB → 26.0 MB |
| `5_emit_output_qasm` | 35.54 | 22.49 | 22.90 | 136,618 → 136,618 | 44,767 → 44,767 | 6.8 MB → 6.8 MB |

### `heavy_hex_156_fractional` (`O2`)

| Stage | Base (ms) | After (ms) | Native (ms) | Allocs (Base → After) | Reallocs (Base → After) | Bytes (Base → After) |
|---|---:|---:|---:|---:|---:|---:|
| `0a_emit_input_qasm` | 2.56 | 2.59 | 2.46 | 15,498 → 15,498 | 3,998 → 3,998 | 807,041 → 807,041 |
| `0b_frontend_lower` | 6.93 | 5.62 | 8.77 | 62,900 → 62,900 | 31 → 31 | 11,699,825 → 11,699,825 |
| `1_stage1_optimizer_o2` | 34.94 | 22.32 | 24.00 | 129,407 → 129,407 | 1,428 → 1,428 | 15,086,790 → 15,086,790 |
| `1.5_swap_elision` | 0.56 | 0.34 | 0.44 | 5,458 → 5,458 | 0 → 0 | 633,611 → 633,611 |
| `2_pre_routing_translate` | 15.34 | 9.27 | 9.73 | 92,805 → 92,805 | 489 → 489 | 4,905,172 → 4,905,172 |
| **`3_sabre_routing_b1` (#2)** | **1,755.59** | **968.01 (-44.9%)** | 1,019.66 | 5,623,247 → 5,345,354 (**-4.9%**) | **19,137 → 1,275 (-93.3%)** | 598.1 MB → 592.4 MB |
| **`4_post_route_direction` (#3)** | **1,223.45** | **883.18 (-27.8%)** | 927.62 | 5,126,366 → 5,126,366 | 4 → 4 | 253.8 MB → 253.8 MB |
| **`4.5_kak_resynthesis` (#1)** | **12,590.98** | **9,441.11 (-25.0%)** | 9,636.83 | 17,394,015 → 15,007,592 (**-13.7%**) | 110,351 → 102,183 | **2.22 GB → 1.55 GB (-673 MB, -30.3%)** |
| `4.6_post_kak_1q_fusion` | 1,002.94 | 901.62 | 893.25 | 3,635,044 → 3,635,044 | 282,221 → 282,221 | 422.6 MB → 422.6 MB |
| `5_emit_output_qasm` | 334.90 | 268.11 | 269.31 | 1,182,492 → 1,182,492 | 433,463 → 433,463 | 65.3 MB → 65.3 MB |

*Methodological note*: Single-shot stage timings exhibit minor CPU-frequency variance across runs (visible on untouched stages such as `1_stage1_optimizer_o2`). Allocation counts, realloc counts, bytes allocated, and the 5-trial E2E medians in Section 1 are the deterministic primary evidence.

---

## 3. Top-3 Measured Hotspot Optimizations Implemented

1. **Hotspot #1 (`V4-S09.P137.T02`) — `4.5_kak_resynthesis` (`src/synthesis/kak.rs`, `src/optimizer/passes/kak_resynthesis.rs`)**:
   - Cached the 6 canonical local 1Q synthesis `Target` instances in `OnceLock<Target>` (`cached_local_synthesis_target` in `src/synthesis/kak.rs`) instead of reconstructing a full `Target` + `BTreeMap`s on every `KakSynthesizer::synthesize_with_basis` call (`26,070+` times on `heavy_hex_156_frac`).
   - Added per-pair target legality/basis cache (`pair_cache`), shared `KakScratch` collections across blocks/sweeps (`collect_maximal_convex_2q_block_into`, `check_convexity_bounded_scratch`), and stack `[f64; 4]` / `[PhysicalQubitId; 4]` buffers in `accumulate_block_matrix`, `all_operations_legal`, and `has_illegal_rzz`.
   - Cut `156q` KAK allocations by **2.39M (-13.7%)** and bytes by **673 MB (-30.3%)**; cut `127q` KAK allocations by **203.7K (-15.5%)** and bytes by **18.6 MB (-17.2%)**.
   - Kept exact `skipped_seed_2q_ids.clear()` semantics on zero-CX holes (`holes=2` on sweep 2 of `156q`) after an earlier localized-eviction experiment shifted `156q O2` SHA-256 (`f92c4c807b87` → `30b37c42cc86`). **All 6/6 E2E outputs stay byte-identical.**

2. **Hotspot #2 (`V4-S09.P137.T03`) — `3_sabre_routing_b1` (`src/routing/sabre/fast.rs`, `src/target/legality.rs`)**:
   - Reused `inserted_ids` (`Vec::with_capacity(24)`) across SWAPs and passed `&mut inserted_ids` into `emit_hadamard_fast` instead of allocating a fresh `Vec<OperationId>` per Hadamard and reallocating `inserted_ids` on Heron 9-gate `CZ` SWAP decompositions (**reallocs on `156q` fell `19,137 → 1,275`, -93.3%!**).
   - Replaced per-op `op.wire_effects()` (3 heap `Vec`s per `Non2Q` op × 6 refinement passes) with stack-based direct matching for `Operation::Gate`, and avoided `name.to_string()` when `gate_counts` already contains `name`.
   - Replaced per-node `Vec<PhysicalQubitId>` in `TargetLegalityValidator::validate_node` (`src/target/legality.rs`) with a stack `[PhysicalQubitId; 4]` buffer (allocating `Vec` only on arity > 4 or cold violation paths).

3. **Hotspot #3 (`V4-S09.P137.T04`) — `4_post_route_direction` (`src/translation/direction.rs`)**:
   - Replaced per-operation `Vec<PhysicalQubitId>` allocations in both main and post-correction validation loops of `TwoQubitDirectionCorrector::correct_circuit` with stack `[PhysicalQubitId; 4]` buffers (eliminating per-op heap allocs whenever direction reversal executes).
   - *Honest measurement note*: In `profile_stages`, all routed 2Q edges were already legal, hitting `correct_circuit`'s pre-existing `all_legal` `circuit.clone()` fast path (`572,160` / `5,126,366` allocs unchanged in the single-stage probe). `CompilerPipeline` itself already uses `correct_circuit_in_place_if_needed`, avoiding that clone in production E2E runs.

### Correctness Bugs Discovered & Fixed During `156q O3` Profiling

During initial `heavy_hex_156_fractional O3` profiling, all three `V4-S04` non-local passes queued both `batch_replacements` and `individual_replacements` checked against the *pre-mutation* circuit, then applied `batch_replacements` first — invalidating convexity of queued `individual_replacements`:
- `src/optimizer/passes/pauli_network.rs` (failed on `op#1982` before fix)
- `src/optimizer/passes/phase_polynomial.rs` (same latent pattern)
- `src/optimizer/passes/zx_simplify.rs` (failed on `op#720` before fix)

All three now re-check `is_slice_convex(tx.circuit(), &targets)` immediately before each individual replacement and defer `stats` / `net_phase_delta` updates until commit.

---

## 4. `-C target-cpu=native` Evaluation & Offline PGO Disclosure

- **Measured `-C target-cpu=native` result**: Substantial win on compute-dense `heavy_hex_156_frac O3 t=1` (**11,863.91 → 9,706.82 ms, -18.2%**), small win on `156q O2` (**-1.2% / -1.4%**), and noise/slight regression on heap/graph-bound `127q O2` (`644.01 → 688.63 ms`). Recommend `-C target-cpu=native` only for HPC/local builds targeting KAK/`O3`-heavy workloads, not as a blanket portable wheel default.
- **Profile-Guided Optimization (PGO) Status**: **UNMEASURED OFFLINE** — `llvm-profdata`, `perf`, `hyperfine`, and `cargo-flamegraph` are absent in this offline container (no network access to run `rustup component add llvm-tools-preview`). Zero PGO numbers are fabricated.

### Ready-to-Run 4-Step CI PGO Recipe

```bash
# 1. Install LLVM profile tools (online CI runner only)
rustup component add llvm-tools-preview

# 2. Build instrumented release binary and collect representative 127q/156q profile data
rm -rf /tmp/qcc-pgo-data && mkdir -p /tmp/qcc-pgo-data
RUSTFLAGS="-Cprofile-generate=/tmp/qcc-pgo-data" \
  cargo bench --offline --target-dir target/pgo_gen --bench v4_s09_profile -- --label pgo_train

# 3. Merge raw LLVM profile files
LLVM_PROFDATA="$(rustc --print target-libdir)/../bin/llvm-profdata"
"$LLVM_PROFDATA" merge -o /tmp/qcc-pgo-data/merged.profdata /tmp/qcc-pgo-data

# 4. Build optimized Rust binary and Python wheel with merged profile
RUSTFLAGS="-Cprofile-use=/tmp/qcc-pgo-data/merged.profdata -Cllvm-args=-pgo-warn-missing-function" \
  cargo bench --offline --target-dir target/pgo_use --bench v4_s09_profile -- --label pgo_eval --out target/v4_s09_p137_profile/pgo.json

# Optional: apply to portable Python wheel via maturin
RUSTFLAGS="-Cprofile-use=/tmp/qcc-pgo-data/merged.profdata -Cllvm-args=-pgo-warn-missing-function" \
  maturin build --release --manifest-path crates/qcc-python/Cargo.toml
```

---

## 5. Deferred Next-Largest Opportunities (Not Modified in Phase 137)

- **`5_emit_output_qasm`**: `433,463` string reallocs on `156q` (`268 ms`) — easy future `String::with_capacity` + direct `write!` / non-allocating `format_qubit_ref`.
- **`4.6_post_kak_1q_fusion`**: `901.62 ms` / `3.64M` allocs / `282K` reallocs on `156q`.
- **`4.5_kak_resynthesis` on `156q`**: Still `9.44 s` across `7` full-DAG sweeps (`26,070` `CzRzz` blocks); further gains would come from incremental `tx.replace_sequences_batch` / avoiding repeated `deterministic_topological_order()` + `topo_pos` rebuilds across sweeps.
