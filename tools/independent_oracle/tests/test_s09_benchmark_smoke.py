"""Fast schema, determinism, legality & W/T/L sanity test for Phase 138 `s09_suite.py`."""

from __future__ import annotations

import json
import pathlib
import subprocess
import sys
import tempfile
import unittest

REPO_ROOT = pathlib.Path(__file__).resolve().parents[3]
BENCH_SCRIPT = REPO_ROOT / "tools" / "independent_oracle" / "benchmarks" / "s09_suite.py"
if str(BENCH_SCRIPT.parent) not in sys.path:
    sys.path.insert(0, str(BENCH_SCRIPT.parent))

import s09_suite  # noqa: E402


class TestS09BenchmarkSmoke(unittest.TestCase):
    def test_smoke_cli_schema_legality_and_statevector(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            out_path = pathlib.Path(tmp) / "smoke.json"
            proc = subprocess.run(
                [sys.executable, str(BENCH_SCRIPT), "--smoke", "--seed", "138", "--out", str(out_path)],
                cwd=REPO_ROOT,
                capture_output=True,
                text=True,
                timeout=30,
                check=False,
            )
            self.assertEqual(proc.returncode, 0, f"stderr:\n{proc.stderr}\nstdout:\n{proc.stdout}")
            data = json.loads(out_path.read_text(encoding="utf-8"))

            self.assertEqual(data["phase"], "V4-S09.P138")
            self.assertEqual(data["external_packages_available"], {"benchpress": False, "mqt_bench": False})
            self.assertIn("benchpress", data["disclosure"].lower())
            self.assertIn("mqt.bench", data["disclosure"].lower())
            self.assertEqual(data["max_statevector_qubits"], 10)
            self.assertTrue(data["summary"]["all_legal"])
            self.assertTrue(data["summary"]["all_sv_passed"])
            self.assertLess(data["summary"]["worst_sv_err"], 1e-10)
            self.assertLess(data["summary"]["worst_ancilla_leak"], 1e-10)
            self.assertGreater(data["environment"]["peak_hwm_mb"], 0.0)
            self.assertEqual(len(data["records"]), 3)

            for rec in data["records"]:
                self.assertEqual(rec["qcc"]["basis_gates"] if "basis_gates" in rec["qcc"] else rec["basis_gates"], rec["basis_gates"])
                self.assertEqual(rec["qcc"]["sv_status"], "PASS")
                self.assertEqual(rec["qiskit"]["sv_status"], "PASS")
                self.assertTrue(rec["qcc"]["legal"])
                self.assertTrue(rec["qiskit"]["legal"])
                self.assertEqual(rec["qcc"]["trials"], rec["qiskit"]["trials"])

    def test_wtl_aggregation_math(self) -> None:
        fake = [
            {"qcc": {"two_q_count": 4}, "qiskit": {"two_q_count": 6}},
            {"qcc": {"two_q_count": 5}, "qiskit": {"two_q_count": 5}},
            {"qcc": {"two_q_count": 9}, "qiskit": {"two_q_count": 7}},
            {"qcc": {"two_q_count": 1}, "qiskit": {"two_q_count": 2}},
        ]
        self.assertEqual(
            s09_suite.compute_wtl(fake, "two_q_count"),
            {"wins": 2, "ties": 1, "losses": 1},
        )

    def test_suite_generators_cover_all_levels_and_families_deterministically(self) -> None:
        small_a = s09_suite.build_small_suite(138)
        small_b = s09_suite.build_small_suite(138)
        self.assertEqual(
            [w.qasm_source for w in small_a],
            [w.qasm_source for w in small_b],
        )
        self.assertEqual({w.level for w in small_a}, set(s09_suite.ABSTRACTION_LEVELS))
        self.assertEqual({w.family for w in small_a}, set(s09_suite.BENCH_FAMILIES))
        for w in small_a:
            self.assertLessEqual(w.num_physical, s09_suite.MAX_STATEVECTOR_QUBITS)

        large = s09_suite.build_large_suite(138)
        presets = {w.target_preset for w in large}
        self.assertEqual(
            presets,
            {
                "heavy_hex_27",
                "heavy_hex_65",
                "heavy_hex_127",
                "heavy_hex_133_fractional",
                "heavy_hex_156_fractional",
            },
        )
        # Exact edge-count parity with QCC Rust topology builders
        for preset, (exp_n, exp_e) in {
            "heavy_hex_27": (27, 28),
            "heavy_hex_65": (65, 72),
            "heavy_hex_127": (127, 144),
            "heavy_hex_133_fractional": (133, 150),
            "heavy_hex_156_fractional": (156, 176),
        }.items():
            n, edges, _, _ = s09_suite._undirected_edges_for_preset(preset)
            self.assertEqual((n, len(edges)), (exp_n, exp_e), preset)


if __name__ == "__main__":
    unittest.main()
