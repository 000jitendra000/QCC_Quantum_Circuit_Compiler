# Stage `V4-S09` Phase 138 — RAM-Bounded Local `Benchpress`-Style & `MQT` 4-Level Benchmark Report (`QCC` vs. `Qiskit 2.6.2`)

- **Phase**: `V4-S09.P138` (`qcc-py 0.9.5` post-Phase-137 `9e04872` + 4 high-ROI diagnostic fixes + 2 final surgical tweaks)
- **Runner**: [`tools/independent_oracle/benchmarks/s09_suite.py`](../../tools/independent_oracle/benchmarks/s09_suite.py)
- **Smoke Test**: [`tools/independent_oracle/tests/test_s09_benchmark_smoke.py`](../../tools/independent_oracle/tests/test_s09_benchmark_smoke.py) (`3/3 PASS`)
- **Raw JSON Artifacts**:
  - Pre-fix baseline: `target/v4_s09_bench/s09_results.json` (`28` comps) & `target/v4_s09_bench/s09_large.json` (`16` comps)
  - **Final post-tweak current**: `target/v4_s09_bench/s09_results_post.json` (`30` comps) & `target/v4_s09_bench/s09_large_post.json` (`16` comps) — **`46` matched comparisons total** (`N = 3` measured trials + `1` untimed warmup each).
- **Environment**: Linux, `18` CPUs, `7.5 GiB` RAM, Python `3.12.3`, `qiskit 2.6.2`, `qcc-py 0.9.5` (release build), `rustc 1.97.0`, 100% offline.

---

## 1. Offline & Fairness Disclosures

1. **Absent Upstream Packages**: PyPI packages `benchpress` and `mqt.bench` are **not installed** in this offline container. This suite executes deterministic local `Benchpress`-style circuit families (`GHZ`, `BV`, `QFT`, `QAOA`, `QV`, `Ising`, `Random`) and `MQT`-style 4-level abstraction tiers (`alg`, `indep`, `nativegates`, `mapped`) directly on live `qiskit 2.6.2` and `qcc-py 0.9.5`.
2. **Equal Trials & Unequal Internal Compute Budgets**: Both compilers receive identical input circuits, coupling maps, native basis gates, and `N = 3` measured trials (`1` untimed warmup). QCC runs single-candidate routing (`routing_candidates=1`, `elide_swaps=True`, `kak_resynthesis=True`, `score_after_kak=False`, `use_vf2_layout=None` → enabled by default in `O2`/`O3`, `threads=None`), whereas Qiskit `O2`/`O3` run internal randomized SABRE trials (`equal_internal_compute_budget = false`).
3. **Heron Fractional `rzz` Domain Strictness**: QCC enforces IBM Heron's bounded parameter domain **`0 < θ ≤ π/2`** (`0` out-of-domain `rzz` gates across every workload). Qiskit's `RZZGate` accepts arbitrary angles, emitting out-of-domain `rzz` gates on non-native workloads (`alg_qaoa_5q_heron`: `9` OOD; `hh133_routed_ising_200`: `71` / `70` OOD; `hh156_routed_ising_200`: `63` / `48` OOD).
4. **RAM & Verification Guard**: Strict `MAX_STATEVECTOR_QUBITS = 10`, `gc.collect()` between workloads, and `/proc/self/status` `VmRSS`/`VmHWM` monitoring. Peak host RSS remained **`≤ 255.2 MB`** (`< 3.4%` of the `7.5 GiB` container limit).
5. **W/T/L Rule**: Lower is better — **Win** if `QCC < Qiskit`, **Tie** if `QCC == Qiskit`, **Loss** if `QCC > Qiskit` (strict `<`/`>` for `median_ms`).

---

## 2. Diagnostic Fixes & Final Surgical Tweaks Applied

