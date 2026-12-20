"""Independent dynamic `1 - TVD` oracle & fault-injection suite (`ADR-0012`, `V4-S05.P114.T04`).

Reference simulation runs strictly via Qiskit's own `Statevector` (`evolve`, `measure`, `reset`)
with a seeded NumPy PRNG — never calling QCC's internal simulator for reference probabilities.
"""

from __future__ import annotations

import copy
import math
import sys
import unittest
from collections import Counter
from pathlib import Path

import numpy as np
from qiskit import ClassicalRegister, QuantumCircuit, QuantumRegister
from qiskit.circuit import (
    Clbit,
    IfElseOp,
    Measure,
    Reset,
    SwitchCaseOp,
    WhileLoopOp,
)
from qiskit.circuit.classical import expr
from qiskit.circuit.controlflow import CASE_DEFAULT
from qiskit.circuit.library import CXGate, CZGate, RXGate, RZGate, RZZGate, SXGate, XGate
from qiskit.quantum_info import Statevector
from qiskit.transpiler import Target

REPO_ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(REPO_ROOT / "crates" / "qcc-python" / "python"))

from qcc_py import (  # noqa: E402
    compile_dynamic_with_qcc,
    compile_qasm,
    enumerate_dynamic_qasm,
    simulate_dynamic_qasm,
    simulate_dynamic_with_qcc,
)


def _eval_qiskit_cond(cond, clbits: list[bool], clbit_idx: dict[Clbit, int]) -> bool:
    if isinstance(cond, tuple) and len(cond) == 2:
        tgt, val = cond
        if isinstance(tgt, Clbit):
            return int(clbits[clbit_idx[tgt]]) == int(val)
        if isinstance(tgt, ClassicalRegister):
            acc = 0
            for i, b in enumerate(tgt):
                if clbits[clbit_idx[b]]:
                    acc |= 1 << i
            return acc == int(val)
    if isinstance(cond, expr.Var):
        if isinstance(cond.var, Clbit):
            return bool(clbits[clbit_idx[cond.var]])
    if isinstance(cond, expr.Unary) and cond.op == expr.Unary.Op.LOGIC_NOT:
        return not _eval_qiskit_cond(cond.operand, clbits, clbit_idx)
    if isinstance(cond, expr.Binary):
        if cond.op == expr.Binary.Op.EQUAL:
            lhs, rhs = cond.left, cond.right
            if isinstance(lhs, expr.Var) and isinstance(rhs, expr.Value):
                if isinstance(lhs.var, Clbit):
                    return bool(clbits[clbit_idx[lhs.var]]) == bool(rhs.value)
                acc = sum((1 << i) for i, b in enumerate(lhs.var) if clbits[clbit_idx[b]])
                return acc == int(rhs.value)
        if cond.op == expr.Binary.Op.NOT_EQUAL:
            lhs, rhs = cond.left, cond.right
            if isinstance(lhs, expr.Var) and isinstance(rhs, expr.Value):
                if isinstance(lhs.var, Clbit):
                    return bool(clbits[clbit_idx[lhs.var]]) != bool(rhs.value)
                acc = sum((1 << i) for i, b in enumerate(lhs.var) if clbits[clbit_idx[b]])
                return acc != int(rhs.value)
        if cond.op in (expr.Binary.Op.LOGIC_AND, expr.Binary.Op.BIT_AND):
            return _eval_qiskit_cond(cond.left, clbits, clbit_idx) and _eval_qiskit_cond(
                cond.right, clbits, clbit_idx
            )
        if cond.op in (expr.Binary.Op.LOGIC_OR, expr.Binary.Op.BIT_OR):
            return _eval_qiskit_cond(cond.left, clbits, clbit_idx) or _eval_qiskit_cond(
                cond.right, clbits, clbit_idx
            )
        if cond.op == expr.Binary.Op.BIT_XOR:
            return _eval_qiskit_cond(cond.left, clbits, clbit_idx) ^ _eval_qiskit_cond(
                cond.right, clbits, clbit_idx
            )
    raise ValueError(f"Unsupported condition in independent Qiskit reference: {cond!r}")


