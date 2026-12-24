#!/usr/bin/env python3
"""On-demand external third-party benchmark runner: QCC v1.0.0 vs. live Qiskit.

Benchmarks unmodified `qcc-py` against live `qiskit` on two upstream suites:
  1. `mqt`: Real `mqt-bench` (>= 2.3.0) circuits from 5q up to 127q/133q.
  2. `benchpress`: Curated RAM-bounded circuits discovered directly from a cloned
     `Qiskit/benchpress` repository (2..127q, 10..4000 ops, up to 20 circuits).

Also supports:
  - `all`: Runs both `mqt` and `benchpress` (requires `--benchpress-dir`).
  - `local-smoke`: Offline sanity check using 2 tiny synthetic circuits (no upstream
    packages required) to verify all 5 compiler modes, legality, `Statevector` checks,
    `W/T/L` aggregation, and JSON/Markdown output.

Reuses QCC's exact topology builders, legality checks, Heron `(0, pi/2]` RZZ domain
check, ADR-0001 layout-aware `Statevector` equivalence verifier (`<= 10q`), and
`/proc/self/status` `VmHWM` RAM guard from `tools/independent_oracle/benchmarks/s09_suite.py`.
"""

from __future__ import annotations

import argparse
import gc
import inspect
import json
import math
import os
import pathlib
import signal
import statistics
import subprocess
import sys
import time
import traceback
from collections import defaultdict
from dataclasses import dataclass
from typing import Any

from qiskit import QuantumCircuit, transpile

REPO_ROOT = pathlib.Path(__file__).resolve().parents[2]
S09_DIR = REPO_ROOT / "tools" / "independent_oracle" / "benchmarks"
if str(S09_DIR) not in sys.path:
    sys.path.insert(0, str(S09_DIR))

import s09_suite as s09  # noqa: E402
from qcc_py import QccTranspilePass  # noqa: E402
from qiskit.transpiler import PassManager  # noqa: E402


QISKIT_SEED = 42
DEFAULT_TRIALS = 3
DEFAULT_TIMEOUT_S = 45
DEFAULT_RAM_LIMIT_MB = 4096.0
DEFAULT_TOL = 1e-10
MAX_BENCHPRESS_CIRCUITS = 20
STANDARD_UNITARY_GATES = frozenset(
    {
        "id",
        "x",
        "y",
        "z",
        "h",
        "s",
        "sdg",
        "t",
        "tdg",
        "sx",
        "sxdg",
        "rx",
        "ry",
        "rz",
        "p",
        "u",
        "u1",
        "u2",
        "u3",
        "cx",
        "cy",
        "cz",
        "ch",
        "swap",
        "iswap",
        "ecr",
        "cp",
        "crx",
        "cry",
        "crz",
        "rxx",
        "ryy",
        "rzz",
        "ccx",
        "cswap",
        "barrier",
    }
)
CONTROL_FLOW_OPS = frozenset({"if_else", "while_loop", "switch_case", "for_loop"})

COMPILER_MODES: tuple[dict[str, Any], ...] = (
    {"key": "qiskit_o2", "label": "Qiskit O2", "compiler": "qiskit", "opt_level": 2},
    {"key": "qiskit_o3", "label": "Qiskit O3", "compiler": "qiskit", "opt_level": 3},
    {
        "key": "qcc_o2_b1",
        "label": "QCC O2 (B=1)",
        "compiler": "qcc",
        "opt_level": 2,
        "routing_candidates": 1,
        "score_after_kak": False,
    },
    {
        "key": "qcc_o3_b1",
        "label": "QCC O3 (B=1)",
        "compiler": "qcc",
        "opt_level": 3,
        "routing_candidates": 1,
        "score_after_kak": False,
    },
    {
        "key": "qcc_o2_b4_skak",
        "label": "QCC O2 (B=4+skak)",
        "compiler": "qcc",
        "opt_level": 2,
        "routing_candidates": 4,
        "score_after_kak": True,
    },
)

WTL_PAIRS: tuple[tuple[str, str, str], ...] = (
    ("QCC O2 (B=1) vs. Qiskit O2", "qcc_o2_b1", "qiskit_o2"),
    ("QCC O2 (B=4+skak) vs. Qiskit O2", "qcc_o2_b4_skak", "qiskit_o2"),
    ("QCC O3 (B=1) vs. Qiskit O3", "qcc_o3_b1", "qiskit_o3"),
)


@dataclass
class ExternalWorkload:
    workload_id: str
    suite: str
    family: str
    source_ref: str
    target_preset: str
    num_logical: int
    num_physical: int
    basis_gates: tuple[str, ...]
    is_heron_fractional: bool
    edges: list[tuple[int, int]]
    qiskit_circuit: QuantumCircuit
    final_measurements_stripped: bool
    decomposed_wrappers: bool


def _safe_qiskit_version() -> str:
    import qiskit

    return str(qiskit.__version__)


def _safe_qcc_version() -> str:
    import importlib.metadata

    try:
        return importlib.metadata.version("qcc-py")
    except importlib.metadata.PackageNotFoundError:
        return "unknown"


