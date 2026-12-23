#!/usr/bin/env bash
# Real Profile-Guided Optimization (PGO) benchmark harness for QCC.
#
# Implements the exact 4-step workflow from `docs/benchmarks/v4_s09_profile_and_pgo.md`
# using `benches/v4_s09_profile.rs` (`heavy_hex_127` & `heavy_hex_156_frac`).
# Passes `--target "$HOST_TRIPLE"` on baseline, profile-generate, and profile-use
# builds so proc-macros/build scripts are NOT instrumented.
#
# Usage:
#   tools/benchmarks/run_pgo_ci.sh [OUT_DIR] [OUTER_RUNS]
#     OUT_DIR    default: target/external_pgo_report
#     OUTER_RUNS default: 3  (each run executes v4_s09_profile's internal 5-trial O2 / 3-trial O3 suite)

set -euo pipefail

OUT_DIR="${1:-target/external_pgo_report}"
OUTER_RUNS="${2:-3}"
PGO_DATA_DIR="/tmp/qcc-pgo-data"

mkdir -p "$OUT_DIR"

HOST_TRIPLE="$(rustc -vV | sed -n 's/^host: //p')"
if [[ -z "$HOST_TRIPLE" ]]; then
  echo "ERROR: could not determine rustc host triple" >&2
  exit 1
fi

LLVM_PROFDATA="$(rustc --print target-libdir)/../bin/llvm-profdata"
if [[ ! -x "$LLVM_PROFDATA" ]]; then
  echo "ERROR: llvm-profdata not found or not executable at: $LLVM_PROFDATA" >&2
  echo "Install it via: rustup component add llvm-tools-preview" >&2
  exit 1
fi

echo "[pgo] rustc: $(rustc --version)"
echo "[pgo] host triple: $HOST_TRIPLE"
echo "[pgo] llvm-profdata: $LLVM_PROFDATA"
echo "[pgo] out_dir: $OUT_DIR | outer_runs: $OUTER_RUNS"

find_bench_bin() {
  local target_dir="$1"
  local bin
  bin="$(find "$target_dir/$HOST_TRIPLE/release/deps" -maxdepth 1 -type f -executable -name 'v4_s09_profile-*' ! -name '*.d' | sort | tail -n 1)"
  if [[ -z "$bin" || ! -x "$bin" ]]; then
    echo "ERROR: compiled v4_s09_profile binary not found under $target_dir/$HOST_TRIPLE/release/deps" >&2
    exit 1
  fi
  echo "$bin"
}

# --- Step A: Baseline release benchmark build (uninstrumented) ---
echo "[pgo] Step 1/4: Building baseline release benchmark (target=$HOST_TRIPLE)..."
cargo bench --no-run --target "$HOST_TRIPLE" --target-dir target/pgo_base --bench v4_s09_profile
BASE_BIN="$(find_bench_bin target/pgo_base)"
BASE_BYTES="$(stat -c%s "$BASE_BIN")"
echo "[pgo] baseline bin: $BASE_BIN (${BASE_BYTES} bytes)"

echo "[pgo] Warming up baseline benchmark (1 run)..."
"$BASE_BIN" --label baseline_warmup > "$OUT_DIR/baseline_warmup.log"

for i in $(seq 1 "$OUTER_RUNS"); do
  echo "[pgo] Baseline run $i/$OUTER_RUNS..."
  "$BASE_BIN" --label "baseline_${i}" --out "$OUT_DIR/baseline_${i}.json" > "$OUT_DIR/baseline_${i}.log"
done

# --- Step B: Instrumented profile-generate build & training run ---
echo "[pgo] Step 2/4: Building profile-generate benchmark..."
rm -rf "$PGO_DATA_DIR"
mkdir -p "$PGO_DATA_DIR"
RUSTFLAGS="-Cprofile-generate=$PGO_DATA_DIR" \
  cargo bench --no-run --target "$HOST_TRIPLE" --target-dir target/pgo_gen --bench v4_s09_profile
GEN_BIN="$(find_bench_bin target/pgo_gen)"
echo "[pgo] Running training workload (pgo_train)..."
"$GEN_BIN" --label pgo_train --out "$OUT_DIR/pgo_train.json" > "$OUT_DIR/pgo_train.log"

PROFRAW_COUNT="$(find "$PGO_DATA_DIR" -maxdepth 2 -type f -name '*.profraw' | wc -l)"
echo "[pgo] Collected $PROFRAW_COUNT .profraw file(s) in $PGO_DATA_DIR"
if [[ "$PROFRAW_COUNT" -eq 0 ]]; then
  echo "ERROR: zero .profraw files produced under $PGO_DATA_DIR" >&2
  exit 1
fi

# --- Step C: Merge LLVM profile data ---
echo "[pgo] Step 3/4: Merging profiles with llvm-profdata..."
"$LLVM_PROFDATA" merge -o "$PGO_DATA_DIR/merged.profdata" "$PGO_DATA_DIR"
MERGED_BYTES="$(stat -c%s "$PGO_DATA_DIR/merged.profdata")"
echo "[pgo] merged.profdata: ${MERGED_BYTES} bytes"

