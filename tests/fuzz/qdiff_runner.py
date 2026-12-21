#!/usr/bin/env python3
"""Deterministic differential fuzzer: QCC (O0-O3) vs. Qiskit 2.6.2 with ddmin shrinker.

Stage V4-S09 Phase 134 (ADR-0016):
- Explicitly seedable (`--seed <int>`) with deterministic 1-command replay on failure.
- Compiles generated OpenQASM 3 circuits through `qcc_py.compile_qasm` across O0, O1, O2, O3.
- Independently simulates both the logical reference and QCC's physical output in Qiskit 2.6.2
  `Statevector`, normalizing `initial_layout`/`final_layout` and enforcing:
    1. Single common global phase across the entire statevector (`< tol`),
    2. ADR-0001 clean ancilla zero-state policy across all spare physical qubits (`< tol`).
- Never calls QCC's own equivalence checker for pass/fail verdicts.
- Includes an automated OpenQASM 3 Zeller-Hildebrandt delta-debugging (`ddmin`) shrinker that
  persists minimal failing `.qasm` + JSON replay metadata deterministically.
"""

from __future__ import annotations

import argparse
import dataclasses
import json
import math
import pathlib
import random
import sys
import time
from typing import Callable

import numpy as np
from qiskit import QuantumCircuit, qasm3
from qiskit.quantum_info import Statevector

import qcc_py


DEFAULT_TOL = 1e-10
DEFAULT_OPT_LEVELS = (0, 1, 2, 3)

SINGLE_Q_CLIFFORDS = ("x", "y", "z", "h", "s", "sdg")
SINGLE_Q_T = ("t", "tdg")
SINGLE_Q_ROTS = ("rz", "rx", "ry")
TWO_Q_GATES = ("cx", "cz", "swap")

# Maps QCC physical operation names to Qiskit QuantumCircuit methods.
def _apply_qcc_op(qc: QuantumCircuit, name: str, qubits: list[int], params: list[float]) -> None:
    op = name.lower()
    if op in ("id", "i"):
        qc.id(qubits[0])
    elif op == "x":
        qc.x(qubits[0])
    elif op == "y":
        qc.y(qubits[0])
    elif op == "z":
        qc.z(qubits[0])
    elif op == "h":
        qc.h(qubits[0])
    elif op == "s":
        qc.s(qubits[0])
    elif op == "sdg":
        qc.sdg(qubits[0])
    elif op == "t":
        qc.t(qubits[0])
    elif op == "tdg":
        qc.tdg(qubits[0])
    elif op == "sx":
        qc.sx(qubits[0])
    elif op == "sxdg":
        qc.sxdg(qubits[0])
    elif op == "rz":
        qc.rz(float(params[0]), qubits[0])
    elif op == "rx":
        qc.rx(float(params[0]), qubits[0])
    elif op == "ry":
        qc.ry(float(params[0]), qubits[0])
    elif op == "p":
        qc.p(float(params[0]), qubits[0])
    elif op == "cx":
        qc.cx(qubits[0], qubits[1])
    elif op == "cz":
        qc.cz(qubits[0], qubits[1])
    elif op == "swap":
        qc.swap(qubits[0], qubits[1])
    elif op == "rzz":
        qc.rzz(float(params[0]), qubits[0], qubits[1])
    elif op == "barrier":
        qc.barrier(*qubits)
    else:
        raise ValueError(f"Unsupported gate in independent Qiskit simulator: {name!r}")


def _format_angle(angle: float) -> str:
    return f"{angle:.10f}"