def _safe_mqt_version() -> str | None:
    try:
        import mqt.bench

        return str(getattr(mqt.bench, "__version__", "unknown"))
    except Exception:
        return None


def _git_head(repo_dir: pathlib.Path) -> str | None:
    try:
        proc = subprocess.run(
            ["git", "-C", str(repo_dir), "rev-parse", "HEAD"],
            capture_output=True,
            text=True,
            check=False,
        )
        if proc.returncode == 0:
            return proc.stdout.strip()
    except OSError:
        pass
    return None


def _select_eagle_target(num_qubits: int) -> str:
    if num_qubits <= 9:
        return "grid:3x3"
    if num_qubits <= 27:
        return "heavy_hex_27"
    if num_qubits <= 65:
        return "heavy_hex_65"
    if num_qubits <= 127:
        return "heavy_hex_127"
    raise ValueError(f"circuit width {num_qubits} exceeds Eagle heavy_hex_127")


def _select_benchpress_target(num_qubits: int) -> str:
    if num_qubits <= 27:
        return "heavy_hex_27"
    if num_qubits <= 65:
        return "heavy_hex_65"
    if num_qubits <= 127:
        return "heavy_hex_127"
    raise ValueError(f"circuit width {num_qubits} exceeds heavy_hex_127")


def _preprocess_circuit(
    qc: QuantumCircuit,
) -> tuple[QuantumCircuit | None, bool, bool, str | None]:
    """Prepares an upstream circuit identically for QCC and Qiskit.

    1. Strips terminal measurements (`remove_final_measurements(inplace=False)`).
    2. Rejects dynamic control-flow or remaining mid-circuit `measure`/`reset` ops.
    3. Decomposes high-level composite wrappers (e.g., `QFT`, `TwoLocal`, `mcx`) in
       at most 4 bounded passes without invoking target optimization.
    Returns `(processed_qc, final_measurements_stripped, decomposed_wrappers, skip_reason)`.
    """
    raw_ops = qc.count_ops()
    had_measure = int(raw_ops.get("measure", 0)) > 0
    work = qc.remove_final_measurements(inplace=False) if had_measure else qc.copy()
    stripped = had_measure and int(work.count_ops().get("measure", 0)) < int(raw_ops.get("measure", 0))

    ops = work.count_ops()
    for op_name in ops:
        low = op_name.lower()
        if low in CONTROL_FLOW_OPS:
            return None, stripped, False, f"dynamic control-flow op {op_name!r}"
        if low in ("measure", "reset"):
            return None, stripped, False, f"remaining non-unitary op {op_name!r} after terminal strip"

    # Also drop unused classical bits so both compilers see a pure unitary circuit
    if work.num_clbits > 0 and int(work.count_ops().get("measure", 0)) == 0:
        clean = QuantumCircuit(work.num_qubits, name=work.name)
        qmap = {old_q: clean.qubits[i] for i, old_q in enumerate(work.qubits)}
        for inst in work.data:
            if inst.operation.name.lower() == "barrier":
                continue
            clean.append(inst.operation, [qmap[q] for q in inst.qubits])
        work = clean

    decomposed = False
    for _ in range(4):
        unknown = [
            inst.operation.name.lower()
            for inst in work.data
            if inst.operation.name.lower() not in STANDARD_UNITARY_GATES
        ]
        if not unknown:
            break
        work = work.decompose()
        decomposed = True

    remaining_bad = sorted(
        {
            inst.operation.name.lower()
            for inst in work.data
            if inst.operation.name.lower() not in STANDARD_UNITARY_GATES
        }
    )
    if remaining_bad:
        # Final check: if any remaining op is non-unitary/control-flow, skip cleanly
        for name in remaining_bad:
            if name in CONTROL_FLOW_OPS or name in ("measure", "reset", "initialize"):
                return None, stripped, decomposed, f"unsupported op after decompose: {remaining_bad[:5]}"
        return None, stripped, decomposed, f"undecomposed wrapper gate(s): {remaining_bad[:5]}"

    if work.num_qubits < 2:
        return None, stripped, decomposed, f"circuit has fewer than 2 qubits ({work.num_qubits})"

    return work, stripped, decomposed, None


def _count_metrics(qc: QuantumCircuit) -> tuple[int, int, int, int, int, int]:
    """Returns `(two_q, cx, cz, rzz, total_1q, depth_2q)`."""
    two_q, cx, cz, rzz = s09._count_qiskit_2q(qc)
    total_1q = 0
    for inst in qc.data:
        if len(inst.qubits) == 1 and inst.operation.name.lower() not in s09.ALLOWED_NON_UNITARY:
            total_1q += 1
    depth_2q = int(
        qc.depth(
            filter_function=lambda inst: len(inst.qubits) == 2
            and inst.operation.name.lower() not in s09.ALLOWED_NON_UNITARY
        )
    )
    return two_q, cx, cz, rzz, total_1q, depth_2q


