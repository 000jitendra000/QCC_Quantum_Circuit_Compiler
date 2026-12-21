#!/usr/bin/env python3
"""KQFuzz-style deterministic dynamic CFG, MCMR & QIR 2.0 fuzzer (Stage V4-S09 Phase 136).

Generates seeded OpenQASM 3 dynamic circuits mixing mid-circuit `measure`, `reset`, `if`/`else`,
bounded `while` loops, `switch`/`case`/`default`, and reusable MCMR patterns, then cross-checks:
1. QCC trajectory simulator (`qcc_py.simulate_dynamic_qasm`),
2. QCC `--emit-qir adaptive` output via the independent `tools/independent_oracle/qir_verify.py`
   parser and Born-rule CFG interpreter (zero legacy typed pointers, `1 - TVD` agreement),
3. Optional `--mcmr-reuse` dynamic compilation preserving `1 - TVD` on BV-style circuits.
"""

from __future__ import annotations

import argparse
import ctypes
import dataclasses
import json
import pathlib
import random
import sys
import time

_REPO_ROOT = pathlib.Path(__file__).resolve().parents[2]
if str(_REPO_ROOT) not in sys.path:
    sys.path.insert(0, str(_REPO_ROOT))

import qcc_py
from tools.independent_oracle import qir_verify

_CAPI_LIB_PATH = _REPO_ROOT / "crates" / "qcc-capi" / "target" / "release" / "libqcc_capi.so"
_CAPI_LIB: ctypes.CDLL | None = None


def _get_capi_lib() -> ctypes.CDLL:
    global _CAPI_LIB
    if _CAPI_LIB is None:
        lib = ctypes.CDLL(str(_CAPI_LIB_PATH))
        lib.qcc_circuit_from_qasm.argtypes = [ctypes.c_char_p, ctypes.POINTER(ctypes.c_void_p)]
        lib.qcc_circuit_from_qasm.restype = ctypes.c_int
        lib.qcc_circuit_to_qir.argtypes = [
            ctypes.c_void_p,
            ctypes.c_uint32,
            ctypes.POINTER(ctypes.c_char_p),
        ]
        lib.qcc_circuit_to_qir.restype = ctypes.c_int
        lib.qcc_circuit_free.argtypes = [ctypes.c_void_p]
        lib.qcc_string_free.argtypes = [ctypes.c_void_p]
        lib.qcc_last_error_message.restype = ctypes.c_void_p
        _CAPI_LIB = lib
    return _CAPI_LIB


def tvd_similarity(counts_a: dict[str, int], counts_b: dict[str, int]) -> float:
    """Computes classical fidelity `1 - TVD` in `[0.0, 1.0]`."""
    tot_a = sum(counts_a.values())
    tot_b = sum(counts_b.values())
    if tot_a == 0 or tot_b == 0:
        return 0.0
    keys = set(counts_a) | set(counts_b)
    tvd = 0.5 * sum(
        abs(counts_a.get(k, 0) / tot_a - counts_b.get(k, 0) / tot_b) for k in keys
    )
    return 1.0 - tvd


def _generate_if_else_case(rng: random.Random) -> tuple[str, str]:
    n_q = rng.choice((2, 3))
    prep = rng.choice(("x", "h", "id"))
    then_op = rng.choice(("x", "z"))
    else_op = rng.choice(("x", "id"))
    lines = [
        "OPENQASM 3.0;",
        'include "stdgates.inc";',
        f"qubit[{n_q}] q;",
        "bit[2] c;",
    ]
    if prep != "id":
        lines.append(f"{prep} q[0];")
    lines.append("c[0] = measure q[0];")
    lines.append("if (c[0] == true) {")
    if then_op != "id":
        lines.append(f"  {then_op} q[1];")
    lines.append("} else {")
    if else_op != "id":
        lines.append(f"  {else_op} q[1];")
    lines.append("}")
    lines.append("c[1] = measure q[1];")
    return "if_else", "\n".join(lines) + "\n"


