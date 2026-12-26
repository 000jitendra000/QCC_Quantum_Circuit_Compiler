"""Independent QIR 2.0 textual LLVM IR (`.ll`) parser, validator, and execution oracle (`V4-S07.P125`).

Strictly independent of QCC's internal Rust simulator and internal QIR verifier:
- Parses QIR 2.0 `.ll` directly in Python (opaque `ptr` pointers only).
- Auto-detects optional external `qir-runner` on `PATH` via `shutil.which("qir-runner")`.
- Falls back transparently to an independent Qiskit `2.6.2` `Statevector` + NumPy Born-rule
  QIR 2.0 CFG interpreter, explicitly reporting `execution_backend` as either
  `"qir_runner"` or `"python_qiskit_qir_interpreter"`.

Usage:
    python3 tools/independent_oracle/qir_verify.py <file.ll> [--profile base|adaptive] [--shots N] [--seed S] [--json]
"""

from __future__ import annotations

import argparse
import json
import math
import re
import shutil
import subprocess
import sys
from collections import Counter
from dataclasses import asdict, dataclass, field
from pathlib import Path
from typing import Any

import numpy as np
from qiskit import QuantumCircuit
from qiskit.circuit.library import (
    CCXGate,
    CXGate,
    CZGate,
    HGate,
    RXGate,
    RYGate,
    RZGate,
    RZZGate,
    SdgGate,
    SGate,
    SwapGate,
    SXdgGate,
    SXGate,
    TdgGate,
    TGate,
    XGate,
    YGate,
    ZGate,
)
from qiskit.quantum_info import Statevector

BACKEND_QIR_RUNNER = "qir_runner"
BACKEND_PYTHON_SIM = "python_qiskit_qir_interpreter"

FORBIDDEN_TYPED_POINTERS = ("%Qubit*", "%Result*", "i8*")
DEFAULT_MAX_STEPS = 50_000


class QirValidationError(ValueError):
    """Raised when a QIR 2.0 `.ll` module fails independent structural validation."""


class QirExecutionError(RuntimeError):
    """Raised when QIR 2.0 execution fails or exceeds the step budget."""


@dataclass
class QirDeclaration:
    name: str
    ret_ty: str
    param_tys: list[str]


@dataclass
class QirModule:
    entry_name: str
    profile: str
    required_num_qubits: int
    required_num_results: int
    global_phase_rad: float
    declarations: dict[str, QirDeclaration]
    blocks: dict[str, list[str]]
    block_order: list[str]
    qis_gate_counts: dict[str, int] = field(default_factory=dict)


@dataclass
class QirVerifyReport:
    valid: bool
    profile: str
    execution_backend: str
    qir_runner_available: bool
    required_num_qubits: int
    required_num_results: int
    global_phase_rad: float
    qis_gate_counts: dict[str, int]
    recorded_results: list[int]
    shots: int
    counts: dict[str, int]


def detect_qir_runner() -> str | None:
    """Returns full path to `qir-runner` if available on `PATH`, else `None`."""
    return shutil.which("qir-runner")


def _strip_comment(line: str) -> str:
    in_str = False
    escaped = False
    for i, ch in enumerate(line):
        if in_str:
            if escaped:
                escaped = False
            elif ch == "\\":
                escaped = True
            elif ch == '"':
                in_str = False
        elif ch == '"':
            in_str = True
        elif ch == ";":
            return line[:i]
    return line


def _split_top_level_commas(text: str) -> list[str]:
    parts: list[str] = []
    depth = 0
    start = 0
    for i, ch in enumerate(text):
        if ch == "(":
            depth += 1
        elif ch == ")":
            depth = max(0, depth - 1)
        elif ch == "," and depth == 0:
            item = text[start:i].strip()
            if item:
                parts.append(item)
            start = i + 1
    tail = text[start:].strip()
    if tail:
        parts.append(tail)
    return parts


def _parse_static_ptr(arg_text: str) -> int:
    s = arg_text.strip()
    if s.startswith("ptr "):
        s = s[4:].strip()
    if s == "null":
        return 0
    m = re.fullmatch(r"inttoptr\s*\(\s*i64\s+(\d+)\s+to\s+ptr\s*\)", s)
    if m:
        return int(m.group(1))
    raise QirExecutionError(f"unsupported QIR static pointer operand: {arg_text!r}")


