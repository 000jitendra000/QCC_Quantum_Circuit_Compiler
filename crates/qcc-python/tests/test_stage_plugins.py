"""End-to-end tests for composable Qiskit 2.6 transpiler stage plugins (layout, routing, translation, optimization)."""

from __future__ import annotations

import math

import pytest
from qiskit import QuantumCircuit, transpile
from qiskit.circuit import Parameter
from qiskit.circuit.library import (
    CXGate,
    CZGate,
    ECRGate,
    Measure,
    QFTGate,
    Reset,
    RXGate,
    RXXGate,
    RZGate,
    RZZGate,
    SXGate,
    XGate,
    iSwapGate,
)
from qiskit.primitives import StatevectorSampler
from qiskit.quantum_info import Operator, Statevector
from qiskit.transpiler import CouplingMap, Layout, PassManager, Target
from qiskit.transpiler.preset_passmanagers.plugin import list_stage_plugins

import qcc_py
from qcc_py import (
    QccLayoutPass,
    QccLayoutStagePlugin,
    QccOptimizationPass,
    QccOptimizationStagePlugin,
    QccRoutingStagePlugin,
    QccTranslationPass,
    QccTranslationStagePlugin,
    compute_layout_batched,
    optimize_physical_circuit_batched,
    translate_circuit_batched,
)
from qcc_py._qcc_py import OP_CX, OP_H, OP_RZ, OP_SWAP, OP_X


def _build_vendor_target(
    num_qubits: int,
    edges: list[tuple[int, int]],
    two_q_kind: str,
    *,
    directed: bool = False,
    with_x: bool = True,
    with_rx: bool = False,
) -> Target:
    """Build a realistic Qiskit Target for a given vendor native basis and coupling topology."""
    t = Target(num_qubits=num_qubits)
    q1_props = {(i,): None for i in range(num_qubits)}
    theta = Parameter("theta")
    t.add_instruction(RZGate(theta), q1_props)
    t.add_instruction(SXGate(), q1_props)
    if with_x:
        t.add_instruction(XGate(), q1_props)
    if with_rx:
        t.add_instruction(RXGate(theta), q1_props)
    t.add_instruction(Measure(), q1_props)
    t.add_instruction(Reset(), q1_props)

    edge_props: dict[tuple[int, int], None] = {}
    for u, v in edges:
        edge_props[(u, v)] = None
        if not directed:
            edge_props[(v, u)] = None

    if two_q_kind == "cx":
        t.add_instruction(CXGate(), edge_props)
    elif two_q_kind == "cz":
        t.add_instruction(CZGate(), edge_props)
    elif two_q_kind == "cz_rzz":
        t.add_instruction(CZGate(), edge_props)
        t.add_instruction(RZZGate(theta), edge_props)
    elif two_q_kind == "ecr":
        t.add_instruction(ECRGate(), edge_props)
    elif two_q_kind == "iswap":
        t.add_instruction(iSwapGate(), edge_props)
    elif two_q_kind == "rxx":
        t.add_instruction(RXXGate(theta), edge_props)
    elif two_q_kind == "rzz":
        t.add_instruction(RZZGate(theta), edge_props)
    else:
        raise ValueError(f"Unknown two_q_kind: {two_q_kind}")
    return t


def _grid_edges(rows: int, cols: int) -> list[tuple[int, int]]:
    edges: list[tuple[int, int]] = []
    for r in range(rows):
        for c in range(cols):
            u = r * cols + c
            if c + 1 < cols:
                edges.append((u, u + 1))
            if r + 1 < rows:
                edges.append((u, (r + 1) * cols + c))
    return edges


def _kings_edges(rows: int, cols: int) -> list[tuple[int, int]]:
    edges = _grid_edges(rows, cols)
    for r in range(rows - 1):
        for c in range(cols - 1):
            edges.append((r * cols + c, (r + 1) * cols + c + 1))
            edges.append((r * cols + c + 1, (r + 1) * cols + c))
    return edges


def _all_to_all_edges(n: int) -> list[tuple[int, int]]:
    return [(i, j) for i in range(n) for j in range(i + 1, n)]


def _assert_target_legal(qc: QuantumCircuit, target: Target) -> None:
    """Assert every instruction in `qc` is natively supported on its exact physical qubits."""
    op_names = set(target.operation_names)
    for inst in qc.data:
        name = inst.operation.name
        if name == "barrier":
            continue
        assert name in op_names, f"Illegal gate '{name}' not in target basis {sorted(op_names)}"
        qargs = tuple(qc.find_bit(q).index for q in inst.qubits)
        assert target.instruction_supported(name, qargs), (
            f"Gate '{name}' illegal on physical qubits {qargs}"
        )


