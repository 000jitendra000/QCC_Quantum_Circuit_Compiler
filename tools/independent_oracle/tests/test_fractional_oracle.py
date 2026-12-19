"""Independent Qiskit 2.6.2 oracle tests & fault injections for Heron fractional gates (Phase 96)."""

from __future__ import annotations

import json
import math
import pathlib
import re
import subprocess
import sys
import tempfile
import unittest

import numpy as np
from qiskit import QuantumCircuit, qasm3
from qiskit.quantum_info import Statevector

ORACLE_DIR = pathlib.Path(__file__).resolve().parents[1]
REPO_ROOT = ORACLE_DIR.parents[1]
QCC_BIN = REPO_ROOT / "target" / "release" / "qcc"
if str(ORACLE_DIR) not in sys.path:
    sys.path.insert(0, str(ORACLE_DIR))

from equivalence.layout import compute_max_residual_ancilla_population_matrix, embed_logical_statevector  # noqa: E402
from generators.ising_qaoa import (  # noqa: E402
    FractionalOracleCase,
    build_qiskit_logical_circuit,
    generate_fractional_suite,
)
from qasm3_compat import adapt_colliding_registers  # noqa: E402

RZZ_CALL_RE = re.compile(
    r"^\s*rzz\s*\(([^)]+)\)\s+[A-Za-z_]\w*\[(\d+)\]\s*,\s*[A-Za-z_]\w*\[(\d+)\]\s*;",
    re.MULTILINE,
)
STRICT_TOL = 1e-12


def _audit_rzz_domain_in_qasm(qasm_text: str) -> list[float]:
    """Static audit checking every emitted rzz(theta) call strictly lies in (0, pi/2]."""
    angles: list[float] = []
    # Skip gate definition body lines by scanning only lines outside `gate rzz ... { ... }`.
    in_gate_def = False
    for line in qasm_text.splitlines():
        stripped = line.strip()
        if stripped.startswith("gate "):
            in_gate_def = True
            continue
        if in_gate_def:
            if "}" in stripped:
                in_gate_def = False
            continue
        m = RZZ_CALL_RE.match(line)
        if m:
            raw_expr = m.group(1).strip()
            theta = float(eval(raw_expr, {"__builtins__": {}}, {"pi": math.pi}))
            if not math.isfinite(theta):
                raise AssertionError(f"Non-finite rzz angle '{raw_expr}'")
            if not (0.0 < theta <= (math.pi / 2.0) + 1e-12):
                raise AssertionError(
                    f"Out-of-domain rzz({theta}) in emitted QASM3 (must satisfy 0 < theta <= pi/2)"
                )
            angles.append(theta)
    return angles


def _verify_common_phase_and_ancillas(
    logical_qc: QuantumCircuit,
    physical_qc: QuantumCircuit,
    init_l2p: dict[int, int],
    final_l2p: dict[int, int],
    *,
    tol: float = STRICT_TOL,
) -> tuple[float, float]:
    """Verify full 2^n_phys statevector equivalence with one common phase + ADR-0001 ancillas."""
    n_log = logical_qc.num_qubits
    n_phys = physical_qc.num_qubits
    unused_final = [p for p in range(n_phys) if p not in set(final_l2p.values())]

    # Deterministic input columns: computational basis |0>, |1<<k>, |11..1>, plus |+..+>, plus 2 seeded states.
    dim_log = 1 << n_log
    cols = []
    for idx in [0] + [1 << k for k in range(n_log)] + [dim_log - 1]:
        v = np.zeros(dim_log, dtype=np.complex128)
        v[idx] = 1.0
        cols.append(v)
    cols.append(np.full(dim_log, 1.0 / math.sqrt(dim_log), dtype=np.complex128))
    rng = np.random.default_rng(9696)
    for _ in range(2):
        v = rng.normal(size=dim_log) + 1j * rng.normal(size=dim_log)
        v /= np.linalg.norm(v)
        cols.append(v)

    ref_outs = []
    phys_outs = []
    max_ancilla = 0.0
    for inp in cols:
        ref_vec = Statevector(inp).evolve(logical_qc).data
        ref_emb = embed_logical_statevector(
            ref_vec, final_l2p, num_logical=n_log, num_physical=n_phys
        )
        in_emb = embed_logical_statevector(
            inp, init_l2p, num_logical=n_log, num_physical=n_phys
        )
        phys_vec = Statevector(in_emb).evolve(physical_qc).data
        ref_outs.append(ref_emb)
        phys_outs.append(phys_vec)

    phys_mat = np.column_stack(phys_outs)
    ref_mat = np.column_stack(ref_outs)
    if unused_final:
        max_ancilla = compute_max_residual_ancilla_population_matrix(
            phys_mat, tuple(unused_final)
        )
    overlap = np.vdot(phys_mat, ref_mat)
    if abs(overlap) < 1e-12:
        return float("inf"), float(max_ancilla)
    phase = overlap / abs(overlap)
    max_diff = float(np.max(np.abs(ref_mat - phase * phys_mat)))
    return max_diff, float(max_ancilla)