def _parse_double(arg_text: str) -> float:
    s = arg_text.strip()
    if s.startswith("double "):
        s = s[7:].strip()
    try:
        val = float(s)
    except ValueError as exc:
        raise QirExecutionError(f"invalid double literal: {arg_text!r}") from exc
    if not math.isfinite(val):
        raise QirExecutionError(f"non-finite double literal: {arg_text!r}")
    return val


def _parse_i64(arg_text: str) -> int:
    s = arg_text.strip()
    if s.startswith("i64 "):
        s = s[4:].strip()
    return int(s)


def _parse_call(rhs: str) -> tuple[str, str, list[str]] | None:
    m = re.match(r"call\s+(\S+)\s+@([A-Za-z0-9_.$]+)\((.*)\)$", rhs.strip())
    if not m:
        return None
    ret_ty, name, raw_args = m.group(1), m.group(2), m.group(3).strip()
    args = _split_top_level_commas(raw_args) if raw_args else []
    return ret_ty, name, args


def _collect_labels(line: str) -> list[str]:
    return re.findall(r"label\s+%([A-Za-z0-9_.$]+)", line)


def parse_and_validate_qir(
    ll_text: str,
    expected_profile: str | None = None,
) -> QirModule:
    """Independently parses and structurally validates a QIR 2.0 `.ll` module."""
    lines = ll_text.splitlines()
    declarations: dict[str, QirDeclaration] = {}
    has_module_flags = False
    found_major = False
    found_minor = False
    found_dyn_q = False
    found_dyn_r = False
    attr_line: str | None = None

    for idx, raw in enumerate(lines, start=1):
        line = _strip_comment(raw).strip()
        if not line:
            continue
        for tok in FORBIDDEN_TYPED_POINTERS:
            if tok in line:
                raise QirValidationError(
                    f"line {idx}: forbidden legacy typed pointer {tok!r} (QIR 2.0 requires opaque ptr)"
                )
        if line.startswith("declare "):
            m = re.match(
                r"declare\s+(\S+)\s+@([A-Za-z0-9_.$]+)\((.*)\)(?:\s+#\d+)?$", line
            )
            if not m:
                raise QirValidationError(f"line {idx}: malformed declare: {line!r}")
            ret_ty, name, params_s = m.group(1), m.group(2), m.group(3).strip()
            params = _split_top_level_commas(params_s) if params_s else []
            declarations[name] = QirDeclaration(name=name, ret_ty=ret_ty, param_tys=params)
        elif line.startswith("!llvm.module.flags"):
            has_module_flags = True
        elif '"qir_major_version"' in line and "i32 2" in line:
            found_major = True
        elif '"qir_minor_version"' in line and "i32 0" in line:
            found_minor = True
        elif '"dynamic_qubit_management"' in line and "i1 false" in line:
            found_dyn_q = True
        elif '"dynamic_result_management"' in line and "i1 false" in line:
            found_dyn_r = True
        elif line.startswith("attributes #0 ="):
            attr_line = line

    if not (has_module_flags and found_major and found_minor and found_dyn_q and found_dyn_r):
        raise QirValidationError(
            "missing required QIR 2.0 !llvm.module.flags "
            "(qir_major_version=2, qir_minor_version=0, dynamic_qubit_management=false, "
            "dynamic_result_management=false)"
        )
    if attr_line is None:
        raise QirValidationError("missing attributes #0 entry-point metadata")
    for req in ('"entry_point"', '"output_labeling_schema"'):
        if req not in attr_line:
            raise QirValidationError(f"missing required entry-point attribute {req}")

    if '"qir_profiles"="base_profile"' in attr_line:
        profile = "base_profile"
    elif '"qir_profiles"="adaptive_profile"' in attr_line:
        profile = "adaptive_profile"
    else:
        raise QirValidationError('missing or unsupported "qir_profiles" attribute')

    if expected_profile is not None:
        norm = expected_profile.lower()
        if norm in ("base", "base_profile"):
            norm = "base_profile"
        elif norm in ("adaptive", "adaptive_profile"):
            norm = "adaptive_profile"
        if profile != norm:
            raise QirValidationError(f"expected profile {norm!r}, found {profile!r}")

    def _attr_int(key: str) -> int:
        m = re.search(rf'"{key}"="(\d+)"', attr_line or "")
        if not m:
            raise QirValidationError(f'missing integer attribute "{key}"')
        return int(m.group(1))

    req_q = _attr_int("required_num_qubits")
    req_r = _attr_int("required_num_results")
    m_gp = re.search(r'"qcc_global_phase_rad"="([^"]+)"', attr_line)
    gphase = float(m_gp.group(1)) if m_gp else 0.0

    # Parse entry function body into CFG basic blocks.
    entry_name: str | None = None
    in_func = False
    blocks: dict[str, list[str]] = {}
    block_order: list[str] = []
    cur_label: str | None = None
    terminated = False
    ssa_defs: set[str] = set()
    ref_labels: list[tuple[int, str]] = []
    qis_gate_counts: dict[str, int] = {}
    base_seen_mz = False
    switch_buf: str | None = None

    for idx, raw in enumerate(lines, start=1):
        line = _strip_comment(raw).strip()
        if not line:
            continue
        if not in_func:
            m_fn = re.match(r"define\s+void\s+@([A-Za-z0-9_.$]+)\(\)\s*#0\s*\{$", line)
            if m_fn:
                entry_name = m_fn.group(1)
                in_func = True
            continue
        if line == "}":
            if switch_buf is not None:
                raise QirValidationError(f"line {idx}: unclosed switch table")
            if cur_label is not None and not terminated:
                raise QirValidationError(f"line {idx}: block '{cur_label}' missing terminator")
            in_func = False
            continue

        if switch_buf is not None:
            switch_buf += " " + line
            if "]" in line:
                for lbl in _collect_labels(switch_buf):
                    ref_labels.append((idx, lbl))
                blocks[cur_label].append(switch_buf)  # type: ignore[index]
                switch_buf = None
                terminated = True
            continue

        if re.fullmatch(r"[A-Za-z0-9_.$]+:", line):
            if cur_label is not None and not terminated:
                raise QirValidationError(f"line {idx}: block '{cur_label}' fell through")
            lbl = line[:-1]
            if lbl in blocks:
                raise QirValidationError(f"line {idx}: duplicate basic block label '{lbl}'")
            blocks[lbl] = []
            block_order.append(lbl)
            cur_label = lbl
            terminated = False
            continue

        if cur_label is None:
            raise QirValidationError(f"line {idx}: instruction outside basic block: {line!r}")
        if terminated:
            raise QirValidationError(
                f"line {idx}: instruction after terminator in block '{cur_label}': {line!r}"
            )

        if " = " in line:
            lhs, rhs = line.split(" = ", 1)
            lhs = lhs.strip()
            if lhs.startswith("%"):
                if lhs in ssa_defs:
                    raise QirValidationError(f"line {idx}: duplicate SSA definition '{lhs}'")
                ssa_defs.add(lhs)
        else:
            rhs = line

        if line.startswith("ret "):
            blocks[cur_label].append(line)
            terminated = True
            continue
        if line.startswith("br "):
            if profile == "base_profile":
                raise QirValidationError(f"line {idx}: branch forbidden in Base Profile")
            for lbl in _collect_labels(line):
                ref_labels.append((idx, lbl))
            blocks[cur_label].append(line)
            terminated = True
            continue
        if line.startswith("switch "):
            if profile == "base_profile":
                raise QirValidationError(f"line {idx}: switch forbidden in Base Profile")
            if "]" in line:
                for lbl in _collect_labels(line):
                    ref_labels.append((idx, lbl))
                blocks[cur_label].append(line)
                terminated = True
            else:
                switch_buf = line
            continue

        call_info = _parse_call(rhs)
        if call_info is not None:
            ret_ty, callee, args = call_info
            if callee.startswith("__quantum__"):
                decl = declarations.get(callee)
                if decl is None:
                    raise QirValidationError(
                        f"line {idx}: undeclared intrinsic '@{callee}'"
                    )
                if decl.ret_ty != ret_ty or len(decl.param_tys) != len(args):
                    raise QirValidationError(
                        f"line {idx}: call signature mismatch for '@{callee}'"
                    )
                if callee.startswith("__quantum__qis__"):
                    qis_gate_counts[callee] = qis_gate_counts.get(callee, 0) + 1
                if profile == "base_profile":
                    if callee in ("__quantum__qis__reset__body", "__quantum__rt__read_result"):
                        raise QirValidationError(
                            f"line {idx}: '{callee}' forbidden in Base Profile"
                        )
                    if callee == "__quantum__qis__mz__body":
                        base_seen_mz = True
                    elif callee.startswith("__quantum__qis__") and base_seen_mz:
                        raise QirValidationError(
                            f"line {idx}: reversible QIS call '{callee}' after mz in Base Profile"
                        )

        blocks[cur_label].append(line)

    if entry_name is None:
        raise QirValidationError("missing entry function definition")
    if in_func:
        raise QirValidationError("unclosed entry function body")
    for idx, lbl in ref_labels:
        if lbl not in blocks:
            raise QirValidationError(f"line {idx}: dangling branch target '%{lbl}'")

    return QirModule(
        entry_name=entry_name,
        profile=profile,
        required_num_qubits=req_q,
        required_num_results=req_r,
        global_phase_rad=gphase,
        declarations=declarations,
        blocks=blocks,
        block_order=block_order,
        qis_gate_counts=dict(sorted(qis_gate_counts.items())),
    )