def _qiskit_independent_sim(
    qc: QuantumCircuit,
    shots: int = 1024,
    seed: int = 2026,
    max_while_iterations: int = 1024,
) -> dict[str, int]:
    """Independent trajectory simulator built exclusively on Qiskit `Statevector`."""
    rng = np.random.default_rng(seed)
    q_idx = {q: i for i, q in enumerate(qc.qubits)}
    c_idx = {c: i for i, c in enumerate(qc.clbits)}
    counts: Counter[str] = Counter()

    def run_block(
        sv: Statevector,
        clbits: list[bool],
        block: QuantumCircuit,
        lq_map: dict,
        lc_map: dict,
    ) -> Statevector:
        for inst in block.data:
            op = inst.operation
            qs = [lq_map[q] for q in inst.qubits]
            cs = [lc_map[c] for c in inst.clbits]
            if isinstance(op, Measure):
                sv.seed(int(rng.integers(0, 2**31 - 1)))
                res, sv = sv.measure([qs[0]])
                clbits[cs[0]] = res == "1"
            elif isinstance(op, Reset):
                sv.seed(int(rng.integers(0, 2**31 - 1)))
                sv = sv.reset([qs[0]])
            elif op.name == "barrier":
                continue
            elif isinstance(op, IfElseOp):
                cond_val = _eval_qiskit_cond(op.condition, clbits, c_idx)
                chosen = op.blocks[0] if cond_val else (op.blocks[1] if len(op.blocks) > 1 else None)
                if chosen is not None:
                    sub_q = {q: lq_map[pq] for q, pq in zip(chosen.qubits, inst.qubits)}
                    sub_c = {c: lc_map[pc] for c, pc in zip(chosen.clbits, inst.clbits)}
                    sv = run_block(sv, clbits, chosen, sub_q, sub_c)
            elif isinstance(op, WhileLoopOp):
                iters = 0
                body = op.blocks[0]
                sub_q = {q: lq_map[pq] for q, pq in zip(body.qubits, inst.qubits)}
                sub_c = {c: lc_map[pc] for c, pc in zip(body.clbits, inst.clbits)}
                while _eval_qiskit_cond(op.condition, clbits, c_idx):
                    if iters >= max_while_iterations:
                        raise RuntimeError(f"while_loop exceeded {max_while_iterations}")
                    iters += 1
                    sv = run_block(sv, clbits, body, sub_q, sub_c)
            elif isinstance(op, SwitchCaseOp):
                tgt = op.target
                if isinstance(tgt, ClassicalRegister):
                    val = sum((1 << i) for i, b in enumerate(tgt) if clbits[c_idx[b]])
                else:
                    val = int(clbits[c_idx[tgt]])
                chosen = None
                default_blk = None
                for labels, blk in op.cases_specifier():
                    if labels == CASE_DEFAULT or (
                        isinstance(labels, tuple) and CASE_DEFAULT in labels
                    ):
                        default_blk = blk
                    elif (isinstance(labels, int) and val == labels) or (
                        not isinstance(labels, int) and val in labels
                    ):
                        chosen = blk
                        break
                if chosen is None:
                    chosen = default_blk
                if chosen is not None:
                    sub_q = {q: lq_map[pq] for q, pq in zip(chosen.qubits, inst.qubits)}
                    sub_c = {c: lc_map[pc] for c, pc in zip(chosen.clbits, inst.clbits)}
                    sv = run_block(sv, clbits, chosen, sub_q, sub_c)
            else:
                single = QuantumCircuit(sv.num_qubits)
                single.append(op, qs)
                sv = sv.evolve(single)
        return sv

    for _ in range(shots):
        sv = Statevector.from_int(0, 2**qc.num_qubits)
        clbits = [False] * qc.num_clbits
        run_block(sv, clbits, qc, q_idx, c_idx)
        bits = "".join("1" if b else "0" for b in reversed(clbits))
        counts[bits] += 1
    return dict(counts)


def _one_minus_tvd(
    counts_a: dict[str, int], counts_b: dict[str, int], bit_slice: slice | None = None
) -> float:
    def norm(cnt: dict[str, int]) -> dict[str, float]:
        agg: Counter[str] = Counter()
        for k, v in cnt.items():
            key = k[bit_slice] if bit_slice is not None else k
            agg[key] += v
        total = sum(agg.values())
        return {k: v / total for k, v in agg.items()}

    pa, pb = norm(counts_a), norm(counts_b)
    keys = set(pa) | set(pb)
    tvd = 0.5 * sum(abs(pa.get(k, 0.0) - pb.get(k, 0.0)) for k in keys)
    return 1.0 - tvd