def _assert_logical_equiv(logical: QuantumCircuit, compiled: QuantumCircuit, *, tol: float = 1e-8) -> None:
    """Assert full-unitary equivalence up to one common global phase (ADR-0001 ancillas stay |0>)."""
    import numpy as np

    assert compiled.layout is not None, "Compiled circuit must expose TranspileLayout"
    n_log = logical.num_qubits
    n_phys = compiled.num_qubits
    op_orig = Operator(logical).data
    op_comp = Operator.from_circuit(compiled).data

    if n_phys == n_log:
        overlap = np.vdot(op_orig, op_comp)
        phase = overlap / abs(overlap) if abs(overlap) > 1e-15 else 1.0
        err = float(np.max(np.abs(op_comp - phase * op_orig)))
        assert err < tol, f"Unitary max error {err:.3e} >= {tol:.3e} (layout={compiled.layout})"
        return

    # Ancilla-padded circuit: embed logical unitary with ancillas fixed to |0> and check
    # every logical input column (all 2^n_log columns) plus zero ancilla leakage.
    final_idx = compiled.layout.final_index_layout(filter_ancillas=True)
    assert len(final_idx) == n_log
    used_phys = set(int(p) for p in final_idx)
    anc_phys = [p for p in range(n_phys) if p not in used_phys]
    expected = np.zeros((1 << n_phys, 1 << n_log), dtype=complex)
    actual = np.zeros((1 << n_phys, 1 << n_log), dtype=complex)
    for col in range(1 << n_log):
        # Input physical basis state: ancillas in |0>, logical qubits in `col`
        # Note: Operator.from_circuit(compiled) ALREADY undoes initial_layout + final_layout on
        # rows & cols in Qiskit 2.6.2, placing ancillas at bits n_log..n_phys-1.
        actual[:, col] = op_comp[:, col]
        for row in range(1 << n_log):
            expected[row, col] = op_orig[row, col]

    overlap = np.vdot(expected, actual)
    phase = overlap / abs(overlap) if abs(overlap) > 1e-15 else 1.0
    err = float(np.max(np.abs(actual - phase * expected)))
    assert err < tol, (
        f"Ancilla-padded unitary max error {err:.3e} >= {tol:.3e} "
        f"(n_log={n_log}, n_phys={n_phys}, anc={anc_phys}, layout={compiled.layout})"
    )


def _sample_counts(qc: QuantumCircuit, *, shots: int = 4096, seed: int = 1234) -> dict[str, int]:
    sampler = StatevectorSampler(seed=seed)
    job = sampler.run([qc], shots=shots)
    pub = job.result()[0]
    creg_name = next(iter(pub.data))
    return getattr(pub.data, creg_name).get_counts()


def _make_sample_circuit(n: int = 4) -> QuantumCircuit:
    qc = QuantumCircuit(n)
    qc.h(0)
    qc.rx(0.37, 1)
    qc.ry(-0.51, 2)
    qc.cx(0, n - 1)
    qc.cp(math.pi / 4.0, 1, 2)
    qc.cx(2, 0)
    if n > 3:
        qc.cz(1, 3)
    qc.t(0)
    qc.s(2)
    return qc


# ============================================================================
# 1. Plugin Discovery & Entry Points
# ============================================================================


def test_stage_plugins_registered_in_qiskit():
    for stage in ("layout", "routing", "translation", "optimization"):
        plugins = list_stage_plugins(stage)
        assert "qcc" in plugins, f"Expected 'qcc' in {stage} plugins, got {plugins}"
    assert issubclass(QccLayoutStagePlugin, object)
    assert issubclass(QccRoutingStagePlugin, object)
    assert issubclass(QccTranslationStagePlugin, object)
    assert issubclass(QccOptimizationStagePlugin, object)


# ============================================================================
# 2. Direct Single-Stage Rust FFI Contracts
# ============================================================================