def _apply_qis_unitary(
    sv: Statevector,
    callee: str,
    args: list[str],
    num_qubits: int,
) -> Statevector:
    """Applies a QIR 2.0 reversible QIS gate to a little-endian Qiskit `Statevector`."""
    qc = QuantumCircuit(num_qubits)
    if callee == "__quantum__qis__h__body":
        qc.append(HGate(), [_parse_static_ptr(args[0])])
    elif callee == "__quantum__qis__x__body":
        qc.append(XGate(), [_parse_static_ptr(args[0])])
    elif callee == "__quantum__qis__y__body":
        qc.append(YGate(), [_parse_static_ptr(args[0])])
    elif callee == "__quantum__qis__z__body":
        qc.append(ZGate(), [_parse_static_ptr(args[0])])
    elif callee == "__quantum__qis__s__body":
        qc.append(SGate(), [_parse_static_ptr(args[0])])
    elif callee == "__quantum__qis__s__adj":
        qc.append(SdgGate(), [_parse_static_ptr(args[0])])
    elif callee == "__quantum__qis__t__body":
        qc.append(TGate(), [_parse_static_ptr(args[0])])
    elif callee == "__quantum__qis__t__adj":
        qc.append(TdgGate(), [_parse_static_ptr(args[0])])
    elif callee == "__quantum__qis__sx__body":
        qc.append(SXGate(), [_parse_static_ptr(args[0])])
    elif callee == "__quantum__qis__sx__adj":
        qc.append(SXdgGate(), [_parse_static_ptr(args[0])])
    elif callee == "__quantum__qis__rx__body":
        qc.append(RXGate(_parse_double(args[0])), [_parse_static_ptr(args[1])])
    elif callee == "__quantum__qis__ry__body":
        qc.append(RYGate(_parse_double(args[0])), [_parse_static_ptr(args[1])])
    elif callee == "__quantum__qis__rz__body":
        qc.append(RZGate(_parse_double(args[0])), [_parse_static_ptr(args[1])])
    elif callee == "__quantum__qis__cnot__body":
        qc.append(CXGate(), [_parse_static_ptr(args[0]), _parse_static_ptr(args[1])])
    elif callee == "__quantum__qis__cz__body":
        qc.append(CZGate(), [_parse_static_ptr(args[0]), _parse_static_ptr(args[1])])
    elif callee == "__quantum__qis__swap__body":
        qc.append(SwapGate(), [_parse_static_ptr(args[0]), _parse_static_ptr(args[1])])
    elif callee == "__quantum__qis__rzz__body":
        qc.append(
            RZZGate(_parse_double(args[0])),
            [_parse_static_ptr(args[1]), _parse_static_ptr(args[2])],
        )
    elif callee == "__quantum__qis__ccx__body":
        qc.append(
            CCXGate(),
            [
                _parse_static_ptr(args[0]),
                _parse_static_ptr(args[1]),
                _parse_static_ptr(args[2]),
            ],
        )
    else:
        raise QirExecutionError(f"unsupported QIS gate in interpreter: {callee}")
    return sv.evolve(qc)


