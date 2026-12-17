"""End-to-end tests for QCC PyO3 FFI bindings and Qiskit 2.6 transpiler plugin (WP7b-2)."""

from __future__ import annotations

import math
import pathlib
import sys

import numpy as np
import pytest
from qiskit import QuantumCircuit, transpile
from qiskit.circuit import Parameter
from qiskit.circuit.library import QFTGate
from qiskit.quantum_info import Statevector
from qiskit.transpiler import CouplingMap, PassManager
from qiskit.transpiler.exceptions import TranspilerError
from qiskit.transpiler.preset_passmanagers.plugin import list_stage_plugins

import qcc_py
from qcc_py import (
    CompiledCircuitResult,
    QccRoutingStagePlugin,
    QccTranspilePass,
    compile_circuit,
    compile_qasm,
    compile_with_qcc,
)

REPO_ROOT = pathlib.Path(__file__).resolve().parents[3]
ORACLE_DIR = REPO_ROOT / "tools" / "independent_oracle"
if str(ORACLE_DIR) not in sys.path:
    sys.path.insert(0, str(ORACLE_DIR))

from benchmark.run_baseline import (  # noqa: E402
    _build_qiskit_coupling_map,
    _select_default_workloads,
)
from runners.qiskit_reference import run_logical_reference  # noqa: E402


def _assert_unitary_statevector_equiv(
    logical_qc: QuantumCircuit,
    phys_qc: QuantumCircuit,
    *,
    tol: float = 1e-12,
) -> float:
    """Verify full physical statevector equivalence up to one common global phase (ADR-0001).

    Checks that every unused ancilla stays strictly in |0> (no tracing out).
    """
    n_log = logical_qc.num_qubits
    n_phys = phys_qc.num_qubits
    assert phys_qc.layout is not None, "Compiled QuantumCircuit must expose TranspileLayout"
    final_idx = phys_qc.layout.final_index_layout(filter_ancillas=True)
    assert len(final_idx) == n_log

    sv_log = Statevector.from_instruction(logical_qc).data
    sv_phys = Statevector.from_instruction(phys_qc).data

    expected = np.zeros(1 << n_phys, dtype=complex)
    for x in range(1 << n_log):
        p_idx = 0
        for q_i in range(n_log):
            if (x >> q_i) & 1:
                p_idx |= 1 << int(final_idx[q_i])
        expected[p_idx] = sv_log[x]

    # Single common global phase alignment across the entire statevector
    overlap = np.vdot(expected, sv_phys)
    if abs(overlap) > 1e-15:
        phase = overlap / abs(overlap)
        max_err = float(np.max(np.abs(sv_phys - phase * expected)))
    else:
        max_err = float(np.max(np.abs(sv_phys - expected)))

    # Also verify ancilla leakage == 0 cleanly
    used_phys = set(int(p) for p in final_idx)
    ancilla_leak = 0.0
    for idx, amp in enumerate(sv_phys):
        for p in range(n_phys):
            if p not in used_phys and ((idx >> p) & 1):
                ancilla_leak = max(ancilla_leak, float(abs(amp)))
    assert ancilla_leak < tol, f"ADR-0001 ancilla leakage detected: {ancilla_leak:.3e}"
    assert max_err < tol, f"Statevector max amplitude error {max_err:.3e} >= {tol:.3e}"
    return max_err


def _heavy_hex_27_edges() -> list[tuple[int, int]]:
    return [
        (0, 1), (1, 2), (1, 4), (2, 3), (3, 5), (4, 7), (5, 8), (6, 7), (7, 10),
        (8, 9), (8, 11), (10, 12), (11, 14), (12, 13), (12, 15), (13, 14), (14, 16),
        (15, 18), (16, 19), (17, 18), (18, 21), (19, 20), (19, 22), (21, 23), (22, 25),
        (23, 24), (24, 25), (25, 26),
    ]