# --- Step D: Profile-use build (do NOT silence missing-function warnings) ---
echo "[pgo] Step 4/4: Building profile-use benchmark (warnings preserved)..."
RUSTFLAGS="-Cprofile-use=$PGO_DATA_DIR/merged.profdata -Cllvm-args=-pgo-warn-missing-function" \
  cargo bench --no-run --target "$HOST_TRIPLE" --target-dir target/pgo_use --bench v4_s09_profile \
  2> >(tee "$OUT_DIR/pgo_use_build_warnings.log" >&2)
PGO_BIN="$(find_bench_bin target/pgo_use)"
PGO_BYTES="$(stat -c%s "$PGO_BIN")"
echo "[pgo] pgo bin: $PGO_BIN (${PGO_BYTES} bytes)"

echo "[pgo] Warming up PGO benchmark (1 run)..."
"$PGO_BIN" --label pgo_warmup > "$OUT_DIR/pgo_warmup.log"

for i in $(seq 1 "$OUTER_RUNS"); do
  echo "[pgo] PGO run $i/$OUTER_RUNS..."
  "$PGO_BIN" --label "pgo_${i}" --out "$OUT_DIR/pgo_${i}.json" > "$OUT_DIR/pgo_${i}.log"
done

# --- Aggregate & compare with pure stdlib Python ---
python3 - "$OUT_DIR" "$OUTER_RUNS" "$HOST_TRIPLE" "$BASE_BYTES" "$PGO_BYTES" "$PROFRAW_COUNT" "$MERGED_BYTES" <<'PY'
import json
import os
import statistics
import sys
from pathlib import Path

out_dir = Path(sys.argv[1])
outer_runs = int(sys.argv[2])
host_triple = sys.argv[3]
base_bytes = int(sys.argv[4])
pgo_bytes = int(sys.argv[5])
profraw_count = int(sys.argv[6])
merged_bytes = int(sys.argv[7])

def load_series(prefix: str):
    series = {}
    for i in range(1, outer_runs + 1):
        data = json.loads((out_dir / f"{prefix}_{i}.json").read_text(encoding="utf-8"))
        for entry in data["end_to_end"]:
            key = f"{entry['name']}|{entry['opt_level']}|t={entry['threads']}"
            series.setdefault(key, []).append(entry["p50_ms"])
    return series

base = load_series("baseline")
pgo = load_series("pgo")

rows = []
for key in sorted(base.keys()):
    b_vals = base[key]
    p_vals = pgo[key]
    b_med = statistics.median(b_vals)
    p_med = statistics.median(p_vals)
    delta_pct = ((p_med - b_med) / b_med * 100.0) if b_med > 0 else 0.0
    speedup = (b_med / p_med) if p_med > 0 else 0.0
    rows.append({
        "workload": key,
        "baseline_median_ms": round(b_med, 3),
        "baseline_min_ms": round(min(b_vals), 3),
        "baseline_max_ms": round(max(b_vals), 3),
        "pgo_median_ms": round(p_med, 3),
        "pgo_min_ms": round(min(p_vals), 3),
        "pgo_max_ms": round(max(p_vals), 3),
        "delta_pct": round(delta_pct, 2),
        "speedup_ratio": round(speedup, 3),
    })

warn_text = (out_dir / "pgo_use_build_warnings.log").read_text(encoding="utf-8")
warn_count = sum(1 for line in warn_text.splitlines() if "warning:" in line.lower())

report = {
    "host_triple": host_triple,
    "outer_runs": outer_runs,
    "profraw_files": profraw_count,
    "merged_profdata_bytes": merged_bytes,
    "baseline_binary_bytes": base_bytes,
    "pgo_binary_bytes": pgo_bytes,
    "binary_size_delta_bytes": pgo_bytes - base_bytes,
    "pgo_build_warning_lines": warn_count,
    "workloads": rows,
}

(out_dir / "pgo_report.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")

lines = [
    "## Real LLVM PGO Benchmark Report (`benches/v4_s09_profile.rs`)",
    "",
    f"- **Host**: `{host_triple}` | **Outer Runs**: `{outer_runs}` (after 1 warmup each)",
    f"- **Profiles Merged**: `{profraw_count}` `.profraw` -> `{merged_bytes}` bytes `merged.profdata`",
    f"- **Bench Binary Size**: baseline `{base_bytes}` B vs. PGO `{pgo_bytes}` B (delta `{pgo_bytes - base_bytes:+d}` B)",
    f"- **`pgo-use` Warning Lines**: `{warn_count}` (see `pgo_use_build_warnings.log`)",
    "",
    "| Workload | Baseline med (min–max) ms | PGO med (min–max) ms | Delta % | Speedup |",
    "| --- | --- | --- | --- | --- |",
]
for r in rows:
    lines.append(
        f"| `{r['workload']}` | {r['baseline_median_ms']:.2f} ({r['baseline_min_ms']:.2f}–{r['baseline_max_ms']:.2f}) "
        f"| {r['pgo_median_ms']:.2f} ({r['pgo_min_ms']:.2f}–{r['pgo_max_ms']:.2f}) "
        f"| {r['delta_pct']:+.2f}% | {r['speedup_ratio']:.3f}× |"
    )

md = "\n".join(lines) + "\n"
print("\n" + md)
step_summary = os.environ.get("GITHUB_STEP_SUMMARY")
if step_summary:
    with open(step_summary, "a", encoding="utf-8") as sf:
        sf.write(md + "\n")
PY
