"""Targeted Phase 136 tests for dynamic CFG + MCMR + QIR 2.0 fuzzer (V4-S09.P136)."""

from __future__ import annotations

import unittest

from tests.fuzz import dynamic_fuzzer as df
from tools.independent_oracle import qir_verify


class TestDynamicFuzzer(unittest.TestCase):
    def test_dynamic_cfg_mcmr_qir_campaign_40_cases(self) -> None:
        summary = df.run_dynamic_fuzz_campaign(seed=136, cases=40, shots=512, min_fidelity=0.88)
        print(
            f"\n[P136 DynamicFuzz] passed={summary['passed']}/{summary['cases']} "
            f"min_1_minus_tvd={summary['min_1_minus_tvd']:.4f} "
            f"per_kind={summary['per_kind_pass']} elapsed={summary['elapsed_s']}s"
        )
        self.assertEqual(summary["failed"], 0, summary["failures"])
        self.assertEqual(summary["passed"], 40)
        self.assertGreaterEqual(summary["min_1_minus_tvd"], 0.88)

    def test_three_adversarial_dynamic_fault_injections_caught(self) -> None:
        # Fault 1: Flipped branch condition (x instead of id in then branch).
        q_good = (
            "OPENQASM 3.0;\ninclude \"stdgates.inc\";\nqubit[2] q;\nbit[2] c;\n"
            "x q[0];\nc[0] = measure q[0];\nif (c[0] == true) { x q[1]; }\nc[1] = measure q[1];\n"
        )
        ll_good = df.emit_qir_adaptive_via_cli(q_good)
        mod_good = qir_verify.parse_and_validate_qir(ll_good, expected_profile="adaptive")
        cnt_good, _ = qir_verify.simulate_qir_shots(mod_good, shots=256, seed=1)

        # Mutate QIR to drop the branch X gate -> fidelity drops to 0.0!
        ll_dropped_x = ll_good.replace(
            "call void @__quantum__qis__x__body(ptr inttoptr (i64 1 to ptr))",
            "; FAULT_DROPPED_X",
        )
        mod_bad = qir_verify.parse_and_validate_qir(ll_dropped_x, expected_profile="adaptive")
        cnt_bad, _ = qir_verify.simulate_qir_shots(mod_bad, shots=256, seed=1)
        self.assertLess(df.tvd_similarity(cnt_good, cnt_bad), 0.1)

        # Fault 2: Dropped reset in while loop breaks termination / output fidelity.
        q_no_reset = (
            "OPENQASM 3.0;\ninclude \"stdgates.inc\";\nqubit[2] q;\nbit[2] c;\n"
            "x q[0];\nc[0] = measure q[0];\n"
            "while (c[0] == true) { x q[1]; c[0] = measure q[0]; }\n"
            "c[1] = measure q[1];\n"
        )
        q_with_reset = (
            "OPENQASM 3.0;\ninclude \"stdgates.inc\";\nqubit[2] q;\nbit[2] c;\n"
            "x q[0];\nc[0] = measure q[0];\n"
            "while (c[0] == true) { reset q[0]; x q[1]; c[0] = measure q[0]; }\n"
            "c[1] = measure q[1];\n"
        )
        ll_no_reset = df.emit_qir_adaptive_via_cli(q_no_reset)
        ll_with_reset = df.emit_qir_adaptive_via_cli(q_with_reset)
        c_wr, _ = qir_verify.simulate_qir_shots(
            qir_verify.parse_and_validate_qir(ll_with_reset, expected_profile="adaptive"),
            shots=128,
            seed=2,
            max_steps=64,
        )
        dropped_reset_caught = False
        try:
            c_nr, _ = qir_verify.simulate_qir_shots(
                qir_verify.parse_and_validate_qir(ll_no_reset, expected_profile="adaptive"),
                shots=128,
                seed=2,
                max_steps=64,
            )
            dropped_reset_caught = df.tvd_similarity(c_nr, c_wr) < 0.1
        except qir_verify.QirExecutionError:
            # Dropped reset causes non-terminating while loop, caught cleanly by step guard.
            dropped_reset_caught = True
        self.assertTrue(dropped_reset_caught)

        # Fault 3: Legacy typed pointer (`%Qubit*`) in QIR 2.0 `.ll` rejected fail-closed.
        ll_legacy = ll_good.replace("ptr inttoptr", "%Qubit* inttoptr")
        with self.assertRaises(Exception):
            qir_verify.parse_and_validate_qir(ll_legacy, expected_profile="adaptive")

        print("[P136 Dynamic Faults] Detected 3/3 (branch flip, dropped reset, legacy typed ptr)")


if __name__ == "__main__":
    unittest.main()