def _measure_qubit_born(
    sv: Statevector,
    qubit: int,
    rng: np.random.Generator,
) -> tuple[Statevector, int]:
    """Performs projective Z-basis measurement on little-endian `qubit`."""
    amps = np.array(sv.data, dtype=np.complex128, copy=True)
    mask = 1 << qubit
    indices = np.arange(amps.shape[0])
    p0 = float(np.sum(np.abs(amps[(indices & mask) == 0]) ** 2))
    outcome = 0 if rng.random() < p0 else 1
    sel = (indices & mask) != 0 if outcome == 1 else (indices & mask) == 0
    amps[~sel] = 0.0
    norm = float(np.linalg.norm(amps))
    if norm > 0.0:
        amps /= norm
    return Statevector(amps), outcome


def _reset_qubit(sv: Statevector, qubit: int, rng: np.random.Generator) -> Statevector:
    """Active reset to `|0>` via projective measurement + conditional `X`."""
    sv2, outcome = _measure_qubit_born(sv, qubit, rng)
    if outcome == 1:
        qc = QuantumCircuit(sv.num_qubits)
        qc.x(qubit)
        sv2 = sv2.evolve(qc)
    return sv2


def _eval_operand(tok: str, env: dict[str, int]) -> int:
    s = tok.strip()
    if s == "true":
        return 1
    if s == "false":
        return 0
    if s.startswith("%"):
        if s not in env:
            raise QirExecutionError(f"undefined SSA value {s!r}")
        return env[s]
    return int(s)