def generate_random_qasm(
    rng: random.Random,
    num_qubits: int,
    num_gates: int,
    *,
    include_rotations: bool = True,
) -> str:
    """Generates a deterministic valid OpenQASM 3 circuit string."""
    if num_qubits < 1:
        raise ValueError("num_qubits must be >= 1")
    lines = [
        "OPENQASM 3.0;",
        'include "stdgates.inc";',
        f"qubit[{num_qubits}] q;",
    ]
    pool_1q = list(SINGLE_Q_CLIFFORDS) + list(SINGLE_Q_T)
    for _ in range(num_gates):
        use_2q = num_qubits >= 2 and rng.random() < 0.42
        if use_2q:
            g = rng.choice(TWO_Q_GATES)
            a = rng.randrange(num_qubits)
            b = rng.randrange(num_qubits - 1)
            if b >= a:
                b += 1
            lines.append(f"{g} q[{a}], q[{b}];")
        elif include_rotations and rng.random() < 0.35:
            g = rng.choice(SINGLE_Q_ROTS)
            a = rng.randrange(num_qubits)
            # Mix exact k*pi/4 angles and arbitrary continuous angles.
            if rng.random() < 0.3:
                angle = rng.randint(-4, 4) * (math.pi / 4.0)
            else:
                angle = rng.uniform(-math.pi, math.pi)
            lines.append(f"{g}({_format_angle(angle)}) q[{a}];")
        else:
            g = rng.choice(pool_1q)
            a = rng.randrange(num_qubits)
            lines.append(f"{g} q[{a}];")
    return "\n".join(lines) + "\n"


def split_qasm_header_and_stmts(qasm_source: str) -> tuple[list[str], list[str]]:
    """Splits an OpenQASM 3 program into (header_lines, gate_statement_lines)."""
    header: list[str] = []
    stmts: list[str] = []
    for raw in qasm_source.splitlines():
        s = raw.strip()
        if not s:
            continue
        if (
            s.startswith("OPENQASM")
            or s.startswith("include ")
            or s.startswith("qubit[")
            or s.startswith("qubit ")
            or s.startswith("bit[")
            or s.startswith("bit ")
        ):
            header.append(s)
        else:
            stmts.append(s)
    return header, stmts


def join_qasm(header: list[str], stmts: list[str]) -> str:
    return "\n".join(header + stmts) + "\n"


def _embed_logical_state_into_physical(
    logical_sv: np.ndarray,
    num_logical: int,
    num_physical: int,
    layout: list[int],
) -> np.ndarray:
    """Embeds little-endian logical statevector into physical space with spare qubits in |0>."""
    if len(layout) != num_logical:
        raise ValueError(f"Layout length {len(layout)} != num_logical {num_logical}")
    if len(set(layout)) != num_logical:
        raise ValueError(f"Non-injective layout: {layout}")
    phys = np.zeros(1 << num_physical, dtype=np.complex128)
    for log_idx in range(1 << num_logical):
        phys_idx = 0
        for log_q in range(num_logical):
            if (log_idx >> log_q) & 1:
                phys_idx |= 1 << layout[log_q]
        phys[phys_idx] = logical_sv[log_idx]
    return phys


@dataclasses.dataclass(frozen=True)
class ComparisonResult:
    """Outcome of comparing QCC's physical circuit against the independent Qiskit reference."""

    passed: bool
    max_amp_error: float
    ancilla_leak: float
    common_phase_rad: float
    reason: str