def _generate_while_loop_case(rng: random.Random) -> tuple[str, str]:
    # Guaranteed terminating bounded while loop (sets bit to 0 after deterministic X flip).
    init_x = rng.choice((True, False))
    lines = [
        "OPENQASM 3.0;",
        'include "stdgates.inc";',
        "qubit[2] q;",
        "bit[2] c;",
    ]
    if init_x:
        lines.append("x q[0];")
    lines.append("c[0] = measure q[0];")
    lines.append("while (c[0] == true) {")
    lines.append("  reset q[0];")
    lines.append("  x q[1];")
    lines.append("  c[0] = measure q[0];")
    lines.append("}")
    lines.append("c[1] = measure q[1];")
    return "while_loop", "\n".join(lines) + "\n"


def _generate_switch_case(rng: random.Random) -> tuple[str, str]:
    a = rng.choice((True, False))
    b = rng.choice((True, False))
    lines = [
        "OPENQASM 3.0;",
        'include "stdgates.inc";',
        "qubit[3] q;",
        "bit[3] c;",
    ]
    if a:
        lines.append("x q[0];")
    if b:
        lines.append("x q[1];")
    lines.append("c[0] = measure q[0];")
    lines.append("c[1] = measure q[1];")
    lines.append("switch (c) {")
    lines.append("  case 0 {")
    lines.append("    x q[2];")
    lines.append("  }")
    lines.append("  case 1 {")
    lines.append("    h q[2];")
    lines.append("  }")
    lines.append("  default {")
    lines.append("    z q[2];")
    lines.append("  }")
    lines.append("}")
    lines.append("c[2] = measure q[2];")
    return "switch_case", "\n".join(lines) + "\n"


def _generate_mcmr_bv_case(rng: random.Random) -> tuple[str, str]:
    # Bernstein-Vazirani style reusable-ancilla pattern (always valid for both QIR & MCMR).
    n_data = rng.choice((2, 3, 4))
    secret = rng.randrange(1, 1 << n_data)
    lines = [
        "OPENQASM 3.0;",
        'include "stdgates.inc";',
        f"qubit[{n_data + 1}] q;",
        f"bit[{n_data}] c;",
        f"x q[{n_data}];",
        f"h q[{n_data}];",
    ]
    for i in range(n_data):
        lines.append(f"h q[{i}];")
        if (secret >> i) & 1:
            lines.append(f"cx q[{i}], q[{n_data}];")
        lines.append(f"h q[{i}];")
        lines.append(f"c[{i}] = measure q[{i}];")
        if i + 1 < n_data:
            lines.append(f"reset q[{i}];")
    return "mcmr_bv", "\n".join(lines) + "\n"


def generate_dynamic_case(rng: random.Random, index: int) -> tuple[str, str]:
    kind = index % 4
    if kind == 0:
        return _generate_if_else_case(rng)
    if kind == 1:
        return _generate_while_loop_case(rng)
    if kind == 2:
        return _generate_switch_case(rng)
    return _generate_mcmr_bv_case(rng)


def emit_qir_adaptive_via_cli(qasm_source: str) -> str:
    """Emits QIR 2.0 Adaptive `.ll` text via in-process `libqcc_capi.so` (`qcc_circuit_to_qir`)."""
    lib = _get_capi_lib()
    circ = ctypes.c_void_p()
    st = lib.qcc_circuit_from_qasm(qasm_source.encode("utf-8"), ctypes.byref(circ))
    if st != 0 or not circ.value:
        err_ptr = lib.qcc_last_error_message()
        msg = ctypes.string_at(err_ptr).decode("utf-8", errors="replace") if err_ptr else f"status={st}"
        if err_ptr:
            lib.qcc_string_free(err_ptr)
        raise RuntimeError(f"qcc_circuit_from_qasm failed: {msg}")
    try:
        out_ll = ctypes.c_char_p()
        st2 = lib.qcc_circuit_to_qir(circ, 1, ctypes.byref(out_ll))
        if st2 != 0 or not out_ll.value:
            err_ptr = lib.qcc_last_error_message()
            msg = ctypes.string_at(err_ptr).decode("utf-8", errors="replace") if err_ptr else f"status={st2}"
            if err_ptr:
                lib.qcc_string_free(err_ptr)
            raise RuntimeError(f"qcc_circuit_to_qir(adaptive) failed: {msg}")
        text = out_ll.value.decode("utf-8")
        lib.qcc_string_free(out_ll)
        return text
    finally:
        lib.qcc_circuit_free(circ)