def _execute_single_shot(
    module: QirModule,
    rng: np.random.Generator,
    max_steps: int,
) -> tuple[Statevector, dict[int, int], list[int]]:
    n_q = max(1, module.required_num_qubits)
    init = np.zeros(1 << n_q, dtype=np.complex128)
    init[0] = np.exp(1j * module.global_phase_rad)
    sv = Statevector(init)

    results: dict[int, int] = {}
    recorded: list[int] = []
    env: dict[str, int] = {}

    cur = module.block_order[0]
    steps = 0
    while True:
        if cur not in module.blocks:
            raise QirExecutionError(f"jumped to missing block '{cur}'")
        insts = module.blocks[cur]
        jumped = False
        for line in insts:
            steps += 1
            if steps > max_steps:
                raise QirExecutionError(
                    f"execution exceeded max_steps={max_steps} (possible infinite while loop)"
                )

            if line.startswith("ret "):
                return sv, results, recorded

            if line.startswith("br label %"):
                cur = re.match(r"br\s+label\s+%([A-Za-z0-9_.$]+)", line).group(1)  # type: ignore[union-attr]
                jumped = True
                break

            if line.startswith("br i1 "):
                m = re.match(
                    r"br\s+i1\s+(\S+),\s*label\s+%([A-Za-z0-9_.$]+),\s*label\s+%([A-Za-z0-9_.$]+)",
                    line,
                )
                if not m:
                    raise QirExecutionError(f"malformed br i1: {line!r}")
                cond_val = _eval_operand(m.group(1), env)
                cur = m.group(2) if cond_val != 0 else m.group(3)
                jumped = True
                break

            if line.startswith("switch i64 "):
                m = re.match(
                    r"switch\s+i64\s+(\S+),\s*label\s+%([A-Za-z0-9_.$]+)\s*\[(.*)\]",
                    line,
                )
                if not m:
                    raise QirExecutionError(f"malformed switch: {line!r}")
                val = _eval_operand(m.group(1), env)
                default_lbl = m.group(2)
                cases = re.findall(r"i64\s+(\d+),\s*label\s+%([A-Za-z0-9_.$]+)", m.group(3))
                cur = default_lbl
                for c_val, c_lbl in cases:
                    if int(c_val) == val:
                        cur = c_lbl
                        break
                jumped = True
                break

            lhs: str | None = None
            rhs = line
            if " = " in line:
                lhs_s, rhs = line.split(" = ", 1)
                lhs = lhs_s.strip()

            call_info = _parse_call(rhs)
            if call_info is not None:
                _, callee, args = call_info
                if callee == "__quantum__rt__initialize":
                    continue
                if callee == "__quantum__qis__mz__body":
                    q_idx = _parse_static_ptr(args[0])
                    r_idx = _parse_static_ptr(args[1])
                    sv, bit = _measure_qubit_born(sv, q_idx, rng)
                    results[r_idx] = bit
                elif callee == "__quantum__qis__reset__body":
                    q_idx = _parse_static_ptr(args[0])
                    sv = _reset_qubit(sv, q_idx, rng)
                elif callee == "__quantum__rt__read_result":
                    r_idx = _parse_static_ptr(args[0])
                    if lhs is not None:
                        env[lhs] = results.get(r_idx, 0)
                elif callee == "__quantum__rt__result_record_output":
                    recorded.append(_parse_static_ptr(args[0]))
                elif callee == "__quantum__rt__tuple_record_output":
                    continue
                elif callee.startswith("__quantum__qis__"):
                    sv = _apply_qis_unitary(sv, callee, args, n_q)
                else:
                    raise QirExecutionError(f"unsupported runtime call: {callee}")
                continue

            if lhs is not None:
                if m := re.match(r"zext\s+i1\s+(\S+)\s+to\s+i64", rhs):
                    env[lhs] = 1 if _eval_operand(m.group(1), env) else 0
                elif m := re.match(r"shl\s+i64\s+(\S+),\s*(\S+)", rhs):
                    env[lhs] = (_eval_operand(m.group(1), env) << _eval_operand(m.group(2), env)) & ((1 << 64) - 1)
                elif m := re.match(r"or\s+i(?:1|64)\s+(\S+),\s*(\S+)", rhs):
                    env[lhs] = _eval_operand(m.group(1), env) | _eval_operand(m.group(2), env)
                elif m := re.match(r"and\s+i(?:1|64)\s+(\S+),\s*(\S+)", rhs):
                    env[lhs] = _eval_operand(m.group(1), env) & _eval_operand(m.group(2), env)
                elif m := re.match(r"xor\s+i1\s+(\S+),\s*(\S+)", rhs):
                    env[lhs] = (_eval_operand(m.group(1), env) ^ _eval_operand(m.group(2), env)) & 1
                elif m := re.match(r"icmp\s+(eq|ne)\s+i64\s+(\S+),\s*(\S+)", rhs):
                    a = _eval_operand(m.group(2), env)
                    b = _eval_operand(m.group(3), env)
                    env[lhs] = int(a == b if m.group(1) == "eq" else a != b)
                elif m := re.match(r"select\s+i1\s+(\S+),\s*i(?:1|64)\s+(\S+),\s*i(?:1|64)\s+(\S+)", rhs):
                    env[lhs] = _eval_operand(m.group(2), env) if _eval_operand(m.group(1), env) else _eval_operand(m.group(3), env)
                else:
                    raise QirExecutionError(f"unsupported SSA instruction: {line!r}")

        if not jumped:
            raise QirExecutionError(f"block '{cur}' ended without terminator")