### Initial 4 High-ROI Diagnostic Fixes
1. **`O3` Reorder Loop Convergence (`src/optimizer/pipeline.rs`)**: Terminate the outer optimization loop when `commutation_reorder` is the only pass modifying the circuit, or on iteration `>= 2` with zero gate/2Q reduction.
2. **Strict Pre-Routing `new_2q < orig_2q` Guard (`phase_polynomial.rs`, `pauli_network.rs`, `zx_simplify.rs`, `pipeline.rs`)**: Pre-routing `O3` non-local passes require strict 2Q reduction (`require_strict_2q_reduction = true`; standalone pass default remains `false` to preserve `ADR-0011` tie-break contracts).
3. **Zero-`rz` Heron `CZ + SX` SWAP (`src/routing/sabre/fast.rs`, `src/routing/swap_insertion.rs`)**: Exact identity `((SX ⊗ SX) · CZ)^3 · e^{+i 3π/2} = SWAP` (`0 rz + 6 sx`, `6` layers, verified `< 1e-15` unitary error).
4. **Benchmark Taxonomy (`s09_suite.py`)**: `mapped_random_9q_grid3x3` contains strictly `grid:3x3`-adjacent edges; the original non-adjacent 9q circuit is preserved as `indep_random_9q_grid3x3`.

### 2 Final Surgical Tweaks
1. **Batched Disjoint Swaps in `CommutationReorderPass` (`src/optimizer/passes/commutation_reorder.rs:262-383`)**: Load `ordered_nodes()` **once** per pass instead of re-sorting after every swap; sweep `while i + 1 < n_nodes` applying disjoint adjacent swaps (`ordered_nodes.swap(i, i + 1); i += 2;`) and commit a single `tx.reorder_operations(&new_order)` rebuild at pass end.
   - *Trade-off disclosed honestly*: Disjoint-swap batching slightly changes swap order relative to immediate-reload greedy swapping (`hh65_random_500cx O3` `2Q`: `6,245 → 6,442`, `+61` vs. Qiskit `6,381`; `hamiltonian_pauli_3q` in `test_o3_nonlocal_oracle.py`: `CX 12→6` → `CX 12→10`, `err=1.11e-15`, test still passes).
2. **Fast-Fail `VF2Layout` Enabled by Default at `O2`/`O3` (`src/routing/placement/vf2.rs:469-760`, `placement/mod.rs:27`, `sabre/bidirectional.rs:37-374`, `compiler/config.rs:169-188`, `cli/compile.rs:88-1119`, `crates/qcc-python/src/lib.rs`, `qiskit_plugin.py`)**: Added `O(E)` trivial-identity zero-SWAP check (`is_identity_zero_swap_on_target`), `O(V+E)` edge-count/degree-sequence pre-reject (`target_can_embed_pattern_undir`), and distance-reusing `find_vf2_layout_for_circuit_with_distances`; changed `CompilerConfig::default().use_vf2_layout = true` (`O2`/`O3` on in `for_level`), with `Option<bool>` overrides in CLI (`--vf2-layout`/`--no-vf2-layout`) and `qcc-py` (`use_vf2_layout: bool | None = None`).

### Key Previous Post-Fix vs. Final Post-Tweak Deltas (`QCC`, `N = 3` Trials)

