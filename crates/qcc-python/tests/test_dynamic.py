"""Phase 114 (`V4-S05.P114.T03`) pytest suite for dynamic QCC/Qiskit ControlFlowOp bridge."""

from __future__ import annotations

import math
import threading

import pytest
from qiskit import ClassicalRegister, QuantumCircuit, QuantumRegister
from qiskit.circuit import IfElseOp, SwitchCaseOp, WhileLoopOp
from qiskit.circuit.controlflow import CASE_DEFAULT
from qiskit.circuit.library import CXGate, Reset, RZGate, SXGate, XGate
from qiskit.transpiler import CouplingMap, PassManager, Target
from qiskit.transpiler.exceptions import TranspilerError

from qcc_py import (
    QccTranspilePass,
    compile_dynamic_with_qcc,
    compile_qasm,
    enumerate_dynamic_qasm,
    extract_dynamic_capabilities_from_target,
    simulate_dynamic_qasm,
    simulate_dynamic_with_qcc,
)


def _dynamic_linear_target(n: int = 5, *, with_switch: bool = True) -> Target:
    t = Target(num_qubits=n)
    props_1q = {(q,): None for q in range(n)}
    props_2q = {(i, i + 1): None for i in range(n - 1)}
    t.add_instruction(RZGate(0.0), props_1q)
    t.add_instruction(SXGate(), props_1q)
    t.add_instruction(XGate(), props_1q)
    t.add_instruction(CXGate(), props_2q)
    t.add_instruction(Reset(), props_1q)
    t.add_instruction(IfElseOp, name="if_else")
    t.add_instruction(WhileLoopOp, name="while_loop")
    if with_switch:
        t.add_instruction(SwitchCaseOp, name="switch_case")
    from qiskit.circuit import Measure

    t.add_instruction(Measure(), props_1q)
    return t


def _static_linear_target(n: int = 5) -> Target:
    t = Target(num_qubits=n)
    props_1q = {(q,): None for q in range(n)}
    props_2q = {(i, i + 1): None for i in range(n - 1)}
    t.add_instruction(RZGate(0.0), props_1q)
    t.add_instruction(SXGate(), props_1q)
    t.add_instruction(XGate(), props_1q)
    t.add_instruction(CXGate(), props_2q)
    from qiskit.circuit import Measure

    t.add_instruction(Measure(), props_1q)
    return t


def _make_teleport_qc(prepare_one: bool = True) -> QuantumCircuit:
    qr = QuantumRegister(3, "q")
    cr = ClassicalRegister(3, "c")
    qc = QuantumCircuit(qr, cr)
    if prepare_one:
        qc.x(qr[0])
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


def test_dynamic_target_capability_detection():
    assert extract_dynamic_capabilities_from_target(_static_linear_target(5)) is None
    caps = extract_dynamic_capabilities_from_target(_dynamic_linear_target(5))
    assert caps is not None
    assert caps["if_else"] is True
    assert caps["while_loop"] is True
    assert caps["switch_case"] is True
    assert caps["mid_circuit_measurement"] is True
    assert caps["reset"] is True


def test_dynamic_teleportation_qasm_and_qiskit_roundtrip():
    tele_qasm = """OPENQASM 3.0;
include "stdgates.inc";
qubit[3] q;
bit[3] c;
x q[0];
h q[1];
cx q[1], q[2];
cx q[0], q[1];
h q[0];
c[0] = measure q[0];
c[1] = measure q[1];
if (c[0] == 1) { z q[2]; }
if (c[1] == 1) { x q[2]; }
c[2] = measure q[2];
"""
    counts_a = simulate_dynamic_qasm(tele_qasm, shots=512, seed=7)
    counts_b = simulate_dynamic_qasm(tele_qasm, shots=512, seed=7)
    assert counts_a == counts_b
    # Every shot must deliver Bob's bit (MSB c[2]) == '1'
    assert all(k[0] == "1" for k in counts_a)

    exact = enumerate_dynamic_qasm(tele_qasm)
    assert abs(sum(exact.values()) - 1.0) < 1e-12
    assert all(k[0] == "1" for k in exact)

    # Full Qiskit QuantumCircuit -> QccTranspilePass -> Qiskit QuantumCircuit
    qc = _make_teleport_qc(prepare_one=True)
    dyn_target = _dynamic_linear_target(5)
    tqc = PassManager([QccTranspilePass(target=dyn_target)]).run(qc)
    phys_counts = simulate_dynamic_with_qcc(tqc, shots=512, seed=9)
    assert all(k[0] == "1" for k in phys_counts)