def _heavy_hex_65_edges() -> list[tuple[int, int]]:
    # Matches brickwall_heavy_hex(num_rails=5, hex_cols=2)
    edges = []
    # Build identical rail/bridge structure (65 qubits, 72 edges)
    inner_len = 4 * 2 + 3  # 11
    outer_len = inner_len - 1  # 10
    bridges_per_layer = 3
    next_id = 0
    rail_maps = []
    for r in range(5):
        c_start, length = (0, outer_len) if r == 0 else ((1, outer_len) if r == 4 else (0, inner_len))
        col_map = {}
        prev = None
        for off in range(length):
            col = c_start + off
            q = next_id
            next_id += 1
            col_map[col] = q
            if prev is not None:
                edges.append((prev, q))
            prev = q
        rail_maps.append(col_map)
        if r < 4:
            phase = 0 if r % 2 == 0 else 2
            next_start = 1 if r + 2 == 5 else 0
            for k in range(bridges_per_layer):
                col = 4 * k + phase
                bridge = next_id
                next_id += 1
                top = rail_maps[r][col]
                bottom_off = col - next_start
                bottom = next_id + (bridges_per_layer - 1 - k) + bottom_off
                edges.append((top, bridge))
                edges.append((bridge, bottom))
    assert next_id == 65
    assert len(edges) == 72
    return edges


# ============================================================================
# 1. Direct Structured FFI (`compile_circuit` & `compile_qasm`)
# ============================================================================


def test_direct_ffi_compile_circuit_and_global_phase():
    ops = [
        ("h", [0], []),
        ("rz", [1], [math.pi / 3.0]),
        ("cx", [0, 2], []),
        ("cp", [1, 2], [math.pi / 4.0]),
        ("crz", [0, 1], [-math.pi / 5.0]),
    ]
    res = compile_circuit(
        3,
        ops,
        [(0, 1), (1, 2), (2, 3)],
        4,
        global_phase=0.42,
        kak_resynthesis=True,
    )
    assert isinstance(res, CompiledCircuitResult)
    assert res.num_logical_qubits == 3
    assert res.num_physical_qubits == 4
    assert len(res.initial_layout) == 3
    assert len(res.final_layout) == 3
    assert res.is_legal is True
    assert res.verification_status == "verified_equivalent"
    assert res.is_equivalent is True
    assert res.compile_time_ms >= 0.0
    assert res.cx_count >= 1


def test_direct_ffi_chronological_measure_reset_barrier():
    ops = [
        ("h", [0], []),
        ("cx", [0, 1], []),
        ("barrier", [0, 1], []),
        ("measure", [0, 0], []),
        ("reset", [0], []),
        ("x", [0], []),
        ("measure", [0, 1], []),
        ("measure", [1, 2], []),
    ]
    res = compile_circuit(2, ops, [(0, 1)], 2, num_clbits=3)
    assert res.is_legal is True
    assert res.verification_status == "skipped_non_unitary"
    assert res.is_equivalent is False
    names = [op[0] for op in res.physical_ops]
    assert "barrier" in names
    assert "reset" in names
    assert names.count("measure") == 3
    assert len(res.physical_measures) == 3
    # Reset on q0 happens strictly between first measure (c0) and second measure (c1)
    idx_m0 = next(i for i, op in enumerate(res.physical_ops) if op[0] == "measure" and op[1][1] == 0)
    idx_rst = names.index("reset")
    idx_m1 = next(i for i, op in enumerate(res.physical_ops) if op[0] == "measure" and op[1][1] == 1)
    assert idx_m0 < idx_rst < idx_m1


def test_direct_ffi_compile_qasm_presets():
    qasm = """OPENQASM 3.0;
include "stdgates.inc";
qubit[4] q;
h q[0];
cx q[0], q[1];
cx q[0], q[2];
cx q[0], q[3];
"""
    out_qasm, res = compile_qasm(qasm, target="grid:2x2", kak_resynthesis=True)
    assert "OPENQASM 3.0;" in out_qasm
    assert res.num_physical_qubits == 4
    assert res.is_legal is True
    assert res.verification_status == "verified_equivalent"
    assert res.is_equivalent is True


# ============================================================================
# 2. All 18 Phase 70 Canonical Workloads via `compile_with_qcc`
# ============================================================================


