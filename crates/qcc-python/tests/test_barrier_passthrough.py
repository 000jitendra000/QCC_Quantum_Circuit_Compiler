"""Regression tests for Bug #2: `barrier` pass-through in direct QASM and `sabre+qcc` dynamic pipelines."""

from __future__ import annotations

import math
from collections import defaultdict

import numpy as np
import pytest
from qiskit import QuantumCircuit, transpile
from qiskit.circuit import Clbit, IfElseOp, Measure, Parameter, Reset, SwitchCaseOp, WhileLoopOp
from qiskit.circuit.library import CXGate, RZGate, SXGate, XGate
from qiskit.transpiler import Target

import qcc_py


def _dynamic_linear5_target() -> Target:
    t = Target(num_qubits=5)
    q1 = {(i,): None for i in range(5)}
    t.add_instruction(RZGate(Parameter("theta")), q1)
    t.add_instruction(SXGate(), q1)
    t.add_instruction(XGate(), q1)
    t.add_instruction(Measure(), q1)
    t.add_instruction(Reset(), q1)
    edges = [(i, i + 1) for i in range(4)]
    t.add_instruction(CXGate(), {e: None for e in edges} | {(v, u): None for u, v in edges})
    t.add_instruction(IfElseOp, name="if_else")
    t.add_instruction(WhileLoopOp, name="while_loop")
    return t


def _assert_recursive_target_legal(qc: QuantumCircuit, target: Target, qmap: dict | None = None) -> None:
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
                _assert_recursive_target_legal(blk, target, sub_qmap)
            continue
        assert op.name in allowed, f"illegal gate '{op.name}' not in {sorted(allowed)}"
        qargs = tuple(qmap[q] for q in inst.qubits)
        if len(qargs) == 2:
            qp = target.get(op.name)
            assert qp is not None and qargs in qp, f"illegal 2Q edge {op.name}{qargs}"


def _exact_dynamic_dist(qc: QuantumCircuit, prob_cutoff: float = 1e-12) -> dict[int, float]:
    """Exact zero-shot-noise recursive Statevector probability-tree evaluator."""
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


@pytest.mark.parametrize("opt_level", [0, 1, 2, 3])
@pytest.mark.parametrize(
    "qasm",
    [
        'OPENQASM 3.0;\ninclude "stdgates.inc";\nqubit[2] q;\nx q[0];\nbarrier q[0];\nx q[0];\n',
        'OPENQASM 3.0;\ninclude "stdgates.inc";\nqubit[2] q;\nh q[0];\nrz(0.5) q[0];\nbarrier q[0];\nrz(0.7) q[0];\nh q[0];\n',
    ],
)
def test_compile_qasm_barrier_passthrough_and_fence(qasm: str, opt_level: int):
    edges = [(i, i + 1) for i in range(4)]
    out_qasm, res = qcc_py.compile_qasm(
        qasm,
        target="linear:5",
        coupling_edges=edges,
        num_physical_qubits=5,
        directed_coupling=False,
        opt_level=opt_level,
    )
    assert res.is_legal
    lines = [ln.strip() for ln in out_qasm.splitlines() if ln.strip()]
    b_indices = [i for i, ln in enumerate(lines) if ln.startswith("barrier ")]
    assert len(b_indices) == 1, f"expected 1 barrier in:\n{out_qasm}"
    bi = b_indices[0]
    gate_prefixes = ("rz(", "sx ", "x ", "cx ", "rx(", "h ")
    before = [ln for ln in lines[:bi] if ln.startswith(gate_prefixes)]
    after = [ln for ln in lines[bi + 1 :] if ln.startswith(gate_prefixes)]
    assert before and after, f"barrier fence collapsed at O{opt_level}:\n{out_qasm}"


@pytest.mark.parametrize("opt_level", [0, 1, 2, 3])
def test_sabre_plus_qcc_dynamic_with_final_measurements_and_barrier(opt_level: int):
    target = _dynamic_linear5_target()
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
        layout_method="sabre",
        routing_method="qcc",
    )
    _assert_recursive_target_legal(compiled, target)
    assert any(inst.operation.name == "barrier" for inst in compiled.data)

    ref_dist = _exact_dynamic_dist(qc)
    got_dist = _exact_dynamic_dist(compiled)
    tvd = 0.5 * sum(abs(ref_dist.get(k, 0.0) - got_dist.get(k, 0.0)) for k in set(ref_dist) | set(got_dist))
    assert tvd < 1e-9, f"sabre+qcc O{opt_level} TVD mismatch: {tvd:.3e}"
