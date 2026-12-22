#!/usr/bin/env python3
"""RAM-bounded local Benchpress-style & MQT 4-level benchmark suite: QCC vs. Qiskit 2.6.2.

Stage V4-S09 Phase 138 (`V4-S09.P138`, `ADR-0016`):
- **Offline disclosure**: Upstream PyPI packages `benchpress` and `mqt.bench` are NOT installed
  in this offline environment. This module implements deterministic, matched-basis local
  `Benchpress`-style circuit families (`GHZ`, `BV`, `QFT`, `QAOA`, `QV`, `Ising`, `Random`)
  and `MQT`-style 4-level abstraction tiers (`alg`, `indep`, `nativegates`, `mapped`) directly
  against live `qiskit 2.6.2` and release `qcc-py`.
- **RAM-bounded host guard (`7.5 GiB` container)**:
  - Tracks live/peak RSS via `/proc/self/status` (`VmRSS` / `VmHWM`, fallback `resource.getrusage`).
  - Runs `gc.collect()` between every workload.
  - Enforces strict `MAX_STATEVECTOR_QUBITS = 10` (never allocates statevectors above `10q`).
  - Enforces per-workload timeout guard via `signal.SIGALRM`.
- **Fairness & Radical Honesty**:
  - Identical input circuits, coupling maps, native basis gates, and equal declared trial counts
    (`N = 3` default) for QCC (`O2`/`O3`) and Qiskit `2.6.2` (`L2`/`L3`).
  - Discloses unequal internal compute budgets (`QCC routing_candidates=1` vs. Qiskit internal
    randomized SABRE trials) and Heron bounded `rzz` domain `(0, pi/2]` vs. Qiskit unconstrained
    `RZZGate`.
  - Publishes exact Wins / Ties / Losses (`W / T / L`) for `2Q`, `depth`, and `median_ms`.
"""

from __future__ import annotations

import argparse
import gc
import json
import math
import os
import pathlib
import random
import resource
import signal
import statistics
import sys
import time
from dataclasses import asdict, dataclass
from typing import Any

import numpy as np
from qiskit import QuantumCircuit, transpile
from qiskit.quantum_info import Statevector
from qiskit.transpiler import CouplingMap, PassManager

from qcc_py import QccTranspilePass


MAX_STATEVECTOR_QUBITS = 10
DEFAULT_SEED = 138
DEFAULT_TRIALS = 3
DEFAULT_TOL = 1e-10
DEFAULT_CASE_TIMEOUT_S = 180
DEFAULT_RAM_LIMIT_MB = 6400.0
EAGLE_BASIS = ("rz", "sx", "cx")
HERON_FRAC_BASIS = ("rz", "sx", "x", "rx", "cz", "rzz")
ALLOWED_NON_UNITARY = frozenset({"barrier", "measure", "reset"})
ABSTRACTION_LEVELS = ("alg", "indep", "nativegates", "mapped")
BENCH_FAMILIES = ("GHZ", "BV", "QFT", "QAOA", "QV", "Ising", "Random")


OFFLINE_DISCLOSURE = (
    "Upstream PyPI packages `benchpress` and `mqt.bench` are absent offline; "
    "this suite executes deterministic local Benchpress-style families "
    "(GHZ, BV, QFT, QAOA, QV, Ising, Random) and MQT-style 4-level tiers "
    "(alg, indep, nativegates, mapped) directly on live qiskit 2.6.2 and qcc-py."
)


class CaseTimeoutError(TimeoutError):
    """Raised when a single benchmark workload exceeds its configured timeout."""


def _timeout_handler(_signum: int, _frame: Any) -> None:
    raise CaseTimeoutError("workload exceeded per-case timeout")


def get_rss_mb() -> tuple[float, float]:
    """Returns `(current_rss_mb, peak_hwm_mb)` using `/proc/self/status` with `getrusage` fallback."""
    vm_rss_kb = 0.0
    vm_hwm_kb = 0.0
    try:
        with open("/proc/self/status", "r", encoding="utf-8") as fh:
            for line in fh:
                if line.startswith("VmRSS:"):
                    vm_rss_kb = float(line.split()[1])
                elif line.startswith("VmHWM:"):
                    vm_hwm_kb = float(line.split()[1])
        if vm_rss_kb > 0.0 or vm_hwm_kb > 0.0:
            return (vm_rss_kb / 1024.0, vm_hwm_kb / 1024.0)
    except OSError:
        pass
    ru_kb = float(resource.getrusage(resource.RUSAGE_SELF).ru_maxrss)
    return (ru_kb / 1024.0, ru_kb / 1024.0)


def _splitmix64_next(state: int) -> tuple[int, int]:
    state = (state + 0x9E3779B97F4A7C15) & 0xFFFFFFFFFFFFFFFF
    z = state
    z = ((z ^ (z >> 30)) * 0xBF58476D1CE4E5B9) & 0xFFFFFFFFFFFFFFFF
    z = ((z ^ (z >> 27)) * 0x94D049BB133111EB) & 0xFFFFFFFFFFFFFFFF
    return state, (z ^ (z >> 31)) & 0xFFFFFFFFFFFFFFFF


# ============================================================================
# Exact Heavy-Hex / Linear / Ring / Grid Topology Builders (matching QCC Rust)
# ============================================================================


def _heavy_hex_27_edges() -> list[tuple[int, int]]:
    return [
        (0, 1),
        (1, 2),
        (1, 4),
        (2, 3),
        (3, 5),
        (4, 7),
        (5, 8),
        (6, 7),
        (7, 10),
        (8, 9),
        (8, 11),
        (10, 12),
        (11, 14),
        (12, 13),
        (12, 15),
        (13, 14),
        (14, 16),
        (15, 18),
        (16, 19),
        (17, 18),
        (18, 21),
        (19, 20),
        (19, 22),
        (21, 23),
        (22, 25),
        (23, 24),
        (24, 25),
        (25, 26),
    ]