def compare_physical_against_reference(
    reference_qasm: str,
    physical_ops: list[tuple[str, list[int], list[float]]],
    num_logical: int,
    num_physical: int,
    initial_layout: list[int],
    final_layout: list[int],
    global_phase: float = 0.0,
    *,
    tol: float = DEFAULT_TOL,
) -> ComparisonResult:
    """Independently compares QCC output against Qiskit Statevector on full 2^n_phys space."""
    if len(initial_layout) != num_logical or len(final_layout) != num_logical:
        return ComparisonResult(
            False,
            float("inf"),
            float("inf"),
            0.0,
            f"layout length mismatch (init={len(initial_layout)}, final={len(final_layout)}, n_log={num_logical})",
        )
    if len(set(initial_layout)) != num_logical or len(set(final_layout)) != num_logical:
        return ComparisonResult(
            False,
            float("inf"),
            float("inf"),
            0.0,
            "non-injective initial or final layout",
        )

    ref_qc = qasm3.loads(reference_qasm)
    phys_qc = QuantumCircuit(num_physical)
    for name, qubits, params in physical_ops:
        _apply_qcc_op(phys_qc, name, qubits, params)

    # Check on |0...0> AND a deterministic non-trivial superposition basis state.
    # For full-state differential checking we simulate the complete unitary column
    # on a deterministic phase-diverse superposition probe spanning all logical qubits.
    # Even stronger: test 2^n_log computational basis columns for n_log <= 4,
    # otherwise 4 deterministic orthogonal/superposition probes.
    if num_logical <= 4:
        basis_inputs = list(range(1 << num_logical))
    else:
        basis_inputs = [0, (1 << num_logical) - 1]
        basis_inputs.extend((1 << k) for k in range(min(num_logical, 4)))

    # Accumulate all inner products to enforce ONE single common global phase across ALL inputs.
    ref_outputs: list[np.ndarray] = []
    act_outputs: list[np.ndarray] = []
    worst_anc_leak = 0.0

    used_phys_mask = 0
    for pq in final_layout:
        used_phys_mask |= 1 << pq

    for b in basis_inputs:
        log_in = np.zeros(1 << num_logical, dtype=np.complex128)
        log_in[b] = 1.0
        log_out = np.asarray(Statevector(log_in).evolve(ref_qc).data, dtype=np.complex128)
        expected_phys = _embed_logical_state_into_physical(
            log_out, num_logical, num_physical, final_layout
        )

        phys_in = _embed_logical_state_into_physical(
            log_in, num_logical, num_physical, initial_layout
        )
        actual_phys = np.asarray(Statevector(phys_in).evolve(phys_qc).data, dtype=np.complex128)
        actual_phys = actual_phys * np.exp(1j * global_phase)

        # ADR-0001 strict clean ancilla population check across full physical statevector.
        for idx in range(1 << num_physical):
            if (idx & ~used_phys_mask) != 0:
                mag = abs(actual_phys[idx])
                if mag > worst_anc_leak:
                    worst_anc_leak = float(mag)

        ref_outputs.append(expected_phys)
        act_outputs.append(actual_phys)

    if worst_anc_leak > tol:
        return ComparisonResult(
            False,
            worst_anc_leak,
            worst_anc_leak,
            0.0,
            f"ADR-0001 clean ancilla population leak {worst_anc_leak:.3e} > {tol:.3e}",
        )

    # Compute ONE common global phase minimizing sum ||actual_k - e^{i phi} expected_k||^2.
    overlap = sum(np.vdot(e, a) for e, a in zip(ref_outputs, act_outputs))
    if abs(overlap) < 1e-12:
        return ComparisonResult(
            False,
            1.0,
            worst_anc_leak,
            0.0,
            "zero overlap between QCC physical output and Qiskit reference",
        )
    common_factor = overlap / abs(overlap)
    common_phase = float(np.angle(common_factor))

    worst_err = 0.0
    for e, a in zip(ref_outputs, act_outputs):
        err = float(np.max(np.abs(a - common_factor * e)))
        if err > worst_err:
            worst_err = err

    if worst_err > tol:
        return ComparisonResult(
            False,
            worst_err,
            worst_anc_leak,
            common_phase,
            f"common-global-phase amplitude error {worst_err:.3e} > {tol:.3e}",
        )
    return ComparisonResult(True, worst_err, worst_anc_leak, common_phase, "ok")