| Workload / Opt | Post-Fix `2Q` → Post-Tweak `2Q` (Qiskit) | Post-Fix `D` → Post-Tweak `D` (Qiskit) | Post-Fix Py ms → Post-Tweak Py ms (Qiskit) | Post-Fix `sw` → Post-Tweak `sw` |
|---|---|---|---|---|
| **`hh27_random_200cx O3`** | `1,425` → **`1,395`** (`1,370`) | `541` → `574` (**beats `575`**) | `177.34` → **`78.04` (-56.0%)** (`66.78`) | `425` → **`413`** |
| **`hh65_random_500cx O3`** | `6,245` → `6,442` (`6,381`) | `1,343` → `1,402` (`1,183`) | `764.52` → **`325.58` (-57.4%)** (`227.87`) | `1,957` → `2,026` |
| **`hh127_random_1000cx O2`** | `19,979` → `19,979` (`19,578`) | `3,046` → `3,046` (`2,660`) | `721.72` → **`591.16`** (`843.65`, **1.43×**) | `6,415` → `6,415` |
| **`hh127_random_1000cx O3`** | `19,834` → `19,880` (`19,456`) | `3,428` → **`3,118`** (`2,503`) | `2,529.61` → **`1,506.51` (-40.4%)** (`1,407.89`) | `6,360` → `6,386` |
| **`mapped_random_9q_grid3x3 O2`** | `36` → **`28`** (**ties `28`**) | `38` → **`28`** (`27`) | `10.07` → `11.52` (`9.28`) | `4` → **`0`** |
| **`mapped_random_9q_grid3x3 O3`** | `36` → **`28`** (**ties `28`**) | `38` → **`26`** (**beats `27`**) | `16.86` → **`13.29`** (`14.18`, **1.07×**) | `4` → **`0`** |
| **`hh133_native_ising_2p O2`** | `300` → `300` (`300`) | `45` → `45` (`45`) | `45.86` → **`28.74`** (`47.50`, **1.65×**) | `0` → `0` |
| **`hh133_native_ising_2p O3`** | `300` → `300` (`300`) | `45` → `45` (`45`) | `69.95` → **`51.77`** (`72.34`, **1.40×**) | `0` → `0` |
| **`hh156_native_ising_2p O2`** | `352` → `352` (`352`) | `50` → `50` (`50`) | `46.91` → **`32.30`** (`47.58`, **1.47×**) | `0` → `0` |
| **`hh156_native_ising_2p O3`** | `352` → `352` (`352`) | `50` → `50` (`50`) | `74.59` → **`50.55`** (`71.46`, **1.41×**) | `0` → `0` |

---

## 3. Aggregate Win / Tie / Loss (`W / T / L`) Summary — Final Post-Tweak (`46` Comparisons)

| Scope | Comparisons | `2Q` Count (`W / T / L`) | `Depth` (`W / T / L`) | `median_ms` (`W / T / L`) | Legal | `Statevector` (`≤ 10q`) | Peak HWM |
|---|---:|---:|---:|---:|---|---|---:|
| **Suite 1 (`≤ 10q`, `O2`)** | 15 | `0 / 9 / 6` | `2 / 6 / 7` | **`12 / 0 / 3`** | 100% | 15/15 PASS | 123.2 MB |
| **Suite 1 (`≤ 10q`, `O3`)** | 15 | `0 / 10 / 5` | `3 / 5 / 7` | **`14 / 0 / 1`** | 100% | 15/15 PASS | 123.2 MB |
| **Suite 1 Subtotal** | **30** | **`0 / 19 / 11`** | **`5 / 11 / 14`** | **`26 / 0 / 4`** | **30/30** | **30/30 PASS** (`≤ 1.49e-15`, anc `0.0`) | **123.2 MB** |
| **Suite 2 (`27q–156q`, `O2`)** | 8 | `2 / 2 / 4` | `1 / 2 / 5` | **`6 / 0 / 2`** | 100% | `>10q` skipped | 255.2 MB |
| **Suite 2 (`27q–156q`, `O3`)** | 8 | `0 / 2 / 6` | `2 / 2 / 4` | **`5 / 0 / 3`** | 100% | `>10q` skipped | 255.2 MB |
| **Suite 2 Subtotal** | **16** | **`2 / 4 / 10`** | **`3 / 4 / 9`** | **`11 / 0 / 5`** | **16/16** | **N/A (`>10q`)** | **255.2 MB** |
| **Combined Post-Tweak Total** | **46** | **`2 / 23 / 21`** | **`8 / 15 / 23`** | **`37 / 0 / 9`** | **46/46** | **30/30 PASS** | **255.2 MB** |
| *(Previous Post-Fix Total)* | *(46)* | *(`3 / 21 / 22`)* | *(`7 / 15 / 24`)* | *(`33 / 0 / 13`)* | *(46/46)* | *(30/30 PASS)* | *(237 MB)* |
| *(Pre-Fix Baseline Total)* | *(44)* | *(`2 / 21 / 21`)* | *(`5 / 14 / 25`)* | *(`26 / 0 / 18`)* | *(44/44)* | *(28/28 PASS)* | *(250 MB)* |

---

## 4. Suite 1 — Small-Width (`≤ 10q`) Final Post-Tweak Table (`s09_results_post.json`)

