"""Independent Qiskit 2.6.2 oracle tests & fault injections for OptimizationLevel::O3 non-local passes (Phase 109)."""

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

from benchmark.run_baseline import _select_default_workloads  # noqa: E402
from equivalence.layout import (  # noqa: E402
    compute_max_residual_ancilla_population_matrix,
    embed_logical_statevector,
)
from qasm3_compat import adapt_colliding_registers  # noqa: E402
from runners.qiskit_reference import run_logical_reference  # noqa: E402

STRICT_TOL = 1e-12
NONLOCAL_PASS_IDS = ("phase_polynomial", "pauli_network", "zx_simplify")


def _load_emitted_qasm(qasm_text: str) -> QuantumCircuit:
    try:
        return qasm3.loads(qasm_text)
    except Exception as exc:
        if "already inserted in symbol table" not in str(exc):
            raise
        adapted, _ = adapt_colliding_registers(qasm_text)
        return qasm3.loads(adapted)


def _compile_qasm_cli(
    qasm_source: str,
    *,
    target: str,
    opt_level: int,
    routing_candidates: int = 1,
    score_after_kak: bool = False,
    bindings: dict[str, float] | None = None,
    extra_args: list[str] | None = None,
) -> tuple[str, dict, list[dict]]:
    if not QCC_BIN.exists():
        raise FileNotFoundError(f"Release qcc binary not found at {QCC_BIN}")
    with tempfile.TemporaryDirectory(prefix="qcc_o3_oracle_") as td:
        td_path = pathlib.Path(td)
        in_qasm = td_path / "in.qasm"
        out_qasm = td_path / "out.qasm"
        manifest_path = td_path / "manifest.json"
        report_path = td_path / "pass_report.json"
        in_qasm.write_text(qasm_source, encoding="utf-8")

        cmd = [
            str(QCC_BIN),
            "compile",
            "--target",
            target,
            "--opt-level",
            str(opt_level),
            "--emit-manifest",
            str(manifest_path),
            "--pass-report",
            str(report_path),
            "-o",
            str(out_qasm),
        ]
        if routing_candidates > 1:
            cmd.extend(["--routing-candidates", str(routing_candidates)])
        if score_after_kak:
            cmd.append("--score-after-kak")
        if bindings:
            for k, v in bindings.items():
                cmd.extend(["--bind", f"{k}={v}"])
        if extra_args:
            cmd.extend(extra_args)
        cmd.append(str(in_qasm))

        proc = subprocess.run(cmd, capture_output=True, text=True, check=False)
        if proc.returncode != 0:
            raise AssertionError(
                f"qcc CLI failed (opt_level={opt_level}, rc={proc.returncode}): {proc.stderr}"
            )
        emitted_qasm = out_qasm.read_text(encoding="utf-8")
        manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
        pass_report = json.loads(report_path.read_text(encoding="utf-8"))
        return emitted_qasm, manifest, pass_report


def _verify_common_phase_and_ancillas(
    logical_qc: QuantumCircuit,
    physical_qc: QuantumCircuit,
    init_l2p: dict[int, int],
    final_l2p: dict[int, int],
) -> tuple[float, float]:
    n_log = logical_qc.num_qubits
    n_phys = physical_qc.num_qubits
    unused_final = [p for p in range(n_phys) if p not in set(final_l2p.values())]

    dim_log = 1 << n_log
    cols = []
    for idx in [0] + [1 << k for k in range(n_log)] + [dim_log - 1]:
        v = np.zeros(dim_log, dtype=np.complex128)
        v[idx] = 1.0
        cols.append(v)
    cols.append(np.full(dim_log, 1.0 / math.sqrt(dim_log), dtype=np.complex128))
    rng = np.random.default_rng(10900)
    for _ in range(2):
        v = rng.normal(size=dim_log) + 1j * rng.normal(size=dim_log)
        v /= np.linalg.norm(v)
        cols.append(v)

    ref_outs = []
    phys_outs = []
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
    max_anc = (
        compute_max_residual_ancilla_population_matrix(phys_mat, tuple(unused_final))
        if unused_final
        else 0.0
    )
    overlap = np.vdot(phys_mat, ref_mat)
    if abs(overlap) < 1e-12:
        return float("inf"), float(max_anc)
    phase = overlap / abs(overlap)
    max_diff = float(np.max(np.abs(ref_mat - phase * phys_mat)))
    return max_diff, float(max_anc)


def _extract_layouts(manifest: dict) -> tuple[dict[int, int], dict[int, int]]:
    init_l2p = {
        int(k): int(v)
        for k, v in manifest["layout"]["initial_logical_to_physical"].items()
    }
    final_l2p = {
        int(k): int(v)
        for k, v in manifest["layout"]["final_logical_to_physical"].items()
    }
    return init_l2p, final_l2p


