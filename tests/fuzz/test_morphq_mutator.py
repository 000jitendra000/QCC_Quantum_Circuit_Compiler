"""Targeted Phase 135 tests for MorphQ 10-relation metamorphic mutator (V4-S09.P135)."""

from __future__ import annotations

import math
import random
import unittest

from tests.fuzz import morphq_mutator as mq
from tests.fuzz import qdiff_runner as qd


class TestMorphqMutator(unittest.TestCase):
    def test_all_ten_relations_individually_and_determinism(self) -> None:
        self.assertEqual(len(mq.RELATIONS), 10)
        for rel in mq.RELATIONS:
            passed, err, reason = mq.run_single_small_check(
                rel.relation_id, random.Random(100 + hash(rel.relation_id) % 1000 & 0xFFFF), 2, "linear"
            )
            self.assertTrue(passed, f"{rel.relation_id} ({rel.name}) failed: {reason} (err={err})")
            self.assertLess(err, 1e-10)

        # Deterministic mutation replay on same seed.
        base = qd.generate_random_qasm(random.Random(77), 4, 12)
        for rel in mq.RELATIONS:
            m1, meta1 = mq.apply_relation(rel.relation_id, base, random.Random(777))
            m2, meta2 = mq.apply_relation(rel.relation_id, base, random.Random(777))
            self.assertEqual(m1, m2)
            self.assertEqual(meta1, meta2)

    def test_200_iteration_smoke_gate_with_large_n_heavy_hex_27(self) -> None:
        summary = mq.run_metamorphic_campaign(seed=135, iterations=200, large_iterations=20)
        print(
            f"\n[P135 MorphQ] passed={summary['passed']}/{summary['iterations']} "
            f"large(>16q)={summary['large_passed']}/{summary['large_iterations']} "
            f"worst_small_err={summary['worst_small_err']:.3e} elapsed={summary['elapsed_s']}s "
            f"per_rel={summary['per_relation_pass']}"
        )
        self.assertEqual(summary["failed"], 0, summary["failures"])
        self.assertEqual(summary["passed"], 200)
        self.assertEqual(summary["large_passed"], 20)
        self.assertLess(summary["elapsed_s"], 30.0)
        self.assertLess(summary["worst_small_err"], 1e-10)

        # Same seed replay produces identical counts and error metrics.
        s_small = mq.run_metamorphic_campaign(seed=135, iterations=20, large_iterations=0)
        s_small2 = mq.run_metamorphic_campaign(seed=135, iterations=20, large_iterations=0)
        self.assertEqual(s_small["per_relation_pass"], s_small2["per_relation_pass"])
        self.assertEqual(s_small["worst_small_err"], s_small2["worst_small_err"])

    def test_four_adversarial_fault_injections_caught(self) -> None:
        # Fault 1: Broken MR4 phase periodicity (rz(theta + pi) instead of rz(theta + 2*pi)).
        base = "OPENQASM 3.0;\ninclude \"stdgates.inc\";\nqubit[2] q;\nh q[0];\nrz(0.3000000000) q[0];\n"
        bad_mr4 = "OPENQASM 3.0;\ninclude \"stdgates.inc\";\nqubit[2] q;\nh q[0];\nrz(3.4415926536) q[0];\n"
        f1 = qd.compare_physical_against_reference(
            base, [("h", [0], []), ("rz", [0], [0.3 + math.pi])], 2, 2, [0, 1], [0, 1], 0.0
        )
        self.assertFalse(f1.passed)
        _ = bad_mr4

        # Fault 2: Broken MR1 qubit-relabeling inverse map.
        perm_qasm = "OPENQASM 3.0;\ninclude \"stdgates.inc\";\nqubit[2] q;\nx q[1];\n"
        f2 = qd.compare_physical_against_reference(
            "OPENQASM 3.0;\ninclude \"stdgates.inc\";\nqubit[2] q;\nx q[0];\n",
            [("x", [1], [])],
            2,
            2,
            [0, 1],  # Wrong: forgot to invert perm=[1, 0]!
            [0, 1],
            0.0,
        )
        self.assertFalse(f2.passed)
        _ = perm_qasm

        # Fault 3: Corrupted >16q (20q) Clifford circuit caught by polynomial-time StabilizerState!
        rng = random.Random(2026)
        cliff20 = mq.generate_clifford_qasm(rng, 20, 24)
        _, stmts = mq.parse_qasm_circuit(cliff20)
        good_ops = [(s.name, list(s.qubits), []) for s in stmts]
        ok20, _ = mq.verify_clifford_physical_stabilizer(
            cliff20, good_ops, 20, 27, list(range(20)), list(range(20))
        )
        self.assertTrue(ok20)
        corrupted_ops = good_ops + [("x", [13], [])]
        bad20, reason20 = mq.verify_clifford_physical_stabilizer(
            cliff20, corrupted_ops, 20, 27, list(range(20)), list(range(20))
        )
        self.assertFalse(bad20)
        self.assertIn("mismatch", reason20)

        # Also check ADR-0001 spare qubit leak on 20q -> 27q caught in O(n^2)!
        leak20, leak_reason = mq.verify_clifford_physical_stabilizer(
            cliff20, good_ops + [("x", [25], [])], 20, 27, list(range(20)), list(range(20))
        )
        self.assertFalse(leak20)
        self.assertIn("ADR-0001", leak_reason)

        # Fault 4: Broken / non-legal compiled metadata rejected fail-closed.
        class _FakeBadCompiled:
            is_legal = False
            num_logical_qubits = 2
            num_physical_qubits = 2
            initial_layout = [0, 1]
            final_layout = [0, 1]

        ok_meta, _ = mq._validate_compiled_metadata(_FakeBadCompiled(), 2)
        self.assertFalse(ok_meta)

        print("[P135 Faults] Detected 4/4 metamorphic faults (incl. 20q->27q StabilizerState + ADR-0001 leak)")


if __name__ == "__main__":
    unittest.main()