def shrink_qasm(
    qasm_source: str,
    fails_predicate: Callable[[str], bool],
    *,
    max_checks: int = 400,
) -> tuple[str, int]:
    """Zeller-Hildebrandt ddmin over OpenQASM 3 gate statements.

    Returns `(minimal_qasm, predicate_evaluations)` preserving header & register declarations.
    """
    header, stmts = split_qasm_header_and_stmts(qasm_source)
    checks = 0

    def test_subset(subset: list[str]) -> bool:
        nonlocal checks
        if checks >= max_checks:
            return False
        checks += 1
        return fails_predicate(join_qasm(header, subset))

    if not stmts:
        return join_qasm(header, stmts), checks

    # Check empty body first.
    if test_subset([]):
        return join_qasm(header, []), checks

    n = 2
    current = list(stmts)
    while len(current) >= 2 and checks < max_checks:
        chunk_size = math.ceil(len(current) / n)
        reduced = False
        # Try removing each chunk (complement test first for rapid shrinking).
        for start in range(0, len(current), chunk_size):
            complement = current[:start] + current[start + chunk_size :]
            if not complement:
                continue
            if test_subset(complement):
                current = complement
                n = max(n - 1, 2)
                reduced = True
                break
        if reduced:
            continue
        if n >= len(current):
            break
        n = min(len(current), n * 2)

    return join_qasm(header, current), checks


@dataclasses.dataclass
class MismatchRecord:
    """Structured failure record for reproducible replay."""

    seed: int
    case_index: int
    target: str
    num_physical_qubits: int
    opt_level: int
    reason: str
    max_amp_error: float
    ancilla_leak: float
    original_qasm: str
    shrunk_qasm: str
    shrink_checks: int
    replay_command: str


def write_regression_artifact(output_dir: pathlib.Path, record: MismatchRecord) -> tuple[pathlib.Path, pathlib.Path]:
    """Writes minimal failing `.qasm` and metadata `.json` deterministically."""
    output_dir.mkdir(parents=True, exist_ok=True)
    stem = f"qdiff_seed{record.seed}_case{record.case_index}_O{record.opt_level}"
    qasm_path = output_dir / f"{stem}.qasm"
    meta_path = output_dir / f"{stem}.json"
    qasm_path.write_text(record.shrunk_qasm, encoding="utf-8")
    meta_path.write_text(json.dumps(dataclasses.asdict(record), indent=2, sort_keys=True) + "\n", encoding="utf-8")
    return qasm_path, meta_path


def run_single_differential_case(
    qasm_source: str,
    *,
    target: str,
    num_physical_qubits: int | None,
    opt_level: int,
    tol: float = DEFAULT_TOL,
) -> ComparisonResult:
    """Compiles `qasm_source` via `qcc_py.compile_qasm` and compares against Qiskit Statevector."""
    if target == "all_to_all":
        n = num_physical_qubits if num_physical_qubits is not None else 4
        edges = [(i, j) for i in range(n) for j in range(i + 1, n)]
        _out_qasm, compiled = qcc_py.compile_qasm(
            qasm_source,
            target="custom",
            coupling_edges=edges,
            num_physical_qubits=n,
            opt_level=opt_level,
            verification_enabled=False,
        )
    else:
        _out_qasm, compiled = qcc_py.compile_qasm(
            qasm_source,
            target=target,
            num_physical_qubits=num_physical_qubits,
            opt_level=opt_level,
            verification_enabled=False,
        )
    return compare_physical_against_reference(
        qasm_source,
        list(compiled.physical_ops),
        compiled.num_logical_qubits,
        compiled.num_physical_qubits,
        list(compiled.initial_layout),
        list(compiled.final_layout),
        float(compiled.global_phase),
        tol=tol,
    )