def test_direct_single_stage_ffi_contracts():
    # Build a small 3q circuit: h q[0]; cx q[0], q[2]; rz(0.5) q[1]; swap q[0], q[1]
    op_codes = [OP_H, OP_CX, OP_RZ, OP_SWAP]
    qubit_offsets = [0, 1, 3, 4, 6]
    qubits = [0, 0, 2, 1, 0, 1]
    param_offsets = [0, 0, 0, 1, 1]
    params = [0.5]
    clbit_targets = [-1, -1, -1, -1]
    edges = [(0, 1), (1, 2), (2, 3)]

    # compute_layout_batched: injective, no gate rewrites
    l_o0 = compute_layout_batched(
        3, op_codes, qubit_offsets, qubits, param_offsets, params, clbit_targets, [], edges, 4, opt_level=0
    )
    assert l_o0 == [0, 1, 2]
    l_o2 = compute_layout_batched(
        3, op_codes, qubit_offsets, qubits, param_offsets, params, clbit_targets, [], edges, 4, opt_level=2
    )
    assert len(l_o2) == 3
    assert len(set(l_o2)) == 3
    assert all(0 <= p < 4 for p in l_o2)

    # translate_circuit_batched: 0 SWAPs, zero permutation
    tr_codes = [OP_H, OP_CX, OP_RZ, OP_CX]
    tr_qoff = [0, 1, 3, 4, 6]
    tr_qs = [0, 0, 1, 2, 1, 0]  # directed edge (1, 0) reversed vs (0, 1)
    tr_poff = [0, 0, 0, 1, 1]
    tr_res = translate_circuit_batched(
        3, tr_codes, tr_qoff, tr_qs, tr_poff, params, [-1, -1, -1, -1], [], [(0, 1), (1, 2)], 3,
        directed_coupling=True, basis_mode="cx",
    )
    assert tr_res.router_swaps_inserted == 0
    assert tr_res.initial_layout == [0, 1, 2]
    assert tr_res.final_layout == [0, 1, 2]
    assert tr_res.is_legal is True

    # optimize_physical_circuit_batched: cancels inverse X·X and keeps layout identity + 0 SWAPs
    opt_codes = [OP_X, OP_X, OP_CX, OP_CX]
    opt_qoff = [0, 1, 2, 4, 6]
    opt_qs = [0, 0, 0, 1, 0, 1]
    opt_poff = [0, 0, 0, 0, 0]
    opt_res = optimize_physical_circuit_batched(
        3, opt_codes, opt_qoff, opt_qs, opt_poff, [], [-1, -1, -1, -1], [], [(0, 1), (1, 2)], 3,
        opt_level=2, basis_mode="cx",
    )
    assert opt_res.router_swaps_inserted == 0
    assert opt_res.initial_layout == [0, 1, 2]
    assert opt_res.final_layout == [0, 1, 2]
    assert opt_res.gate_count == 0
    assert opt_res.is_legal is True


# ============================================================================
# 3. All-QCC 4-Stage Pipeline Across O0..O3 and Multi-Vendor Targets
# ============================================================================


@pytest.mark.parametrize("opt_level", [0, 1, 2, 3])
def test_all_qcc_stages_across_opt_levels_linear_cx(opt_level: int):
    qc = _make_sample_circuit(4)
    target = _build_vendor_target(5, [(0, 1), (1, 2), (2, 3), (3, 4)], "cx", directed=True)
    tc = transpile(
        qc,
        target=target,
        optimization_level=opt_level,
        layout_method="qcc",
        routing_method="qcc",
        translation_method="qcc",
        optimization_method="qcc",
        seed_transpiler=42,
    )
    _assert_target_legal(tc, target)
    _assert_logical_equiv(qc, tc)


@pytest.mark.parametrize(
    ("name", "num_q", "edges", "kind", "directed", "with_rx"),
    [
        ("ibm_cx_dir", 5, [(0, 1), (1, 2), (2, 3), (3, 4)], "cx", True, False),
        ("ibm_ecr_dir", 5, [(0, 1), (1, 2), (2, 3), (3, 4)], "ecr", True, False),
        ("ibm_heron_cz_rzz", 5, [(0, 1), (1, 2), (2, 3), (3, 4)], "cz_rzz", False, True),
        ("google_grid_cz", 6, _grid_edges(2, 3), "cz", False, False),
        ("google_grid_iswap", 6, _grid_edges(2, 3), "iswap", False, True),
        ("ion_rxx", 4, _all_to_all_edges(4), "rxx", False, True),
        ("ion_rzz", 4, _all_to_all_edges(4), "rzz", False, True),
        ("neutral_atom_kings_cz", 6, _kings_edges(2, 3), "cz", False, False),
    ],
)
def test_all_qcc_stages_multi_vendor_targets(
    name: str,
    num_q: int,
    edges: list[tuple[int, int]],
    kind: str,
    directed: bool,
    with_rx: bool,
):
    qc = _make_sample_circuit(4)
    target = _build_vendor_target(
        num_q, edges, kind, directed=directed, with_x=True, with_rx=with_rx
    )
    tc = transpile(
        qc,
        target=target,
        optimization_level=2,
        layout_method="qcc",
        routing_method="qcc",
        translation_method="qcc",
        optimization_method="qcc",
        seed_transpiler=42,
    )
    _assert_target_legal(tc, target)
    _assert_logical_equiv(qc, tc, tol=1e-7)