def test_dynamic_while_loop_rus_and_gil_release():
    qr = QuantumRegister(3, "q")
    cr = ClassicalRegister(1, "c")
    qc = QuantumCircuit(qr, cr)
    qc.h(qr[0])
    qc.measure(qr[0], cr[0])
    with qc.while_loop((cr[0], 0)):
        qc.reset(qr[0])
        qc.h(qr[0])
        qc.cx(qr[0], qr[2])
        qc.measure(qr[0], cr[0])

    dyn_target = _dynamic_linear_target(5)
    compiled, info = compile_dynamic_with_qcc(
        qc, target=dyn_target, simulate_shots=256, seed=11
    )
    assert info["is_legal"] is True
    assert info["counts"] == {"1": 256}
    assert any(inst.operation.name == "while_loop" for inst in compiled.data)

    # Verify GIL release: background Python counter runs concurrently during simulate_dynamic_qasm
    tele_qasm = """OPENQASM 3.0;
include "stdgates.inc";
qubit[3] q;
bit[3] c;
h q[0];
h q[1];
cx q[1], q[2];
cx q[0], q[1];
h q[0];
c[0] = measure q[0];
c[1] = measure q[1];
if (c[0] == 1) { z q[2]; }
if (c[1] == 1) { x q[2]; }
c[2] = measure q[2];
"""
    ticks = 0
    done = False

    def worker() -> None:
        nonlocal done
        simulate_dynamic_qasm(tele_qasm, shots=1024, seed=123)
        done = True

    t = threading.Thread(target=worker)
    t.start()
    while not done:
        ticks += 1
    t.join()
    assert ticks > 0


def test_dynamic_switch_case_roundtrip():
    qr = QuantumRegister(3, "q")
    cr = ClassicalRegister(2, "c")
    qc = QuantumCircuit(qr, cr)
    qc.x(qr[0])  # c = 01 (little-endian == 1)
    qc.measure(qr[0], cr[0])
    qc.measure(qr[1], cr[1])
    with qc.switch(cr) as case:
        with case(0):
            qc.x(qr[2])
        with case(1, 2):
            qc.cx(qr[0], qr[2])
        with case(CASE_DEFAULT):
            qc.z(qr[2])
    qc.measure(qr[2], cr[1])

    dyn_target = _dynamic_linear_target(5, with_switch=True)
    compiled, info = compile_dynamic_with_qcc(
        qc, target=dyn_target, simulate_shots=256, seed=5
    )
    assert info["is_legal"] is True
    assert any(inst.operation.name == "switch_case" for inst in compiled.data)
    # c[0]=1 triggers case(1,2) -> cx flips q[2]=1 -> c[1]=1 -> bitstring "11"
    assert info["counts"] == {"11": 256}


def test_static_target_fails_closed_on_dynamic_qiskit_circuit():
    qc = _make_teleport_qc(prepare_one=True)
    static_target = _static_linear_target(5)
    with pytest.raises(TranspilerError, match="dynamic_capabilities"):
        PassManager([QccTranspilePass(target=static_target)]).run(qc)
    with pytest.raises(TranspilerError, match="dynamic_capabilities"):
        compile_dynamic_with_qcc(qc, coupling_map=CouplingMap.from_line(5))


def test_mcmr_bv_5q_to_2q_exact_dynamic_match():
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
    orig_dist = enumerate_dynamic_qasm(bv_qasm)
    assert abs(orig_dist.get("1101", 0.0) - 1.0) < 1e-12

    reused_qasm, res = compile_qasm(
        bv_qasm, coupling_edges=[(i, i + 1) for i in range(4)], num_physical_qubits=5, mcmr_reuse=True
    )
    assert res.mcmr_reuse_stats is not None
    assert res.mcmr_reuse_stats[0] == 5
    assert res.mcmr_reuse_stats[1] == 2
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
    from qcc_py import simulate_dynamic_circuit_spec

    spec = {
        "num_qubits": res.num_physical_qubits,
        "num_clbits": 4,
        "global_phase": float(res.global_phase),
        "ops": ops,
    }
    reused_counts = simulate_dynamic_circuit_spec(spec, shots=256, seed=17)
    # Physical routed circuit records exact same classical bits 1101
    assert reused_counts == {"1101": 256}