def _run_compiler_mode(
    wl: ExternalWorkload,
    mode: dict[str, Any],
    trials: int,
    *,
    tol: float,
) -> dict[str, Any]:
    cm = s09._make_coupling_map(wl.edges)
    basis = list(wl.basis_gates)
    key = mode["key"]

    if mode["compiler"] == "qiskit":
        opt_level = int(mode["opt_level"])
        # 1 untimed warmup
        _ = transpile(
            wl.qiskit_circuit,
            basis_gates=basis,
            coupling_map=cm,
            optimization_level=opt_level,
            seed_transpiler=QISKIT_SEED,
        )
        trial_ms: list[float] = []
        best_out: QuantumCircuit | None = None
        best_2q = math.inf
        for _ in range(trials):
            t0 = time.perf_counter()
            out_qc = transpile(
                wl.qiskit_circuit,
                basis_gates=basis,
                coupling_map=cm,
                optimization_level=opt_level,
                seed_transpiler=QISKIT_SEED,
            )
            elapsed_ms = (time.perf_counter() - t0) * 1000.0
            trial_ms.append(round(elapsed_ms, 4))
            tq, _, _, _ = s09._count_qiskit_2q(out_qc)
            if best_out is None or tq < best_2q:
                best_out = out_qc
                best_2q = tq

        assert best_out is not None
        two_q, cx, cz, rzz, total_1q, depth_2q = _count_metrics(best_out)
        legal, ood_rzz, legal_errors = s09._verify_qiskit_legality(
            best_out, wl.basis_gates, wl.edges, wl.is_heron_fractional
        )

        sv_status = "skipped_exceeds_qubit_limit"
        sv_max_err: float | None = None
        sv_anc_leak: float | None = None
        if wl.num_physical <= s09.MAX_STATEVECTOR_QUBITS:
            try:
                init_full = best_out.layout.initial_index_layout()
                init_layout = [int(p) for p in init_full[: wl.num_logical]]
                final_layout = [int(p) for p in best_out.layout.final_index_layout(filter_ancillas=True)]
                sv_max_err, sv_anc_leak = s09._compare_statevector_with_layout(
                    wl.qiskit_circuit, best_out, init_layout, final_layout
                )
                sv_status = "PASS" if (sv_max_err <= tol and sv_anc_leak <= tol) else "FAIL"
            except Exception as exc:
                sv_status = f"ERROR: {exc}"

        return {
            "mode": key,
            "compiler": "qiskit",
            "opt_level": opt_level,
            "trials": trials,
            "seeds": [QISKIT_SEED] * trials,
            "trial_ms": trial_ms,
            "median_ms": statistics.median(trial_ms),
            "rust_median_ms": None,
            "two_q_count": two_q,
            "cx_count": cx,
            "cz_count": cz,
            "rzz_count": rzz,
            "total_1q": total_1q,
            "depth": int(best_out.depth()),
            "depth_2q": depth_2q,
            "swaps": None,
            "legal": legal,
            "legal_errors": legal_errors,
            "ood_rzz": ood_rzz,
            "statevector_status": sv_status,
            "statevector_err": sv_max_err,
            "ancilla_leak": sv_anc_leak,
        }

    # QCC mode via QccTranspilePass
    opt_level = int(mode["opt_level"])
    pass_kwargs: dict[str, Any] = {
        "opt_level": opt_level,
        "elide_swaps": True,
        "kak_resynthesis": True,
        "routing_candidates": int(mode["routing_candidates"]),
        "verification_enabled": False,
        "score_after_kak": bool(mode["score_after_kak"]),
    }
    if wl.target_preset.startswith(("linear:", "ring:")):
        pass_kwargs["coupling_map"] = cm
    else:
        pass_kwargs["target_preset"] = wl.target_preset

    qcc_pass = QccTranspilePass(**pass_kwargs)
    pm = PassManager([qcc_pass])

    # 1 untimed warmup
    _ = pm.run(wl.qiskit_circuit)

    trial_ms = []
    rust_ms: list[float] = []
    last_out: QuantumCircuit | None = None
    last_meta = None
    for _ in range(trials):
        t0 = time.perf_counter()
        out_qc = pm.run(wl.qiskit_circuit)
        elapsed_ms = (time.perf_counter() - t0) * 1000.0
        meta = qcc_pass.last_result
        trial_ms.append(round(elapsed_ms, 4))
        rust_ms.append(round(float(meta.rust_compile_ms), 4))
        last_out = out_qc
        last_meta = meta

    assert last_out is not None and last_meta is not None
    two_q, cx, cz, rzz, total_1q, depth_2q = _count_metrics(last_out)
    qiskit_legal, ood_rzz, legal_errors = s09._verify_qiskit_legality(
        last_out, wl.basis_gates, wl.edges, wl.is_heron_fractional
    )
    legal = bool(last_meta.is_legal) and qiskit_legal

    sv_status = "skipped_exceeds_qubit_limit"
    sv_max_err = None
    sv_anc_leak = None
    if wl.num_physical <= s09.MAX_STATEVECTOR_QUBITS:
        try:
            init_layout = [int(p) for p in last_meta.initial_layout]
            final_layout = [int(p) for p in last_meta.final_layout]
            sv_max_err, sv_anc_leak = s09._compare_statevector_with_layout(
                wl.qiskit_circuit, last_out, init_layout, final_layout
            )
            sv_status = "PASS" if (sv_max_err <= tol and sv_anc_leak <= tol) else "FAIL"
        except Exception as exc:
            sv_status = f"ERROR: {exc}"

    return {
        "mode": key,
        "compiler": "qcc",
        "opt_level": opt_level,
        "routing_candidates": int(mode["routing_candidates"]),
        "score_after_kak": bool(mode["score_after_kak"]),
        "trials": trials,
        "trial_ms": trial_ms,
        "median_ms": statistics.median(trial_ms),
        "rust_median_ms": statistics.median(rust_ms),
        "two_q_count": two_q,
        "cx_count": cx,
        "cz_count": cz,
        "rzz_count": rzz,
        "total_1q": total_1q,
        "depth": int(last_out.depth()),
        "depth_2q": depth_2q,
        "swaps": int(last_meta.router_swaps_inserted),
        "legal": legal,
        "legal_errors": legal_errors,
        "ood_rzz": ood_rzz,
        "statevector_status": sv_status,
        "statevector_err": sv_max_err,
        "ancilla_leak": sv_anc_leak,
    }