def _build_brickwall_heavy_hex(num_rails: int, hex_cols: int) -> tuple[int, list[tuple[int, int]]]:
    inner_len = 4 * hex_cols + 3
    outer_len = inner_len - 1
    bridges_per_layer = hex_cols + 1
    rail_maps: list[dict[int, int]] = []
    edges: list[tuple[int, int]] = []
    next_id = 0

    for r in range(num_rails):
        if r == 0:
            c_start, length = 0, outer_len
        elif r + 1 == num_rails:
            c_start, length = 1, outer_len
        else:
            c_start, length = 0, inner_len

        col_to_q: dict[int, int] = {}
        prev: int | None = None
        for offset in range(length):
            col = c_start + offset
            q = next_id
            next_id += 1
            col_to_q[col] = q
            if prev is not None:
                edges.append((prev, q))
            prev = q
        rail_maps.append(col_to_q)

        if r + 1 < num_rails:
            phase = 0 if r % 2 == 0 else 2
            next_start = 1 if r + 2 == num_rails else 0
            for k in range(bridges_per_layer):
                col = 4 * k + phase
                bridge = next_id
                next_id += 1
                top = rail_maps[r][col]
                bottom_offset = col - next_start
                bottom = next_id + (bridges_per_layer - 1 - k) + bottom_offset
                edges.append((top, bridge))
                edges.append((bridge, bottom))

    return next_id, edges


def _build_heron_heavy_hex(
    num_rails: int,
    rail_len: int,
    even_bridges: tuple[int, ...],
    odd_bridges: tuple[int, ...],
    trailing_stubs: tuple[int, ...] | None,
) -> tuple[int, list[tuple[int, int]]]:
    rails: list[list[int]] = []
    edges: list[tuple[int, int]] = []
    next_id = 0

    for r in range(num_rails):
        row: list[int] = []
        for c in range(rail_len):
            q = next_id
            next_id += 1
            if c > 0:
                edges.append((row[c - 1], q))
            row.append(q)
        rails.append(row)

        if r + 1 < num_rails:
            cols = even_bridges if r % 2 == 0 else odd_bridges
            next_rail_base = next_id + len(cols)
            for col in cols:
                bridge = next_id
                next_id += 1
                edges.append((rails[r][col], bridge))
                edges.append((bridge, next_rail_base + col))

    if trailing_stubs is not None:
        last_rail = rails[num_rails - 1]
        for col in trailing_stubs:
            stub = next_id
            next_id += 1
            edges.append((last_rail[col], stub))

    return next_id, edges


def _undirected_edges_for_preset(preset: str) -> tuple[int, list[tuple[int, int]], tuple[str, ...], bool]:
    """Returns `(num_physical, undirected_edges, basis_gates, is_heron_fractional)`."""
    if preset.startswith("linear:"):
        n = int(preset.split(":", 1)[1])
        return n, [(i, i + 1) for i in range(n - 1)], EAGLE_BASIS, False
    if preset.startswith("ring:"):
        n = int(preset.split(":", 1)[1])
        edges = [(i, (i + 1) % n) for i in range(n)] if n >= 3 else [(0, 1)]
        norm = sorted({(min(u, v), max(u, v)) for u, v in edges})
        return n, norm, EAGLE_BASIS, False
    if preset.startswith("grid:"):
        dims = preset.split(":", 1)[1]
        rows, cols = (int(x) for x in dims.split("x", 1))
        edges: list[tuple[int, int]] = []
        for r in range(rows):
            for c in range(cols):
                u = r * cols + c
                if c + 1 < cols:
                    edges.append((u, u + 1))
                if r + 1 < rows:
                    edges.append((u, u + cols))
        return rows * cols, edges, EAGLE_BASIS, False
    if preset == "heron_line_5_fractional":
        return 5, [(i, i + 1) for i in range(4)], HERON_FRAC_BASIS, True
    if preset == "heavy_hex_27":
        return 27, _heavy_hex_27_edges(), EAGLE_BASIS, False
    if preset == "heavy_hex_65":
        n, edges = _build_brickwall_heavy_hex(5, 2)
        return n, edges, EAGLE_BASIS, False
    if preset == "heavy_hex_127":
        n, edges = _build_brickwall_heavy_hex(7, 3)
        return n, edges, EAGLE_BASIS, False
    if preset == "heavy_hex_133_fractional":
        n, edges = _build_heron_heavy_hex(
            7, 15, (0, 4, 8, 12), (2, 6, 10, 14), (0, 4, 8, 12)
        )
        return n, edges, HERON_FRAC_BASIS, True
    if preset == "heavy_hex_156_fractional":
        n, edges = _build_heron_heavy_hex(
            8, 16, (3, 7, 11, 15), (1, 5, 9, 13), None
        )
        return n, edges, HERON_FRAC_BASIS, True
    raise ValueError(f"Unsupported preset: {preset}")


def _make_coupling_map(edges: list[tuple[int, int]]) -> CouplingMap:
    directed: list[list[int]] = []
    for u, v in edges:
        directed.append([u, v])
        directed.append([v, u])
    return CouplingMap(directed)


# ============================================================================
# Deterministic Circuit & OpenQASM 3 Generators
# ============================================================================


@dataclass
class BenchmarkWorkload:
    workload_id: str
    suite: str  # "small" or "large"
    family: str
    level: str  # "alg", "indep", "nativegates", "mapped"
    target_preset: str
    num_logical: int
    num_physical: int
    basis_gates: tuple[str, ...]
    is_heron_fractional: bool
    seed: int
    edges: list[tuple[int, int]]
    qasm_source: str
    qiskit_circuit: QuantumCircuit