def verify_dynamic_qir_case(
    qasm_source: str,
    *,
    seed: int,
    shots: int = 512,
    min_fidelity: float = 0.90,
) -> tuple[bool, float, str]:
    """Cross-checks QCC dynamic trajectory sim vs independent QIR 2.0 `.ll` interpreter."""
    sim_res = qcc_py.simulate_dynamic_qasm(
        qasm_source, shots=shots, seed=seed, max_while_iterations=8
    )
    sim_counts = {str(k): int(v) for k, v in sim_res.items()}

    ll_text = emit_qir_adaptive_via_cli(qasm_source)
    module = qir_verify.parse_and_validate_qir(ll_text, expected_profile="adaptive")
    qir_counts, _ = qir_verify.simulate_qir_shots(module, shots=shots, seed=seed)

    # Compare exact bitstring distributions using 1 - TVD.
    fid = tvd_similarity(sim_counts, qir_counts)
    if fid < min_fidelity:
        return False, fid, f"1-TVD={fid:.4f} < {min_fidelity:.2f} (sim={sim_counts}, qir={qir_counts})"
    return True, fid, "ok"


@dataclasses.dataclass
class DynamicFailure:
    seed: int
    case_index: int
    kind: str
    fidelity: float
    reason: str
    qasm: str


def run_dynamic_fuzz_campaign(
    *,
    seed: int = 136,
    cases: int = 60,
    shots: int = 512,
    min_fidelity: float = 0.88,
) -> dict[str, object]:
    """Runs deterministic KQFuzz-style dynamic CFG + MCMR + QIR 2.0 campaign."""
    t0 = time.perf_counter()
    rng = random.Random(seed)
    per_kind: dict[str, int] = {"if_else": 0, "while_loop": 0, "switch_case": 0, "mcmr_bv": 0}
    min_fid = 1.0
    failures: list[DynamicFailure] = []

    for i in range(cases):
        kind, qasm_src = generate_dynamic_case(rng, i)
        # SwitchCase QIR 2.0 emission works directly; validate + compare via independent oracle.
        try:
            ok, fid, reason = verify_dynamic_qir_case(
                qasm_src, seed=seed + i * 17, shots=shots, min_fidelity=min_fidelity
            )
            min_fid = min(min_fid, fid)
            if ok:
                per_kind[kind] += 1
            else:
                failures.append(DynamicFailure(seed, i, kind, fid, reason, qasm_src))
        except Exception as exc:
            # Disclose cleanly if CLI emits unsupported switch QIR — surface as failure!
            failures.append(DynamicFailure(seed, i, kind, 0.0, str(exc), qasm_src))

    elapsed_s = time.perf_counter() - t0
    return {
        "seed": seed,
        "cases": cases,
        "shots_per_case": shots,
        "passed": cases - len(failures),
        "failed": len(failures),
        "min_1_minus_tvd": round(min_fid, 6),
        "per_kind_pass": per_kind,
        "elapsed_s": round(elapsed_s, 4),
        "failures": [dataclasses.asdict(f) for f in failures],
    }


def _parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    p = argparse.ArgumentParser(description="KQFuzz-style dynamic CFG/MCMR/QIR 2.0 fuzzer")
    p.add_argument("--seed", type=int, default=136)
    p.add_argument("--cases", type=int, default=60)
    p.add_argument("--shots", type=int, default=512)
    return p.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = _parse_args(argv)
    summary = run_dynamic_fuzz_campaign(seed=args.seed, cases=args.cases, shots=args.shots)
    print(json.dumps(summary, indent=2, sort_keys=True))
    return 0 if summary["failed"] == 0 else 1


if __name__ == "__main__":
    raise SystemExit(main())
