"""Independent QIR 2.0 `.ll` execution oracle and fault-injection suite (`V4-S07.P125`).

Invokes `./target/release/qcc compile --emit-qir <base|adaptive>` black-box on OpenQASM 3
inputs and verifies emitted QIR 2.0 `.ll` text independently in Python against Qiskit `2.6.2`
logical references (`Statevector < 1e-12` for Base Profile; `1 - TVD` for Adaptive Profile).
"""

from __future__ import annotations

import math
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import numpy as np
from qiskit import QuantumCircuit
from qiskit.quantum_info import Statevector

REPO_ROOT = Path(__file__).resolve().parents[3]
ORACLE_DIR = REPO_ROOT / "tools" / "independent_oracle"
sys.path.insert(0, str(ORACLE_DIR))

import qir_verify as qv  # noqa: E402

QCC_BIN = REPO_ROOT / "target" / "release" / "qcc"


def _compile_qasm_to_qir(qasm: str, profile: str, extra_args: list[str] | None = None) -> str:
    with tempfile.NamedTemporaryFile(mode="w", suffix=".qasm", delete=False) as tf:
        tf.write(qasm)
        qasm_path = Path(tf.name)
    try:
        cmd = [str(QCC_BIN), "compile", "--emit-qir", profile]
        if extra_args:
            cmd.extend(extra_args)
        cmd.append(str(qasm_path))
        proc = subprocess.run(cmd, capture_output=True, text=True, check=False)
        if proc.returncode != 0:
            raise AssertionError(
                f"qcc compile failed (rc={proc.returncode}): {proc.stderr or proc.stdout}"
            )
        return proc.stdout
    finally:
        qasm_path.unlink(missing_ok=True)


def _qiskit_teleport_ref(theta_y: float, theta_z: float, shots: int = 4096) -> dict[str, int]:
    """Computes exact theoretical measurement distribution for teleported qubit q[2]."""
    qc = QuantumCircuit(1)
    if abs(theta_y) > 0:
        qc.ry(theta_y, 0)
    if abs(theta_z) > 0:
        qc.rz(theta_z, 0)
    sv = Statevector.from_instruction(qc)
    p0 = float(abs(sv.data[0]) ** 2)
    c0 = round(p0 * shots)
    c1 = shots - c0
    counts: dict[str, int] = {}
    if c0 > 0:
        counts["0"] = c0
    if c1 > 0:
        counts["1"] = c1
    return counts