def _compile_case_with_qcc_cli(case: FractionalOracleCase) -> tuple[str, dict]:
    if not QCC_BIN.exists():
        raise FileNotFoundError(f"Release qcc binary not found at {QCC_BIN}")
    with tempfile.TemporaryDirectory(prefix="qcc_frac_oracle_") as td:
        td_path = pathlib.Path(td)
        in_qasm = td_path / f"{case.case_id}.qasm"
        out_qasm = td_path / f"{case.case_id}_out.qasm"
        manifest_path = td_path / f"{case.case_id}_manifest.json"
        in_qasm.write_text(case.to_openqasm3(), encoding="utf-8")

        cmd = [
            str(QCC_BIN),
            "compile",
            "--target",
            case.target_preset,
            "--emit-manifest",
            str(manifest_path),
            "-o",
            str(out_qasm),
            str(in_qasm),
        ]
        proc = subprocess.run(cmd, capture_output=True, text=True, check=False)
        if proc.returncode != 0:
            raise AssertionError(
                f"qcc CLI failed for {case.case_id} (rc={proc.returncode}): {proc.stderr}"
            )
        emitted_qasm = out_qasm.read_text(encoding="utf-8")
        manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
        return emitted_qasm, manifest


class TestFractionalOracle(unittest.TestCase):
    """End-to-end independent Qiskit 2.6.2 verification for fractional Heron circuits."""

    def test_18_canonical_fractional_cases_end_to_end(self) -> None:
        suite = generate_fractional_suite()
        self.assertEqual(len(suite), 18)
        worst_diff = 0.0
        worst_ancilla = 0.0
        total_rzz = 0

        for case in suite:
            with self.subTest(case=case.case_id):
                emitted_qasm, manifest = _compile_case_with_qcc_cli(case)
                rzz_angles = _audit_rzz_domain_in_qasm(emitted_qasm)
                total_rzz += len(rzz_angles)

                try:
                    phys_qc = qasm3.loads(emitted_qasm)
                except Exception as exc:
                    if "already inserted in symbol table" not in str(exc):
                        raise
                    # Documented ADR-0004 fallback: keep `gate rzz(...) { ... }` preamble verbatim
                    # while alpha-renaming colliding physical register `p` in the circuit body.
                    gate_block_re = re.compile(r"gate rzz\([^)]*\)\s+[^{]+\{[^}]*\}\s*", re.DOTALL)
                    match = gate_block_re.search(emitted_qasm)
                    if match:
                        preamble = match.group(0)
                        without_gate = emitted_qasm[: match.start()] + emitted_qasm[match.end() :]
                        adapted_body, _ = adapt_colliding_registers(without_gate)
                        inc_marker = 'include "stdgates.inc";\n'
                        if inc_marker in adapted_body:
                            adapted_qasm = adapted_body.replace(
                                inc_marker, f"{inc_marker}\n{preamble}\n", 1
                            )
                        else:
                            adapted_qasm = f"{preamble}\n{adapted_body}"
                    else:
                        adapted_qasm, _ = adapt_colliding_registers(emitted_qasm)
                    phys_qc = qasm3.loads(adapted_qasm)
                self.assertEqual(phys_qc.num_qubits, 5)
                self.assertEqual(phys_qc.count_ops().get("cx", 0), 0)

                logical_qc = build_qiskit_logical_circuit(case)
                init_l2p = {int(k): int(v) for k, v in manifest["layout"]["initial_logical_to_physical"].items()}
                final_l2p = {int(k): int(v) for k, v in manifest["layout"]["final_logical_to_physical"].items()}

                max_diff, max_anc = _verify_common_phase_and_ancillas(
                    logical_qc, phys_qc, init_l2p, final_l2p
                )
                worst_diff = max(worst_diff, max_diff)
                worst_ancilla = max(worst_ancilla, max_anc)
                self.assertLess(max_diff, STRICT_TOL, f"{case.case_id}: max_diff={max_diff:.3e}")
                self.assertLess(max_anc, STRICT_TOL, f"{case.case_id}: max_anc={max_anc:.3e}")

        print(
            f"\n[P096 Oracle] Verified {len(suite)}/18 fractional cases in Qiskit 2.6.2: "
            f"total_rzz={total_rzz}, worst_diff={worst_diff:.3e}, worst_ancilla={worst_ancilla:.3e}"
        )

    def test_fault_injection_1_out_of_domain_rzz_rejected(self) -> None:
        for bad in (0.0, -0.3, 2.1):
            with self.subTest(bad_angle=bad):
                qasm = (
                    'OPENQASM 3.0;\ninclude "stdgates.inc";\n'
                    "qubit[2] q;\n"
                    f"rzz({bad}) q[0], q[1];\n"
                )
                with self.assertRaises(AssertionError):
                    _audit_rzz_domain_in_qasm(qasm)

    def test_fault_injection_2_wrong_rzz_factor_of_two_caught(self) -> None:
        theta = 0.43
        ref = QuantumCircuit(2)
        ref.h([0, 1])
        ref.rzz(theta, 0, 1)

        # Injected bug: exp(-i * theta * Z⊗Z) = RZZ(2 * theta)
        faulty = QuantumCircuit(2)
        faulty.h([0, 1])
        faulty.rzz(2.0 * theta, 0, 1)

        diff, _ = _verify_common_phase_and_ancillas(ref, faulty, {0: 0, 1: 1}, {0: 0, 1: 1})
        self.assertGreater(diff, 0.1, "Factor-of-2 RZZ fault must be caught")

    def test_fault_injection_3_wrong_half_pi_cz_sign_caught(self) -> None:
        ref = QuantumCircuit(2)
        ref.h([0, 1])
        ref.rzz(math.pi / 2.0, 0, 1)

        # Injected bug: (Sdg ⊗ Sdg) CZ instead of (S ⊗ S) CZ
        faulty = QuantumCircuit(2)
        faulty.h([0, 1])
        faulty.cz(0, 1)
        faulty.sdg([0, 1])

        diff, _ = _verify_common_phase_and_ancillas(ref, faulty, {0: 0, 1: 1}, {0: 0, 1: 1})
        self.assertGreater(diff, 0.5, "Wrong RZZ(pi/2) Sdg⊗Sdg sign fault must be caught")

    def test_fault_injection_4_corrupted_ancilla_and_layout_caught(self) -> None:
        ref = QuantumCircuit(4)
        ref.h([0, 1, 2, 3])
        ref.rzz(0.37, 0, 1)

        # Injected bug 4a: residual population on ancilla q[4]
        bad_anc = QuantumCircuit(5)
        bad_anc.h([0, 1, 2, 3])
        bad_anc.rzz(0.37, 0, 1)
        bad_anc.x(4)
        diff_a, anc_pop = _verify_common_phase_and_ancillas(
            ref, bad_anc, {0: 0, 1: 1, 2: 2, 3: 3}, {0: 0, 1: 1, 2: 2, 3: 3}
        )
        self.assertGreater(anc_pop, 0.5, "Ancilla population fault must be caught")
        self.assertGreater(diff_a, 0.5)

        # Injected bug 4b: corrupted final layout permutation
        good_phys = QuantumCircuit(5)
        good_phys.h([0, 1, 2, 3])
        good_phys.rzz(0.37, 0, 1)
        diff_l, _ = _verify_common_phase_and_ancillas(
            ref, good_phys, {0: 0, 1: 1, 2: 2, 3: 3}, {0: 1, 1: 0, 2: 2, 3: 3}
        )
        self.assertGreater(diff_l, 0.1, "Layout permutation fault must be caught")


if __name__ == "__main__":
    unittest.main()
