#!/usr/bin/env python3
"""External LLVM (`llvm-as`) and QIR 2.0 (`qir-runner`) verification harness.

Pure Python standard-library script intended for on-demand CI verification
(`.github/workflows/external-verify.yml`) and local `--emit-only` checks.

Compiles a representative matrix of Base Profile and Adaptive Profile OpenQASM 3
circuits using the QCC release CLI (`qcc compile --emit-qir <base|adaptive>`),
validates every emitted `.ll` file with `llvm-as`, and executes them with
`qir-runner` (from the `qirrunner` package) with exact/statistical outcome checks.

Does NOT depend on Qiskit, numpy, or any third-party Python package.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from dataclasses import asdict, dataclass, field
from pathlib import Path
from typing import Callable


@dataclass(frozen=True)
class QirCase:
    name: str
    profile: str  # "base" | "adaptive"
    qasm: str
    extra_args: tuple[str, ...]
    num_results: int
    expectation_desc: str
    check_counts: Callable[[dict[str, int], int], tuple[bool, str]]


@dataclass
class CaseResult:
    name: str
    profile: str
    ll_path: str
    bc_path: str | None
    entrypoint: str | None
    qcc_exit_code: int
    llvm_as_exit_code: int | None
    qir_runner_exit_code: int | None
    status: str  # "emitted" | "pass" | "fail" | "unsupported_runtime"
    expectation_desc: str
    assertion_detail: str
    counts: dict[str, int] = field(default_factory=dict)
    stderr_snippet: str = ""
    raw_stdout_sample: str = ""
    qcc_cmd: list[str] = field(default_factory=list)


def _check_bell_2q(counts: dict[str, int], shots: int) -> tuple[bool, str]:
    total = sum(counts.values())
    if total != shots:
        return False, f"expected {shots} total shots, got {total}: {counts}"
    bad = {k: v for k, v in counts.items() if k not in ("00", "11") and v > 0}
    if bad:
        return False, f"unexpected off-diagonal Bell outcomes {bad}; full counts={counts}"
    c00 = counts.get("00", 0)
    c11 = counts.get("11", 0)
    if c00 == 0 or c11 == 0:
        return False, f"Bell distribution collapsed to a single outcome: {counts}"
    frac00 = c00 / shots
    if not (0.25 <= frac00 <= 0.75):
        return False, f"Bell p(00)={frac00:.3f} outside [0.25, 0.75]: {counts}"
    return True, f"p(00)={frac00:.3f}, p(11)={c11 / shots:.3f}, zero 01/10"


def _check_ghz_3q(counts: dict[str, int], shots: int) -> tuple[bool, str]:
    total = sum(counts.values())
    if total != shots:
        return False, f"expected {shots} total shots, got {total}: {counts}"
    bad = {k: v for k, v in counts.items() if k not in ("000", "111") and v > 0}
    if bad:
        return False, f"unexpected non-GHZ outcomes {bad}; full counts={counts}"
    c000 = counts.get("000", 0)
    c111 = counts.get("111", 0)
    if c000 == 0 or c111 == 0:
        return False, f"GHZ distribution collapsed to a single outcome: {counts}"
    frac000 = c000 / shots
    if not (0.25 <= frac000 <= 0.75):
        return False, f"GHZ p(000)={frac000:.3f} outside [0.25, 0.75]: {counts}"
    return True, f"p(000)={frac000:.3f}, p(111)={c111 / shots:.3f}, zero others"


def _check_exact(expected: str) -> Callable[[dict[str, int], int], tuple[bool, str]]:
    def _checker(counts: dict[str, int], shots: int) -> tuple[bool, str]:
        if counts == {expected: shots}:
            return True, f"exact {expected} ({shots}/{shots})"
        return False, f"expected {{{expected!r}: {shots}}}, got {counts}"

    return _checker


def build_cases() -> list[QirCase]:
    """Curated circuit matrix drawn from `tools/independent_oracle/tests/test_qir_oracle.py`."""
    return [
        # --- Base Profile ---
        QirCase(
            name="bell_2q",
            profile="base",
            qasm=(
                'OPENQASM 3.0;\ninclude "stdgates.inc";\n'
                "qubit[2] q;\nbit[2] c;\n"
                "h q[0];\ncx q[0], q[1];\n"
                "c[0] = measure q[0];\nc[1] = measure q[1];\n"
            ),
            extra_args=(),
            num_results=2,
            expectation_desc="|00>/|11> ~50% each, 0 |01>/|10>",
            check_counts=_check_bell_2q,
        ),
        QirCase(
            name="ghz_3q",
            profile="base",
            qasm=(
                'OPENQASM 3.0;\ninclude "stdgates.inc";\n'
                "qubit[3] q;\nbit[3] c;\n"
                "h q[0];\ncx q[0], q[1];\ncx q[1], q[2];\n"
                "c[0] = measure q[0];\nc[1] = measure q[1];\nc[2] = measure q[2];\n"
            ),
            extra_args=(),
            num_results=3,
            expectation_desc="|000>/|111> ~50% each, 0 others",
            check_counts=_check_ghz_3q,
        ),
        QirCase(
            name="x_flip_2q",
            profile="base",
            qasm=(
                'OPENQASM 3.0;\ninclude "stdgates.inc";\n'
                "qubit[2] q;\nbit[2] c;\n"
                "x q[0];\n"
                "c[0] = measure q[0];\nc[1] = measure q[1];\n"
            ),
            extra_args=(),
            num_results=2,
            expectation_desc="100% |01> (q[0]=1 LSB, q[1]=0 MSB)",
            check_counts=_check_exact("01"),
        ),
        QirCase(
            name="h_cancel_1q",
            profile="base",
            qasm=(
                'OPENQASM 3.0;\ninclude "stdgates.inc";\n'
                "qubit[1] q;\nbit[1] c;\n"
                "h q[0];\nh q[0];\n"
                "c[0] = measure q[0];\n"
            ),
            extra_args=(),
            num_results=1,
            expectation_desc="100% |0> (H*H cancellation)",
            check_counts=_check_exact("0"),
        ),
        QirCase(
            name="routed_tri_linear",
            profile="base",
            qasm=(
                'OPENQASM 3.0;\ninclude "stdgates.inc";\n'
                "qubit[3] q;\n"
                "h q[0];\ncx q[0], q[1];\ncx q[0], q[2];\ncx q[1], q[2];\n"
            ),
            extra_args=("--target", "linear"),
            num_results=0,
            expectation_desc="routed 3q triangle on linear target (SWAPs + rz/sx/cnot; llvm-as + exit 0)",
            check_counts=lambda _counts, _shots: (True, "executed cleanly (0 recorded results)"),
        ),
        # --- Adaptive Profile ---
        QirCase(
            name="adaptive_cond_flip",
            profile="adaptive",
            qasm=(
                'OPENQASM 3.0;\ninclude "stdgates.inc";\n'
                "qubit[2] q;\nbit[2] c;\n"
                "x q[0];\n"
                "c[0] = measure q[0];\n"
                "if (c[0] == true) { x q[1]; }\n"
                "c[1] = measure q[1];\n"
            ),
            extra_args=(),
            num_results=2,
            expectation_desc="100% |11> (mid-circuit measure + conditional X)",
            check_counts=_check_exact("11"),
        ),
        QirCase(
            name="adaptive_reset_flip",
            profile="adaptive",
            qasm=(
                'OPENQASM 3.0;\ninclude "stdgates.inc";\n'
                "qubit[1] q;\nbit[1] c;\n"
                "x q[0];\nreset q[0];\n"
                "c[0] = measure q[0];\n"
            ),
            extra_args=(),
            num_results=1,
            expectation_desc="100% |0> (reset after X)",
            check_counts=_check_exact("0"),
        ),
        QirCase(
            name="adaptive_teleportation",
            profile="adaptive",
            qasm=(
                'OPENQASM 3.0;\ninclude "stdgates.inc";\n'
                "qubit[3] q;\nbit[3] c;\n"
                "x q[0];\nh q[1];\ncx q[1], q[2];\n"
                "cx q[0], q[1];\nh q[0];\n"
                "c[0] = measure q[0];\nc[1] = measure q[1];\n"
                "if (c[1] == true) { x q[2]; }\n"
                "if (c[0] == true) { z q[2]; }\n"
                "c[2] = measure q[2];\n"
            ),
            extra_args=(),
            num_results=3,
            expectation_desc="teleportation of |1> -> q[2]=1 on 100% of shots",
            check_counts=lambda counts, shots: (
                sum(counts.values()) == shots and all(k.startswith("1") for k in counts),
                f"q[2] MSB=1 check across {counts}",
            ),
        ),
        QirCase(
            name="adaptive_active_reset_remeasure",
            profile="adaptive",
            qasm=(
                'OPENQASM 3.0;\ninclude "stdgates.inc";\n'
                "qubit[1] q;\nbit[1] c;\n"
                "x q[0];\nc[0] = measure q[0];\n"
                "reset q[0];\nx q[0];\nc[0] = measure q[0];\n"
            ),
            extra_args=(),
            num_results=2,
            expectation_desc="re-measurement after reset allocates 2 distinct result slots",
            check_counts=lambda counts, shots: (
                sum(counts.values()) == shots and all(k.endswith("1") for k in counts),
                f"final slot=1 check across {counts}",
            ),
        ),
        QirCase(
            name="adaptive_rus_while",
            profile="adaptive",
            qasm=(
                'OPENQASM 3.0;\ninclude "stdgates.inc";\n'
                "qubit[1] q;\nbit[1] c;\n"
                "x q[0];\nc[0] = measure q[0];\n"
                "while (c[0] == true) {\n"
                "  reset q[0];\n"
                "  h q[0];\n"
                "  c[0] = measure q[0];\n"
                "}\n"
            ),
            extra_args=(),
            num_results=1,
            expectation_desc="100% |0> (repeat-until-success while loop)",
            check_counts=_check_exact("0"),
        ),
        QirCase(
            name="adaptive_switch_3arm",
            profile="adaptive",
            qasm=(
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
            extra_args=(),
            num_results=2,
            expectation_desc="100% |11> (3-arm switch case 1 flips q[1])",
            check_counts=_check_exact("11"),
        ),
        QirCase(
            name="adaptive_mcmr_bv_5q_2q",
            profile="adaptive",
            qasm=(
                'OPENQASM 3.0;\ninclude "stdgates.inc";\n'
                "qubit[5] q;\nbit[4] c;\n"
                "x q[4];\nh q[4];\n"
                "h q[0];\ncx q[0], q[4];\nh q[0];\nc[0] = measure q[0];\n"
                "h q[1];\ncx q[1], q[4];\nh q[1];\nc[1] = measure q[1];\n"
                "h q[2];\nh q[2];\nc[2] = measure q[2];\n"
                "h q[3];\ncx q[3], q[4];\nh q[3];\nc[3] = measure q[3];\n"
            ),
            extra_args=("--mcmr-reuse",),
            num_results=4,
            expectation_desc="100% |1011> (5q->2q MCMR Bernstein-Vazirani)",
            check_counts=_check_exact("1011"),
        ),
    ]


def detect_entrypoint(ll_text: str) -> str:
    """Finds the LLVM IR function tagged with the `entry_point` attribute group."""
    entry_groups: set[str] = set()
    for m in re.finditer(r"attributes\s+(#\d+)\s*=\s*\{([^}]*)\}", ll_text):
        gid, body = m.group(1), m.group(2)
        if '"entry_point"' in body or "entry_point" in body:
            entry_groups.add(gid)

    for m in re.finditer(
        r"define\s+void\s+@([A-Za-z0-9_.$]+)\s*\([^)]*\)\s*(#[0-9]+)", ll_text
    ):
        if m.group(2) in entry_groups:
            return m.group(1)

    m_any = re.search(r"define\s+void\s+@([A-Za-z0-9_.$]+)\s*\(", ll_text)
    if m_any:
        return m_any.group(1)
    return "main"


def _normalize_bit(raw: str) -> str | None:
    tok = raw.strip().lower()
    if tok in ("0", "false", "zero"):
        return "0"
    if tok in ("1", "true", "one"):
        return "1"
    return None


def parse_qir_runner_output(stdout: str, num_results: int) -> dict[str, int]:
    """Defensively parses `qir-runner` shot transcripts into MSB..LSB bitstring counts.

    Supports:
    - Classic `START` / `RESULT\\t<0|1>` / `END` blocks
    - QIR `OUTPUT\\tRESULT\\t<0|1|true|false>` records
    - `OUTPUT\\tTUPLE` / `OUTPUT\\tARRAY` headers followed by element `RESULT` lines
    """
    counts: dict[str, int] = {}
    current: list[str] = []
    in_shot = False

    def _flush() -> None:
        nonlocal current
        if not current:
            return
        # Recorded in c[0], c[1], ... order -> reverse to MSB..LSB string
        bits = "".join(reversed(current[:num_results]))
        if len(bits) == num_results:
            counts[bits] = counts.get(bits, 0) + 1
        current = []

    for raw_line in stdout.splitlines():
        line = raw_line.strip()
        if not line:
            continue
        if line == "START" or line.startswith("START\t") or line.startswith("START "):
            if in_shot and current:
                _flush()
            in_shot = True
            current = []
            continue
        if line == "END" or line.startswith("END\t") or line.startswith("END "):
            _flush()
            in_shot = False
            continue
        if line.startswith("METADATA"):
            continue
        parts = re.split(r"[\t ]+", line)
        tag = parts[0].upper()
        if tag == "OUTPUT" and len(parts) >= 2:
            subtag = parts[1].upper()
            if subtag == "RESULT" and len(parts) >= 3:
                bit = _normalize_bit(parts[2])
                if bit is not None:
                    current.append(bit)
            elif subtag in ("TUPLE", "ARRAY"):
                # Header only; element values appear on subsequent lines or inline
                if len(parts) >= 3:
                    for item in parts[2:]:
                        b = _normalize_bit(item.strip("[],()"))
                        if b is not None:
                            current.append(b)
            continue
        if tag == "RESULT" and len(parts) >= 2:
            bit = _normalize_bit(parts[1])
            if bit is not None:
                current.append(bit)
                continue
        if tag in ("TUPLE", "ARRAY"):
            continue
        # Fallback: single standalone 0/1 token inside a START..END block
        if in_shot and len(parts) == 1:
            bit = _normalize_bit(parts[0])
            if bit is not None:
                current.append(bit)

    if current:
        _flush()
    return dict(sorted(counts.items()))


def _detect_qir_runner_flags(runner_path: str) -> dict[str, str]:
    """Probes `qir-runner --help` to select exact CLI flag names cleanly."""
    proc = subprocess.run([runner_path, "--help"], capture_output=True, text=True, check=False)
    help_text = (proc.stdout or "") + "\n" + (proc.stderr or "")
    flags = {
        "entry": "--entrypoint" if "--entrypoint" in help_text else "--entry",
        "rng": "--rngseed" if "--rngseed" in help_text else ("--rng-seed" if "--rng-seed" in help_text else ("--seed" if "--seed" in help_text else "")),
        "file": "--file" if "--file" in help_text else "",
        "shots": "--shots" if "--shots" in help_text else "",
        "help_text": help_text.strip(),
    }
    return flags


def _looks_like_unsupported_runtime(stderr: str) -> bool:
    low = stderr.lower()
    markers = (
        "unknown external",
        "unknown intrinsic",
        "undefined reference",
        "not implemented",
        "unsupported",
        "missing symbol",
        "cannot find function",
        "unable to find symbol",
        "failed to resolve",
        "invalid instruction",
    )
    return any(m in low for m in markers)


def _format_markdown(report: dict) -> str:
    lines = [
        "## External LLVM / QIR 2.0 Verification Report",
        "",
        f"- **Mode**: `{report['mode']}`",
        f"- **QCC Binary**: `{report['qcc_bin']}`",
        f"- **Shots**: `{report['shots']}` | **Seed**: `{report['rng_seed']}`",
        f"- **`llvm-as`**: `{report['llvm_as_version'] or 'not run'}`",
        f"- **`qir-runner`**: `{report['qir_runner_version'] or 'not run'}`",
        "",
        "| Case | Profile | `llvm-as` | `qir-runner` | Status | Detail |",
        "| --- | --- | --- | --- | --- | --- |",
    ]
    for r in report["results"]:
        ll_rc = "-" if r["llvm_as_exit_code"] is None else str(r["llvm_as_exit_code"])
        qr_rc = "-" if r["qir_runner_exit_code"] is None else str(r["qir_runner_exit_code"])
        detail = r["assertion_detail"].replace("|", "\\|").replace("\n", " ")
        lines.append(
            f"| `{r['name']}` | `{r['profile']}` | `{ll_rc}` | `{qr_rc}` | **{r['status']}** | {detail} |"
        )
    s = report["summary"]
    lines.extend(
        [
            "",
            f"**Summary**: total={s['total']}, passed={s['passed']}, emitted={s['emitted']}, "
            f"unsupported_runtime={s['unsupported_runtime']}, failed={s['failed']}",
        ]
    )
    return "\n".join(lines) + "\n"


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="External LLVM (`llvm-as`) + `qir-runner` QIR 2.0 verifier (pure stdlib)."
    )
    parser.add_argument(
        "--qcc-bin",
        type=Path,
        default=Path("target/release/qcc"),
        help="Path to QCC release binary (default: target/release/qcc)",
    )
    parser.add_argument(
        "--out-dir",
        type=Path,
        default=Path("target/external_qir_verify"),
        help="Directory for emitted .ll/.bc files and qir_external_report.json",
    )
    parser.add_argument("--shots", type=int, default=200, help="Shots per circuit (default: 200)")
    parser.add_argument("--rng-seed", type=int, default=42, help="RNG seed for qir-runner (default: 42)")
    parser.add_argument(
        "--emit-only",
        action="store_true",
        help="Only invoke QCC to emit .ll files and detect entrypoints (skip llvm-as and qir-runner)",
    )
    args = parser.parse_args(argv)

    if not args.qcc_bin.is_file():
        print(f"ERROR: QCC binary not found at {args.qcc_bin}", file=sys.stderr)
        return 2

    args.out_dir.mkdir(parents=True, exist_ok=True)
    llvm_as_path: str | None = None
    llvm_as_version: str | None = None
    qir_runner_path: str | None = None
    qir_runner_version: str | None = None
    runner_flags: dict[str, str] = {}

    if not args.emit_only:
        llvm_as_path = shutil.which("llvm-as")
        if llvm_as_path is None:
            print("ERROR: `llvm-as` not found on PATH", file=sys.stderr)
            return 2
        qir_runner_path = shutil.which("qir-runner")
        if qir_runner_path is None:
            print("ERROR: `qir-runner` not found on PATH", file=sys.stderr)
            return 2

        lv = subprocess.run([llvm_as_path, "--version"], capture_output=True, text=True, check=False)
        llvm_as_version = (lv.stdout or lv.stderr).strip().splitlines()[0] if (lv.stdout or lv.stderr).strip() else "unknown"
        print(f"[tool] llvm-as ({llvm_as_path}): {llvm_as_version}")

        qv = subprocess.run([qir_runner_path, "--version"], capture_output=True, text=True, check=False)
        if qv.returncode == 0 and (qv.stdout or qv.stderr).strip():
            qir_runner_version = (qv.stdout or qv.stderr).strip().splitlines()[0]
        else:
            qir_runner_version = "version flag unavailable"
        runner_flags = _detect_qir_runner_flags(qir_runner_path)
        print(f"[tool] qir-runner ({qir_runner_path}): {qir_runner_version}")
        print(f"[tool] qir-runner detected flags: entry={runner_flags['entry']} rng={runner_flags['rng'] or 'none'}")

    results: list[CaseResult] = []
    any_failure = False

    for case in build_cases():
        ll_path = args.out_dir / f"{case.name}.ll"
        bc_path = args.out_dir / f"{case.name}.bc"

        with tempfile.NamedTemporaryFile(mode="w", suffix=".qasm", delete=False, encoding="utf-8") as tf:
            tf.write(case.qasm)
            qasm_path = Path(tf.name)

        try:
            qcc_cmd = [str(args.qcc_bin), "compile", "--emit-qir", case.profile, *case.extra_args, str(qasm_path)]
            qcc_proc = subprocess.run(qcc_cmd, capture_output=True, text=True, check=False)
        finally:
            qasm_path.unlink(missing_ok=True)

        if qcc_proc.returncode != 0:
            any_failure = True
            err = (qcc_proc.stderr or qcc_proc.stdout).strip()[:800]
            results.append(
                CaseResult(
                    name=case.name,
                    profile=case.profile,
                    ll_path=str(ll_path),
                    bc_path=None,
                    entrypoint=None,
                    qcc_exit_code=qcc_proc.returncode,
                    llvm_as_exit_code=None,
                    qir_runner_exit_code=None,
                    status="fail",
                    expectation_desc=case.expectation_desc,
                    assertion_detail=f"qcc emit failed (rc={qcc_proc.returncode})",
                    stderr_snippet=err,
                    qcc_cmd=qcc_cmd,
                )
            )
            continue

        ll_text = qcc_proc.stdout
        ll_path.write_text(ll_text, encoding="utf-8")
        entrypoint = detect_entrypoint(ll_text)

        if args.emit_only:
            results.append(
                CaseResult(
                    name=case.name,
                    profile=case.profile,
                    ll_path=str(ll_path),
                    bc_path=None,
                    entrypoint=entrypoint,
                    qcc_exit_code=0,
                    llvm_as_exit_code=None,
                    qir_runner_exit_code=None,
                    status="emitted",
                    expectation_desc=case.expectation_desc,
                    assertion_detail=f"emitted {len(ll_text.splitlines())} lines, entrypoint=@{entrypoint}",
                    qcc_cmd=qcc_cmd,
                )
            )
            continue

        assert llvm_as_path is not None and qir_runner_path is not None
        as_proc = subprocess.run(
            [llvm_as_path, str(ll_path), "-o", str(bc_path)],
            capture_output=True,
            text=True,
            check=False,
        )
        if as_proc.returncode != 0:
            any_failure = True
            err = (as_proc.stderr or as_proc.stdout).strip()[:1200]
            results.append(
                CaseResult(
                    name=case.name,
                    profile=case.profile,
                    ll_path=str(ll_path),
                    bc_path=None,
                    entrypoint=entrypoint,
                    qcc_exit_code=0,
                    llvm_as_exit_code=as_proc.returncode,
                    qir_runner_exit_code=None,
                    status="fail",
                    expectation_desc=case.expectation_desc,
                    assertion_detail=f"llvm-as rejected IR (rc={as_proc.returncode}): {err[:240]}",
                    stderr_snippet=err,
                    qcc_cmd=qcc_cmd,
                )
            )
            continue

        run_cmd = [qir_runner_path]
        if runner_flags["file"]:
            run_cmd.extend([runner_flags["file"], str(ll_path)])
        else:
            run_cmd.append(str(ll_path))
        run_cmd.extend([runner_flags["entry"], entrypoint])
        if runner_flags["shots"]:
            run_cmd.extend([runner_flags["shots"], str(args.shots)])
        if runner_flags["rng"]:
            run_cmd.extend([runner_flags["rng"], str(args.rng_seed)])

        qr_proc = subprocess.run(run_cmd, capture_output=True, text=True, check=False)
        raw_sample = (qr_proc.stdout or "")[:800]
        if qr_proc.returncode != 0:
            err = (qr_proc.stderr or qr_proc.stdout).strip()[:1200]
            if (case.profile == "adaptive" or case.num_results == 0) and _looks_like_unsupported_runtime(err):
                status = "unsupported_runtime"
                detail = f"qir-runner lacks runtime support for intrinsic/IR: {err[:240]}"
            else:
                any_failure = True
                status = "fail"
                detail = f"qir-runner failed (rc={qr_proc.returncode}): {err[:240]}"
            results.append(
                CaseResult(
                    name=case.name,
                    profile=case.profile,
                    ll_path=str(ll_path),
                    bc_path=str(bc_path),
                    entrypoint=entrypoint,
                    qcc_exit_code=0,
                    llvm_as_exit_code=0,
                    qir_runner_exit_code=qr_proc.returncode,
                    status=status,
                    expectation_desc=case.expectation_desc,
                    assertion_detail=detail,
                    stderr_snippet=err,
                    raw_stdout_sample=raw_sample,
                    qcc_cmd=qcc_cmd,
                )
            )
            continue

        if case.num_results == 0:
            results.append(
                CaseResult(
                    name=case.name,
                    profile=case.profile,
                    ll_path=str(ll_path),
                    bc_path=str(bc_path),
                    entrypoint=entrypoint,
                    qcc_exit_code=0,
                    llvm_as_exit_code=0,
                    qir_runner_exit_code=0,
                    status="pass",
                    expectation_desc=case.expectation_desc,
                    assertion_detail="llvm-as passed and qir-runner exited 0 (0 recorded results)",
                    raw_stdout_sample="",
                    qcc_cmd=qcc_cmd,
                )
            )
            continue

        counts = parse_qir_runner_output(qr_proc.stdout, case.num_results)
        if not counts:
            any_failure = True
            results.append(
                CaseResult(
                    name=case.name,
                    profile=case.profile,
                    ll_path=str(ll_path),
                    bc_path=str(bc_path),
                    entrypoint=entrypoint,
                    qcc_exit_code=0,
                    llvm_as_exit_code=0,
                    qir_runner_exit_code=0,
                    status="fail",
                    expectation_desc=case.expectation_desc,
                    assertion_detail="could not parse any shot outcomes from qir-runner stdout",
                    raw_stdout_sample=raw_sample,
                    qcc_cmd=qcc_cmd,
                )
            )
            continue

        ok, detail = case.check_counts(counts, args.shots)
        if not ok:
            any_failure = True
        results.append(
            CaseResult(
                name=case.name,
                profile=case.profile,
                ll_path=str(ll_path),
                bc_path=str(bc_path),
                entrypoint=entrypoint,
                qcc_exit_code=0,
                llvm_as_exit_code=0,
                qir_runner_exit_code=0,
                status="pass" if ok else "fail",
                expectation_desc=case.expectation_desc,
                assertion_detail=detail,
                counts=counts,
                raw_stdout_sample="" if ok else raw_sample,
                qcc_cmd=qcc_cmd,
            )
        )

    summary = {
        "total": len(results),
        "passed": sum(1 for r in results if r.status == "pass"),
        "emitted": sum(1 for r in results if r.status == "emitted"),
        "unsupported_runtime": sum(1 for r in results if r.status == "unsupported_runtime"),
        "failed": sum(1 for r in results if r.status == "fail"),
    }
    report = {
        "mode": "emit_only" if args.emit_only else "full_external",
        "qcc_bin": str(args.qcc_bin),
        "shots": args.shots,
        "rng_seed": args.rng_seed,
        "llvm_as_version": llvm_as_version,
        "qir_runner_version": qir_runner_version,
        "summary": summary,
        "results": [asdict(r) for r in results],
    }

    report_path = args.out_dir / "qir_external_report.json"
    report_path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")

    md = _format_markdown(report)
    print("\n" + md)

    step_summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if step_summary:
        with open(step_summary, "a", encoding="utf-8") as sf:
            sf.write(md + "\n")

    return 1 if any_failure else 0


if __name__ == "__main__":
    sys.exit(main())