def _fetch_mqt_circuit(name: str, num_qubits: int) -> QuantumCircuit:
    """Fetches a circuit from `mqt-bench` across 1.x/2.x API signatures."""
    import mqt.bench as mb

    if hasattr(mb, "get_benchmark"):
        fn = mb.get_benchmark
        level = mb.BenchmarkLevel.INDEP if hasattr(mb, "BenchmarkLevel") else "indep"
        sig = inspect.signature(fn)
        params = list(sig.parameters.keys())
        if "benchmark" in params and "circuit_size" in params:
            return fn(benchmark=name, level=level, circuit_size=num_qubits)
        if "benchmark_name" in params and "circuit_size" in params:
            return fn(benchmark_name=name, level=level, circuit_size=num_qubits)
        return fn(name, level, num_qubits)
    if hasattr(mb, "get_benchmark_indep"):
        return mb.get_benchmark_indep(name, num_qubits)
    raise RuntimeError("mqt.bench exposes neither get_benchmark nor get_benchmark_indep")


def _mqt_specs() -> list[tuple[str, int, str]]:
    """Curated MQT Bench matrix: `(benchmark_name, num_qubits, target_preset)`."""
    return [
        # Small (<= 10q, exact Statevector checked)
        ("ghz", 6, "grid:3x3"),
        ("dj", 7, "grid:3x3"),
        ("qft", 5, "grid:3x3"),
        ("qft", 8, "grid:3x3"),
        ("qaoa", 6, "grid:3x3"),
        ("vqe_real_amp", 6, "grid:3x3"),
        ("wstate", 6, "grid:3x3"),
        ("vqe_su2", 6, "grid:3x3"),
        ("qpeexact", 6, "grid:3x3"),
        # Medium / Large Eagle (27q - 127q)
        ("ghz", 27, "heavy_hex_27"),
        ("ghz", 65, "heavy_hex_65"),
        ("ghz", 127, "heavy_hex_127"),
        ("dj", 27, "heavy_hex_27"),
        ("dj", 65, "heavy_hex_65"),
        ("qft", 20, "heavy_hex_27"),
        ("qft", 30, "heavy_hex_65"),
        ("qaoa", 16, "heavy_hex_27"),
        ("wstate", 27, "heavy_hex_27"),
        ("wstate", 65, "heavy_hex_65"),
        ("vqe_su2", 20, "heavy_hex_27"),
        # Large Heron 133q fractional
        ("ghz", 50, "heavy_hex_133_fractional"),
        ("qaoa", 20, "heavy_hex_133_fractional"),
        ("dj", 50, "heavy_hex_133_fractional"),
    ]


def _run_unstripped_measure_probe() -> dict[str, Any]:
    """Single-circuit diagnostic probe on raw unstripped `ghz(5)` with terminal measure."""
    qc = QuantumCircuit(5)
    qc.h(0)
    for i in range(4):
        qc.cx(i, i + 1)
    qc.measure_all()
    try:
        pm = PassManager([QccTranspilePass(opt_level=2, target_preset="heavy_hex_27", routing_candidates=1)])
        _ = pm.run(qc)
        return {"circuit": "ghz_5_with_measure", "target": "heavy_hex_27", "status": "pass", "error": None}
    except Exception as exc:
        return {
            "circuit": "ghz_5_with_measure",
            "target": "heavy_hex_27",
            "status": "fail",
            "error": str(exc)[:400],
        }


def _load_qasm_file(path: pathlib.Path) -> QuantumCircuit:
    text = path.read_text(encoding="utf-8", errors="replace")
    if "OPENQASM 3" in text[:200]:
        import qiskit.qasm3 as qasm3

        return qasm3.loads(text)
    return QuantumCircuit.from_qasm_str(text)