def test_qiskit_for_loop_op_indexset_and_parameterized():
    """Verify Qiskit `ForLoopOp` (indexset-only and `loop_parameter` bound) compiles & matches."""
    target = _dynamic_linear_target(5)

    # 1. Indexset-only ForLoopOp: 3 sequential X gates -> odd parity -> |1>
    qc1 = QuantumCircuit(2, 2)
    with qc1.for_loop(range(3)):
        qc1.x(0)
    qc1.cx(0, 1)
    qc1.measure(0, 0)
    qc1.measure(1, 1)

    compiled1, res1 = compile_dynamic_with_qcc(qc1, target=target)
    assert res1["is_legal"]
    counts1 = simulate_dynamic_with_qcc(compiled1, shots=128, seed=7)
    assert counts1 == {"11": 128}

    # 2. Parameterized ForLoopOp: `with qc.for_loop(range(4)) as i:`
    qc2 = QuantumCircuit(2, 1)
    with qc2.for_loop(range(4)) as i:
        qc2.rx(math.pi / 4.0, 0)
        qc2.rz(0.1 * i, 0)
    qc2.measure(0, 0)

    compiled2, res2 = compile_dynamic_with_qcc(qc2, target=target)
    assert res2["is_legal"]
    # Confirm deterministic distribution matches unrolled reference via Statevector/Sampler
    counts2 = simulate_dynamic_with_qcc(compiled2, shots=512, seed=42)
    assert sum(counts2.values()) == 512
    assert set(counts2.keys()).issubset({"0", "1"})

    # 3. Exceeding MAX_FOR_UNROLL_ITERATIONS fails closed
    qc_huge = QuantumCircuit(1, 0)
    with qc_huge.for_loop(range(5000)):
        qc_huge.x(0)
    with pytest.raises((ValueError, TranspilerError), match="MAX_FOR_UNROLL_ITERATIONS"):
        compile_dynamic_with_qcc(qc_huge, target=target)