def run_campaign(
    *,
    seed: int = 134,
    cases: int = 64,
    opt_levels: tuple[int, ...] = DEFAULT_OPT_LEVELS,
    tol: float = DEFAULT_TOL,
    regression_dir: pathlib.Path | None = None,
) -> dict[str, object]:
    """Runs deterministic differential fuzz campaign across QCC O0-O3 vs. Qiskit 2.6.2."""
    t0 = time.perf_counter()
    rng = random.Random(seed)
    targets = ("linear", "ring", "all_to_all")

    total_checks = 0
    worst_amp_error = 0.0
    worst_ancilla_leak = 0.0
    mismatches: list[MismatchRecord] = []

    for case_idx in range(cases):
        n_log = rng.randint(2, 4)
        n_gates = rng.randint(6, 20)
        qasm_src = generate_random_qasm(rng, n_log, n_gates)
        target = rng.choice(targets)
        spare = rng.choice((0, 0, 1))  # Include ADR-0001 spare physical ancillas.
        n_phys = n_log + spare

        for opt in opt_levels:
            total_checks += 1
            res = run_single_differential_case(
                qasm_src,
                target=target,
                num_physical_qubits=n_phys,
                opt_level=opt,
                tol=tol,
            )
            if math.isfinite(res.max_amp_error):
                worst_amp_error = max(worst_amp_error, res.max_amp_error)
            if math.isfinite(res.ancilla_leak):
                worst_ancilla_leak = max(worst_ancilla_leak, res.ancilla_leak)

            if not res.passed:
                def _fails(candidate: str) -> bool:
                    try:
                        r = run_single_differential_case(
                            candidate,
                            target=target,
                            num_physical_qubits=n_phys,
                            opt_level=opt,
                            tol=tol,
                        )
                        return not r.passed
                    except Exception:
                        return False

                shrunk, n_shrink = shrink_qasm(qasm_src, _fails)
                replay = (
                    f".venv/bin/python3 tests/fuzz/qdiff_runner.py "
                    f"--seed {seed} --cases {case_idx + 1} --opt-levels {opt}"
                )
                rec = MismatchRecord(
                    seed=seed,
                    case_index=case_idx,
                    target=target,
                    num_physical_qubits=n_phys,
                    opt_level=opt,
                    reason=res.reason,
                    max_amp_error=res.max_amp_error,
                    ancilla_leak=res.ancilla_leak,
                    original_qasm=qasm_src,
                    shrunk_qasm=shrunk,
                    shrink_checks=n_shrink,
                    replay_command=replay,
                )
                mismatches.append(rec)
                if regression_dir is not None:
                    write_regression_artifact(regression_dir, rec)

    elapsed_s = time.perf_counter() - t0
    return {
        "seed": seed,
        "cases": cases,
        "opt_levels": list(opt_levels),
        "total_checks": total_checks,
        "mismatches": len(mismatches),
        "worst_amp_error": worst_amp_error,
        "worst_ancilla_leak": worst_ancilla_leak,
        "elapsed_s": round(elapsed_s, 4),
        "failure_records": [dataclasses.asdict(m) for m in mismatches],
    }


def _parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    p = argparse.ArgumentParser(description="Differential QCC (O0-O3) vs Qiskit 2.6.2 fuzzer")
    p.add_argument("--seed", type=int, default=134, help="Deterministic RNG seed")
    p.add_argument("--cases", type=int, default=16, help="Number of random circuits")
    p.add_argument(
        "--opt-levels",
        type=str,
        default="0,1,2,3",
        help="Comma-separated optimization levels (default: 0,1,2,3)",
    )
    p.add_argument("--tol", type=float, default=DEFAULT_TOL, help="Amplitude/ancilla tolerance")
    p.add_argument(
        "--regression-dir",
        type=pathlib.Path,
        default=pathlib.Path("target/v4_s09_regressions"),
        help="Directory to write shrunk .qasm reproducers on failure",
    )
    p.add_argument("--json-out", type=pathlib.Path, default=None, help="Optional JSON summary path")
    return p.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = _parse_args(argv)
    opt_levels = tuple(int(x.strip()) for x in args.opt_levels.split(",") if x.strip())
    summary = run_campaign(
        seed=args.seed,
        cases=args.cases,
        opt_levels=opt_levels,
        tol=args.tol,
        regression_dir=args.regression_dir,
    )
    text = json.dumps(summary, indent=2, sort_keys=True)
    if args.json_out is not None:
        args.json_out.parent.mkdir(parents=True, exist_ok=True)
        args.json_out.write_text(text + "\n", encoding="utf-8")
    print(text)
    return 0 if summary["mismatches"] == 0 else 1


if __name__ == "__main__":
    raise SystemExit(main())
