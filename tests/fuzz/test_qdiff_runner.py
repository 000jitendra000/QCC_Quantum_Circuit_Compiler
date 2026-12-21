"""Targeted Phase 134 tests for differential fuzzer and ddmin shrinker (V4-S09.P134)."""

from __future__ import annotations

import json
import math
import pathlib
import random
import tempfile
import unittest

from tests.fuzz import qdiff_runner as qd


class TestQdiffRunner(unittest.TestCase):
    def test_generator_determinism_and_gate_coverage(self) -> None:
        q1 = qd.generate_random_qasm(random.Random(42), 4, 40)
        q2 = qd.generate_random_qasm(random.Random(42), 4, 40)
        self.assertEqual(q1, q2)
        self.assertTrue(q1.startswith("OPENQASM 3.0;\n"))
        header, stmts = qd.split_qasm_header_and_stmts(q1)
        self.assertEqual(len(stmts), 40)
        self.assertIn("qubit[4] q;", header)

    def test_live_differential_64_checks_o0_to_o3_vs_qiskit(self) -> None:
        # 16 deterministic circuits x 4 opt levels (O0, O1, O2, O3) = 64 differential checks,
        # covering linear, ring, all_to_all, arbitrary rotations, and ADR-0001 spare ancillas.
        summary = qd.run_campaign(seed=134, cases=16, opt_levels=(0, 1, 2, 3))
        print(
            f"\n[P134 QDiff] cases={summary['cases']} checks={summary['total_checks']} "
            f"mismatches={summary['mismatches']} worst_err={summary['worst_amp_error']:.3e} "
            f"worst_anc={summary['worst_ancilla_leak']:.3e} elapsed={summary['elapsed_s']}s"
        )
        self.assertEqual(summary["total_checks"], 64)
        self.assertEqual(summary["mismatches"], 0, summary["failure_records"])
        self.assertLess(summary["worst_amp_error"], 1e-10)
        self.assertLess(summary["worst_ancilla_leak"], 1e-10)

        # Deterministic replay produces identical metrics (excluding wall-clock elapsed_s).
        summary2 = qd.run_campaign(seed=134, cases=16, opt_levels=(0, 1, 2, 3))
        for k in ("seed", "cases", "total_checks", "mismatches", "worst_amp_error", "worst_ancilla_leak"):
            self.assertEqual(summary[k], summary2[k])

    def test_four_adversarial_fault_injections_caught(self) -> None:
        ref = "OPENQASM 3.0;\ninclude \"stdgates.inc\";\nqubit[2] q;\nh q[0];\ncx q[0], q[1];\n"
        good_ops = [("h", [0], []), ("cx", [0, 1], [])]

        # Baseline passes cleanly.
        ok = qd.compare_physical_against_reference(ref, good_ops, 2, 3, [0, 1], [0, 1], 0.0)
        self.assertTrue(ok.passed)

        # Fault 1: Flipped/wrong gate (missing CX -> separable state instead of Bell).
        f1 = qd.compare_physical_against_reference(ref, [("h", [0], [])], 2, 3, [0, 1], [0, 1], 0.0)
        self.assertFalse(f1.passed)

        # Fault 2: Wrong final layout permutation (swapped logical qubits).
        f2 = qd.compare_physical_against_reference(
            "OPENQASM 3.0;\ninclude \"stdgates.inc\";\nqubit[2] q;\nx q[0];\n",
            [("x", [0], [])],
            2,
            2,
            [0, 1],
            [1, 0],
            0.0,
        )
        self.assertFalse(f2.passed)

        # Fault 3: Residual ADR-0001 ancilla population on spare qubit q2.
        f3 = qd.compare_physical_against_reference(
            ref,
            [("h", [0], []), ("cx", [0, 1], []), ("rx", [2], [0.2])],
            2,
            3,
            [0, 1],
            [0, 1],
            0.0,
        )
        self.assertFalse(f3.passed)
        self.assertGreater(f3.ancilla_leak, 1e-3)

        # Fault 4: Corrupted relative phase (Z instead of I after H).
        f4 = qd.compare_physical_against_reference(
            "OPENQASM 3.0;\ninclude \"stdgates.inc\";\nqubit[2] q;\nh q[0];\n",
            [("h", [0], []), ("z", [0], [])],
            2,
            2,
            [0, 1],
            [0, 1],
            0.0,
        )
        self.assertFalse(f4.passed)

        # Bonus check: global phase difference is strictly allowed (single common phase).
        gp_ok = qd.compare_physical_against_reference(
            ref, good_ops, 2, 3, [0, 1], [0, 1], math.pi * 0.37
        )
        self.assertTrue(gp_ok.passed)
        print("[P134 Faults] Detected 4/4 differential faults (+ common global phase PASS)")

    def test_ddmin_shrinker_and_artifact_writer(self) -> None:
        # 20-gate circuit containing one synthetic trigger gate ("rz(1.2345678900) q[1];").
        rng = random.Random(999)
        orig = qd.generate_random_qasm(rng, 3, 19, include_rotations=False)
        lines = orig.splitlines()
        insert_at = len(lines) // 2
        lines.insert(insert_at, "rz(1.2345678900) q[1];")
        full_qasm = "\n".join(lines) + "\n"

        def fails_pred(candidate: str) -> bool:
            return "rz(1.2345678900) q[1];" in candidate

        shrunk, checks = qd.shrink_qasm(full_qasm, fails_pred)
        shrunk_hdr, shrunk_stmts = qd.split_qasm_header_and_stmts(shrunk)
        self.assertIn("OPENQASM 3.0;", shrunk_hdr)
        self.assertEqual(shrunk_stmts, ["rz(1.2345678900) q[1];"])
        self.assertTrue(fails_pred(shrunk))

        # Determinism of shrinking.
        shrunk2, checks2 = qd.shrink_qasm(full_qasm, fails_pred)
        self.assertEqual(shrunk, shrunk2)
        self.assertEqual(checks, checks2)

        # Artifact writer produces minimal .qasm + replay metadata JSON.
        with tempfile.TemporaryDirectory() as tmp:
            rec = qd.MismatchRecord(
                seed=999,
                case_index=0,
                target="linear",
                num_physical_qubits=3,
                opt_level=2,
                reason="synthetic ddmin test",
                max_amp_error=0.5,
                ancilla_leak=0.0,
                original_qasm=full_qasm,
                shrunk_qasm=shrunk,
                shrink_checks=checks,
                replay_command=".venv/bin/python3 tests/fuzz/qdiff_runner.py --seed 999 --cases 1 --opt-levels 2",
            )
            q_path, m_path = qd.write_regression_artifact(pathlib.Path(tmp), rec)
            self.assertEqual(q_path.read_text(encoding="utf-8"), shrunk)
            meta = json.loads(m_path.read_text(encoding="utf-8"))
            self.assertEqual(meta["seed"], 999)
            self.assertEqual(meta["shrunk_qasm"], shrunk)

        print(f"[P134 ddmin] Shrunk 20 gates -> {len(shrunk_stmts)} gate in {checks} checks")


if __name__ == "__main__":
    unittest.main()