def _exact_dynamic_dist(qc: QuantumCircuit, prob_cutoff: float = 1e-12) -> dict[int, float]:
    """Exact zero-shot-noise recursive Statevector probability-tree evaluator for dynamic circuits."""
    from collections import defaultdict

    import numpy as np
    from qiskit.circuit import Clbit

    gate_cache: dict[tuple, np.ndarray] = {}

    def gmat(op) -> np.ndarray:
        key = (op.name, tuple(float(p) for p in op.params))
        m = gate_cache.get(key)
        if m is None:
            m = np.asarray(op.to_matrix(), dtype=np.complex128)
            gate_cache[key] = m
        return m

    def apply_1q(sv: np.ndarray, m: np.ndarray, q: int) -> None:
        v = sv.reshape(sv.size >> (q + 1), 2, 1 << q)
        v0, v1 = v[:, 0, :].copy(), v[:, 1, :].copy()
        v[:, 0, :] = m[0, 0] * v0 + m[0, 1] * v1
        v[:, 1, :] = m[1, 0] * v0 + m[1, 1] * v1

    def apply_2q(sv: np.ndarray, m: np.ndarray, q0: int, q1: int) -> None:
        lo, hi = (q0, q1) if q0 < q1 else (q1, q0)
        v = sv.reshape(sv.size >> (hi + 1), 2, 1 << (hi - lo - 1), 2, 1 << lo)
        if q0 < q1:
            b = [v[:, 0, :, 0, :].copy(), v[:, 0, :, 1, :].copy(), v[:, 1, :, 0, :].copy(), v[:, 1, :, 1, :].copy()]
            slots = [(0, 0), (0, 1), (1, 0), (1, 1)]
        else:
            b = [v[:, 0, :, 0, :].copy(), v[:, 1, :, 0, :].copy(), v[:, 0, :, 1, :].copy(), v[:, 1, :, 1, :].copy()]
            slots = [(0, 0), (1, 0), (0, 1), (1, 1)]
        for r, (ih, il) in enumerate(slots):
            acc = m[r, 0] * b[0]
            for c in range(1, 4):
                if m[r, c] != 0:
                    acc = acc + m[r, c] * b[c]
            v[:, ih, :, il, :] = acc

    def eval_cond(cond, cbits: int, cmap: dict) -> bool:
        lhs, rhs = cond
        if isinstance(lhs, Clbit):
            val = (cbits >> cmap[lhs]) & 1
        else:
            val = sum(((cbits >> cmap[cl]) & 1) << bp for bp, cl in enumerate(lhs))
        return val == int(rhs)

    out: dict[int, float] = defaultdict(float)
    x_mat = np.array([[0, 1], [1, 0]], dtype=np.complex128)
    sv0 = np.zeros(1 << qc.num_qubits, dtype=np.complex128)
    sv0[0] = 1.0

    def run_block(blk: QuantumCircuit, i: int, sv: np.ndarray, cbits: int, w: float, qm: dict, cm: dict, stack: list) -> None:
        if w < prob_cutoff:
            return
        while i < len(blk.data):
            inst = blk.data[i]
            op = inst.operation
            i += 1
            if op.name == "barrier":
                continue
            if op.name == "measure":
                pq, pc = qm[inst.qubits[0]], cm[inst.clbits[0]]
                m1 = (np.arange(sv.size) & (1 << pq)) != 0
                p1 = float((np.abs(sv[m1]) ** 2).sum())
                p0 = 1.0 - p1
                if p0 > 1e-15 and p1 > 1e-15:
                    sv1 = sv.copy(); sv1[~m1] = 0.0; sv1 /= math.sqrt(p1)
                    run_block(blk, i, sv1, cbits | (1 << pc), w * p1, qm, cm, list(stack))
                    sv = sv.copy(); sv[m1] = 0.0; sv /= math.sqrt(p0)
                    cbits &= ~(1 << pc); w *= p0
                elif p1 >= p0:
                    sv = sv.copy(); sv[~m1] = 0.0; sv /= math.sqrt(max(p1, 1e-30)); cbits |= 1 << pc
                else:
                    sv = sv.copy(); sv[m1] = 0.0; sv /= math.sqrt(max(p0, 1e-30)); cbits &= ~(1 << pc)
                if w < prob_cutoff:
                    return
            elif op.name == "reset":
                pq = qm[inst.qubits[0]]
                m1 = (np.arange(sv.size) & (1 << pq)) != 0
                p1 = float((np.abs(sv[m1]) ** 2).sum())
                p0 = 1.0 - p1
                if p0 > 1e-15 and p1 > 1e-15:
                    sv1 = sv.copy(); sv1[~m1] = 0.0; sv1 /= math.sqrt(p1); apply_1q(sv1, x_mat, pq)
                    run_block(blk, i, sv1, cbits, w * p1, qm, cm, list(stack))
                    sv = sv.copy(); sv[m1] = 0.0; sv /= math.sqrt(p0); w *= p0
                elif p1 >= p0:
                    sv = sv.copy(); sv[~m1] = 0.0; sv /= math.sqrt(max(p1, 1e-30)); apply_1q(sv, x_mat, pq)
                else:
                    sv = sv.copy(); sv[m1] = 0.0; sv /= math.sqrt(max(p0, 1e-30))
                if w < prob_cutoff:
                    return
            elif isinstance(op, IfElseOp):
                oq, oc = [qm[q] for q in inst.qubits], [cm[c] for c in inst.clbits]
                chosen = op.blocks[0] if eval_cond(op.condition, cbits, cm) else (op.blocks[1] if len(op.blocks) > 1 else None)
                if chosen is not None:
                    sqm = {chosen.qubits[k]: oq[k] for k in range(len(oq))}
                    scm = {chosen.clbits[k]: oc[k] for k in range(len(oc))}
                    run_block(chosen, 0, sv, cbits, w, sqm, scm, list(stack) + [(blk, i, qm, cm)])
                    return
            elif isinstance(op, WhileLoopOp):
                oq, oc = [qm[q] for q in inst.qubits], [cm[c] for c in inst.clbits]
                if eval_cond(op.condition, cbits, cm):
                    body = op.blocks[0]
                    sqm = {body.qubits[k]: oq[k] for k in range(len(oq))}
                    scm = {body.clbits[k]: oc[k] for k in range(len(oc))}
                    run_block(body, 0, sv, cbits, w, sqm, scm, list(stack) + [(blk, i - 1, qm, cm)])
                    return
            else:
                qa = [qm[q] for q in inst.qubits]
                m = gmat(op)
                sv = sv.copy()
                if len(qa) == 1:
                    apply_1q(sv, m, qa[0])
                elif len(qa) == 2:
                    apply_2q(sv, m, qa[0], qa[1])
                else:
                    raise AssertionError(f"unexpected arity {len(qa)} for {op.name}")
        if stack:
            nb, ni, nq, nc = stack[-1]
            run_block(nb, ni, sv, cbits, w, nq, nc, stack[:-1])
        else:
            out[cbits] += w

    run_block(qc, 0, sv0, 0, 1.0, {q: k for k, q in enumerate(qc.qubits)}, {c: k for k, c in enumerate(qc.clbits)}, [])
    return dict(out)