| Workload ID | Level | Family | Opt | QCC `2Q` | Qiskit `2Q` | QCC `D` | Qiskit `D` | QCC Py / Rust ms | Qiskit ms | Speedup | Swaps | SV Err (`QCC`) | OOD `rzz` (`QCC/Qk`) |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `alg_ghz_6q_ring` | `alg` | GHZ | `O2` | 5 | 5 | 8 | 8 | 0.74 / 0.48 | 6.08 | **8.19×** | 0 | `2.22e-16` | 0 / 0 |
| `alg_ghz_6q_ring` | `alg` | GHZ | `O3` | 5 | 5 | 8 | 8 | 0.92 / 0.62 | 6.62 | **7.20×** | 0 | `2.22e-16` | 0 / 0 |
| `alg_bv_7q_grid3x3` | `alg` | BV | `O2` | 1 | 1 | 7 | 6 | 1.66 / 1.30 | 7.90 | **4.77×** | 0 | `6.75e-16` | 0 / 0 |
| `alg_bv_7q_grid3x3` | `alg` | BV | `O3` | 1 | 1 | 7 | 6 | 1.85 / 1.42 | 7.12 | **3.85×** | 0 | `6.75e-16` | 0 / 0 |
| `alg_qft_5q_linear` | `alg` | QFT | `O2` | 42 | 40 | 65 | 56 | 6.65 / 5.70 | 15.27 | **2.30×** | 8 | `5.01e-16` | 0 / 0 |
| `alg_qft_5q_linear` | `alg` | QFT | `O3` | 44 | 40 | 57 | 56 | 16.43 / 15.21 | 16.46 | **1.00×** | 9 | `9.34e-16` | 0 / 0 |
| `alg_qaoa_5q_heron` | `alg` | QAOA | `O2` | 32 | 31 | **42** | 64 | 5.00 / 4.12 | 15.30 | **3.06×** | 8 | `6.51e-16` | **0** / 9 |
| `alg_qaoa_5q_heron` | `alg` | QAOA | `O3` | 32 | 31 | **42** | 64 | 5.59 / 4.80 | 18.01 | **3.22×** | 8 | `6.51e-16` | **0** / 9 |
| `indep_qv_6q_grid3x3` | `indep` | QV | `O2` | 37 | 34 | 84 | 57 | 12.56 / 11.22 | 16.64 | **1.32×** | 3 | `6.77e-16` | 0 / 0 |
| `indep_qv_6q_grid3x3` | `indep` | QV | `O3` | 37 | 37 | 84 | 58 | 16.20 / 14.91 | 18.03 | **1.11×** | 3 | `5.87e-16` | 0 / 0 |
| `indep_qaoa_8q_grid3x3` | `indep` | QAOA | `O2` | 32 | 32 | 61 | 61 | 11.28 / 10.25 | 10.04 | 0.89× | 0 | `9.21e-16` | 0 / 0 |
| `indep_qaoa_8q_grid3x3` | `indep` | QAOA | `O3` | 32 | 32 | 68 | 61 | 12.85 / 11.76 | 14.68 | **1.14×** | 0 | `8.33e-16` | 0 / 0 |
| `indep_random_6q_ring` | `indep` | Random | `O2` | 36 | 33 | **49** | 55 | 5.32 / 4.32 | 17.86 | **3.36×** | 8 | `3.46e-16` | 0 / 0 |
| `indep_random_6q_ring` | `indep` | Random | `O3` | 36 | 33 | **48** | 55 | 7.44 / 6.34 | 16.79 | **2.26×** | 8 | `3.55e-16` | 0 / 0 |
| `native_qft_5q_linear` | `nativegates` | QFT | `O2` | 42 | 40 | 65 | 56 | 7.33 / 6.28 | 15.01 | **2.05×** | 8 | `6.18e-16` | 0 / 0 |
| `native_qft_5q_linear` | `nativegates` | QFT | `O3` | 44 | 40 | 57 | 56 | 17.14 / 16.17 | 17.34 | **1.01×** | 9 | `8.53e-16` | 0 / 0 |
| `native_ising_5q_heron` | `nativegates` | Ising | `O2` | 8 | 8 | 11 | 11 | 3.07 / 2.41 | 7.33 | **2.39×** | 0 | `1.00e-15` | 0 / 0 |
| `native_ising_5q_heron` | `nativegates` | Ising | `O3` | 8 | 8 | 11 | 11 | 3.25 / 2.67 | 9.53 | **2.93×** | 0 | `1.00e-15` | 0 / 0 |
| `native_qv_6q_ring` | `nativegates` | QV | `O2` | 29 | 29 | 54 | 48 | 10.26 / 8.80 | 16.51 | **1.61×** | 3 | `9.81e-16` | 0 / 0 |
| `native_qv_6q_ring` | `nativegates` | QV | `O3` | 29 | 29 | 55 | 48 | 15.28 / 13.88 | 15.56 | **1.02×** | 3 | `8.85e-16` | 0 / 0 |
| `mapped_ising_9q_grid3x3` | `mapped` | Ising | `O2` | 48 | 48 | 49 | 49 | 17.35 / 15.82 | 9.34 | 0.54× | 0 | `7.59e-16` | 0 / 0 |
| `mapped_ising_9q_grid3x3` | `mapped` | Ising | `O3` | 48 | 48 | 49 | 49 | 20.39 / 18.78 | 14.12 | 0.69× | 0 | `7.59e-16` | 0 / 0 |
| `mapped_ghz_9q_grid3x3` | `mapped` | GHZ | `O2` | 8 | 8 | 11 | 11 | 2.32 / 1.91 | 6.20 | **2.67×** | 0 | `0.00e+00` | 0 / 0 |
| `mapped_ghz_9q_grid3x3` | `mapped` | GHZ | `O3` | 8 | 8 | 11 | 11 | 2.64 / 2.26 | 8.16 | **3.09×** | 0 | `0.00e+00` | 0 / 0 |
| `indep_random_9q_grid3x3` | `indep` | Random | `O2` | 54 | 47 | 69 | 54 | 12.37 / 11.06 | 17.41 | **1.41×** | 10 | `1.60e-16` | 0 / 0 |
| `indep_random_9q_grid3x3` | `indep` | Random | `O3` | 54 | 43 | 63 | 46 | 12.81 / 11.63 | 19.13 | **1.49×** | 10 | `1.57e-16` | 0 / 0 |
| `mapped_random_9q_grid3x3` | `mapped` | Random | `O2` | 28 | 28 | 28 | 27 | 11.52 / 10.23 | 9.28 | 0.81× | **0** | `1.36e-16` | 0 / 0 |
| `mapped_random_9q_grid3x3` | `mapped` | Random | `O3` | 28 | 28 | **26** | 27 | 13.29 / 12.17 | 14.18 | **1.07×** | **0** | `1.11e-16` | 0 / 0 |
| `mapped_qaoa_5q_heron` | `mapped` | QAOA | `O2` | 8 | 8 | 11 | 11 | 2.53 / 2.00 | 6.97 | **2.76×** | 0 | `8.05e-16` | 0 / 0 |
| `mapped_qaoa_5q_heron` | `mapped` | QAOA | `O3` | 8 | 8 | 11 | 11 | 3.06 / 2.50 | 10.19 | **3.33×** | 0 | `8.05e-16` | 0 / 0 |