def _emit_qasm_from_qc(qc: QuantumCircuit) -> str:
    """Deterministic OpenQASM 3.0 emitter supporting all gates generated in this suite."""
    lines = [
        "OPENQASM 3.0;",
        'include "stdgates.inc";',
        f"qubit[{qc.num_qubits}] q;",
    ]
    uses_rzz = any(inst.operation.name == "rzz" for inst in qc.data)
    if uses_rzz:
        lines.extend(
            [
                "",
                "gate rzz(theta) a, b {",
                "  cx a, b;",
                "  rz(theta) b;",
                "  cx a, b;",
                "}",
                "",
            ]
        )
    for inst in qc.data:
        name = inst.operation.name.lower()
        qargs = [qc.find_bit(q).index for q in inst.qubits]
        params = [float(p) for p in inst.operation.params]
        q_str = ", ".join(f"q[{i}]" for i in qargs)
        if params:
            p_str = ", ".join(f"{p:.12f}" for p in params)
            lines.append(f"{name}({p_str}) {q_str};")
        else:
            lines.append(f"{name} {q_str};")
    return "\n".join(lines) + "\n"


def _build_ghz(n: int) -> QuantumCircuit:
    qc = QuantumCircuit(n)
    qc.h(0)
    for i in range(n - 1):
        qc.cx(i, i + 1)
    return qc


def _build_bv(n: int, seed: int) -> QuantumCircuit:
    rng = random.Random(seed)
    qc = QuantumCircuit(n)
    anc = n - 1
    qc.x(anc)
    for i in range(n):
        qc.h(i)
    hidden = [rng.randint(0, 1) for _ in range(n - 1)]
    if not any(hidden):
        hidden[0] = 1
    for i, bit in enumerate(hidden):
        if bit:
            qc.cx(i, anc)
    for i in range(n - 1):
        qc.h(i)
    return qc