def simulate_qir_statevector(ll_text: str) -> Statevector:
    """Extracts the exact little-endian pre-measurement `Statevector` of a Base Profile module."""
    module = parse_and_validate_qir(ll_text, expected_profile="base_profile")
    n_q = max(1, module.required_num_qubits)
    init = np.zeros(1 << n_q, dtype=np.complex128)
    init[0] = np.exp(1j * module.global_phase_rad)
    sv = Statevector(init)

    for line in module.blocks[module.block_order[0]]:
        if line.startswith("ret "):
            break
        call_info = _parse_call(line)
        if call_info is None:
            continue
        _, callee, args = call_info
        if callee in (
            "__quantum__rt__initialize",
            "__quantum__qis__mz__body",
            "__quantum__rt__result_record_output",
            "__quantum__rt__tuple_record_output",
        ):
            continue
        if callee.startswith("__quantum__qis__"):
            sv = _apply_qis_unitary(sv, callee, args, n_q)
    return sv


def format_result_bits_little_endian(
    results: dict[int, int],
    recorded: list[int],
) -> str:
    """Formats recorded result indices into a Qiskit-style MSB..LSB bitstring (`r[0]` rightmost)."""
    if not recorded:
        return ""
    return "".join(str(results.get(idx, 0)) for idx in reversed(recorded))