# ============================================================================
# 4. Cross-Stage Mix-and-Match Composability
# ============================================================================


@pytest.mark.parametrize(
    ("layout_m", "routing_m", "translation_m", "opt_m"),
    [
        ("qcc", "sabre", "default", "default"),
        ("dense", "qcc", "default", "default"),
        ("sabre", "qcc", "default", "default"),
        ("trivial", "qcc", "default", "default"),
        ("default", "sabre", "qcc", "default"),
        ("default", "sabre", "default", "qcc"),
        ("qcc", "qcc", "default", "qcc"),
        ("dense", "qcc", "qcc", "qcc"),
    ],
)
def test_cross_stage_composability(layout_m: str, routing_m: str, translation_m: str, opt_m: str):
    qc = _make_sample_circuit(4)
    target = _build_vendor_target(5, [(0, 1), (1, 2), (2, 3), (3, 4)], "cx", directed=False)
    tc = transpile(
        qc,
        target=target,
        optimization_level=2,
        layout_method=layout_m,
        routing_method=routing_m,
        translation_method=translation_m,
        optimization_method=opt_m,
        seed_transpiler=7,
    )
    _assert_target_legal(tc, target)
    _assert_logical_equiv(qc, tc)


def test_translation_stage_plugin_with_basis_gates_only():
    qc = _make_sample_circuit(3)
    tc = transpile(
        qc,
        basis_gates=["rz", "sx", "x", "cx"],
        translation_method="qcc",
        optimization_level=1,
    )
    allowed = {"rz", "sx", "x", "cx", "barrier"}
    assert all(inst.operation.name in allowed for inst in tc.data)
    assert Operator(qc).equiv(Operator(tc), atol=1e-8)


def test_optimization_stage_returns_none_at_o0():
    from qiskit.transpiler.passmanager_config import PassManagerConfig

    cfg = PassManagerConfig(coupling_map=CouplingMap.from_line(4))
    assert QccOptimizationStagePlugin().pass_manager(cfg, optimization_level=0) is None
    assert QccOptimizationStagePlugin().pass_manager(cfg, optimization_level=2) is not None


# ============================================================================
# 5. Explicit Initial Layout, Virtual Permutation & Ancilla-Padded Routing
# ============================================================================


def test_explicit_initial_layout_preserved():
    qc = _make_sample_circuit(4)
    target = _build_vendor_target(5, [(0, 1), (1, 2), (2, 3), (3, 4)], "cx", directed=False)
    explicit = [3, 1, 0, 2]
    tc = transpile(
        qc,
        target=target,
        initial_layout=explicit,
        optimization_level=2,
        layout_method="qcc",
        routing_method="qcc",
        translation_method="qcc",
        optimization_method="qcc",
        seed_transpiler=42,
    )
    assert tc.layout is not None
    assert tc.layout.initial_index_layout(filter_ancillas=True) == explicit
    _assert_target_legal(tc, target)
    _assert_logical_equiv(qc, tc)


@pytest.mark.parametrize("opt_level", [2, 3])
def test_virtual_permutation_layout_preserved_with_logical_swap(opt_level: int):
    qc = QuantumCircuit(4)
    qc.h(0)
    qc.x(1)
    qc.cx(0, 3)
    qc.swap(0, 2)
    qc.cx(1, 2)
    qc.swap(1, 3)

    target = _build_vendor_target(5, [(0, 1), (1, 2), (2, 3), (3, 4)], "cx", directed=False)
    tc = transpile(
        qc,
        target=target,
        optimization_level=opt_level,
        layout_method="qcc",
        routing_method="qcc",
        translation_method="qcc",
        optimization_method="qcc",
        seed_transpiler=42,
    )
    _assert_target_legal(tc, target)
    _assert_logical_equiv(qc, tc)

    # Also verify via StatevectorSampler
    qc_m = qc.copy()
    qc_m.measure_all()
    tc_m = transpile(
        qc_m,
        target=target,
        optimization_level=opt_level,
        layout_method="qcc",
        routing_method="qcc",
        translation_method="qcc",
        optimization_method="qcc",
        seed_transpiler=42,
    )
    ref_counts = _sample_counts(qc_m, shots=4096)
    got_counts = _sample_counts(tc_m, shots=4096)
    for key in set(ref_counts) | set(got_counts):
        assert abs(ref_counts.get(key, 0) - got_counts.get(key, 0)) / 4096.0 < 0.05