def test_phase70_all_18_workloads_statevector_equivalence():
    workloads = _select_default_workloads()
    assert len(workloads) == 18

    worst_err_default = 0.0
    worst_err_kak_b4 = 0.0

    for case in workloads:
        ref = run_logical_reference(case, compute_operator=False)
        assert ref.ok and ref.circuit is not None, f"Failed logical ref for {case.case_id}"
        logical_qc = ref.circuit
        cm = _build_qiskit_coupling_map(case.target, max(case.logical_qubits, 2))

        # Mode 1: Default B=1, no KAK
        tqc_default = compile_with_qcc(logical_qc, coupling_map=cm, kak_resynthesis=False)
        err1 = _assert_unitary_statevector_equiv(logical_qc, tqc_default, tol=1e-12)
        worst_err_default = max(worst_err_default, err1)

        # Mode 2: KAK + B=4
        tqc_kak_b4 = compile_with_qcc(
            logical_qc,
            coupling_map=cm,
            kak_resynthesis=True,
            routing_candidates=4,
            routing_objective="min-swaps",
        )
        err2 = _assert_unitary_statevector_equiv(logical_qc, tqc_kak_b4, tol=1e-12)
        worst_err_kak_b4 = max(worst_err_kak_b4, err2)

    print(
        f"\n[WP7b-2] 18 Phase 70 workloads worst max_err: default={worst_err_default:.3e}, kak+B4={worst_err_kak_b4:.3e}"
    )
    assert worst_err_default < 1e-12
    assert worst_err_kak_b4 < 1e-12


# ============================================================================
# 3. Qiskit 2.6 PassManagerStagePlugin (`routing_method="qcc"`)
# ============================================================================


def test_qiskit_routing_plugin_discovery_and_transpile():
    routing_plugins = list_stage_plugins("routing")
    assert "qcc" in routing_plugins, f"Expected 'qcc' in {routing_plugins}, got {routing_plugins}"

    # 3q non-adjacent linear
    qc_3q = QuantumCircuit(3)
    qc_3q.h(0)
    qc_3q.cx(0, 1)
    qc_3q.cx(1, 2)
    qc_3q.cx(0, 2)
    qc_3q.global_phase = 0.25

    t_3q = transpile(
        qc_3q,
        coupling_map=CouplingMap.from_line(3, bidirectional=True),
        basis_gates=["rz", "sx", "cx"],
        routing_method="qcc",
        optimization_level=2,
        seed_transpiler=42,
    )
    _assert_unitary_statevector_equiv(qc_3q, t_3q)

    # 4q QFT on linear and ring
    qc_qft4 = QuantumCircuit(4)
    qc_qft4.append(QFTGate(4), [0, 1, 2, 3])
    qc_qft4 = qc_qft4.decompose()
    for cm in [
        CouplingMap.from_line(4, bidirectional=True),
        CouplingMap.from_ring(4, bidirectional=True),
    ]:
        t_qft = transpile(
            qc_qft4,
            coupling_map=cm,
            basis_gates=["rz", "sx", "cx"],
            routing_method="qcc",
            optimization_level=2,
            seed_transpiler=42,
        )
        _assert_unitary_statevector_equiv(qc_qft4, t_qft)

    # 4q-on-6q spare ancilla ADR-0001 check
    qc_4q = QuantumCircuit(4)
    qc_4q.h(0)
    qc_4q.cx(0, 3)
    qc_4q.ry(0.7, 2)
    qc_4q.cx(2, 1)
    t_6q = transpile(
        qc_4q,
        coupling_map=CouplingMap.from_line(6, bidirectional=True),
        basis_gates=["rz", "sx", "cx"],
        routing_method="qcc",
        optimization_level=2,
        seed_transpiler=42,
    )
    assert t_6q.num_qubits == 6
    _assert_unitary_statevector_equiv(qc_4q, t_6q)


# ============================================================================
# 4. Fail-Closed Validation Tests
# ============================================================================


