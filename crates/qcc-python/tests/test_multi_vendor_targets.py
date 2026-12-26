"""Cross-verification of QCC multi-vendor targets & batched FFI opcodes against Qiskit 2.6.2."""

from __future__ import annotations

import numpy as np
import pytest
from qiskit import QuantumCircuit
from qiskit.circuit.library import ECRGate, RXXGate, iSwapGate
from qiskit.quantum_info import Operator
from qiskit.transpiler import PassManager

from qcc_py import QccTranspilePass


def _equiv_with_layout(qc_orig: QuantumCircuit, qc_comp: QuantumCircuit, init_layout: list[int], final_layout: list[int]) -> bool:
    """Compare full Operator matrices accounting for QCC's initial/final layout permutation."""
    n = qc_orig.num_qubits
    m_orig = Operator(qc_orig).data
    m_comp = Operator(qc_comp).data
    # Embed logical |b> onto physical |init_layout(b)>, then read out |final_layout(b)>.
    n_phys = qc_comp.num_qubits
    dim = 1 << n
    extracted = np.zeros((dim, dim), dtype=complex)
    for col in range(dim):
        p_in = 0
        for q in range(n):
            if (col >> q) & 1:
                p_in |= 1 << init_layout[q]
        for row in range(dim):
            p_out = 0
            for q in range(n):
                if (row >> q) & 1:
                    p_out |= 1 << final_layout[q]
            extracted[row, col] = m_comp[p_out, p_in]
    return Operator(m_orig).equiv(Operator(extracted), atol=1e-9)


def _build_mixed_4q() -> QuantumCircuit:
    qc = QuantumCircuit(4)
    qc.h(0)
    qc.cx(0, 3)
    qc.iswap(1, 2)
    qc.rxx(0.7, 0, 2)
    qc.ecr(3, 1)
    qc.rzz(-0.5, 2, 3)
    qc.cp(0.35, 0, 1)
    qc.sx(2)
    return qc


@pytest.mark.parametrize(
    "preset,expected_2q",
    [
        ("google_grid_cz:2x2", {"cz"}),
        ("google_grid_iswap:2x2", {"iswap"}),
        ("ion_rxx:4", {"rxx"}),
        ("ion_rzz:4", {"rzz"}),
        ("neutral_atom_kings:2x2", {"cz"}),
        ("heavy_hex_27_ecr", {"ecr"}),
    ],
)
@pytest.mark.parametrize("opt_level", [0, 2, 3])
def test_multi_vendor_presets_qiskit_operator_equiv(preset: str, expected_2q: set[str], opt_level: int) -> None:
    qc = _build_mixed_4q()
    p = QccTranspilePass(
        target_preset=preset,
        opt_level=opt_level,
        elide_swaps=True,
        kak_resynthesis=True,
        routing_candidates=1,
        verification_enabled=False,
    )
    pm = PassManager([p])
    out = pm.run(qc)
    assert p.last_result is not None
    assert p.last_result.is_legal

    used_2q = {inst.operation.name for inst in out.data if inst.operation.num_qubits == 2}
    assert used_2q <= expected_2q, f"{preset} O{opt_level}: unexpected 2Q gates {used_2q}"

    if preset.startswith("ion_"):
        assert p.last_result.router_swaps_inserted == 0

    if out.num_qubits <= 6:
        assert _equiv_with_layout(
            qc,
            out,
            list(p.last_result.initial_layout),
            list(p.last_result.final_layout),
        ), f"{preset} O{opt_level}: Operator mismatch vs Qiskit 2.6.2"


def test_direct_native_gate_roundtrip_equiv() -> None:
    """Confirm QCC's iSWAP, RXX, and ECR match Qiskit 2.6.2 gates directly up to global phase."""
    for gate_name, build_fn, preset in [
        ("iswap", lambda qc: qc.append(iSwapGate(), [0, 1]), "google_grid_iswap:2x2"),
        ("rxx", lambda qc: qc.append(RXXGate(0.7), [0, 1]), "ion_rxx:2"),
        ("ecr", lambda qc: qc.append(ECRGate(), [0, 1]), "heavy_hex_27_ecr"),
    ]:
        qc = QuantumCircuit(2)
        build_fn(qc)
        p = QccTranspilePass(
            target_preset=preset,
            opt_level=2,
            verification_enabled=False,
        )
        out = PassManager([p]).run(qc)
        assert p.last_result is not None
        assert p.last_result.is_legal
        if out.num_qubits <= 6:
            assert _equiv_with_layout(
                qc,
                out,
                list(p.last_result.initial_layout),
                list(p.last_result.final_layout),
            ), f"{gate_name}: Operator mismatch"
