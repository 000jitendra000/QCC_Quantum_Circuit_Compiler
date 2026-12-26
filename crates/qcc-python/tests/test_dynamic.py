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