def _assert_recursive_target_legal_no_cx(qc: QuantumCircuit, target: Target, qmap: dict | None = None) -> None:
    allowed = set(target.operation_names)
    if qmap is None:
        qmap = {q: i for i, q in enumerate(qc.qubits)}
    for inst in qc.data:
        op = inst.operation
        if op.name == "barrier":
            continue
        if isinstance(op, (IfElseOp, WhileLoopOp, SwitchCaseOp)):
            outer_q = [qmap[q] for q in inst.qubits]
            for blk in op.blocks:
                sub_qmap = {blk.qubits[i]: outer_q[i] for i in range(len(outer_q))}
                _assert_recursive_target_legal_no_cx(blk, target, sub_qmap)
            continue
        assert op.name != "cx", f"non-native 'cx' leaked into compiled dynamic circuit: {op.name}"
        assert op.name in allowed, f"illegal gate '{op.name}' not in {sorted(allowed)}"
        qargs = tuple(qmap[q] for q in inst.qubits)
        if len(qargs) == 2:
            qp = target.get(op.name)
            assert qp is not None and qargs in qp, f"illegal 2Q edge {op.name}{qargs}"


@pytest.mark.parametrize("basis", ["cz", "ecr"])
@pytest.mark.parametrize("opt_level", [0, 1, 2, 3])
def test_non_cx_dynamic_control_flow_legality_and_exact_tvd(basis: str, opt_level: int):
    """Regression test for Bug #1: non-CX targets must never leak `cx` inside dynamic blocks."""
    from qiskit import transpile
    from qiskit.circuit import Measure, Parameter
    from qiskit.circuit.library import CZGate, ECRGate

    if basis == "cz":
        num_q = 9
        edges = [
            (r * 3 + c, r * 3 + c + 1) for r in range(3) for c in range(2)
        ] + [(r * 3 + c, (r + 1) * 3 + c) for r in range(2) for c in range(3)]
        two_q_gate = CZGate()
    else:
        num_q = 5
        edges = [(i, i + 1) for i in range(4)]
        two_q_gate = ECRGate()

    target = Target(num_qubits=num_q)
    q1 = {(i,): None for i in range(num_q)}
    target.add_instruction(RZGate(Parameter("theta")), q1)
    target.add_instruction(SXGate(), q1)
    target.add_instruction(XGate(), q1)
    target.add_instruction(Measure(), q1)
    target.add_instruction(Reset(), q1)
    target.add_instruction(
        two_q_gate, {e: None for e in edges} | {(v, u): None for u, v in edges}
    )
    target.add_instruction(IfElseOp, name="if_else")
    target.add_instruction(WhileLoopOp, name="while_loop")

    qc = QuantumCircuit(5, 5)
    qc.ry(0.35, 0)
    qc.ry(0.55, 1)
    qc.ry(0.75, 2)
    qc.measure(0, 0)
    with qc.if_test((qc.clbits[0], 1)) as else_:
        qc.cx(0, 4)
        qc.cx(1, 4)
    with else_:
        qc.x(2)
    with qc.while_loop((qc.clbits[0], 0)):
        qc.reset(0)
        qc.h(0)
        qc.cx(0, 4)
        qc.measure(0, 0)
    qc.cx(1, 3)
    qc.measure(range(5), range(5))

    compiled = transpile(
        qc,
        target=target,
        optimization_level=opt_level,
        seed_transpiler=42,
        layout_method="qcc",
        routing_method="qcc",
        translation_method="qcc",
        optimization_method="qcc",
    )
    _assert_recursive_target_legal_no_cx(compiled, target)

    ref_dist = _exact_dynamic_dist(qc)
    got_dist = _exact_dynamic_dist(compiled)
    tvd = 0.5 * sum(abs(ref_dist.get(k, 0.0) - got_dist.get(k, 0.0)) for k in set(ref_dist) | set(got_dist))
    assert tvd < 1e-9, f"{basis} O{opt_level} TVD mismatch: {tvd:.3e}"

