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
import threading
import time

from qcc_py import (
    BatchedCompileResult,
    CompiledCircuitResult,
    QccRoutingStagePlugin,
    QccTranspilePass,
    compile_circuit,
    compile_circuit_batched,
    compile_qasm,
    compile_with_qcc,
)
from qcc_py._qcc_py import (
    OP_BARRIER,
    OP_CX,
    OP_H,
    OP_MEASURE,
    OP_RESET,
    OP_RZ,
    OP_X,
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

        # Mode 1: Explicit KAK opt-out B=1
        tqc_no_kak = compile_with_qcc(logical_qc, coupling_map=cm, kak_resynthesis=False)
        err1 = _assert_unitary_statevector_equiv(logical_qc, tqc_no_kak, tol=1e-12)
        worst_err_default = max(worst_err_default, err1)

        # Mode 2: Default KAK (v0.4.0+) + B=4
        tqc_kak_b4 = compile_with_qcc(
            logical_qc,
            coupling_map=cm,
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

    # 1. Unsupported gate (`r` — note `rzz` is native since Phase 96 and `ecr` since Phase B1)
    qc_unsup = QuantumCircuit(2)
    qc_unsup.r(0.5, 0.2, 0)
    with pytest.raises(TranspilerError, match="Unsupported gate"):
        compile_with_qcc(qc_unsup, coupling_map=cm4)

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
        compile_circuit(2, [("r", [0], [0.5, 0.2])], [(0, 1)], 2)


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

        qcc_pass = QccTranspilePass(coupling_map=cm)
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


# ============================================================================
# 6. Phase 90: Batched Flat-Buffer FFI, V4-S01 Options & GIL Release Proof
# ============================================================================


def test_batched_matches_legacy_compile_circuit_and_statevector():
    # Unitary with nonzero global phase via compile_circuit vs compile_circuit_batched
    ops = [
        ("h", [0], []),
        ("rz", [1], [math.pi / 3.0]),
        ("cx", [0, 2], []),
        ("rz", [2], [-0.41]),
        ("cx", [1, 2], []),
    ]
    legacy = compile_circuit(
        3,
        ops,
        [(0, 1), (1, 2), (2, 3)],
        4,
        global_phase=0.37,
        kak_resynthesis=True,
    )
    batched = compile_circuit_batched(
        3,
        [OP_H, OP_RZ, OP_CX, OP_RZ, OP_CX],
        [0, 1, 2, 4, 5, 7],
        [0, 1, 0, 2, 2, 1, 2],
        [0, 0, 1, 1, 2, 2],
        [math.pi / 3.0, -0.41],
        [-1, -1, -1, -1, -1],
        [],
        [(0, 1), (1, 2), (2, 3)],
        4,
        global_phase=0.37,
        kak_resynthesis=True,
    )
    assert isinstance(batched, BatchedCompileResult)
    assert batched.initial_layout == legacy.initial_layout
    assert batched.final_layout == legacy.final_layout
    assert batched.gate_count == legacy.gate_count
    assert batched.cx_count == legacy.cx_count
    assert batched.depth == legacy.depth
    assert batched.router_swaps_inserted == legacy.router_swaps_inserted
    assert math.isclose(batched.global_phase, legacy.global_phase, abs_tol=1e-12)
    assert batched.is_legal is True
    assert batched.is_equivalent is True
    assert batched.rust_compile_ms >= 0.0

    # End-to-end Qiskit Statevector equivalence via compile_with_qcc (uses batched path)
    qc = QuantumCircuit(3)
    qc.h(0)
    qc.rz(math.pi / 3.0, 1)
    qc.cx(0, 2)
    qc.rz(-0.41, 2)
    qc.cx(1, 2)
    qc.global_phase = 0.37
    tqc = compile_with_qcc(qc, coupling_map=CouplingMap.from_line(4, bidirectional=True))
    _assert_unitary_statevector_equiv(qc, tqc, tol=1e-12)

    # Non-unitary with Barrier + Measure + Reset preserves chronological order
    m_legacy = compile_circuit(
        2,
        [
            ("h", [0], []),
            ("cx", [0, 1], []),
            ("barrier", [0, 1], []),
            ("measure", [0, 0], []),
            ("reset", [0], []),
            ("x", [0], []),
            ("measure", [0, 1], []),
        ],
        [(0, 1)],
        2,
        num_clbits=2,
    )
    m_batched = compile_circuit_batched(
        2,
        [OP_H, OP_CX, OP_BARRIER, OP_MEASURE, OP_RESET, OP_X, OP_MEASURE],
        [0, 1, 3, 5, 6, 7, 8, 9],
        [0, 0, 1, 0, 1, 0, 0, 0, 0],
        [0, 0, 0, 0, 0, 0, 0, 0],
        [],
        [-1, -1, -1, 0, -1, -1, 1],
        [],
        [(0, 1)],
        2,
        num_clbits=2,
    )
    assert m_batched.is_legal is True
    assert m_batched.verification_status == "skipped_non_unitary"
    assert m_batched.physical_measures == m_legacy.physical_measures
    assert OP_BARRIER in m_batched.op_codes
    assert OP_RESET in m_batched.op_codes
    assert m_batched.op_codes.count(OP_MEASURE) == 2
    idx_m0 = m_batched.op_codes.index(OP_MEASURE)
    idx_rst = m_batched.op_codes.index(OP_RESET)
    idx_m1 = len(m_batched.op_codes) - 1 - m_batched.op_codes[::-1].index(OP_MEASURE)
    assert idx_m0 < idx_rst < idx_m1


def test_v4_s01_options_threads_vf2_and_score_after_kak():
    # 1. threads=1 vs threads=4 produce identical outputs on heavy_hex_27
    qc27 = _build_synthetic_qc(27, 120, 0xBEEF)
    cm27 = CouplingMap(_heavy_hex_27_edges())
    cm27.make_symmetric()
    p1 = QccTranspilePass(coupling_map=cm27, routing_candidates=4, threads=1)
    p4 = QccTranspilePass(coupling_map=cm27, routing_candidates=4, threads=4)
    _ = PassManager([p1]).run(qc27)
    _ = PassManager([p4]).run(qc27)
    assert p1.last_result is not None and p4.last_result is not None
    assert p1.last_result.initial_layout == p4.last_result.initial_layout
    assert p1.last_result.final_layout == p4.last_result.final_layout
    assert p1.last_result.cx_count == p4.last_result.cx_count
    assert p1.last_result.depth == p4.last_result.depth

    # 2. use_vf2_layout=True achieves 0 SWAPs on scrambled embeddable chain
    qc_chain = QuantumCircuit(5)
    perm = [3, 0, 4, 2, 1]
    qc_chain.h(perm[0])
    for a, b in zip(perm, perm[1:]):
        qc_chain.cx(a, b)
    p_vf2 = QccTranspilePass(
        coupling_map=CouplingMap.from_line(6, bidirectional=True),
        use_vf2_layout=True,
        vf2_post_layout=True,
    )
    t_vf2 = PassManager([p_vf2]).run(qc_chain)
    assert p_vf2.last_result is not None
    assert p_vf2.last_result.router_swaps_inserted == 0
    _assert_unitary_statevector_equiv(qc_chain, t_vf2, tol=1e-12)

    # 3. score_after_kak=True on B=4 produces valid <1e-12 output
    qc_dense = _build_synthetic_qc(6, 24, 0x777)
    t_post = compile_with_qcc(
        qc_dense,
        coupling_map=CouplingMap.from_line(6, bidirectional=True),
        routing_candidates=4,
        score_after_kak=True,
        post_kak_top_k=4,
    )
    _assert_unitary_statevector_equiv(qc_dense, t_post, tol=1e-12)


def test_gil_released_during_rust_compilation():
    from qcc_py.qiskit_plugin import _dag_to_batched_arrays
    from qiskit.converters import circuit_to_dag

    qc = _build_synthetic_qc(65, 500, 0x55AA)
    dag = circuit_to_dag(qc)
    (
        num_qubits,
        num_clbits,
        op_codes,
        qubit_offsets,
        qubits,
        param_offsets,
        params,
        clbit_targets,
        custom_names,
        global_phase,
    ) = _dag_to_batched_arrays(dag)
    edges = _heavy_hex_65_edges()

    stop_flag = threading.Event()
    ticks = 0

    def heartbeat() -> None:
        nonlocal ticks
        while not stop_flag.is_set():
            ticks += 1
            time.sleep(0.001)

    t = threading.Thread(target=heartbeat)
    t.start()
    try:
        res = compile_circuit_batched(
            num_qubits,
            op_codes,
            qubit_offsets,
            qubits,
            param_offsets,
            params,
            clbit_targets,
            custom_names,
            edges,
            65,
            num_clbits=num_clbits,
            global_phase=global_phase,
            routing_candidates=4,
        )
    finally:
        stop_flag.set()
        t.join(timeout=2.0)

    assert res.is_legal is True
    assert ticks > 5, (
        f"Expected Python heartbeat thread to progress during Rust compile (GIL released), got ticks={ticks} (rust_ms={res.rust_compile_ms:.2f})"
    )


# ============================================================================
# 7. Phase 96 (V4-S02.P096): Heron CZ + Fractional RZZ(theta) + RX(theta)
# ============================================================================


def _assert_heron_fractional_basis_and_domain(qc: QuantumCircuit) -> dict[str, int]:
    allowed = {"rz", "sx", "x", "rx", "cz", "rzz"}
    counts: dict[str, int] = {}
    for inst in qc.data:
        name = inst.operation.name
        assert name in allowed, f"Unexpected non-Heron gate '{name}' in {qc.count_ops()}"
        counts[name] = counts.get(name, 0) + 1
        if name == "rzz":
            theta = float(inst.operation.params[0])
            assert 0.0 < theta <= (math.pi / 2.0) + 1e-12, (
                f"Emitted RZZGate({theta}) violates Heron domain (0, pi/2]"
            )
    assert counts.get("cx", 0) == 0
    return counts


def test_heron_fractional_qaoa_ising_cp_and_domain_folding():
    # 1. 4-qubit QAOA MaxCut on 5-qubit heron_line_5_fractional (ancilla q[4] checked via ADR-0001)
    qaoa = QuantumCircuit(4)
    for i in range(4):
        qaoa.h(i)
    for gamma, beta in [(0.31, 0.42), (0.73, 0.27), (1.19, 0.58)]:
        for i in range(3):
            qaoa.cx(i, i + 1)
            qaoa.rz(gamma, i + 1)
            qaoa.cx(i, i + 1)
        for i in range(4):
            qaoa.rx(2.0 * beta, i)

    qcc_frac = QccTranspilePass(target_preset="heron_line_5_fractional")
    t_frac = PassManager([qcc_frac]).run(qaoa)
    frac_res = qcc_frac.last_result
    assert frac_res is not None
    assert frac_res.is_legal is True
    assert frac_res.num_physical_qubits == 5
    frac_counts = _assert_heron_fractional_basis_and_domain(t_frac)
    frac_err = _assert_unitary_statevector_equiv(qaoa, t_frac, tol=1e-12)

    cm5 = CouplingMap.from_line(5, bidirectional=True)
    qcc_cz = QccTranspilePass(coupling_map=cm5, basis_mode="cz")
    t_cz = PassManager([qcc_cz]).run(qaoa)
    cz_res = qcc_cz.last_result
    assert cz_res is not None
    assert cz_res.is_legal is True
    assert cz_res.cx_count == 0
    _assert_unitary_statevector_equiv(qaoa, t_cz, tol=1e-12)

    frac_2q = frac_res.cz_count + frac_res.rzz_count
    assert frac_2q * 2 <= cz_res.cz_count + 2, (
        f"Expected ~50% 2Q reduction vs CZ-only: frac={frac_2q}, cz_only={cz_res.cz_count}"
    )
    print(
        f"\n[P096] heron_line_5 QAOA: CZ-only 2Q={cz_res.cz_count} vs Fractional 2Q={frac_2q} "
        f"(cz={frac_res.cz_count}, rzz={frac_res.rzz_count}, rx={frac_counts.get('rx', 0)}), max_err={frac_err:.3e}"
    )

    # 2. Direct RZZ inputs (negative, obtuse > pi/2, pi/2 boundary, tiny noise) + custom fractional Target
    ising = QuantumCircuit(4)
    ising.h([0, 1, 2, 3])
    ising.rzz(-0.4, 0, 1)
    ising.rzz(2.3, 1, 2)
    ising.rzz(math.pi / 2.0, 2, 3)
    ising.rzz(1e-15, 0, 1)
    ising.rx(0.55, [0, 1, 2, 3])

    t_ising = compile_with_qcc(ising, coupling_map=cm5, basis_mode="heron_fractional")
    _assert_heron_fractional_basis_and_domain(t_ising)
    ising_err = _assert_unitary_statevector_equiv(ising, t_ising, tol=1e-12)
    assert ising_err < 1e-12

    # 3. Controlled-phase circuit via custom fractional basis_mode
    cp_qc = QuantumCircuit(3)
    cp_qc.h([0, 1, 2])
    cp_qc.cp(0.67, 0, 1)
    cp_qc.crz(-0.83, 1, 2)
    t_cp = compile_with_qcc(
        cp_qc,
        coupling_map=CouplingMap.from_line(4, bidirectional=True),
        basis_mode="heron_fractional",
    )
    _assert_heron_fractional_basis_and_domain(t_cp)
    cp_err = _assert_unitary_statevector_equiv(cp_qc, t_cp, tol=1e-12)
    assert cp_err < 1e-12


def test_heavy_hex_133_fractional_in_process_smoke():
    # Match exact heavy_hex_133 undirected edges from QCC's Heron preset (7 rails of 15 + 6x4 bridges + 4 stubs = 150 edges)
    rails = []
    edges: list[tuple[int, int]] = []
    next_id = 0
    for r in range(7):
        row = []
        for c in range(15):
            q = next_id
            next_id += 1
            if c > 0:
                edges.append((row[-1], q))
            row.append(q)
        rails.append(row)
        if r < 6:
            cols = [0, 4, 8, 12] if r % 2 == 0 else [2, 6, 10, 14]
            next_base = next_id + len(cols)
            for col in cols:
                b = next_id
                next_id += 1
                edges.append((rails[r][col], b))
                edges.append((b, next_base + col))
    for col in [0, 4, 8, 12]:
        s = next_id
        next_id += 1
        edges.append((rails[6][col], s))
    assert next_id == 133 and len(edges) == 150

    ising_133 = QuantumCircuit(133)
    ising_133.h(range(133))
    for idx, (u, v) in enumerate(edges):
        gamma = 0.15 + (idx % 13) * 0.08
        ising_133.rzz(gamma, u, v)
    for i in range(133):
        ising_133.rx(0.45, i)

    qcc_pass = QccTranspilePass(target_preset="heavy_hex_133_fractional")
    t0 = time.perf_counter()
    t_133 = PassManager([qcc_pass]).run(ising_133)
    py_total_ms = (time.perf_counter() - t0) * 1000.0
    res = qcc_pass.last_result
    assert res is not None
    assert res.is_legal is True
    assert res.num_physical_qubits == 133
    assert res.cx_count == 0
    assert res.cz_count == 0
    assert res.rzz_count == 150
    counts = _assert_heron_fractional_basis_and_domain(t_133)
    print(
        f"\n[P096] heavy_hex_133_fractional (150 ZZ edges): "
        f"rust_ms={res.rust_compile_ms:.2f}, py_total_ms={py_total_ms:.2f}, "
        f"rzz={res.rzz_count}, cz={res.cz_count}, cx={res.cx_count}, "
        f"rx={counts.get('rx', 0)}, gates={res.gate_count}, depth={res.depth}"
    )


def test_o3_nonlocal_compilation_and_statevector_equivalence():
    qc = QuantumCircuit(3)
    # XX(0,1,0.3), ZZ(0,1,0.5), XX(0,1,0.7), ZZ(0,1,-0.5)
    qc.h([0, 1])
    qc.cx(1, 0)
    qc.rz(0.3, 0)
    qc.cx(1, 0)
    qc.h([0, 1])
    qc.cx(1, 0)
    qc.rz(0.5, 0)
    qc.cx(1, 0)
    qc.h([0, 1])
    qc.cx(1, 0)
    qc.rz(0.7, 0)
    qc.cx(1, 0)
    qc.h([0, 1])
    qc.cx(1, 0)
    qc.rz(-0.5, 0)
    qc.cx(1, 0)
    qc.cx(1, 2)
    qc.rz(0.4, 2)
    qc.cx(1, 2)

    cmap = CouplingMap.from_line(4)  # 1 spare ancilla (ADR-0001 clean-ancilla check)
    t_o2 = compile_with_qcc(qc, coupling_map=cmap, opt_level=2)
    t_o3 = compile_with_qcc(qc, coupling_map=cmap, opt_level=3)
    t_o2_nokak = compile_with_qcc(qc, coupling_map=cmap, opt_level=2, kak_resynthesis=False)
    t_o3_nokak = compile_with_qcc(qc, coupling_map=cmap, opt_level=3, kak_resynthesis=False)

    _assert_unitary_statevector_equiv(qc, t_o2, tol=1e-12)
    _assert_unitary_statevector_equiv(qc, t_o3, tol=1e-12)
    _assert_unitary_statevector_equiv(qc, t_o2_nokak, tol=1e-12)
    _assert_unitary_statevector_equiv(qc, t_o3_nokak, tol=1e-12)
    assert t_o3.count_ops().get("cx", 0) <= t_o2.count_ops().get("cx", 0)
    assert sum(t_o3.count_ops().values()) <= sum(t_o2.count_ops().values())
    assert t_o3.count_ops().get("sx", 0) <= t_o2.count_ops().get("sx", 0)
    assert t_o3_nokak.count_ops().get("cx", 0) < t_o2_nokak.count_ops().get("cx", 0)


def test_mcmr_reuse_bv_5q_to_2q():
    bv_qasm = """OPENQASM 3.0;
include "stdgates.inc";
qubit[5] q;
bit[4] c;
x q[4];
h q[4];
h q[0];
cx q[0], q[4];
h q[0];
c[0] = measure q[0];
h q[1];
h q[1];
c[1] = measure q[1];
h q[2];
cx q[2], q[4];
h q[2];
c[2] = measure q[2];
h q[3];
cx q[3], q[4];
h q[3];
c[3] = measure q[3];
"""
    edges = [(i, i + 1) for i in range(4)]
    _qasm_off, res_off = compile_qasm(bv_qasm, coupling_edges=edges, num_physical_qubits=5)
    assert res_off.mcmr_reuse_stats is None
    assert res_off.num_logical_qubits == 5

    _qasm_on, res_on = compile_qasm(
        bv_qasm, coupling_edges=edges, num_physical_qubits=5, mcmr_reuse=True
    )
    assert res_on.mcmr_reuse_stats is not None
    q_before, q_after, resets, _rej = res_on.mcmr_reuse_stats
    assert q_before == 5
    assert q_after == 2
    assert resets == 3
    assert res_on.is_legal is True


def test_kak_resynthesis_o0_default_parity():
    # Exact Clifford cz;cx block where KAK 1-CX gauge freedom introduces non-Clifford-looking rz
    # angles when enabled, whereas O0 default (kak_resynthesis=None) must skip KAK cleanly.
    qasm = """OPENQASM 3.0;
include "stdgates.inc";
qubit[2] q;
cz q[0], q[1];
cx q[0], q[1];
"""
    q_o0_def, r_o0_def = compile_qasm(qasm, target="linear", opt_level=0)
    q_o0_off, r_o0_off = compile_qasm(qasm, target="linear", opt_level=0, kak_resynthesis=False)
    q_o0_on, r_o0_on = compile_qasm(qasm, target="linear", opt_level=0, kak_resynthesis=True)
    q_o2_def, r_o2_def = compile_qasm(qasm, target="linear", opt_level=2)
    q_o2_on, r_o2_on = compile_qasm(qasm, target="linear", opt_level=2, kak_resynthesis=True)

    assert q_o0_def == q_o0_off
    assert r_o0_def.cx_count == r_o0_off.cx_count
    assert r_o0_def.is_legal and r_o0_on.is_legal
    # Explicit override True at O0 reduces cz+cx -> 1 CX.
    assert r_o0_on.cx_count < r_o0_def.cx_count
    assert q_o0_on != q_o0_def
    # O2 default (None) enables KAK identically to explicit True.
    assert q_o2_def == q_o2_on
    assert r_o2_def.cx_count == r_o2_on.cx_count


def test_sprint1_cy_and_standard_2q_gates_exact():
    from qiskit.circuit.library import (
        CSdgGate,
        CSGate,
        CSXGate,
        CYGate,
        DCXGate,
        RXXGate,
        RYYGate,
        iSwapGate,
    )

    gates = [
        ("cy", CYGate()),
        ("cs", CSGate()),
        ("csdg", CSdgGate()),
        ("csx", CSXGate()),
        ("dcx", DCXGate()),
        ("iswap", iSwapGate()),
        ("rxx", RXXGate(0.73)),
        ("ryy", RYYGate(-0.61)),
    ]
    cm = CouplingMap.from_line(3)
    for name, gate in gates:
        qc = QuantumCircuit(2)
        qc.h(0)
        qc.append(gate, [0, 1])
        qc.rz(0.3, 1)
        for opt in (0, 1, 2, 3):
            out = compile_with_qcc(qc, coupling_map=cm, opt_level=opt)
            _assert_unitary_statevector_equiv(qc, out, tol=1e-12)


def test_sprint1_20q_clifford_with_cy_heavy_hex_27():
    from qiskit.quantum_info import random_clifford

    qc = QuantumCircuit(20)
    # Build deterministic 20q Clifford mixing H/S/CX/CZ/CY (matching Benchpress clifford_20 shape)
    c4 = random_clifford(4, seed=2026).to_circuit()
    for base in range(0, 20, 4):
        qc.compose(c4, qubits=range(base, base + 4), inplace=True)
    for q in range(0, 19, 2):
        qc.cy(q, q + 1)
    for q in range(1, 19, 2):
        qc.cy(q + 1, q)
    for opt in (0, 1, 2, 3):
        qcc_pass = QccTranspilePass(opt_level=opt, target_preset="heavy_hex_27")
        pm = PassManager([qcc_pass])
        out = pm.run(qc)
        assert out.num_qubits == 27
        assert qcc_pass.last_result is not None
        assert qcc_pass.last_result.is_legal is True


def _strip_measures_and_barriers(qc: QuantumCircuit) -> tuple[QuantumCircuit, dict[int, int]]:
    """Extracts pure unitary circuit and `{clbit_idx: qubit_idx}` map from a circuit."""
    unitary = QuantumCircuit(qc.num_qubits)
    unitary.global_phase = qc.global_phase
    c_to_q: dict[int, int] = {}
    q_idx = {q: i for i, q in enumerate(qc.qubits)}
    c_idx = {c: i for i, c in enumerate(qc.clbits)}
    for inst in qc.data:
        name = inst.operation.name
        if name == "barrier":
            continue
        if name == "measure":
            c_to_q[c_idx[inst.clbits[0]]] = q_idx[inst.qubits[0]]
            continue
        unitary.append(inst.operation, [q_idx[q] for q in inst.qubits])
    return unitary, c_to_q


def _marginal_clbit_probs(qc: QuantumCircuit) -> dict[str, float]:
    """Computes exact computational-basis probabilities for classical bits from Statevector."""
    unitary, c_to_q = _strip_measures_and_barriers(qc)
    sv = Statevector.from_instruction(unitary).data
    probs = np.abs(sv) ** 2
    n_c = qc.num_clbits
    dist: dict[str, float] = {}
    for basis_idx, p in enumerate(probs):
        if p < 1e-15:
            continue
        c_bits = ["0"] * n_c
        for ci, qi in c_to_q.items():
            if (basis_idx >> qi) & 1:
                c_bits[n_c - 1 - ci] = "1"
        key = "".join(c_bits)
        dist[key] = dist.get(key, 0.0) + float(p)
    return dist


def _compact_active_clbit_probs(qc: QuantumCircuit, max_sv_qubits: int = 10) -> dict[str, float]:
    """Computes exact classical-bit probabilities without allocating 2^27 statevectors.

    When `qc.num_qubits > max_sv_qubits`, asserts that zero gates act on untouched ancillas
    (ADR-0001 clean |0> policy) and compacts only active physical qubits into a small circuit.
    """
    if qc.num_qubits <= max_sv_qubits:
        return _marginal_clbit_probs(qc)

    unitary_full, c_to_q = _strip_measures_and_barriers(qc)
    q_idx = {q: i for i, q in enumerate(unitary_full.qubits)}
    active = sorted(
        {q_idx[q] for inst in unitary_full.data for q in inst.qubits} | set(c_to_q.values())
    )
    assert len(active) <= max_sv_qubits, f"too many active qubits: {len(active)}"
    remap = {old: new for new, old in enumerate(active)}
    compact = QuantumCircuit(len(active))
    compact.global_phase = unitary_full.global_phase
    for inst in unitary_full.data:
        compact.append(inst.operation, [remap[q_idx[q]] for q in inst.qubits])

    sv = Statevector.from_instruction(compact).data
    probs = np.abs(sv) ** 2
    n_c = qc.num_clbits
    dist: dict[str, float] = {}
    for basis_idx, p in enumerate(probs):
        if p < 1e-15:
            continue
        c_bits = ["0"] * n_c
        for ci, old_qi in c_to_q.items():
            if (basis_idx >> remap[old_qi]) & 1:
                c_bits[n_c - 1 - ci] = "1"
        key = "".join(c_bits)
        dist[key] = dist.get(key, 0.0) + float(p)
    return dist


def test_sprint1_unstripped_terminal_measure_routing_and_probabilities():
    # 1. Bell (2q)
    bell = QuantumCircuit(2)
    bell.h(0)
    bell.cx(0, 1)
    bell.measure_all()

    # 2. GHZ (5q) — exact Bug B reproducer on heavy_hex_27
    ghz5 = QuantumCircuit(5)
    ghz5.h(0)
    for i in range(4):
        ghz5.cx(i, i + 1)
    ghz5.measure_all()

    # 3. Asymmetric 5q routed circuit (non-trivial probabilities across |01011> etc.)
    asym5 = QuantumCircuit(5, 5)
    asym5.x(0)
    asym5.x(1)
    asym5.x(3)
    asym5.ry(0.65, 2)
    asym5.cx(0, 4)
    asym5.cx(2, 4)
    asym5.cx(1, 3)
    asym5.barrier()
    for i in range(5):
        asym5.measure(i, i)

    cases = [
        ("bell_hh27", bell, "heavy_hex_27", 27),
        ("ghz5_linear", ghz5, "linear", 5),
        ("ghz5_hh27", ghz5, "heavy_hex_27", 27),
        ("asym5_linear", asym5, "linear", 5),
        ("asym5_hh27", asym5, "heavy_hex_27", 27),
    ]
    for label, qc, preset, expected_phys in cases:
        ref_dist = _marginal_clbit_probs(qc)
        for opt in (0, 1, 2, 3):
            qcc_pass = QccTranspilePass(opt_level=opt, target_preset=preset)
            pm = PassManager([qcc_pass])
            out = pm.run(qc)
            assert out.num_qubits == expected_phys, f"{label} O{opt}"
            assert qcc_pass.last_result is not None
            assert qcc_pass.last_result.is_legal is True, f"{label} O{opt}"
            assert qcc_pass.last_result.num_physical_qubits == expected_phys
            assert len(qcc_pass.property_set["layout"].get_virtual_bits()) == expected_phys
            assert len(qcc_pass.property_set["final_layout"].get_virtual_bits()) == expected_phys

            out_dist = _compact_active_clbit_probs(out)
            all_keys = set(ref_dist) | set(out_dist)
            max_diff = max(abs(ref_dist.get(k, 0.0) - out_dist.get(k, 0.0)) for k in all_keys)
            assert max_diff < 1e-12, (
                f"{label} O{opt}: max_prob_diff={max_diff}, ref={ref_dist}, out={out_dist}"
            )