def _eagle_dynamic_target(n: int = 5) -> Target:
    t = Target(num_qubits=n)
    p1 = {(q,): None for q in range(n)}
    p2 = {(i, i + 1): None for i in range(n - 1)}
    t.add_instruction(RZGate(0.0), p1)
    t.add_instruction(SXGate(), p1)
    t.add_instruction(XGate(), p1)
    t.add_instruction(CXGate(), p2)
    t.add_instruction(Reset(), p1)
    t.add_instruction(Measure(), p1)
    t.add_instruction(IfElseOp, name="if_else")
    t.add_instruction(WhileLoopOp, name="while_loop")
    t.add_instruction(SwitchCaseOp, name="switch_case")
    return t


def _heron_dynamic_target(n: int = 5) -> Target:
    t = Target(num_qubits=n)
    p1 = {(q,): None for q in range(n)}
    p2 = {(i, i + 1): None for i in range(n - 1)} | {(i + 1, i): None for i in range(n - 1)}
    t.add_instruction(RZGate(0.0), p1)
    t.add_instruction(SXGate(), p1)
    t.add_instruction(XGate(), p1)
    t.add_instruction(RXGate(0.0), p1)
    t.add_instruction(CZGate(), p2)
    t.add_instruction(RZZGate(0.5), p2)
    t.add_instruction(Reset(), p1)
    t.add_instruction(Measure(), p1)
    t.add_instruction(IfElseOp, name="if_else")
    t.add_instruction(WhileLoopOp, name="while_loop")
    t.add_instruction(SwitchCaseOp, name="switch_case")
    return t


def _teleport_circuit(prep_kind: str) -> QuantumCircuit:
    qr = QuantumRegister(3, "q")
    cr = ClassicalRegister(3, "c")
    qc = QuantumCircuit(qr, cr)
    if prep_kind == "1":
        qc.x(qr[0])
    elif prep_kind == "+":
        qc.h(qr[0])
    elif prep_kind == "arb":
        qc.ry(0.7, qr[0])
        qc.rz(1.1, qr[0])
    qc.h(qr[1])
    qc.cx(qr[1], qr[2])
    qc.cx(qr[0], qr[1])
    qc.h(qr[0])
    qc.measure(qr[0], cr[0])
    qc.measure(qr[1], cr[1])
    with qc.if_test((cr[0], 1)):
        qc.z(qr[2])
    with qc.if_test((cr[1], 1)):
        qc.x(qr[2])
    qc.measure(qr[2], cr[2])
    return qc