def _classify_benchpress_family(path: pathlib.Path, root: pathlib.Path) -> str:
    rel = path.relative_to(root).as_posix().lower()
    for fam in ("qasmbench", "feynman", "qv", "qaoa", "clifford", "hamiltonian"):
        if fam in rel:
            return fam
    parts = path.relative_to(root).parts
    return parts[0] if len(parts) > 1 else "other"


def _discover_benchpress_workloads(
    benchpress_dir: pathlib.Path,
) -> tuple[list[ExternalWorkload], dict[str, int]]:
    """Discovers up to 20 balanced, RAM-bounded real `.qasm` circuits from `Qiskit/benchpress`."""
    all_files = sorted(benchpress_dir.rglob("*.qasm"))
    skip_counts: dict[str, int] = defaultdict(int)
    candidates: list[tuple[str, str, pathlib.Path, QuantumCircuit, bool, bool]] = []

    for fpath in all_files:
        try:
            # Skip huge files quickly (> 2 MB) to protect RAM and parse time
            if fpath.stat().st_size > 2 * 1024 * 1024:
                skip_counts["file_too_large"] += 1
                continue
            qc = _load_qasm_file(fpath)
        except Exception:
            skip_counts["parse_error"] += 1
            continue

        if not (2 <= qc.num_qubits <= 127):
            skip_counts["width_out_of_range"] += 1
            continue
        raw_ops = len(qc.data)
        if not (10 <= raw_ops <= 4000):
            skip_counts["ops_out_of_range"] += 1
            continue

        processed, stripped, decomposed, reason = _preprocess_circuit(qc)
        if processed is None:
            skip_counts[f"preprocess:{(reason or 'unknown').split(':')[0]}"] += 1
            continue
        if not (10 <= len(processed.data) <= 4000):
            skip_counts["post_preprocess_ops_out_of_range"] += 1
            continue

        fam = _classify_benchpress_family(fpath, benchpress_dir)
        rel = fpath.relative_to(benchpress_dir).as_posix()
        bucket = (
            "small"
            if processed.num_qubits <= 10
            else ("medium" if processed.num_qubits <= 27 else "large")
        )
        candidates.append((bucket, fam, fpath, processed, stripped, decomposed))

    # Deterministic balanced selection across small (<=8), medium (<=6), large (<=6)
    quotas = {"small": 8, "medium": 6, "large": 6}
    selected: list[tuple[str, str, pathlib.Path, QuantumCircuit, bool, bool]] = []
    for bucket, quota in quotas.items():
        b_cands = [c for c in candidates if c[0] == bucket]
        by_fam: dict[str, list[tuple[str, str, pathlib.Path, QuantumCircuit, bool, bool]]] = defaultdict(list)
        for c in b_cands:
            by_fam[c[1]].append(c)
        fam_keys = sorted(by_fam.keys())
        taken = 0
        idx = 0
        while taken < quota and fam_keys:
            progressed = False
            for fk in fam_keys:
                if idx < len(by_fam[fk]) and taken < quota:
                    selected.append(by_fam[fk][idx])
                    taken += 1
                    progressed = True
            if not progressed:
                break
            idx += 1

    # Top up up to MAX_BENCHPRESS_CIRCUITS if some buckets had fewer files
    selected_paths = {c[2] for c in selected}
    for c in candidates:
        if len(selected) >= MAX_BENCHPRESS_CIRCUITS:
            break
        if c[2] not in selected_paths:
            selected.append(c)
            selected_paths.add(c[2])

    workloads: list[ExternalWorkload] = []
    for _bucket, fam, fpath, qc, stripped, decomposed in selected:
        preset = _select_benchpress_target(qc.num_qubits)
        num_phys, edges, basis, is_heron_frac = s09._undirected_edges_for_preset(preset)
        rel = fpath.relative_to(benchpress_dir).as_posix()
        wl_id = f"bp_{fam}_{fpath.stem}_{qc.num_qubits}q"
        workloads.append(
            ExternalWorkload(
                workload_id=wl_id,
                suite="benchpress",
                family=fam,
                source_ref=rel,
                target_preset=preset,
                num_logical=qc.num_qubits,
                num_physical=num_phys,
                basis_gates=basis,
                is_heron_fractional=is_heron_frac,
                edges=edges,
                qiskit_circuit=qc,
                final_measurements_stripped=stripped,
                decomposed_wrappers=decomposed,
            )
        )

    stats = {
        "discovered_qasm_files": len(all_files),
        "eligible_after_filter": len(candidates),
        "selected": len(workloads),
        **dict(sorted(skip_counts.items())),
    }
    return workloads, stats