def simulate_qir_shots(
    module: QirModule,
    shots: int = 1024,
    seed: int = 42,
    max_steps: int = DEFAULT_MAX_STEPS,
) -> tuple[dict[str, int], list[int]]:
    """Simulates `shots` independent executions of `module` with a seeded NumPy PRNG."""
    rng = np.random.default_rng(seed)
    counts: Counter[str] = Counter()
    last_recorded: list[int] = []
    for _ in range(shots):
        _, res_map, recorded = _execute_single_shot(module, rng, max_steps)
        last_recorded = recorded
        key = format_result_bits_little_endian(res_map, recorded)
        counts[key] += 1
    return dict(sorted(counts.items())), last_recorded


def parse_qir_runner_output(stdout: str, num_results: int) -> dict[str, int]:
    """Parses `qir-runner` text transcripts (e.g. `OUTPUT\\nRESULT\\t0` / tuple lines) into counts."""
    counts: Counter[str] = Counter()
    cur_bits: list[str] = []
    for raw in stdout.splitlines():
        line = raw.strip()
        if not line:
            continue
        if line.startswith("START"):
            cur_bits = []
        elif line.startswith("RESULT"):
            m = re.search(r"\b([01])\b", line)
            if m:
                cur_bits.append(m.group(1))
        elif line.startswith("TUPLE"):
            continue
        elif line.startswith("END"):
            if cur_bits:
                # Reverse to Qiskit MSB..LSB convention (`r[0]` rightmost).
                counts["".join(reversed(cur_bits))] += 1
            cur_bits = []
    if cur_bits:
        counts["".join(reversed(cur_bits))] += 1
    if not counts and num_results == 0:
        return {"": 1}
    return dict(sorted(counts.items()))


def run_qir_runner(
    ll_path: Path,
    entry_name: str,
    num_results: int,
    shots: int,
    runner_path: str,
) -> dict[str, int]:
    """Executes `qir-runner` subprocess cleanly, propagating any non-zero exit code."""
    cmd = [runner_path, "--file", str(ll_path), "--entry", entry_name, "--shots", str(shots)]
    proc = subprocess.run(cmd, capture_output=True, text=True, check=False)
    if proc.returncode != 0:
        raise QirExecutionError(
            f"qir-runner failed (exit {proc.returncode}): {proc.stderr.strip() or proc.stdout.strip()}"
        )
    return parse_qir_runner_output(proc.stdout, num_results)


def compare_statevectors_up_to_phase(actual: Statevector, expected: Statevector) -> float:
    """Returns worst-case amplitude diff after removing one common global phase."""
    a = np.asarray(actual.data, dtype=np.complex128)
    b = np.asarray(expected.data, dtype=np.complex128)
    if a.shape != b.shape:
        raise ValueError(f"statevector shape mismatch: {a.shape} != {b.shape}")
    overlap = np.vdot(b, a)
    if abs(overlap) < 1e-15:
        return float(np.max(np.abs(a - b)))
    phase = overlap / abs(overlap)
    return float(np.max(np.abs(a - phase * b)))


def compute_tvd(counts_a: dict[str, int], counts_b: dict[str, int]) -> float:
    """Computes Total Variation Distance in `[0.0, 1.0]` between two histograms."""
    total_a = sum(counts_a.values())
    total_b = sum(counts_b.values())
    if total_a == 0 and total_b == 0:
        return 0.0
    keys = set(counts_a.keys()) | set(counts_b.keys())
    return 0.5 * sum(
        abs(counts_a.get(k, 0) / max(1, total_a) - counts_b.get(k, 0) / max(1, total_b))
        for k in keys
    )


def verify_qir_text(
    ll_text: str,
    *,
    expected_profile: str | None = None,
    shots: int = 1024,
    seed: int = 42,
    use_qir_runner: bool = True,
    ll_path: Path | None = None,
    max_steps: int = DEFAULT_MAX_STEPS,
) -> QirVerifyReport:
    """Parses, validates, and executes a QIR 2.0 `.ll` module with truthful backend labeling."""
    module = parse_and_validate_qir(ll_text, expected_profile=expected_profile)
    runner = detect_qir_runner() if use_qir_runner else None
    if runner is not None and ll_path is not None:
        counts = run_qir_runner(ll_path, module.entry_name, module.required_num_results, shots, runner)
        recorded = list(range(module.required_num_results))
        backend = BACKEND_QIR_RUNNER
    else:
        counts, recorded = simulate_qir_shots(module, shots=shots, seed=seed, max_steps=max_steps)
        backend = BACKEND_PYTHON_SIM

    return QirVerifyReport(
        valid=True,
        profile=module.profile,
        execution_backend=backend,
        qir_runner_available=runner is not None,
        required_num_qubits=module.required_num_qubits,
        required_num_results=module.required_num_results,
        global_phase_rad=module.global_phase_rad,
        qis_gate_counts=module.qis_gate_counts,
        recorded_results=recorded,
        shots=shots,
        counts=counts,
    )


