# QCC Stage `V4-S09` Phase 136 — Deterministic Fuzzing Campaign Report (`>= 10,000` Iterations)

- **Date**: 2026-12-21
- **Baseline**: `main` (`d2ddfa1`, post-`v0.9.5`)
- **Governance**: [`ADR-0016`](../decisions/ADR-0016-fuzzing-pgo-benchmarking.md) — `V4-S09.P136.T05`
- **Offline Toolchain Disclosure**: `cargo-fuzz` / libFuzzer is **absent** in this offline environment; sanctioned deterministic pure-Rust (`SplitMix64`), C99 ASan/UBSan/LSan, and Python/Qiskit `2.6.2` seeded harnesses were executed with **zero new external crates** and **zero `pip install`**.

---

## Combined Campaign Ledger (`12,892` Deterministic Iterations)

| Target Harness | Seed | Iterations | Result | Worst Error / Min `1-TVD` | Crashes / Leaks / Panics | Replay Command |
|---|---|---:|:---:|---:|:---:|---|
| `fuzz_lexer` (Rust `[[bin]]`) | `0xCAFE_BABE_DEAD_BEEF` | `4,000` (+`14` edge) | `PASS` | `0` invariant violations | `0 / 0 / 0` | `cargo run --release --offline --bin fuzz_lexer -- --smoke --iterations 4000` |
| `fuzz_parser` (Rust `[[bin]]`) | `0xCAFE_BABE_DEAD_BEEF` | `4,000` (+`19` edge) | `PASS` | `0` invariant violations | `0 / 0 / 0` | `cargo run --release --offline --bin fuzz_parser -- --smoke --iterations 4000` |
| `fuzz_kak_and_capi` (`U(4)` KAK: `CX`/`CZ`/`RZZ`) | `0xDEAD_BEEF_0000_0136` | `2,400` (`800×3`) | `PASS` | `cx=1.555e-15`, `cz=1.888e-15`, `rzz=1.887e-15` (`43.03 ms`) | `0 / 0 / 0` | `cargo test --release --offline --test fuzz_kak_and_capi -- --nocapture` |
| `crates/qcc-capi/tests/fuzz_capi.c` (ASan+UBSan+LSan) | `0xCA910136CAFEBEEF` | `2,000` (`242` compiles / `1,758` rejected) | `PASS` | `0` ASan/UBSan/LSan findings | `0 / 0 / 0` | `gcc -std=c99 -Wall -Wextra -Werror -O1 -fsanitize=address,undefined -Icrates/qcc-capi/include crates/qcc-capi/tests/fuzz_capi.c crates/qcc-capi/target/release/libqcc_capi.a -lpthread -ldl -lm -o /tmp/qcc_fuzz_capi && /tmp/qcc_fuzz_capi && rm -f /tmp/qcc_fuzz_capi` |
| `tests/fuzz/qdiff_runner.py` (`O0–O3` vs. Qiskit `2.6.2`) | `134` / `2026` | `192` (`64` + `128`) | `PASS` | `worst_err=3.944e-12`, `anc=0.0` | `0 / 0 / 0` | `.venv/bin/python3 tests/fuzz/qdiff_runner.py --seed 2026 --cases 32` |
| `tests/fuzz/morphq_mutator.py` (`MR1–MR10` + `>16q`) | `135` | `200` (`20` `>16q` `heavy_hex_27`) | `PASS` | `worst_small_err=4.327e-11`, `20/20` `StabilizerState` | `0 / 0 / 0` | `.venv/bin/python3 tests/fuzz/morphq_mutator.py --seed 135 --iterations 200` |
| `tests/fuzz/dynamic_fuzzer.py` (CFG + MCMR + QIR 2.0) | `136` | `100` (`25×4` kinds, `512` shots) | `PASS` | `min(1-TVD)=0.9141` (`33.90s`) | `0 / 0 / 0` | `.venv/bin/python3 tests/fuzz/dynamic_fuzzer.py --seed 136 --cases 100` |
| **Total** | — | **`12,892`** | **`PASS`** | — | **`0 / 0 / 0`** | — |

---

## Adversarial Fault-Injection Coverage (`11/11` Caught)

- `test_qdiff_runner.py`: **`4/4`** caught (missing `CX`, swapped final layout, `ADR-0001` spare-qubit leak, relative `Z` phase flip) + `ddmin` shrunk `20 -> 1` gate in `7` checks.
- `test_morphq_mutator.py`: **`4/4`** caught (broken `MR4` `π` vs `2π`, broken `MR1` inverse perm, `20q->27q` `StabilizerState` bit flip + `ADR-0001` leak, `is_legal = False`).
- `test_dynamic_fuzzer.py`: **`3/3`** caught (branch `X` dropped, `while` loop reset dropped / non-terminating caught by step limit, legacy `%Qubit*` typed pointer rejected by QIR 2.0 validator).