def test_routing_stage_composes_existing_layout_on_ancilla_padded_circuit():
    from qiskit.transpiler.passes import SetLayout

    qc = QuantumCircuit(3)
    qc.x(0)
    qc.cx(0, 2)
    qc.measure_all()
    cm = CouplingMap.from_line(5)
    preset_layout = Layout({qc.qubits[0]: 2, qc.qubits[1]: 1, qc.qubits[2]: 4})
    qcc_route = qcc_py.QccTranspilePass(coupling_map=cm, opt_level=2, routing_stage_mode=True)
    pm = PassManager([SetLayout(preset_layout), qcc_route])
    out = pm.run(qc)
    assert out.num_qubits == 5
    final_ps_layout = pm.property_set["layout"]
    assert final_ps_layout[qc.qubits[0]] == 2
    assert final_ps_layout[qc.qubits[1]] == 1
    assert final_ps_layout[qc.qubits[2]] == 4


# ============================================================================
# 6. End-to-End StatevectorSampler (SamplerV2) Verification
# ============================================================================


def test_sampler_v2_ghz_qft_and_asymmetric_bitstrings():
    target = _build_vendor_target(6, [(0, 1), (1, 2), (2, 3), (3, 4), (4, 5)], "cx", directed=False)

    # 1. Asymmetric deterministic bitstrings: |1010> and |11001>
    for bitstring in ("1010", "11001"):
        n = len(bitstring)
        qc = QuantumCircuit(n)
        for q_idx, ch in enumerate(reversed(bitstring)):
            if ch == "1":
                qc.x(q_idx)
        qc.measure_all()
        tc = transpile(
            qc,
            target=target,
            optimization_level=2,
            layout_method="qcc",
            routing_method="qcc",
            translation_method="qcc",
            optimization_method="qcc",
            seed_transpiler=42,
        )
        _assert_target_legal(tc, target)
        counts = _sample_counts(tc, shots=1024)
        assert counts == {bitstring: 1024}, f"Expected exact {bitstring}, got {counts}"

    # 2. GHZ(4)
    ghz = QuantumCircuit(4)
    ghz.h(0)
    ghz.cx(0, 1)
    ghz.cx(1, 2)
    ghz.cx(2, 3)
    ghz.measure_all()
    tc_ghz = transpile(
        ghz,
        target=target,
        optimization_level=2,
        layout_method="qcc",
        routing_method="qcc",
        translation_method="qcc",
        optimization_method="qcc",
        seed_transpiler=42,
    )
    _assert_target_legal(tc_ghz, target)
    ghz_counts = _sample_counts(tc_ghz, shots=4096)
    assert set(ghz_counts.keys()) == {"0000", "1111"}
    assert abs(ghz_counts["0000"] - 2048) < 250

    # 3. QFT(3) prepared from |101>
    qft_qc = QuantumCircuit(3)
    qft_qc.x(0)
    qft_qc.x(2)
    qft_qc.append(QFTGate(3), [0, 1, 2])
    tc_qft = transpile(
        qft_qc,
        target=target,
        optimization_level=2,
        layout_method="qcc",
        routing_method="qcc",
        translation_method="qcc",
        optimization_method="qcc",
        seed_transpiler=42,
    )
    _assert_target_legal(tc_qft, target)
    _assert_logical_equiv(qft_qc, tc_qft)
    # Check uniform amplitude distribution on SamplerV2 too
    qft_m = qft_qc.copy()
    qft_m.measure_all()
    tc_qft_m = transpile(
        qft_m,
        target=target,
        optimization_level=2,
        layout_method="qcc",
        routing_method="qcc",
        translation_method="qcc",
        optimization_method="qcc",
        seed_transpiler=42,
    )
    counts = _sample_counts(tc_qft_m, shots=4096)
    assert len(counts) == 8
    for bs, cnt in counts.items():
        assert 380 <= cnt <= 640, f"Unexpected QFT sample count for {bs}: {cnt}"