class TestQirOracle(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        if not QCC_BIN.exists():
            raise RuntimeError(f"Release binary missing at {QCC_BIN}; build with cargo build --release --offline")
        cls.runner = qv.detect_qir_runner()
        print(
            f"\n[P125 Oracle] qir-runner available={cls.runner is not None} "
            f"(backend={qv.BACKEND_QIR_RUNNER if cls.runner else qv.BACKEND_PYTHON_SIM})"
        )

    def test_base_profile_statevector_exact_equivalence(self) -> None:
        cases: list[tuple[str, str, QuantumCircuit, list[str] | None]] = []

        # 1. Bell state (2q)
        qc_bell = QuantumCircuit(2)
        qc_bell.h(0)
        qc_bell.cx(0, 1)
        cases.append(
            (
                "bell_2q",
                'OPENQASM 3.0;\ninclude "stdgates.inc";\nqubit[2] q;\nh q[0];\ncx q[0], q[1];\n',
                qc_bell,
                None,
            )
        )

        # 2. GHZ state (4q)
        qc_ghz = QuantumCircuit(4)
        qc_ghz.h(0)
        qc_ghz.cx(0, 1)
        qc_ghz.cx(1, 2)
        qc_ghz.cx(2, 3)
        cases.append(
            (
                "ghz_4q",
                'OPENQASM 3.0;\ninclude "stdgates.inc";\nqubit[4] q;\nh q[0];\ncx q[0], q[1];\ncx q[1], q[2];\ncx q[2], q[3];\n',
                qc_ghz,
                None,
            )
        )

        # 3. QFT-4 (decomposed CP -> RZ/CX)
        qc_qft = QuantumCircuit(4)
        qasm_lines = ['OPENQASM 3.0;', 'include "stdgates.inc";', 'qubit[4] q;']
        for i in range(4):
            qc_qft.h(i)
            qasm_lines.append(f"h q[{i}];")
            for j in range(i + 1, 4):
                theta = math.pi / (1 << (j - i))
                half = 0.5 * theta
                qc_qft.rz(half, i)
                qc_qft.rz(half, j)
                qc_qft.cx(i, j)
                qc_qft.rz(-half, j)
                qc_qft.cx(i, j)
                qasm_lines.append(f"rz({half!r}) q[{i}];")
                qasm_lines.append(f"rz({half!r}) q[{j}];")
                qasm_lines.append(f"cx q[{i}], q[{j}];")
                qasm_lines.append(f"rz({-half!r}) q[{j}];")
                qasm_lines.append(f"cx q[{i}], q[{j}];")
        cases.append(("qft_4q", "\n".join(qasm_lines) + "\n", qc_qft, None))

        # 4. Heron fractional gates compiled onto heron_line_5_fractional (emits real RZZ/CZ/RX/SX/RZ)
        qc_heron = QuantumCircuit(3)
        qc_heron.rx(0.4, 0)
        qc_heron.rzz(0.75, 0, 1)
        qc_heron.cz(1, 2)
        qc_heron.h(2)
        qc_heron.rz(-0.25, 2)
        heron_qasm = (
            'OPENQASM 3.0;\ninclude "stdgates.inc";\n'
            'qubit[3] q;\n'
            'rx(0.4) q[0];\n'
            'cx q[0], q[1];\n'
            'rz(0.75) q[1];\n'
            'cx q[0], q[1];\n'
            'cz q[1], q[2];\n'
            'h q[2];\n'
            'rz(-0.25) q[2];\n'
        )
        cases.append(("heron_frac_5q", heron_qasm, qc_heron, ["--target", "heron_line_5_fractional"]))

        # 5. Asymmetric endianness check (|10> vs |01>: X on q[0] -> LSB = 1 -> "01")
        qc_asym = QuantumCircuit(2)
        qc_asym.x(0)
        asym_qasm = (
            'OPENQASM 3.0;\ninclude "stdgates.inc";\n'
            'qubit[2] q;\nbit[2] c;\n'
            'x q[0];\nc[0] = measure q[0];\nc[1] = measure q[1];\n'
        )
        cases.append(("endian_asym_2q", asym_qasm, qc_asym, None))

        # 6. Routed 3q circuit with spare ancilla (ADR-0001 clean ancilla check)
        qc_anc = QuantumCircuit(2)
        qc_anc.h(0)
        qc_anc.cx(0, 1)
        anc_qasm = (
            'OPENQASM 3.0;\ninclude "stdgates.inc";\n'
            'qubit[2] q;\nh q[0];\ncx q[0], q[1];\n'
        )
        cases.append(("spare_ancilla_3q", anc_qasm, qc_anc, ["--target", "grid:1x3"]))

        print("\n[P125 Base Profile Table]")
        for label, qasm, ref_qc, extra in cases:
            if label in ("spare_ancilla_3q", "heron_frac_5q"):
                with tempfile.NamedTemporaryFile(suffix=".json", delete=False) as mf:
                    manifest_path = Path(mf.name)
                try:
                    import json as _json
                    ll = _compile_qasm_to_qir(
                        qasm, "base", (extra or []) + ["--emit-manifest", str(manifest_path)]
                    )
                    manifest = _json.loads(manifest_path.read_text(encoding="utf-8"))
                finally:
                    manifest_path.unlink(missing_ok=True)
                mod = qv.parse_and_validate_qir(ll, expected_profile="base")
                sv_qir = qv.simulate_qir_statevector(ll)
                sv_ref = Statevector.from_instruction(ref_qc)
                final_map = {
                    int(k): int(v)
                    for k, v in manifest["layout"]["final_logical_to_physical"].items()
                }
                n_phys = mod.required_num_qubits
                n_log = ref_qc.num_qubits
                # Build full physical reference state with ADR-0001 |0> clean ancillas
                phys_ref = np.zeros(1 << n_phys, dtype=np.complex128)
                for log_idx in range(1 << n_log):
                    phys_idx = 0
                    for lq in range(n_log):
                        if (log_idx >> lq) & 1:
                            phys_idx |= 1 << final_map[lq]
                    phys_ref[phys_idx] = sv_ref.data[log_idx]
                diff = qv.compare_statevectors_up_to_phase(sv_qir, Statevector(phys_ref))
                self.assertLess(diff, 1e-12, f"{label} diff={diff}")
                if label == "heron_frac_5q":
                    self.assertIn("__quantum__qis__rzz__body", mod.qis_gate_counts)
                    self.assertIn("__quantum__qis__cz__body", mod.qis_gate_counts)
            else:
                ll = _compile_qasm_to_qir(qasm, "base", extra)
                mod = qv.parse_and_validate_qir(ll, expected_profile="base")
                sv_qir = qv.simulate_qir_statevector(ll)
                sv_ref = Statevector.from_instruction(ref_qc)
                diff = qv.compare_statevectors_up_to_phase(sv_qir, sv_ref)
                self.assertLess(diff, 1e-12, f"{label} diff={diff}")

            if label == "endian_asym_2q":
                counts, _ = qv.simulate_qir_shots(mod, shots=64, seed=7)
                self.assertEqual(counts, {"01": 64})

            print(
                f"  {label:<18} q={mod.required_num_qubits} r={mod.required_num_results} "
                f"sv_diff={diff:.3e} qis_ops={sum(mod.qis_gate_counts.values())}"
            )

    def test_adaptive_profile_tvd_and_determinism(self) -> None:
        shots = 4096
        print("\n[P125 Adaptive Profile Table]")

        # 1. Quantum teleportation across |0>, |1>, |+>, and arbitrary ry(0.7); rz(1.1)
        for label, prep, ty, tz in [
            ("teleport_0", "", 0.0, 0.0),
            ("teleport_1", "x q[0];\n", math.pi, 0.0),
            ("teleport_+", "h q[0];\n", math.pi / 2.0, 0.0),
            ("teleport_arb", "ry(0.7) q[0];\nrz(1.1) q[0];\n", 0.7, 1.1),
        ]:
            qasm = (
                'OPENQASM 3.0;\ninclude "stdgates.inc";\n'
                'qubit[3] q;\nbit[3] c;\n'
                f'{prep}'
                'h q[1];\ncx q[1], q[2];\n'
                'cx q[0], q[1];\nh q[0];\n'
                'c[0] = measure q[0];\nc[1] = measure q[1];\n'
                'if (c[1] == true) { x q[2]; }\n'
                'if (c[0] == true) { z q[2]; }\n'
                'c[2] = measure q[2];\n'
            )
            ll = _compile_qasm_to_qir(qasm, "adaptive")
            rep1 = qv.verify_qir_text(ll, expected_profile="adaptive", shots=shots, seed=123)
            rep2 = qv.verify_qir_text(ll, expected_profile="adaptive", shots=shots, seed=123)
            self.assertEqual(rep1.counts, rep2.counts)
            self.assertEqual(rep1.execution_backend, rep2.execution_backend)
            # Extract marginal distribution of c[2] (MSB in MSB..LSB string)
            marg: dict[str, int] = {}
            for bits, cnt in rep1.counts.items():
                b2 = bits[0]
                marg[b2] = marg.get(b2, 0) + cnt
            ref = _qiskit_teleport_ref(ty, tz, shots=shots)
            one_minus_tvd = 1.0 - qv.compute_tvd(marg, ref)
            self.assertGreaterEqual(one_minus_tvd, 0.98, f"{label}: 1-TVD={one_minus_tvd}")
            print(f"  {label:<18} 1-TVD={one_minus_tvd:.4f} backend={rep1.execution_backend}")

        # 2. Repeat-until-success WhileLoop (loops while c[0] == 1; terminates with c[0] == 0)
        rus_qasm = (
            'OPENQASM 3.0;\ninclude "stdgates.inc";\n'
            'qubit[1] q;\nbit[1] c;\n'
            'x q[0];\nc[0] = measure q[0];\n'
            'while (c[0] == true) {\n'
            '  reset q[0];\n'
            '  h q[0];\n'
            '  c[0] = measure q[0];\n'
            '}\n'
        )
        rus_ll = _compile_qasm_to_qir(rus_qasm, "adaptive")
        rus_rep = qv.verify_qir_text(rus_ll, expected_profile="adaptive", shots=1024, seed=42)
        one_minus_tvd_rus = 1.0 - qv.compute_tvd(rus_rep.counts, {"0": 1024})
        self.assertEqual(one_minus_tvd_rus, 1.0)
        print(f"  {'rus_while':<18} 1-TVD={one_minus_tvd_rus:.4f} backend={rus_rep.execution_backend}")

        # 3. SwitchCase 3-arm + default (c == 01 -> case 1 -> flips q[1] to 1 -> "11")
        sw_qasm = (
            'OPENQASM 3.0;\ninclude "stdgates.inc";\n'
            'qubit[2] q;\nbit[2] c;\n'
            'x q[0];\nc[0] = measure q[0];\nc[1] = measure q[1];\n'
            'switch (c) {\n'
            '  case 0 { x q[0]; }\n'
            '  case 1 { x q[1]; }\n'
            '  default { z q[1]; }\n'
            '}\n'
            'c[1] = measure q[1];\n'
        )
        sw_ll = _compile_qasm_to_qir(sw_qasm, "adaptive")
        sw_rep = qv.verify_qir_text(sw_ll, expected_profile="adaptive", shots=256, seed=42)
        one_minus_tvd_sw = 1.0 - qv.compute_tvd(sw_rep.counts, {"11": 256})
        self.assertEqual(one_minus_tvd_sw, 1.0)
        print(f"  {'switch_3arm':<18} 1-TVD={one_minus_tvd_sw:.4f} backend={sw_rep.execution_backend}")

        # 4. 5q -> 2q MCMR Bernstein-Vazirani (secret = 1011 => c[0]=1,c[1]=1,c[2]=0,c[3]=1 => "1011")
        bv_qasm = (
            'OPENQASM 3.0;\ninclude "stdgates.inc";\n'
            'qubit[5] q;\nbit[4] c;\n'
            'x q[4];\nh q[4];\n'
            'h q[0];\ncx q[0], q[4];\nh q[0];\nc[0] = measure q[0];\n'
            'h q[1];\ncx q[1], q[4];\nh q[1];\nc[1] = measure q[1];\n'
            'h q[2];\nh q[2];\nc[2] = measure q[2];\n'
            'h q[3];\ncx q[3], q[4];\nh q[3];\nc[3] = measure q[3];\n'
        )
        bv_ll = _compile_qasm_to_qir(bv_qasm, "adaptive", ["--mcmr-reuse"])
        bv_mod = qv.parse_and_validate_qir(bv_ll, expected_profile="adaptive")
        self.assertEqual(bv_mod.required_num_qubits, 2)
        bv_rep = qv.verify_qir_text(bv_ll, expected_profile="adaptive", shots=512, seed=42)
        one_minus_tvd_bv = 1.0 - qv.compute_tvd(bv_rep.counts, {"1011": 512})
        self.assertEqual(one_minus_tvd_bv, 1.0)
        print(
            f"  {'mcmr_bv_5q_2q':<18} 1-TVD={one_minus_tvd_bv:.4f} q={bv_mod.required_num_qubits} "
            f"backend={bv_rep.execution_backend}"
        )

    def test_qir_runner_transcript_parser_and_error_propagation(self) -> None:
        sample = "START\nRESULT\t1\nRESULT\t0\nEND\nSTART\nRESULT\t1\nRESULT\t0\nEND\n"
        self.assertEqual(qv.parse_qir_runner_output(sample, 2), {"01": 2})

        fake_fail = subprocess.CompletedProcess(
            args=["qir-runner"], returncode=2, stdout="", stderr="boom"
        )
        with mock.patch("qir_verify.subprocess.run", return_value=fake_fail):
            with self.assertRaises(qv.QirExecutionError):
                qv.run_qir_runner(Path("dummy.ll"), "main", 1, 10, "qir-runner")

    def test_adversarial_qir_fault_injections(self) -> None:
        caught = 0

        # 1. Sign-flipped rotation angle
        rot_qasm = 'OPENQASM 3.0;\ninclude "stdgates.inc";\nqubit[1] q;\nh q[0];\nrz(0.75) q[0];\n'
        rot_ll = _compile_qasm_to_qir(rot_qasm, "base")
        bad_rot = rot_ll.replace("double 0.75", "double -0.75")
        self.assertNotEqual(bad_rot, rot_ll)
        qc_ref = QuantumCircuit(1)
        qc_ref.h(0)
        qc_ref.rz(0.75, 0)
        diff = qv.compare_statevectors_up_to_phase(
            qv.simulate_qir_statevector(bad_rot), Statevector.from_instruction(qc_ref)
        )
        self.assertGreater(diff, 0.5)
        caught += 1

        # 2. Swapped QIS gate (x -> z on |0>)
        x_ll = _compile_qasm_to_qir(
            'OPENQASM 3.0;\ninclude "stdgates.inc";\nqubit[1] q;\nbit[1] c;\nx q[0];\nc[0] = measure q[0];\n',
            "base",
        )
        bad_gate = x_ll.replace("__quantum__qis__x__body", "__quantum__qis__z__body")
        rep_bad = qv.verify_qir_text(bad_gate, expected_profile="base", shots=128, seed=1)
        self.assertLess(1.0 - qv.compute_tvd(rep_bad.counts, {"1": 128}), 0.1)
        caught += 1

        # 3. Inverted classical branch condition in teleportation
        tp_qasm = (
            'OPENQASM 3.0;\ninclude "stdgates.inc";\n'
            'qubit[3] q;\nbit[3] c;\n'
            'x q[0];\nh q[1];\ncx q[1], q[2];\ncx q[0], q[1];\nh q[0];\n'
            'c[0] = measure q[0];\nc[1] = measure q[1];\n'
            'if (c[1] == true) { x q[2]; }\n'
            'if (c[0] == true) { z q[2]; }\n'
            'c[2] = measure q[2];\n'
        )
        tp_ll = _compile_qasm_to_qir(tp_qasm, "adaptive")
        bad_br = tp_ll.replace(
            "br i1 %r0, label %then_0, label %endif_1",
            "br i1 %r0, label %endif_1, label %then_0",
            1,
        )
        self.assertNotEqual(bad_br, tp_ll)
        rep_tp = qv.verify_qir_text(bad_br, expected_profile="adaptive", shots=512, seed=9)
        marg = {}
        for bits, cnt in rep_tp.counts.items():
            marg[bits[0]] = marg.get(bits[0], 0) + cnt
        self.assertLess(1.0 - qv.compute_tvd(marg, {"1": 512}), 0.75)
        caught += 1

        # 4. Dropped reset in MCMR BV
        bv_qasm = (
            'OPENQASM 3.0;\ninclude "stdgates.inc";\n'
            'qubit[5] q;\nbit[4] c;\n'
            'x q[4];\nh q[4];\n'
            'h q[0];\ncx q[0], q[4];\nh q[0];\nc[0] = measure q[0];\n'
            'h q[1];\ncx q[1], q[4];\nh q[1];\nc[1] = measure q[1];\n'
            'h q[2];\nh q[2];\nc[2] = measure q[2];\n'
            'h q[3];\ncx q[3], q[4];\nh q[3];\nc[3] = measure q[3];\n'
        )
        bv_ll = _compile_qasm_to_qir(bv_qasm, "adaptive", ["--mcmr-reuse"])
        bad_bv = "\n".join(
            l for l in bv_ll.splitlines() if "call void @__quantum__qis__reset__body" not in l
        )
        rep_bv = qv.verify_qir_text(bad_bv, expected_profile="adaptive", shots=256, seed=7)
        self.assertLess(1.0 - qv.compute_tvd(rep_bv.counts, {"1011": 256}), 0.1)
        caught += 1

        # 5. Legacy typed pointer %Qubit*
        bad_ptr = x_ll.replace("ptr null", "%Qubit* null")
        with self.assertRaises(qv.QirValidationError):
            qv.parse_and_validate_qir(bad_ptr)
        caught += 1

        # 6. Infinite while loop caught by max_steps cap
        inf_qasm = (
            'OPENQASM 3.0;\ninclude "stdgates.inc";\n'
            'qubit[1] q;\nbit[1] c;\n'
            'x q[0];\nc[0] = measure q[0];\n'
            'while (c[0] == true) { x q[0]; x q[0]; }\n'
        )
        inf_ll = _compile_qasm_to_qir(inf_qasm, "adaptive")
        with self.assertRaises(qv.QirExecutionError):
            qv.verify_qir_text(inf_ll, expected_profile="adaptive", shots=1, max_steps=200)
        caught += 1

        # 7. Reversed CX operands on |10> -> |11> vs |10>
        cx_ll = _compile_qasm_to_qir(
            'OPENQASM 3.0;\ninclude "stdgates.inc";\nqubit[2] q;\nbit[2] c;\nx q[0];\ncx q[0], q[1];\n'
            'c[0] = measure q[0];\nc[1] = measure q[1];\n',
            "base",
        )
        bad_cx = cx_ll.replace(
            "cnot__body(ptr null, ptr inttoptr (i64 1 to ptr))",
            "cnot__body(ptr inttoptr (i64 1 to ptr), ptr null)",
        )
        self.assertNotEqual(bad_cx, cx_ll)
        rep_cx = qv.verify_qir_text(bad_cx, expected_profile="base", shots=64, seed=3)
        self.assertLess(1.0 - qv.compute_tvd(rep_cx.counts, {"11": 64}), 0.1)
        caught += 1

        self.assertEqual(caught, 7)
        print(f"\n[P125 Faults] Caught {caught}/7 adversarial QIR 2.0 oracle mutations")


if __name__ == "__main__":
    unittest.main()