def _pass_ids(pass_report: list[dict]) -> list[str]:
    return [str(entry.get("pass_id", "")) for entry in pass_report]


def _make_nonlocal_stress_circuits() -> list[tuple[str, str, str]]:
    """Returns (name, target, openqasm3_source) stress circuits where O3 cuts 2Q gates."""
    parity_cascade = """OPENQASM 3.0;
include "stdgates.inc";
qubit[3] q;
cx q[0], q[1];
cx q[1], q[2];
rz(0.35) q[2];
cx q[0], q[2];
rz(0.45) q[2];
cx q[0], q[1];
rz(0.25) q[1];
cx q[1], q[2];
rz(-0.35) q[2];
cx q[0], q[2];
rz(0.55) q[2];
cx q[0], q[1];
cx q[1], q[2];
rz(0.20) q[0];
"""
    hamiltonian_pauli = """OPENQASM 3.0;
include "stdgates.inc";
qubit[3] q;
h q[0]; h q[1]; cx q[1], q[0]; rz(0.3) q[0]; cx q[1], q[0]; h q[0]; h q[1];
cx q[1], q[0]; rz(0.5) q[0]; cx q[1], q[0];
h q[0]; h q[1]; cx q[1], q[0]; rz(0.7) q[0]; cx q[1], q[0]; h q[0]; h q[1];
cx q[1], q[0]; rz(-0.5) q[0]; cx q[1], q[0];
h q[0]; sdg q[1]; h q[1]; cx q[1], q[0]; cx q[2], q[0]; rz(0.4) q[0]; cx q[2], q[0]; cx q[1], q[0]; h q[1]; s q[1]; h q[0];
h q[0]; sdg q[1]; h q[1]; cx q[1], q[0]; cx q[2], q[0]; rz(0.9) q[0]; cx q[2], q[0]; cx q[1], q[0]; h q[1]; s q[1]; h q[0];
"""
    zx_hadamard_cancel = """OPENQASM 3.0;
include "stdgates.inc";
qubit[3] q;
h q[1];
cx q[0], q[1];
h q[1];
s q[0];
cx q[1], q[2];
sdg q[0];
cz q[0], q[1];
cx q[1], q[2];
"""
    return [
        ("parity_cascade_3q", "linear", parity_cascade),
        ("hamiltonian_pauli_3q", "linear", hamiltonian_pauli),
        ("zx_hadamard_cancel_3q", "linear", zx_hadamard_cancel),
    ]