---

## 5. Suite 2 — Large-`n` (`27q`–`156q`) Final Post-Tweak Table (`s09_large_post.json`)

| Workload ID | Target | Opt | QCC `2Q` | Qiskit `2Q` | QCC `D` | Qiskit `D` | QCC Py / Rust ms | Qiskit ms | Speedup | Swaps | OOD `rzz` (`QCC/Qk`) | Peak HWM |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `hh27_random_200cx` | `heavy_hex_27` | `O2` | 1,501 | 1,349 | 582 | 501 | 42.58 / 35.03 | 38.35 | 0.90× | 445 | 0 / 0 | 165.2 MB |
| `hh27_random_200cx` | `heavy_hex_27` | `O3` | 1,395 | 1,370 | **574** | 575 | 78.04 / 70.17 | 66.78 | 0.86× | 413 | 0 / 0 | 167.3 MB |
| `hh27_ghz_27q` | `heavy_hex_27` | `O2` | 70 | 69 | **76** | 112 | **2.78** / 1.92 | 29.32 | **10.55×** | 16 | 0 / 0 | 167.3 MB |
| `hh27_ghz_27q` | `heavy_hex_27` | `O3` | 70 | 69 | **76** | 112 | **3.66** / 2.67 | 36.79 | **10.06×** | 16 | 0 / 0 | 167.3 MB |
| `hh65_random_500cx` | `heavy_hex_65` | `O2` | **6,297** | 6,444 | 1,478 | 1,160 | 221.47 / 195.66 | 172.36 | 0.78× | 1,975 | 0 / 0 | 219.4 MB |
| `hh65_random_500cx` | `heavy_hex_65` | `O3` | 6,442 | 6,381 | 1,402 | 1,183 | 325.58 / 300.86 | 227.87 | 0.70× | 2,026 | 0 / 0 | 219.4 MB |
| `hh127_random_1000cx` | `heavy_hex_127` | `O2` | 19,979 | 19,578 | 3,046 | 2,660 | **591.16** / 531.46 | 843.65 | **1.43×** | 6,415 | 0 / 0 | 242.7 MB |
| `hh127_random_1000cx` | `heavy_hex_127` | `O3` | 19,880 | 19,456 | 3,118 | 2,503 | 1,506.51 / 1,400.52 | 1,407.89 | 0.94× | 6,386 | 0 / 0 | 255.2 MB |
| `hh133_native_ising_2p` | `hh_133_frac` | `O2` | 300 | 300 | 45 | 45 | **28.74** / 16.64 | 47.50 | **1.65×** | 0 | 0 / 0 | 255.2 MB |
| `hh133_native_ising_2p` | `hh_133_frac` | `O3` | 300 | 300 | 45 | 45 | **51.77** / 39.87 | 72.34 | **1.40×** | 0 | 0 / 0 | 255.2 MB |
| `hh133_routed_ising_200` | `hh_133_frac` | `O2` | **2,055** | 2,187 | 515 | 418 | **148.52** / 126.64 | 161.93 | **1.09×** | 625 | **0** / 71 | 255.2 MB |
| `hh133_routed_ising_200` | `hh_133_frac` | `O3` | 2,055 | 2,032 | 515 | 473 | **155.77** / 135.49 | 190.39 | **1.22×** | 625 | **0** / 70 | 255.2 MB |
| `hh156_native_ising_2p` | `hh_156_frac` | `O2` | 352 | 352 | 50 | 50 | **32.30** / 18.24 | 47.58 | **1.47×** | 0 | 0 / 0 | 255.2 MB |
| `hh156_native_ising_2p` | `hh_156_frac` | `O3` | 352 | 352 | 50 | 50 | **50.55** / 39.20 | 71.46 | **1.41×** | 0 | 0 / 0 | 255.2 MB |
| `hh156_routed_ising_200` | `hh_156_frac` | `O2` | 2,177 | 2,100 | 738 | 548 | **138.03** / 120.30 | 181.71 | **1.32×** | 665 | **0** / 63 | 255.2 MB |
| `hh156_routed_ising_200` | `hh_156_frac` | `O3` | 2,177 | 1,971 | 738 | 398 | **165.41** / 143.88 | 233.38 | **1.41×** | 665 | **0** / 48 | 255.2 MB |

*(Remaining honest gaps for Phase 139 / post-`v0.9.8`: (1) depth-blind SABRE scheduling accounts for the remaining `D_2Q` gap; (2) `B=1` trades multi-trial `2Q` count for latency vs. Qiskit's internal randomized trials; (3) `hh127 O3` non-local passes still bring total Py compile time to `1.51 s` vs. `1.41 s` for Qiskit O3. Zero P0/P1 correctness or legality bugs exist.)*

---

## 6. Exact Reproduction Commands

```bash
.venv/bin/python3 -m unittest tools/independent_oracle/tests/test_s09_benchmark_smoke.py -v
.venv/bin/python3 tools/independent_oracle/benchmarks/s09_suite.py --trials 3 --out target/v4_s09_bench/s09_results_post.json
.venv/bin/python3 tools/independent_oracle/benchmarks/s09_suite.py --large-only --trials 3 --out target/v4_s09_bench/s09_large_post.json
```