def _build_local_smoke_workloads() -> list[ExternalWorkload]:
    """Two tiny synthetic circuits for offline harness verification."""
    items: list[tuple[str, str, QuantumCircuit, str]] = [
        ("smoke_ghz_6q", "ghz", s09._build_ghz(6), "grid:3x3"),
        (
            "smoke_qaoa_5q_heron",
            "qaoa",
            s09._build_qaoa(5, seed=42, layers=1, use_rzz=True),
            "heron_line_5_fractional",
        ),
    ]
    out: list[ExternalWorkload] = []
    for wl_id, fam, raw_qc, preset in items:
        qc = raw_qc.copy()
        qc.measure_all()
        processed, stripped, decomposed, reason = _preprocess_circuit(qc)
        if processed is None:
            raise RuntimeError(f"local-smoke preprocess failed for {wl_id}: {reason}")
        num_phys, edges, basis, is_heron_frac = s09._undirected_edges_for_preset(preset)
        out.append(
            ExternalWorkload(
                workload_id=wl_id,
                suite="local-smoke",
                family=fam,
                source_ref=f"synthetic:{wl_id}",
                target_preset=preset,
                num_logical=processed.num_qubits,
                num_physical=num_phys,
                basis_gates=basis,
                is_heron_fractional=is_heron_frac,
                edges=edges,
                qiskit_circuit=processed,
                final_measurements_stripped=stripped,
                decomposed_wrappers=decomposed,
            )
        )
    return out


def _compute_wtl_tables(records: list[dict[str, Any]]) -> dict[str, dict[str, dict[str, int]]]:
    metrics = ("two_q_count", "depth", "depth_2q", "total_1q", "median_ms")
    tables: dict[str, dict[str, dict[str, int]]] = {}
    for title, lhs_key, rhs_key in WTL_PAIRS:
        table: dict[str, dict[str, int]] = {}
        for metric in metrics:
            wins = ties = losses = 0
            for rec in records:
                if rec["status"] != "ok":
                    continue
                lhs = rec["modes"].get(lhs_key)
                rhs = rec["modes"].get(rhs_key)
                if not lhs or not rhs or lhs.get("status") != "ok" or rhs.get("status") != "ok":
                    continue
                lv, rv = lhs[metric], rhs[metric]
                if lv < rv:
                    wins += 1
                elif lv == rv:
                    ties += 1
                else:
                    losses += 1
            table[metric] = {"wins": wins, "ties": ties, "losses": losses}
        tables[title] = table
    return tables


def _format_summary_md(report: dict[str, Any]) -> str:
    env = report["environment"]
    lines = [
        f"## External Benchmark Baseline (`{report['suite']}` — QCC `v{env['qcc_py']}`)",
        "",
        f"- **Qiskit**: `{env['qiskit']}` | **mqt-bench**: `{env['mqt_bench'] or 'not installed'}` | **qcc-py**: `{env['qcc_py']}`",
        f"- **Benchpress HEAD**: `{env.get('benchpress_commit') or 'n/a'}`",
        f"- **Trials**: `{report['trials']}` (1 warmup + {report['trials']} timed; Qiskit `seed_transpiler={QISKIT_SEED}`)",
        f"- **Peak RSS (`VmHWM`)**: `{env['peak_hwm_mb']:.1f} MB`",
        f"- **Unstripped `ghz(5)` measure probe**: `{report['unstripped_measure_probe']['status']}`"
        + (
            f" (`{report['unstripped_measure_probe']['error'][:120]}`)"
            if report["unstripped_measure_probe"].get("error")
            else ""
        ),
        "",
        "### Aggregate W / T / L (Lower Is Better)",
        "",
        "| Comparison | `2q_count` (W/T/L) | `depth` (W/T/L) | `depth_2q` (W/T/L) | `total_1q` (W/T/L) | `median_ms` (W/T/L) |",
        "| --- | --- | --- | --- | --- | --- |",
    ]
    for title, table in report["wtl_tables"].items():
        def _fmt(m: str) -> str:
            t = table[m]
            return f"{t['wins']}/{t['ties']}/{t['losses']}"

        lines.append(
            f"| {title} | {_fmt('two_q_count')} | {_fmt('depth')} | {_fmt('depth_2q')} | {_fmt('total_1q')} | {_fmt('median_ms')} |"
        )

    lines.extend(
        [
            "",
            "### Per-Workload Results",
            "",
            "| Workload | Target | Status | `2Q` (Qk O2 / QCC O2 B1 / QCC O2 B4+s / Qk O3 / QCC O3 B1) | `ms` (Qk O2 / QCC O2 B1 / Qk O3 / QCC O3 B1) | SV |",
            "| --- | --- | --- | --- | --- | --- |",
        ]
    )
    for rec in report["records"]:
        modes = rec["modes"]
        def _m(k: str, field: str) -> str:
            d = modes.get(k)
            if not d or d.get("status") != "ok":
                return "ERR"
            v = d[field]
            return f"{v:.1f}" if isinstance(v, float) else str(v)

        sv_vals = [
            modes[k]["statevector_status"]
            for k in modes
            if modes[k].get("status") == "ok" and modes[k].get("statevector_status") != "skipped_exceeds_qubit_limit"
        ]
        sv_str = "SKIP" if not sv_vals else ("PASS" if all(s == "PASS" for s in sv_vals) else "FAIL")
        lines.append(
            f"| `{rec['workload_id']}` | `{rec['target_preset']}` | `{rec['status']}` "
            f"| {_m('qiskit_o2','two_q_count')} / {_m('qcc_o2_b1','two_q_count')} / {_m('qcc_o2_b4_skak','two_q_count')} / {_m('qiskit_o3','two_q_count')} / {_m('qcc_o3_b1','two_q_count')} "
            f"| {_m('qiskit_o2','median_ms')} / {_m('qcc_o2_b1','median_ms')} / {_m('qiskit_o3','median_ms')} / {_m('qcc_o3_b1','median_ms')} "
            f"| {sv_str} |"
        )
    return "\n".join(lines) + "\n"