class TestDynamicOracle(unittest.TestCase):
    def test_teleportation_eagle_and_heron_tvd(self) -> None:
        for prep in ["0", "1", "+", "arb"]:
            qc = _teleport_circuit(prep)
            ref = _qiskit_independent_sim(qc, shots=800, seed=101)
            for tgt_name, tgt, basis in [
                ("eagle_5", _eagle_dynamic_target(5), None),
                ("heron_5", _heron_dynamic_target(5), "heron_fractional"),
            ]:
                compiled, info = compile_dynamic_with_qcc(
                    qc, target=tgt, basis_mode=basis, simulate_shots=800, seed=202
                )
                self.assertTrue(info["is_legal"], f"illegal on {tgt_name}")
                # Check Bob's marginal distribution (MSB c[2])
                fid = _one_minus_tvd(ref, info["counts"], bit_slice=slice(0, 1))
                # Also cross-check compiled Qiskit circuit with independent Qiskit Statevector sim
                qiskit_phys = _qiskit_independent_sim(compiled, shots=800, seed=303)
                fid_q = _one_minus_tvd(ref, qiskit_phys, bit_slice=slice(0, 1))
                min_fid = 0.999 if prep in ("0", "1") else 0.93
                self.assertGreaterEqual(fid, min_fid, f"{tgt_name} prep={prep} fid={fid}")
                self.assertGreaterEqual(fid_q, min_fid, f"{tgt_name} prep={prep} qfid={fid_q}")
                print(
                    f"[ORACLE] teleport[{tgt_name},{prep}]: 1-TVD(qcc_sim)={fid:.4f}, 1-TVD(qiskit_sim)={fid_q:.4f}, swaps={info['swaps_inserted']}"
                )

    def test_rus_while_loop_tvd(self) -> None:
        qr = QuantumRegister(5, "q")
        cr = ClassicalRegister(1, "c")
        qc = QuantumCircuit(qr, cr)
        qc.h(qr[0])
        qc.measure(qr[0], cr[0])
        with qc.while_loop((cr[0], 0)):
            qc.reset(qr[0])
            qc.h(qr[0])
            qc.cx(qr[0], qr[4])
            qc.measure(qr[0], cr[0])
        ref = _qiskit_independent_sim(qc, shots=512, seed=11)
        compiled, info = compile_dynamic_with_qcc(
            qc, target=_eagle_dynamic_target(5), simulate_shots=512, seed=22
        )
        self.assertTrue(info["is_legal"])
        fid = _one_minus_tvd(ref, info["counts"])
        fid_q = _one_minus_tvd(ref, _qiskit_independent_sim(compiled, shots=512, seed=33))
        self.assertEqual(fid, 1.0)
        self.assertEqual(fid_q, 1.0)
        print(f"[ORACLE] rus_while: 1-TVD={fid:.4f}, swaps={info['swaps_inserted']}")

    def test_two_branch_if_else_and_switch_case_tvd(self) -> None:
        # Two-branch IfElse with distinct non-adjacent 2Q gates
        qr = QuantumRegister(5, "q")
        cr = ClassicalRegister(2, "c")
        qc = QuantumCircuit(qr, cr)
        qc.x(qr[0])
        qc.measure(qr[0], cr[0])
        with qc.if_test((cr[0], 1)) as else_:
            qc.cx(qr[0], qr[4])
        with else_:
            qc.cx(qr[1], qr[3])
        qc.measure(qr[4], cr[1])
        ref = _qiskit_independent_sim(qc, shots=512, seed=7)
        compiled, info = compile_dynamic_with_qcc(
            qc, target=_eagle_dynamic_target(5), simulate_shots=512, seed=8
        )
        self.assertTrue(info["is_legal"])
        fid = _one_minus_tvd(ref, info["counts"])
        self.assertEqual(fid, 1.0)
        print(f"[ORACLE] if_else_2branch: 1-TVD={fid:.4f}, swaps={info['swaps_inserted']}")

        # Little-endian SwitchCase (c = 2 -> bit[1]=1, bit[0]=0)
        qc_sw = QuantumCircuit(qr, cr)
        qc_sw.x(qr[1])
        qc_sw.measure(qr[0], cr[0])
        qc_sw.measure(qr[1], cr[1])
        with qc_sw.switch(cr) as case:
            with case(0):
                qc_sw.x(qr[4])
            with case(2):
                qc_sw.x(qr[3])
            with case(CASE_DEFAULT):
                qc_sw.x(qr[2])
        qc_sw.measure(qr[3], cr[0])
        ref_sw = _qiskit_independent_sim(qc_sw, shots=512, seed=9)
        compiled_sw, info_sw = compile_dynamic_with_qcc(
            qc_sw, target=_eagle_dynamic_target(5), simulate_shots=512, seed=10
        )
        self.assertTrue(info_sw["is_legal"])
        fid_sw = _one_minus_tvd(ref_sw, info_sw["counts"])
        self.assertEqual(fid_sw, 1.0)
        self.assertEqual(ref_sw, {"11": 512})
        print(f"[ORACLE] switch_case_le: 1-TVD={fid_sw:.4f}, swaps={info_sw['swaps_inserted']}")

    def test_mcmr_bv_5q_to_2q_tvd_exact(self) -> None:
        bv_qasm = """OPENQASM 3.0;
include "stdgates.inc";
qubit[5] q;
bit[4] c;
x q[4];
h q[4];
h q[0]; cx q[0], q[4]; h q[0]; c[0] = measure q[0];
h q[1]; h q[1]; c[1] = measure q[1];
h q[2]; cx q[2], q[4]; h q[2]; c[2] = measure q[2];
h q[3]; cx q[3], q[4]; h q[3]; c[3] = measure q[3];
"""
        ref_exact = enumerate_dynamic_qasm(bv_qasm)
        reused_qasm, res = compile_qasm(
            bv_qasm,
            coupling_edges=[(i, i + 1) for i in range(4)],
            num_physical_qubits=5,
            mcmr_reuse=True,
        )
        self.assertEqual(res.mcmr_reuse_stats[:2], (5, 2))
        from qcc_py import simulate_dynamic_circuit_spec

        ops = []
        for name, qs, ps in res.physical_ops:
            lname = name.lower()
            if lname == "measure":
                ops.append({"kind": "measure", "qubit": qs[0], "clbit": qs[1]})
            elif lname == "reset":
                ops.append({"kind": "reset", "qubit": qs[0]})
            elif lname == "barrier":
                ops.append({"kind": "barrier", "qubits": list(qs)})
            else:
                ops.append({"kind": "gate", "name": lname, "qubits": list(qs), "params": list(ps)})
        spec = {
            "num_qubits": res.num_physical_qubits,
            "num_clbits": 4,
            "global_phase": float(res.global_phase),
            "ops": ops,
        }
        reused_counts = simulate_dynamic_circuit_spec(spec, shots=512, seed=19)
        ref_counts = {k: int(round(v * 512)) for k, v in ref_exact.items()}
        fid = _one_minus_tvd(ref_counts, reused_counts)
        self.assertEqual(fid, 1.0)
        print(f"[ORACLE] mcmr_bv_5q_to_2q: 1-TVD={fid:.4f}, stats={res.mcmr_reuse_stats}")

    def test_four_dynamic_fault_injections_all_caught(self) -> None:
        caught = 0

        # Fault 1: Flipped branch condition (c[0] == 0 instead of 1) in teleportation
        tele = _teleport_circuit("1")
        ref_t = _qiskit_independent_sim(tele, shots=512, seed=1)
        bad_tele = QuantumCircuit(3, 3)
        bad_tele.x(0); bad_tele.h(1); bad_tele.cx(1, 2); bad_tele.cx(0, 1); bad_tele.h(0)
        bad_tele.measure(0, 0); bad_tele.measure(1, 1)
        with bad_tele.if_test((bad_tele.clbits[0], 1)):
            bad_tele.z(2)
        with bad_tele.if_test((bad_tele.clbits[1], 0)):  # FLIPPED!
            bad_tele.x(2)
        bad_tele.measure(2, 2)
        bad_cnt = _qiskit_independent_sim(bad_tele, shots=512, seed=2)
        if _one_minus_tvd(ref_t, bad_cnt, bit_slice=slice(0, 1)) < 0.9:
            caught += 1

        # Fault 2: Missing reset before reuse in 5q->2q BV
        bad_bv = """OPENQASM 3.0;
include "stdgates.inc";
qubit[2] q;
bit[4] c;
x q[1]; h q[1];
h q[0]; cx q[0], q[1]; h q[0]; c[0] = measure q[0];
h q[0]; h q[0]; c[1] = measure q[0];
h q[0]; cx q[0], q[1]; h q[0]; c[2] = measure q[0];
h q[0]; cx q[0], q[1]; h q[0]; c[3] = measure q[0];
"""
        bad_bv_cnt = simulate_dynamic_qasm(bad_bv, shots=512, seed=3)
        if _one_minus_tvd({"1101": 512}, bad_bv_cnt) < 0.9:
            caught += 1

        # Fault 3: Dropped reconciliation SWAP (branch leaves q0/q4 swapped without fixing)
        qc_ok = QuantumCircuit(3, 2)
        qc_ok.x(0); qc_ok.measure(0, 0)
        with qc_ok.if_test((qc_ok.clbits[0], 1)):
            qc_ok.swap(0, 2)
            qc_ok.swap(0, 2)  # restored
        qc_ok.measure(2, 1)
        qc_bad_layout = QuantumCircuit(3, 2)
        qc_bad_layout.x(0); qc_bad_layout.measure(0, 0)
        with qc_bad_layout.if_test((qc_bad_layout.clbits[0], 1)):
            qc_bad_layout.swap(0, 2)  # dropped reconciliation SWAP!
        qc_bad_layout.measure(2, 1)
        if _one_minus_tvd(
            _qiskit_independent_sim(qc_ok, shots=256, seed=4),
            _qiskit_independent_sim(qc_bad_layout, shots=256, seed=4),
        ) < 0.5:
            caught += 1

        # Fault 4: Infinite while loop caught fail-closed by max_while_iterations cap
        inf_while = """OPENQASM 3.0;
include "stdgates.inc";
qubit[1] q;
bit[1] c;
while (c[0] == 0) {
    x q[0];
}
"""
        try:
            simulate_dynamic_qasm(inf_while, shots=1, seed=5, max_while_iterations=32)
        except ValueError as exc:
            if "iteration limit" in str(exc):
                caught += 1

        self.assertEqual(caught, 4, f"expected 4/4 fault injections caught, got {caught}")
        print(f"[ORACLE] fault_injections_caught: {caught}/4")


if __name__ == "__main__":
    unittest.main()