def _build_qft(n: int) -> QuantumCircuit:
    """Clean OpenQASM-3-safe QFT using explicit H + RZ + CX decomposition of CP."""
    qc = QuantumCircuit(n)
    for j in range(n):
        qc.h(j)
        for k in range(j + 1, n):
            angle = math.pi / (2 ** (k - j))
            # Exact CP(angle) = RZ(a/2) on both + CX; RZ(-a/2); CX (zero global phase)
            qc.rz(angle / 2.0, j)
            qc.rz(angle / 2.0, k)
            qc.cx(k, j)
            qc.rz(-angle / 2.0, j)
            qc.cx(k, j)
    for i in range(n // 2):
        qc.cx(i, n - 1 - i)
        qc.cx(n - 1 - i, i)
        qc.cx(i, n - 1 - i)
    return qc


def _build_qaoa(n: int, seed: int, *, layers: int = 2, use_rzz: bool = False) -> QuantumCircuit:
    rng = random.Random(seed)
    qc = QuantumCircuit(n)
    for i in range(n):
        qc.h(i)
    for _ in range(layers):
        gamma = rng.uniform(0.15, 0.70)
        beta = rng.uniform(0.15, 0.65)
        for i in range(n):
            j = (i + 1) % n if n >= 3 else 1 - i
            if use_rzz:
                qc.rzz(2.0 * gamma, i, j)
            else:
                qc.cx(i, j)
                qc.rz(2.0 * gamma, j)
                qc.cx(i, j)
        for i in range(n):
            qc.rx(2.0 * beta, i)
    return qc


def _build_qv(n: int, depth: int, seed: int) -> QuantumCircuit:
    rng = random.Random(seed)
    qc = QuantumCircuit(n)
    perm = list(range(n))
    for _ in range(depth):
        rng.shuffle(perm)
        for i in range(0, n - 1, 2):
            a, b = perm[i], perm[i + 1]
            qc.rz(rng.uniform(-math.pi, math.pi), a)
            qc.ry(rng.uniform(-math.pi, math.pi), a)
            qc.rz(rng.uniform(-math.pi, math.pi), b)
            qc.cx(a, b)
            qc.ry(rng.uniform(-math.pi, math.pi), b)
            qc.cx(b, a)
    return qc


def _build_ising(
    n: int,
    edges: list[tuple[int, int]],
    seed: int,
    *,
    layers: int = 2,
    use_rzz: bool = False,
) -> QuantumCircuit:
    """Native-topology or random-pair Ising Trotter evolution (always valid RZZ in (0, pi/2])."""
    rng = random.Random(seed)
    qc = QuantumCircuit(n)
    for i in range(n):
        qc.h(i)
    for _ in range(layers):
        for u, v in edges:
            theta = rng.uniform(0.12, 1.25)
            if use_rzz:
                qc.rzz(theta, u, v)
            else:
                qc.cx(u, v)
                qc.rz(theta, v)
                qc.cx(u, v)
        for i in range(n):
            qc.rx(rng.uniform(0.15, 0.85), i)
    return qc


def _build_random_routed(
    n: int,
    num_2q: int,
    seed: int,
    *,
    fractional: bool = False,
) -> QuantumCircuit:
    """Deterministic SplitMix64 layered random 2Q workload."""
    qc = QuantumCircuit(n)
    s = seed & 0xFFFFFFFFFFFFFFFF
    for i in range(n):
        qc.rz(math.pi / 2.0, i)
        qc.sx(i)
        qc.rz(math.pi / 2.0, i)
    for k in range(num_2q):
        s, r1 = _splitmix64_next(s)
        s, r2 = _splitmix64_next(s)
        a = r1 % n
        b = r2 % (n - 1)
        if b >= a:
            b += 1
        if fractional:
            s, r3 = _splitmix64_next(s)
            theta = 0.1 + ((r3 % 130) / 100.0)  # strictly in (0, pi/2]
            qc.rzz(theta, a, b)
        else:
            qc.rz(0.1 + 0.03 * (k % 11), a)
            qc.cx(a, b)
            qc.rz(0.2 + 0.05 * (k % 7), b)
    return qc


def _build_random_mapped(
    n: int,
    edges: list[tuple[int, int]],
    num_2q: int,
    seed: int,
) -> QuantumCircuit:
    """Deterministic SplitMix64 layered random 2Q workload using ONLY native coupling edges."""
    qc = QuantumCircuit(n)
    s = seed & 0xFFFFFFFFFFFFFFFF
    for i in range(n):
        qc.rz(math.pi / 2.0, i)
        qc.sx(i)
        qc.rz(math.pi / 2.0, i)
    for k in range(num_2q):
        s, r1 = _splitmix64_next(s)
        u, v = edges[r1 % len(edges)]
        if (k & 1) == 1:
            u, v = v, u
        qc.rz(0.1 + 0.03 * (k % 11), u)
        qc.cx(u, v)
        qc.rz(0.2 + 0.05 * (k % 7), v)
    return qc


def _to_native_eagle(qc: QuantumCircuit) -> QuantumCircuit:
    """Pre-lowers a logical circuit into native `{rz, sx, cx}` without coupling routing."""
    return transpile(qc, basis_gates=list(EAGLE_BASIS), optimization_level=0, seed_transpiler=0)


def _to_native_heron(qc: QuantumCircuit) -> QuantumCircuit:
    """Pre-lowers a logical circuit into native `{rz, sx, x, rx, cz, rzz}` without coupling routing."""
    return transpile(qc, basis_gates=list(HERON_FRAC_BASIS), optimization_level=0, seed_transpiler=0)


def _make_workload(
    workload_id: str,
    suite: str,
    family: str,
    level: str,
    target_preset: str,
    qc: QuantumCircuit,
    seed: int,
) -> BenchmarkWorkload:
    num_phys, edges, basis, is_heron_frac = _undirected_edges_for_preset(target_preset)
    return BenchmarkWorkload(
        workload_id=workload_id,
        suite=suite,
        family=family,
        level=level,
        target_preset=target_preset,
        num_logical=qc.num_qubits,
        num_physical=num_phys,
        basis_gates=basis,
        is_heron_fractional=is_heron_frac,
        seed=seed,
        edges=edges,
        qasm_source=_emit_qasm_from_qc(qc),
        qiskit_circuit=qc,
    )


def build_small_suite(seed: int) -> list[BenchmarkWorkload]:
    """Builds small-width (`<= 10q`) workloads spanning all 7 families & all 4 MQT levels."""
    _, g3x3_edges, _, _ = _undirected_edges_for_preset("grid:3x3")
    workloads = [
        # MQT level: alg (high-level algorithmic circuits)
        _make_workload("alg_ghz_6q_ring", "small", "GHZ", "alg", "ring:6", _build_ghz(6), seed + 1),
        _make_workload("alg_bv_7q_grid3x3", "small", "BV", "alg", "grid:3x3", _build_bv(7, seed + 2), seed + 2),
        _make_workload("alg_qft_5q_linear", "small", "QFT", "alg", "linear:5", _build_qft(5), seed + 3),
        _make_workload(
            "alg_qaoa_5q_heron",
            "small",
            "QAOA",
            "alg",
            "heron_line_5_fractional",
            _build_qaoa(5, seed + 4, layers=2, use_rzz=True),
            seed + 4,
        ),
        # MQT level: indep (target-independent logical circuits)
        _make_workload("indep_qv_6q_grid3x3", "small", "QV", "indep", "grid:3x3", _build_qv(6, 5, seed + 5), seed + 5),
        _make_workload(
            "indep_qaoa_8q_grid3x3",
            "small",
            "QAOA",
            "indep",
            "grid:3x3",
            _build_qaoa(8, seed + 6, layers=2, use_rzz=False),
            seed + 6,
        ),
        _make_workload(
            "indep_random_6q_ring",
            "small",
            "Random",
            "indep",
            "ring:6",
            _build_random_routed(6, 20, seed + 7, fractional=False),
            seed + 7,
        ),
        # MQT level: nativegates (already in target native basis, unrouted)
        _make_workload(
            "native_qft_5q_linear",
            "small",
            "QFT",
            "nativegates",
            "linear:5",
            _to_native_eagle(_build_qft(5)),
            seed + 8,
        ),
        _make_workload(
            "native_ising_5q_heron",
            "small",
            "Ising",
            "nativegates",
            "heron_line_5_fractional",
            _to_native_heron(_build_ising(5, [(i, i + 1) for i in range(4)], seed + 9, layers=2, use_rzz=True)),
            seed + 9,
        ),
        _make_workload(
            "native_qv_6q_ring",
            "small",
            "QV",
            "nativegates",
            "ring:6",
            _to_native_eagle(_build_qv(6, 4, seed + 10)),
            seed + 10,
        ),
        # MQT level: mapped (topology-aligned 9q/6q/5q circuits)
        _make_workload(
            "mapped_ising_9q_grid3x3",
            "small",
            "Ising",
            "mapped",
            "grid:3x3",
            _to_native_eagle(_build_ising(9, g3x3_edges, seed + 11, layers=2, use_rzz=False)),
            seed + 11,
        ),
        _make_workload(
            "mapped_ghz_9q_grid3x3",
            "small",
            "GHZ",
            "mapped",
            "grid:3x3",
            _to_native_eagle(_build_ghz(9)),
            seed + 12,
        ),
        _make_workload(
            "indep_random_9q_grid3x3",
            "small",
            "Random",
            "indep",
            "grid:3x3",
            _build_random_routed(9, 28, seed + 13, fractional=False),
            seed + 13,
        ),
        _make_workload(
            "mapped_random_9q_grid3x3",
            "small",
            "Random",
            "mapped",
            "grid:3x3",
            _build_random_mapped(9, g3x3_edges, 28, seed + 15),
            seed + 15,
        ),
        _make_workload(
            "mapped_qaoa_5q_heron",
            "small",
            "QAOA",
            "mapped",
            "heron_line_5_fractional",
            _to_native_heron(_build_ising(5, [(i, i + 1) for i in range(4)], seed + 14, layers=2, use_rzz=True)),
            seed + 14,
        ),
    ]
    return workloads


def build_large_suite(seed: int) -> list[BenchmarkWorkload]:
    """Builds large-`n` Eagle (`27q/65q/127q`) and Heron fractional (`133q/156q`) workloads."""
    _, e133, _, _ = _undirected_edges_for_preset("heavy_hex_133_fractional")
    _, e156, _, _ = _undirected_edges_for_preset("heavy_hex_156_fractional")
    workloads = [
        _make_workload(
            "hh27_random_200cx",
            "large",
            "Random",
            "mapped",
            "heavy_hex_27",
            _build_random_routed(27, 200, seed + 101, fractional=False),
            seed + 101,
        ),
        _make_workload(
            "hh27_ghz_27q",
            "large",
            "GHZ",
            "alg",
            "heavy_hex_27",
            _build_ghz(27),
            seed + 102,
        ),
        _make_workload(
            "hh65_random_500cx",
            "large",
            "Random",
            "mapped",
            "heavy_hex_65",
            _build_random_routed(65, 500, seed + 103, fractional=False),
            seed + 103,
        ),
        _make_workload(
            "hh127_random_1000cx",
            "large",
            "Random",
            "mapped",
            "heavy_hex_127",
            _build_random_routed(127, 1000, seed + 104, fractional=False),
            seed + 104,
        ),
        _make_workload(
            "hh133_native_ising_2p",
            "large",
            "Ising",
            "nativegates",
            "heavy_hex_133_fractional",
            _build_ising(133, e133, seed + 105, layers=2, use_rzz=True),
            seed + 105,
        ),
        _make_workload(
            "hh133_routed_ising_200",
            "large",
            "Ising",
            "indep",
            "heavy_hex_133_fractional",
            _build_random_routed(133, 200, seed + 106, fractional=True),
            seed + 106,
        ),
        _make_workload(
            "hh156_native_ising_2p",
            "large",
            "Ising",
            "nativegates",
            "heavy_hex_156_fractional",
            _build_ising(156, e156, seed + 107, layers=2, use_rzz=True),
            seed + 107,
        ),
        _make_workload(
            "hh156_routed_ising_200",
            "large",
            "Ising",
            "indep",
            "heavy_hex_156_fractional",
            _build_random_routed(156, 200, seed + 108, fractional=True),
            seed + 108,
        ),
    ]
    return workloads


def build_smoke_suite(seed: int) -> list[BenchmarkWorkload]:
    """Tiny fast suite (`< 5s`) for automated schema & sanity unittesting."""
    return [
        _make_workload("smoke_alg_ghz_4q", "small", "GHZ", "alg", "linear:5", _build_ghz(4), seed + 1),
        _make_workload(
            "smoke_native_qaoa_4q_heron",
            "small",
            "QAOA",
            "nativegates",
            "heron_line_5_fractional",
            _to_native_heron(_build_qaoa(4, seed + 2, layers=1, use_rzz=True)),
            seed + 2,
        ),
        _make_workload(
            "smoke_mapped_random_5q",
            "small",
            "Random",
            "mapped",
            "ring:5",
            _build_random_routed(5, 8, seed + 3, fractional=False),
            seed + 3,
        ),
    ]


# ============================================================================
# Independent Legality & Statevector Equivalence Verification
# ============================================================================


def _verify_qiskit_legality(
    qc: QuantumCircuit,
    basis_gates: tuple[str, ...],
    edges: list[tuple[int, int]],
    is_heron_fractional: bool,
) -> tuple[bool, int, list[str]]:
    """Checks basis-gate membership, undirected coupling legality, and Heron RZZ domain."""
    allowed = set(basis_gates) | ALLOWED_NON_UNITARY
    edge_set = {(min(u, v), max(u, v)) for u, v in edges}
    errors: list[str] = []
    ood_rzz = 0
    for inst in qc.data:
        name = inst.operation.name.lower()
        if name not in allowed:
            if len(errors) < 5:
                errors.append(f"illegal gate {name!r}")
            continue
        qargs = [qc.find_bit(q).index for q in inst.qubits]
        if len(qargs) == 2 and name not in ALLOWED_NON_UNITARY:
            pair = (min(qargs[0], qargs[1]), max(qargs[0], qargs[1]))
            if pair not in edge_set and len(errors) < 5:
                errors.append(f"illegal edge {name}{qargs}")
        if is_heron_fractional and name == "rzz":
            theta = float(inst.operation.params[0])
            if not (0.0 < theta <= (math.pi / 2.0) + 1e-12):
                ood_rzz += 1
    return (len(errors) == 0, ood_rzz, errors)


def _compare_statevector_with_layout(
    logical_qc: QuantumCircuit,
    physical_qc: QuantumCircuit,
    initial_layout: list[int],
    final_layout: list[int],
) -> tuple[float, float]:
    """Independently compares `logical_qc` vs. `physical_qc` on `|0...0>` up to one global phase.

    Enforces ADR-0001: every physical qubit outside `final_layout` must remain strictly in `|0>`.
    """
    n_log = logical_qc.num_qubits
    n_phys = physical_qc.num_qubits
    # Build input states on 3 deterministic basis probes for stronger equivalence checking:
    # |0...0>, |101...>, and uniform superposition via H^{⊗n} isn't needed—let's check |0..0>
    # and all computational basis states up to n_log <= 6 (or 4 deterministic probes for 7..10q).
    probes: list[int] = [0]
    if n_log <= 5:
        probes = list(range(1 << n_log))
    else:
        probes = [
            0,
            (1 << n_log) - 1,
            sum(1 << i for i in range(0, n_log, 2)),
            sum(1 << i for i in range(1, n_log, 2)),
        ]

    # Single common global phase learned from the first non-zero amplitude of probe 0.
    common_phase: complex | None = None
    worst_err = 0.0
    worst_anc = 0.0
    final_img = set(final_layout)
    anc_bits = [p for p in range(n_phys) if p not in final_img]
    anc_mask = sum(1 << p for p in anc_bits)

    for basis_idx in probes:
        log_in = np.zeros(1 << n_log, dtype=np.complex128)
        log_in[basis_idx] = 1.0
        log_out = Statevector(log_in).evolve(logical_qc).data

        phys_idx = 0
        for q in range(n_log):
            if (basis_idx >> q) & 1:
                phys_idx |= 1 << initial_layout[q]
        phys_in = np.zeros(1 << n_phys, dtype=np.complex128)
        phys_in[phys_idx] = 1.0
        phys_out = Statevector(phys_in).evolve(physical_qc).data

        # Expected full 2^{n_phys} vector with ancillas strictly |0>.
        expected_phys = np.zeros(1 << n_phys, dtype=np.complex128)
        for out_l in range(1 << n_log):
            amp = log_out[out_l]
            if amp == 0.0:
                continue
            out_p = 0
            for q in range(n_log):
                if (out_l >> q) & 1:
                    out_p |= 1 << final_layout[q]
            expected_phys[out_p] = amp

        # ADR-0001 ancilla population check across all states with any ancilla bit set.
        if anc_mask:
            indices = np.arange(1 << n_phys)
            anc_prob = float(np.sum(np.abs(phys_out[(indices & anc_mask) != 0]) ** 2))
            worst_anc = max(worst_anc, math.sqrt(anc_prob))

        if common_phase is None:
            pivot = int(np.argmax(np.abs(expected_phys)))
            if abs(expected_phys[pivot]) > 1e-12 and abs(phys_out[pivot]) > 1e-12:
                ratio = phys_out[pivot] / expected_phys[pivot]
                common_phase = ratio / abs(ratio)
            else:
                common_phase = 1.0 + 0.0j

        diff = float(np.max(np.abs(phys_out - common_phase * expected_phys)))
        worst_err = max(worst_err, diff)

    return worst_err, worst_anc


def _count_qiskit_2q(qc: QuantumCircuit) -> tuple[int, int, int, int]:
    ops = qc.count_ops()
    cx = int(ops.get("cx", 0))
    cz = int(ops.get("cz", 0))
    rzz = int(ops.get("rzz", 0))
    return (cx + cz + rzz, cx, cz, rzz)


# ============================================================================
# Core Runner & W/T/L Aggregation
# ============================================================================


def _run_qcc_entry(
    wl: BenchmarkWorkload,
    opt_level: int,
    trials: int,
    *,
    tol: float,
) -> dict[str, Any]:
    pass_kwargs: dict[str, Any] = {
        "opt_level": opt_level,
        "elide_swaps": True,
        "kak_resynthesis": True,
        "routing_candidates": 1,
        "verification_enabled": False,
        "score_after_kak": False,
    }
    if wl.target_preset.startswith(("linear:", "ring:")):
        pass_kwargs["coupling_map"] = _make_coupling_map(wl.edges)
    else:
        pass_kwargs["target_preset"] = wl.target_preset

    qcc_pass = QccTranspilePass(**pass_kwargs)
    pm = PassManager([qcc_pass])

    # Warmup (untimed)
    _ = pm.run(wl.qiskit_circuit)

    trial_ms: list[float] = []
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
    two_q, cx, cz, rzz = _count_qiskit_2q(last_out)
    qiskit_legality_ok, ood_rzz, legal_errors = _verify_qiskit_legality(
        last_out, wl.basis_gates, wl.edges, wl.is_heron_fractional
    )
    is_legal = bool(last_meta.is_legal) and qiskit_legality_ok

    sv_status = "skipped_exceeds_qubit_limit"
    sv_max_err: float | None = None
    sv_anc_leak: float | None = None
    if wl.num_physical <= MAX_STATEVECTOR_QUBITS:
        init_layout = [int(p) for p in last_meta.initial_layout]
        final_layout = [int(p) for p in last_meta.final_layout]
        sv_max_err, sv_anc_leak = _compare_statevector_with_layout(
            wl.qiskit_circuit, last_out, init_layout, final_layout
        )
        sv_status = "PASS" if (sv_max_err <= tol and sv_anc_leak <= tol) else "FAIL"

    return {
        "compiler": "qcc",
        "opt_level": opt_level,
        "trials": trials,
        "seeds": [wl.seed] * trials,
        "trial_ms": trial_ms,
        "rust_ms": rust_ms,
        "best_ms": min(trial_ms),
        "median_ms": statistics.median(trial_ms),
        "worst_ms": max(trial_ms),
        "rust_median_ms": statistics.median(rust_ms),
        "two_q_count": two_q,
        "cx_count": cx,
        "cz_count": cz,
        "rzz_count": rzz,
        "depth": int(last_out.depth()),
        "swaps": int(last_meta.router_swaps_inserted),
        "legal": is_legal,
        "legal_errors": legal_errors,
        "out_of_domain_rzz": ood_rzz,
        "sv_status": sv_status,
        "sv_max_err": sv_max_err,
        "sv_ancilla_leak": sv_anc_leak,
        "routing_candidates": 1,
        "equal_internal_compute_budget": False,
    }


def _run_qiskit_entry(
    wl: BenchmarkWorkload,
    opt_level: int,
    trials: int,
    *,
    tol: float,
) -> dict[str, Any]:
    cm = _make_coupling_map(wl.edges)
    basis = list(wl.basis_gates)

    # Warmup (untimed)
    _ = transpile(
        wl.qiskit_circuit,
        basis_gates=basis,
        coupling_map=cm,
        optimization_level=opt_level,
        seed_transpiler=wl.seed,
    )

    trial_ms: list[float] = []
    seeds: list[int] = []
    best_tqc = None
    best_2q = math.inf
    for t in range(trials):
        s = wl.seed + t
        seeds.append(s)
        t0 = time.perf_counter()
        tqc = transpile(
            wl.qiskit_circuit,
            basis_gates=basis,
            coupling_map=cm,
            optimization_level=opt_level,
            seed_transpiler=s,
        )
        elapsed_ms = (time.perf_counter() - t0) * 1000.0
        trial_ms.append(round(elapsed_ms, 4))
        tq, _, _, _ = _count_qiskit_2q(tqc)
        if best_tqc is None or tq < best_2q:
            best_tqc = tqc
            best_2q = tq

    assert best_tqc is not None
    two_q, cx, cz, rzz = _count_qiskit_2q(best_tqc)
    is_legal, ood_rzz, legal_errors = _verify_qiskit_legality(
        best_tqc, wl.basis_gates, wl.edges, wl.is_heron_fractional
    )

    sv_status = "skipped_exceeds_qubit_limit"
    sv_max_err: float | None = None
    sv_anc_leak: float | None = None
    if wl.num_physical <= MAX_STATEVECTOR_QUBITS:
        init_full = best_tqc.layout.initial_index_layout()
        init_layout = [int(p) for p in init_full[: wl.num_logical]]
        final_layout = [int(p) for p in best_tqc.layout.final_index_layout(filter_ancillas=True)]
        sv_max_err, sv_anc_leak = _compare_statevector_with_layout(
            wl.qiskit_circuit, best_tqc, init_layout, final_layout
        )
        sv_status = "PASS" if (sv_max_err <= tol and sv_anc_leak <= tol) else "FAIL"

    return {
        "compiler": "qiskit",
        "opt_level": opt_level,
        "trials": trials,
        "seeds": seeds,
        "trial_ms": trial_ms,
        "best_ms": min(trial_ms),
        "median_ms": statistics.median(trial_ms),
        "worst_ms": max(trial_ms),
        "two_q_count": two_q,
        "cx_count": cx,
        "cz_count": cz,
        "rzz_count": rzz,
        "depth": int(best_tqc.depth()),
        "swaps": None,
        "legal": is_legal,
        "legal_errors": legal_errors,
        "out_of_domain_rzz": ood_rzz,
        "sv_status": sv_status,
        "sv_max_err": sv_max_err,
        "sv_ancilla_leak": sv_anc_leak,
        "equal_internal_compute_budget": False,
    }


def compute_wtl(records: list[dict[str, Any]], metric: str) -> dict[str, int]:
    """Computes `{wins, ties, losses}` for QCC vs. Qiskit on `metric` (lower is better)."""
    wins = ties = losses = 0
    for rec in records:
        qcc_val = rec["qcc"][metric]
        qis_val = rec["qiskit"][metric]
        if qcc_val < qis_val:
            wins += 1
        elif qcc_val == qis_val:
            ties += 1
        else:
            losses += 1
    return {"wins": wins, "ties": ties, "losses": losses}


def run_suite(
    workloads: list[BenchmarkWorkload],
    *,
    opt_levels: tuple[int, ...],
    trials: int,
    tol: float,
    case_timeout_s: int,
    ram_limit_mb: float,
    seed: int,
) -> dict[str, Any]:
    records: list[dict[str, Any]] = []
    worst_sv_err = 0.0
    worst_anc_leak = 0.0
    all_legal = True
    all_sv_ok = True

    old_handler = signal.signal(signal.SIGALRM, _timeout_handler)
    try:
        for wl in workloads:
            for level in opt_levels:
                gc.collect()
                rss_before, hwm_before = get_rss_mb()
                if rss_before > ram_limit_mb:
                    raise MemoryError(
                        f"RSS guard triggered before {wl.workload_id} O{level}: "
                        f"{rss_before:.1f} MB > {ram_limit_mb:.1f} MB"
                    )

                signal.alarm(case_timeout_s)
                try:
                    qcc_res = _run_qcc_entry(wl, level, trials, tol=tol)
                    qiskit_res = _run_qiskit_entry(wl, level, trials, tol=tol)
                finally:
                    signal.alarm(0)

                rss_after, hwm_after = get_rss_mb()
                if not qcc_res["legal"] or not qiskit_res["legal"]:
                    all_legal = False
                for side in (qcc_res, qiskit_res):
                    if side["sv_status"] == "FAIL":
                        all_sv_ok = False
                    if side["sv_max_err"] is not None:
                        worst_sv_err = max(worst_sv_err, float(side["sv_max_err"]))
                    if side["sv_ancilla_leak"] is not None:
                        worst_anc_leak = max(worst_anc_leak, float(side["sv_ancilla_leak"]))

                rec = {
                    "workload_id": wl.workload_id,
                    "suite": wl.suite,
                    "family": wl.family,
                    "level": wl.level,
                    "target_preset": wl.target_preset,
                    "num_logical": wl.num_logical,
                    "num_physical": wl.num_physical,
                    "basis_gates": list(wl.basis_gates),
                    "is_heron_fractional": wl.is_heron_fractional,
                    "opt_level": level,
                    "seed": wl.seed,
                    "qcc": qcc_res,
                    "qiskit": qiskit_res,
                    "speedup_qiskit_over_qcc": round(
                        qiskit_res["median_ms"] / max(qcc_res["median_ms"], 1e-6), 3
                    ),
                    "rss_before_mb": round(rss_before, 2),
                    "rss_after_mb": round(rss_after, 2),
                    "peak_hwm_mb": round(max(hwm_before, hwm_after), 2),
                }
                records.append(rec)
                print(
                    f"[{wl.suite:5s}] {wl.workload_id:24s} O{level} | "
                    f"2Q {qcc_res['two_q_count']:5d} vs {qiskit_res['two_q_count']:5d} | "
                    f"D {qcc_res['depth']:5d} vs {qiskit_res['depth']:5d} | "
                    f"ms {qcc_res['median_ms']:8.2f} vs {qiskit_res['median_ms']:8.2f} "
                    f"({rec['speedup_qiskit_over_qcc']:5.2f}x) | "
                    f"sv={qcc_res['sv_status']}/{qiskit_res['sv_status']} | "
                    f"legal={qcc_res['legal']}/{qiskit_res['legal']} | "
                    f"HWM={rec['peak_hwm_mb']:.0f}MB",
                    flush=True,
                )
    finally:
        signal.alarm(0)
        signal.signal(signal.SIGALRM, old_handler)

    _, final_hwm = get_rss_mb()
    by_level: dict[str, Any] = {}
    for lv in opt_levels:
        subset = [r for r in records if r["opt_level"] == lv]
        by_level[f"O{lv}"] = {
            "count": len(subset),
            "two_q_count": compute_wtl(subset, "two_q_count"),
            "depth": compute_wtl(subset, "depth"),
            "median_ms": compute_wtl(subset, "median_ms"),
        }

    return {
        "schema_version": "1.0.0",
        "phase": "V4-S09.P138",
        "seed": seed,
        "trials": trials,
        "opt_levels": list(opt_levels),
        "max_statevector_qubits": MAX_STATEVECTOR_QUBITS,
        "tolerance": tol,
        "external_packages_available": {
            "benchpress": False,
            "mqt_bench": False,
        },
        "disclosure": OFFLINE_DISCLOSURE,
        "wtl_rule": "win if QCC < Qiskit, tie if QCC == Qiskit, loss if QCC > Qiskit (lower is better)",
        "environment": {
            "cpus": os.cpu_count(),
            "python": sys.version.split()[0],
            "qiskit": _qiskit_version(),
            "qcc_py": _qcc_version(),
            "peak_hwm_mb": round(final_hwm, 2),
        },
        "summary": {
            "total_comparisons": len(records),
            "all_legal": all_legal,
            "all_sv_passed": all_sv_ok,
            "worst_sv_err": worst_sv_err,
            "worst_ancilla_leak": worst_anc_leak,
            "wtl_all": {
                "two_q_count": compute_wtl(records, "two_q_count"),
                "depth": compute_wtl(records, "depth"),
                "median_ms": compute_wtl(records, "median_ms"),
            },
            "wtl_by_opt_level": by_level,
            "abstraction_levels_covered": sorted({r["level"] for r in records}),
            "families_covered": sorted({r["family"] for r in records}),
        },
        "records": records,
    }


def _qiskit_version() -> str:
    import qiskit

    return str(qiskit.__version__)


def _qcc_version() -> str:
    import importlib.metadata

    try:
        return importlib.metadata.version("qcc-py")
    except importlib.metadata.PackageNotFoundError:
        return "unknown"


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--seed", type=int, default=DEFAULT_SEED)
    parser.add_argument("--trials", type=int, default=DEFAULT_TRIALS)
    parser.add_argument("--tol", type=float, default=DEFAULT_TOL)
    parser.add_argument("--opt-levels", type=str, default="2,3")
    parser.add_argument("--case-timeout-s", type=int, default=DEFAULT_CASE_TIMEOUT_S)
    parser.add_argument("--ram-limit-mb", type=float, default=DEFAULT_RAM_LIMIT_MB)
    parser.add_argument("--large-only", action="store_true")
    parser.add_argument("--smoke", action="store_true")
    parser.add_argument("--out", type=pathlib.Path, default=None)
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    opt_levels = tuple(int(x.strip()) for x in args.opt_levels.split(",") if x.strip())
    if args.smoke:
        workloads = build_smoke_suite(args.seed)
        opt_levels = (2,)
        trials = 1
    elif args.large_only:
        workloads = build_large_suite(args.seed)
        trials = args.trials
    else:
        workloads = build_small_suite(args.seed)
        trials = args.trials

    print(f"OFFLINE DISCLOSURE: {OFFLINE_DISCLOSURE}", flush=True)
    report = run_suite(
        workloads,
        opt_levels=opt_levels,
        trials=trials,
        tol=args.tol,
        case_timeout_s=args.case_timeout_s,
        ram_limit_mb=args.ram_limit_mb,
        seed=args.seed,
    )

    if args.out is not None:
        args.out.parent.mkdir(parents=True, exist_ok=True)
        args.out.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
        print(f"Wrote {args.out}", flush=True)

    summary = report["summary"]
    print(f"SUMMARY: {json.dumps(summary, indent=2)}", flush=True)
    if not summary["all_legal"] or not summary["all_sv_passed"]:
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