def _run_suite_workloads(
    suite_name: str,
    workloads: list[ExternalWorkload],
    *,
    trials: int,
    timeout_s: int,
    ram_limit_mb: float,
    tol: float,
    discovery_stats: dict[str, Any] | None = None,
    benchpress_commit: str | None = None,
    fetch_errors: list[dict[str, Any]] | None = None,
) -> dict[str, Any]:
    records: list[dict[str, Any]] = list(fetch_errors or [])
    old_handler = signal.signal(signal.SIGALRM, s09._timeout_handler)
    try:
        for wl in workloads:
            gc.collect()
            rss_before, hwm_before = s09.get_rss_mb()
            if rss_before > ram_limit_mb:
                records.append(
                    {
                        "workload_id": wl.workload_id,
                        "suite": wl.suite,
                        "family": wl.family,
                        "source_ref": wl.source_ref,
                        "target_preset": wl.target_preset,
                        "num_logical": wl.num_logical,
                        "num_physical": wl.num_physical,
                        "status": "skipped_ram_guard",
                        "error": f"RSS {rss_before:.1f} MB > limit {ram_limit_mb:.1f} MB",
                        "modes": {},
                    }
                )
                continue

            mode_results: dict[str, Any] = {}
            any_mode_error = False
            for mode in COMPILER_MODES:
                mkey = mode["key"]
                signal.alarm(timeout_s)
                try:
                    res = _run_compiler_mode(wl, mode, trials, tol=tol)
                    res["status"] = "ok"
                    mode_results[mkey] = res
                except Exception as exc:
                    any_mode_error = True
                    mode_results[mkey] = {
                        "mode": mkey,
                        "status": "error",
                        "error": f"{type(exc).__name__}: {exc}",
                        "traceback_tail": traceback.format_exc(limit=3),
                    }
                finally:
                    signal.alarm(0)

            rss_after, hwm_after = s09.get_rss_mb()
            rec = {
                "workload_id": wl.workload_id,
                "suite": wl.suite,
                "family": wl.family,
                "source_ref": wl.source_ref,
                "target_preset": wl.target_preset,
                "num_logical": wl.num_logical,
                "num_physical": wl.num_physical,
                "basis_gates": list(wl.basis_gates),
                "is_heron_fractional": wl.is_heron_fractional,
                "final_measurements_stripped": wl.final_measurements_stripped,
                "decomposed_wrappers": wl.decomposed_wrappers,
                "status": "partial_error" if any_mode_error else "ok",
                "rss_before_mb": round(rss_before, 2),
                "rss_after_mb": round(rss_after, 2),
                "peak_hwm_mb": round(max(hwm_before, hwm_after), 2),
                "modes": mode_results,
            }
            records.append(rec)
            print(
                f"[{suite_name}] {wl.workload_id:28s} {wl.target_preset:24s} "
                f"status={rec['status']} HWM={rec['peak_hwm_mb']:.0f}MB",
                flush=True,
            )
    finally:
        signal.alarm(0)
        signal.signal(signal.SIGALRM, old_handler)

    probe = _run_unstripped_measure_probe()
    _, final_hwm = s09.get_rss_mb()
    report: dict[str, Any] = {
        "schema_version": "1.0.0",
        "suite": suite_name,
        "trials": trials,
        "timeout_sec": timeout_s,
        "qiskit_seed": QISKIT_SEED,
        "max_statevector_qubits": s09.MAX_STATEVECTOR_QUBITS,
        "tolerance": tol,
        "environment": {
            "cpus": os.cpu_count(),
            "python": sys.version.split()[0],
            "qiskit": _safe_qiskit_version(),
            "qcc_py": _safe_qcc_version(),
            "mqt_bench": _safe_mqt_version(),
            "benchpress_commit": benchpress_commit,
            "peak_hwm_mb": round(final_hwm, 2),
        },
        "discovery_stats": discovery_stats,
        "unstripped_measure_probe": probe,
        "wtl_tables": _compute_wtl_tables(records),
        "records": records,
    }
    return report