def test_fail_closed_unsupported_dynamic_symbolic_and_capacity():
    cm4 = CouplingMap.from_line(4, bidirectional=True)

    # 1. Unsupported gate (`rzz`)
    qc_rzz = QuantumCircuit(2)
    qc_rzz.rzz(0.5, 0, 1)
    with pytest.raises(TranspilerError, match="Unsupported gate"):
        compile_with_qcc(qc_rzz, coupling_map=cm4)

    # 2. Dynamic `if_test` control flow
    qc_dyn = QuantumCircuit(2, 1)
    qc_dyn.h(0)
    qc_dyn.measure(0, 0)
    with qc_dyn.if_test((qc_dyn.clbits[0], 1)):
        qc_dyn.x(1)
    with pytest.raises(TranspilerError, match="Dynamic control-flow"):
        compile_with_qcc(qc_dyn, coupling_map=cm4)

    # 3. Unbound symbolic Parameter
    theta = Parameter("theta")
    qc_sym = QuantumCircuit(2)
    qc_sym.rx(theta, 0)
    with pytest.raises(TranspilerError, match="Unbound symbolic"):
        compile_with_qcc(qc_sym, coupling_map=cm4)

    # 4. Under-sized coupling map
    qc_5q = QuantumCircuit(5)
    qc_5q.cx(0, 1)
    with pytest.raises(TranspilerError, match="fewer than"):
        compile_with_qcc(qc_5q, coupling_map=cm4)

    # 5. Direct FFI unsupported gate -> ValueError
    with pytest.raises(ValueError, match="unsupported"):
        compile_circuit(2, [("rzz", [0, 1], [0.5])], [(0, 1)], 2)


# ============================================================================
# 5. Large-Scale In-Process Heavy-Hex 27q & 65q Tests
# ============================================================================


def _build_synthetic_qc(num_qubits: int, total_cx: int, seed: int) -> QuantumCircuit:
    qc = QuantumCircuit(num_qubits)
    for i in range(num_qubits):
        qc.h(i)
    s = seed
    for k in range(total_cx):
        s = (s + 0x9E3779B97F4A7C15) & 0xFFFFFFFFFFFFFFFF
        z = s
        z = ((z ^ (z >> 30)) * 0xBF58476D1CE4E5B9) & 0xFFFFFFFFFFFFFFFF
        z = ((z ^ (z >> 27)) * 0x94D049BB133111EB) & 0xFFFFFFFFFFFFFFFF
        a = (z ^ (z >> 31)) % num_qubits
        s = (s + 0x9E3779B97F4A7C15) & 0xFFFFFFFFFFFFFFFF
        z = s
        z = ((z ^ (z >> 30)) * 0xBF58476D1CE4E5B9) & 0xFFFFFFFFFFFFFFFF
        z = ((z ^ (z >> 27)) * 0x94D049BB133111EB) & 0xFFFFFFFFFFFFFFFF
        b = (z ^ (z >> 31)) % num_qubits
        if a == b:
            b = (a + 1) % num_qubits
        qc.rz(0.1 + 0.03 * (k % 11), a)
        qc.cx(a, b)
        qc.rz(0.2 + 0.05 * (k % 7), b)
    return qc


def test_large_scale_heavy_hex_27_and_65_in_process():
    for n, cx_in, edges, name in [
        (27, 200, _heavy_hex_27_edges(), "heavy_hex_27"),
        (65, 500, _heavy_hex_65_edges(), "heavy_hex_65"),
    ]:
        qc = _build_synthetic_qc(n, cx_in, 0x100 + n)
        cm = CouplingMap(edges)
        cm.make_symmetric()

        qcc_pass = QccTranspilePass(coupling_map=cm, kak_resynthesis=True)
        tqc = PassManager([qcc_pass]).run(qc)
        res = qcc_pass.last_result
        assert res is not None
        assert res.num_logical_qubits == n
        assert res.num_physical_qubits == n
        assert res.is_legal is True
        assert res.verification_status == "skipped_exceeds_qubit_limit"
        assert res.is_equivalent is False
        assert tqc.layout is not None
        assert len(tqc.layout.final_index_layout(filter_ancillas=True)) == n
        print(
            f"\n[WP7b-2] {name} (in_cx={cx_in}): out_cx={res.cx_count}, swaps={res.router_swaps_inserted}, depth={res.depth}, rust_time_ms={res.compile_time_ms:.2f}"
        )
