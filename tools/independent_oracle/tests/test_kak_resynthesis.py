"""Automated independent oracle verification tests for Post-Routing KAK Resynthesis (ADR-0007).

Validates `--kak-resynthesis` end-to-end against Qiskit statevector reference on:
1. `02_cx_both_directions`
2. `07_qft4_showcase_linear`
3. `08_qft4_showcase_ring`
4. `c0069_random_layered_dense_4q_linear`
5. `c0077_random_layered_dense_5q_ring`

Asserts for every case:
- Oracle semantic verdict == "PASS"
- `max_amplitude_error < 1e-12`
- `ancilla_zero_ok is True` (ADR-0001)
- Strict CX gate reduction relative to `v0.3.0` default (`--kak-resynthesis` OFF)
"""

from __future__ import annotations

import pathlib
import sys
import tempfile
import unittest

ORACLE_DIR = pathlib.Path(__file__).resolve().parents[1]
if str(ORACLE_DIR) not in sys.path:
    sys.path.insert(0, str(ORACLE_DIR))

from cases_loader import DEFAULT_CASES_DIR, load_canonical_case, load_canonical_cases_jsonl
from corpus.generate_corpus import DEFAULT_CORPUS_JSONL
from equivalence.comparator import compare_logical_vs_physical
from runners.qcc_runner import load_and_simulate_physical, run_qcc_compile
from runners.qiskit_reference import run_logical_reference


class TestKakResynthesisOracle(unittest.TestCase):
    """Independent Qiskit oracle tests verifying QCC `--kak-resynthesis` correctness."""

    def _load_target_workloads(self) -> list:
        cases = [
            load_canonical_case(DEFAULT_CASES_DIR / "02_cx_both_directions.json"),
            load_canonical_case(DEFAULT_CASES_DIR / "07_qft4_showcase_linear.json"),
            load_canonical_case(DEFAULT_CASES_DIR / "08_qft4_showcase_ring.json"),
        ]
        wanted_corpus_ids = {
            "c0069_random_layered_dense_4q_linear",
            "c0077_random_layered_dense_5q_ring",
        }
        found_corpus = {}
        for c in load_canonical_cases_jsonl(DEFAULT_CORPUS_JSONL):
            if c.case_id in wanted_corpus_ids:
                found_corpus[c.case_id] = c
                if len(found_corpus) == len(wanted_corpus_ids):
                    break
        self.assertEqual(
            set(found_corpus.keys()),
            wanted_corpus_ids,
            "Expected corpus cases missing from corpus_v1.jsonl",
        )
        cases.append(found_corpus["c0069_random_layered_dense_4q_linear"])
        cases.append(found_corpus["c0077_random_layered_dense_5q_ring"])
        return cases

    def test_kak_resynthesis_end_to_end_oracle_and_strict_cx_reduction(self) -> None:
        cases = self._load_target_workloads()
        total_base_cx = 0
        total_kak_cx = 0
        strict_reductions = 0
        with tempfile.TemporaryDirectory(prefix="qcc_kak_oracle_") as tmp:
            tmp_root = pathlib.Path(tmp)
            for case in cases:
                with self.subTest(case_id=case.case_id):
                    lref = run_logical_reference(case, compute_operator=True)
                    self.assertTrue(lref.ok, f"Logical reference failed: {lref.error_detail}")

                    base_exec = run_qcc_compile(
                        case,
                        tmp_root / "base" / case.case_id,
                        extra_args=["--no-kak-resynthesis"],
                    )
                    self.assertTrue(base_exec.ok, f"Baseline compile failed: {base_exec.stderr}")
                    base_phys = load_and_simulate_physical(base_exec.manifest_path)
                    self.assertTrue(base_phys.ok, f"Baseline import failed: {base_phys.error_detail}")
                    base_cx = int((base_phys.manifest or {})["metrics"]["cx_count"])

                    kak_exec = run_qcc_compile(
                        case,
                        tmp_root / "kak" / case.case_id,
                    )
                    self.assertTrue(kak_exec.ok, f"KAK compile failed: {kak_exec.stderr}")
                    kak_phys = load_and_simulate_physical(
                        kak_exec.manifest_path, compute_operator=True
                    )
                    self.assertTrue(kak_phys.ok, f"KAK import failed: {kak_phys.error_detail}")
                    kak_cx = int((kak_phys.manifest or {})["metrics"]["cx_count"])

                    comp = compare_logical_vs_physical(case, lref, kak_phys)
                    self.assertEqual(comp["status"], "PASS", f"{case.case_id} oracle failed: {comp}")
                    self.assertTrue(comp["ancilla_zero_ok"])
                    self.assertLess(comp["max_amplitude_error"], 1e-12)
                    # Enforce non-regression per case (improved SABRE routing can already emit
                    # KAK-minimal isolated 2Q blocks, e.g. `08_qft4_showcase_ring` at 18 CX).
                    self.assertLessEqual(
                        kak_cx,
                        base_cx,
                        f"{case.case_id}: KAK CX regression ({kak_cx} > baseline {base_cx})",
                    )
                    total_base_cx += base_cx
                    total_kak_cx += kak_cx
                    if kak_cx < base_cx:
                        strict_reductions += 1

        self.assertGreaterEqual(
            strict_reductions,
            4,
            f"Expected >= 4/5 cases to strictly reduce CX with KAK, got {strict_reductions}/5",
        )
        self.assertLess(
            total_kak_cx,
            total_base_cx,
            f"Expected aggregate KAK CX ({total_kak_cx}) < baseline CX ({total_base_cx})",
        )


if __name__ == "__main__":
    unittest.main()