def _run_named_suite(
    suite_name: str,
    *,
    benchpress_dir: pathlib.Path | None,
    trials: int,
    timeout_s: int,
    ram_limit_mb: float,
    tol: float,
) -> dict[str, Any]:
    if suite_name == "local-smoke":
        workloads = _build_local_smoke_workloads()
        return _run_suite_workloads(
            "local-smoke",
            workloads,
            trials=trials,
            timeout_s=timeout_s,
            ram_limit_mb=ram_limit_mb,
            tol=tol,
        )

    if suite_name == "mqt":
        workloads: list[ExternalWorkload] = []
        fetch_errors: list[dict[str, Any]] = []
        for name, n_q, preset in _mqt_specs():
            wl_id = f"mqt_{name}_{n_q}q_{preset.replace(':', '_')}"
            try:
                raw_qc = _fetch_mqt_circuit(name, n_q)
                processed, stripped, decomposed, reason = _preprocess_circuit(raw_qc)
                if processed is None:
                    fetch_errors.append(
                        {
                            "workload_id": wl_id,
                            "suite": "mqt",
                            "family": name,
                            "source_ref": f"mqt-bench:{name}:{n_q}",
                            "target_preset": preset,
                            "num_logical": n_q,
                            "num_physical": s09._undirected_edges_for_preset(preset)[0],
                            "status": "skipped",
                            "error": reason,
                            "modes": {},
                        }
                    )
                    continue
                num_phys, edges, basis, is_heron_frac = s09._undirected_edges_for_preset(preset)
                workloads.append(
                    ExternalWorkload(
                        workload_id=wl_id,
                        suite="mqt",
                        family=name,
                        source_ref=f"mqt-bench:{name}:{n_q}",
                        target_preset=preset,
                        num_logical=processed.num_qubits,
                        num_physical=num_phys,
                        basis_gates=basis,
                        is_heron_fractional=is_heron_frac,
                        edges=edges,
                        qiskit_circuit=processed,
                        final_measurements_stripped=stripped,
                        decomposed_wrappers=decomposed,
                    )
                )
            except Exception as exc:
                fetch_errors.append(
                    {
                        "workload_id": wl_id,
                        "suite": "mqt",
                        "family": name,
                        "source_ref": f"mqt-bench:{name}:{n_q}",
                        "target_preset": preset,
                        "num_logical": n_q,
                        "num_physical": s09._undirected_edges_for_preset(preset)[0],
                        "status": "error",
                        "error": f"{type(exc).__name__}: {exc}",
                        "traceback_tail": traceback.format_exc(limit=3),
                        "modes": {},
                    }
                )
        return _run_suite_workloads(
            "mqt",
            workloads,
            trials=trials,
            timeout_s=timeout_s,
            ram_limit_mb=ram_limit_mb,
            tol=tol,
            fetch_errors=fetch_errors,
        )

    if suite_name == "benchpress":
        if benchpress_dir is None or not benchpress_dir.is_dir():
            raise ValueError("--benchpress-dir must point to an existing cloned Qiskit/benchpress directory")
        commit = _git_head(benchpress_dir)
        workloads, stats = _discover_benchpress_workloads(benchpress_dir)
        return _run_suite_workloads(
            "benchpress",
            workloads,
            trials=trials,
            timeout_s=timeout_s,
            ram_limit_mb=ram_limit_mb,
            tol=tol,
            discovery_stats=stats,
            benchpress_commit=commit,
        )

    raise ValueError(f"Unsupported suite: {suite_name}")


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--suite",
        choices=("mqt", "benchpress", "all", "local-smoke"),
        required=True,
        help="Benchmark suite to run",
    )
    parser.add_argument(
        "--benchpress-dir",
        type=pathlib.Path,
        default=None,
        help="Path to cloned Qiskit/benchpress repository (for --suite benchpress|all)",
    )
    parser.add_argument("--trials", type=int, default=DEFAULT_TRIALS)
    parser.add_argument("--timeout-sec", type=int, default=DEFAULT_TIMEOUT_S)
    parser.add_argument("--ram-limit-mb", type=float, default=DEFAULT_RAM_LIMIT_MB)
    parser.add_argument("--tol", type=float, default=DEFAULT_TOL)
    parser.add_argument(
        "--out-dir",
        type=pathlib.Path,
        default=pathlib.Path("target/external_benchmarks"),
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    args.out_dir.mkdir(parents=True, exist_ok=True)
    suites = ("mqt", "benchpress") if args.suite == "all" else (args.suite,)
    summaries: list[str] = []
    exit_code = 0

    for sname in suites:
        report = _run_named_suite(
            sname,
            benchpress_dir=args.benchpress_dir,
            trials=args.trials,
            timeout_s=args.timeout_sec,
            ram_limit_mb=args.ram_limit_mb,
            tol=args.tol,
        )
        json_path = args.out_dir / f"{sname}_baseline_v1_0_0.json"
        json_path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
        md = _format_summary_md(report)
        summaries.append(md)
        print("\n" + md, flush=True)

        # In local-smoke mode, strictly fail on any legality/SV/compiler failure
        if sname == "local-smoke":
            for rec in report["records"]:
                if rec["status"] != "ok":
                    exit_code = 1
                for mres in rec["modes"].values():
                    if mres.get("status") != "ok":
                        exit_code = 1
                    elif not mres.get("legal"):
                        exit_code = 1
                    elif mres.get("statevector_status") not in ("PASS", "skipped_exceeds_qubit_limit"):
                        exit_code = 1

    summary_md = "\n---\n\n".join(summaries)
    (args.out_dir / "summary.md").write_text(summary_md, encoding="utf-8")
    step_summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if step_summary:
        with open(step_summary, "a", encoding="utf-8") as sf:
            sf.write(summary_md + "\n")

    return exit_code


if __name__ == "__main__":
    raise SystemExit(main())