class TestO3NonLocalOracle(unittest.TestCase):
    """Independent Qiskit 2.6.2 verification for QCC OptimizationLevel::O3."""

    def test_phase70_18_workloads_o2_and_o3_b1_and_b4_skak(self) -> None:
        workloads = _select_default_workloads()
        self.assertEqual(len(workloads), 18)

        worst_o2 = 0.0
        worst_o3 = 0.0
        worst_anc = 0.0
        for case in workloads:
            ref = run_logical_reference(case, compute_operator=False)
            self.assertTrue(ref.ok and ref.circuit is not None, case.case_id)
            logical_qc = ref.circuit
            bindings = dict(case.parameter_bindings) if case.parameter_bindings else None

            for candidates, skak in [(1, False), (4, True)]:
                q2, m2, r2 = _compile_qasm_cli(
                    case.logical_qasm,
                    target=case.target,
                    opt_level=2,
                    routing_candidates=candidates,
                    score_after_kak=skak,
                    bindings=bindings,
                )
                q3, m3, r3 = _compile_qasm_cli(
                    case.logical_qasm,
                    target=case.target,
                    opt_level=3,
                    routing_candidates=candidates,
                    score_after_kak=skak,
                    bindings=bindings,
                )

                # O2 emits zero non-local diagnostics; O3 emits all three.
                ids2 = _pass_ids(r2)
                ids3 = _pass_ids(r3)
                for pid in NONLOCAL_PASS_IDS:
                    self.assertNotIn(pid, ids2, f"{case.case_id}: unexpected {pid} in O2")
                    self.assertIn(pid, ids3, f"{case.case_id}: missing {pid} in O3")

                pc2 = _load_emitted_qasm(q2)
                pc3 = _load_emitted_qasm(q3)
                d2, a2 = _verify_common_phase_and_ancillas(logical_qc, pc2, *_extract_layouts(m2))
                d3, a3 = _verify_common_phase_and_ancillas(logical_qc, pc3, *_extract_layouts(m3))
                worst_o2 = max(worst_o2, d2)
                worst_o3 = max(worst_o3, d3)
                worst_anc = max(worst_anc, a2, a3)
                self.assertLess(d2, STRICT_TOL, f"{case.case_id} O2 B={candidates}: diff={d2:.3e}")
                self.assertLess(d3, STRICT_TOL, f"{case.case_id} O3 B={candidates}: diff={d3:.3e}")
                self.assertLess(a2, STRICT_TOL, f"{case.case_id} O2 B={candidates}: anc={a2:.3e}")
                self.assertLess(a3, STRICT_TOL, f"{case.case_id} O3 B={candidates}: anc={a3:.3e}")

        print(
            f"\n[P109 Oracle] Phase 70 18/18 (O2 & O3, B=1 & B=4+skak): "
            f"worst_o2={worst_o2:.3e}, worst_o3={worst_o3:.3e}, worst_anc={worst_anc:.3e}"
        )

    def test_nonlocal_stress_circuits_o3_strict_2q_reduction_and_equiv(self) -> None:
        summaries = []
        for name, target, qasm_src in _make_nonlocal_stress_circuits():
            with self.subTest(circuit=name):
                logical_qc = qasm3.loads(qasm_src)
                q2, m2, _ = _compile_qasm_cli(
                    qasm_src,
                    target=target,
                    opt_level=2,
                    extra_args=["--no-kak-resynthesis"],
                )
                q3, m3, r3 = _compile_qasm_cli(
                    qasm_src,
                    target=target,
                    opt_level=3,
                    extra_args=["--no-kak-resynthesis"],
                )
                ids3 = _pass_ids(r3)
                for pid in NONLOCAL_PASS_IDS:
                    self.assertIn(pid, ids3)
                pc2 = _load_emitted_qasm(q2)
                pc3 = _load_emitted_qasm(q3)
                cx2 = pc2.count_ops().get("cx", 0)
                cx3 = pc3.count_ops().get("cx", 0)
                self.assertLess(cx3, cx2, f"{name}: expected O3 CX ({cx3}) < O2 CX ({cx2})")

                d3, a3 = _verify_common_phase_and_ancillas(logical_qc, pc3, *_extract_layouts(m3))
                self.assertLess(d3, STRICT_TOL, f"{name}: diff={d3:.3e}")
                self.assertLess(a3, STRICT_TOL, f"{name}: anc={a3:.3e}")
                summaries.append(f"{name}: CX {cx2}->{cx3} (err={d3:.2e})")
        print("\n[P109 Stress] " + "; ".join(summaries))

    def test_nonlocal_fault_injection_probes_detected(self) -> None:
        _, target, qasm_src = _make_nonlocal_stress_circuits()[1]  # hamiltonian_pauli_3q
        logical_qc = qasm3.loads(qasm_src)
        q3, m3, _ = _compile_qasm_cli(qasm_src, target=target, opt_level=3)
        init_l2p, final_l2p = _extract_layouts(m3)

        detected = 0

        # Fault 1: Sign-flipped rz angle in emitted physical QASM3.
        rz_re = re.compile(r"rz\(([^)]+)\)")
        m_rz = rz_re.search(q3)
        self.assertIsNotNone(m_rz)
        assert m_rz is not None
        flipped = q3[: m_rz.start(1)] + f"-({m_rz.group(1)})" + q3[m_rz.end(1) :]
        d_f1, _ = _verify_common_phase_and_ancillas(
            logical_qc, _load_emitted_qasm(flipped), init_l2p, final_l2p
        )
        self.assertGreater(d_f1, 1e-3, "Fault 1 (sign-flipped rz) must be caught")
        detected += 1

        # Fault 2: Dropped gate (remove first sx or cx instruction from emitted QASM3).
        lines = q3.splitlines()
        drop_idx = next(
            i for i, ln in enumerate(lines) if ln.strip().startswith(("cx ", "sx "))
        )
        dropped_qasm = "\n".join(lines[:drop_idx] + lines[drop_idx + 1 :])
        d_f2, _ = _verify_common_phase_and_ancillas(
            logical_qc, _load_emitted_qasm(dropped_qasm), init_l2p, final_l2p
        )
        self.assertGreater(d_f2, 1e-3, "Fault 2 (dropped gate) must be caught")
        detected += 1

        # Fault 3: Corrupted final layout permutation after O3 optimization.
        bad_final = dict(final_l2p)
        bad_final[0], bad_final[1] = bad_final[1], bad_final[0]
        d_f3, _ = _verify_common_phase_and_ancillas(
            logical_qc, _load_emitted_qasm(q3), init_l2p, bad_final
        )
        self.assertGreater(d_f3, 1e-3, "Fault 3 (corrupted layout) must be caught")
        detected += 1

        print(f"\n[P109 Faults] Detected {detected}/3 non-local fault probes")


if __name__ == "__main__":
    unittest.main()