ADAPTIVE_PROFILE_FIXTURES: dict[str, str] = {
    "teleportation": (
        'OPENQASM 3.0;\ninclude "stdgates.inc";\n'
        "qubit[3] q;\nbit[3] c;\n"
        "x q[0];\nh q[1];\ncx q[1], q[2];\n"
        "cx q[0], q[1];\nh q[0];\n"
        "c[0] = measure q[0];\nc[1] = measure q[1];\n"
        "if (c[1] == true) { x q[2]; }\n"
        "if (c[0] == true) { z q[2]; }\n"
        "c[2] = measure q[2];\n"
    ),
    "active_reset_remeasure": (
        'OPENQASM 3.0;\ninclude "stdgates.inc";\n'
        "qubit[1] q;\nbit[1] c;\n"
        "x q[0];\nc[0] = measure q[0];\n"
        "reset q[0];\nx q[0];\nc[0] = measure q[0];\n"
    ),
    "repeat_until_success_while": (
        'OPENQASM 3.0;\ninclude "stdgates.inc";\n'
        "qubit[1] q;\nbit[1] c;\n"
        "x q[0];\nc[0] = measure q[0];\n"
        "while (c[0] == true) {\n"
        "  reset q[0];\n"
        "  h q[0];\n"
        "  c[0] = measure q[0];\n"
        "}\n"
    ),
    "switch_2bit": (
        'OPENQASM 3.0;\ninclude "stdgates.inc";\n'
        "qubit[2] q;\nbit[2] c;\n"
        "x q[0];\nc[0] = measure q[0];\nc[1] = measure q[1];\n"
        "switch (c) {\n"
        "  case 0 { x q[0]; }\n"
        "  case 1 { x q[1]; }\n"
        "  default { z q[1]; }\n"
        "}\n"
        "c[1] = measure q[1];\n"
    ),
}


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Independent QIR 2.0 `.ll` validator and execution oracle (Phase 125)."
    )
    parser.add_argument("ll_file", type=Path, nargs="?", help="Path to QIR 2.0 LLVM IR (.ll) file")
    parser.add_argument(
        "--profile",
        choices=["base", "adaptive"],
        default=None,
        help="Optional expected profile assertion",
    )
    parser.add_argument("--shots", type=int, default=1024, help="Shot count (default: 1024)")
    parser.add_argument("--seed", type=int, default=42, help="PRNG seed (default: 42)")
    parser.add_argument("--json", action="store_true", help="Emit JSON report to stdout")
    parser.add_argument(
        "--list-adaptive-fixtures",
        action="store_true",
        help="List canonical Adaptive Profile fixtures for CI verification.",
    )
    args = parser.parse_args(argv)
    if args.list_adaptive_fixtures:
        print(json.dumps(sorted(ADAPTIVE_PROFILE_FIXTURES.keys())))
        return 0
    if args.ll_file is None:
        parser.error("ll_file is required unless --list-adaptive-fixtures is passed")

    ll_text = args.ll_file.read_text(encoding="utf-8")
    report = verify_qir_text(
        ll_text,
        expected_profile=args.profile,
        shots=args.shots,
        seed=args.seed,
        ll_path=args.ll_file,
    )
    if args.json:
        print(json.dumps(asdict(report), indent=2))
    else:
        print(
            f"[QIR VERIFY PASS] profile={report.profile} backend={report.execution_backend} "
            f"qir_runner_available={report.qir_runner_available} "
            f"q={report.required_num_qubits} r={report.required_num_results} "
            f"shots={report.shots} counts={report.counts}"
        )
    return 0


if __name__ == "__main__":
    sys.exit(main())
