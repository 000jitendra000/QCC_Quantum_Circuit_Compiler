"""Tests for Qiskit BackendV2/Target calibration ingestion and max-fidelity FFI (`V4-S03.P101`)."""

from __future__ import annotations

import math
from datetime import datetime, timezone

import numpy as np
import pytest
from qiskit import QuantumCircuit
from qiskit.circuit import Measure, Reset
from qiskit.circuit.library import CXGate, RZGate, SXGate
from qiskit.providers import QubitProperties
from qiskit.quantum_info import Statevector
from qiskit.transpiler import InstructionProperties, PassManager, Target
from qiskit.transpiler.exceptions import TranspilerError

from qcc_py import (
    QccTranspilePass,
    compile_circuit,
    compile_circuit_batched,
    compile_with_qcc,
    extract_target_from_qiskit_backend,
    extract_target_from_qiskit_target,
)
from qcc_py._qcc_py import OP_CX, OP_H


def _assert_unitary_statevector_equiv(
    logical_qc: QuantumCircuit,
    phys_qc: QuantumCircuit,
    *,
    tol: float = 1e-12,
) -> float:
    """Verify full physical statevector equivalence up to one common global phase (ADR-0001)."""
    n_log = logical_qc.num_qubits
    n_phys = phys_qc.num_qubits
    assert phys_qc.layout is not None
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

    overlap = np.vdot(expected, sv_phys)
    if abs(overlap) > 1e-15:
        phase = overlap / abs(overlap)
        max_err = float(np.max(np.abs(sv_phys - phase * expected)))
    else:
        max_err = float(np.max(np.abs(sv_phys - expected)))

    used_phys = set(int(p) for p in final_idx)
    ancilla_leak = 0.0
    for idx, amp in enumerate(sv_phys):
        for p in range(n_phys):
            if p not in used_phys and ((idx >> p) & 1):
                ancilla_leak = max(ancilla_leak, float(abs(amp)))
    assert ancilla_leak < tol, f"ADR-0001 ancilla leakage: {ancilla_leak:.3e}"
    assert max_err < tol, f"Statevector max amplitude error {max_err:.3e} >= {tol:.3e}"
    return max_err


def _make_calibrated_ring_target(
    num_qubits: int,
    *,
    edge_errors: dict[tuple[int, int], float],
    default_cx_error: float = 0.004,
    sx_error: float = 2e-4,
    ro_errors: dict[int, float] | None = None,
    t1_s: float = 150e-6,
    t2_s: float = 100e-6,
    cx_dur_s: float = 300e-9,
    sx_dur_s: float = 40e-9,
    meas_dur_s: float = 800e-9,
) -> Target:
    qprops = [
        QubitProperties(t1=t1_s, t2=t2_s, frequency=5.0e9 + 1e7 * q)
        for q in range(num_qubits)
    ]
    target = Target(num_qubits=num_qubits, qubit_properties=qprops)

    sx_map = {
        (q,): InstructionProperties(duration=sx_dur_s, error=sx_error)
        for q in range(num_qubits)
    }
    rz_map = {
        (q,): InstructionProperties(duration=0.0, error=0.0)
        for q in range(num_qubits)
    }
    meas_map = {
        (q,): InstructionProperties(
            duration=meas_dur_s,
            error=(ro_errors.get(q, 0.01) if ro_errors is not None else 0.01),
        )
        for q in range(num_qubits)
    }
    reset_map = {
        (q,): InstructionProperties(duration=500e-9, error=0.005)
        for q in range(num_qubits)
    }
    cx_map: dict[tuple[int, int], InstructionProperties] = {}
    for i in range(num_qubits):
        j = (i + 1) % num_qubits
        if i == j:
            continue
        err_fwd = edge_errors.get((i, j), edge_errors.get((j, i), default_cx_error))
        err_rev = edge_errors.get((j, i), edge_errors.get((i, j), default_cx_error))
        cx_map[(i, j)] = InstructionProperties(duration=cx_dur_s, error=err_fwd)
        cx_map[(j, i)] = InstructionProperties(duration=cx_dur_s, error=err_rev)

    target.add_instruction(SXGate(), sx_map)
    target.add_instruction(RZGate(0), rz_map)
    target.add_instruction(CXGate(), cx_map)
    target.add_instruction(Measure(), meas_map)
    target.add_instruction(Reset(), reset_map)
    return target


def _hand_calc_asap_fidelity(
    phys_qc: QuantumCircuit,
    *,
    cx_error: float,
    sx_error: float,
    ro_error: float,
    t2_us: float,
    cx_dur_ns: float,
    sx_dur_ns: float,
    meas_dur_ns: float,
) -> float:
    """Independent ASAP schedule + ADR-0010 analytical F_est reference calculation."""
    busy = [0.0] * phys_qc.num_qubits
    q_end = [0.0] * phys_qc.num_qubits
    active: set[int] = set()
    f_gate = 1.0
    f_ro = 1.0

    for inst in phys_qc.data:
        name = inst.operation.name.lower()
        qs = [phys_qc.find_bit(q).index for q in inst.qubits]
        if name == "barrier":
            continue
        if name == "rz":
            dur, err = 0.0, 0.0
        elif name == "sx":
            dur, err = sx_dur_ns, sx_error
        elif name == "cx":
            dur, err = cx_dur_ns, cx_error
        elif name == "measure":
            dur, err = meas_dur_ns, ro_error
        else:
            raise AssertionError(f"unexpected op '{name}'")

        start = max((q_end[q] for q in qs), default=0.0)
        end = start + dur
        for q in qs:
            q_end[q] = end
            busy[q] += dur
            active.add(q)
        if name == "measure":
            f_ro *= 1.0 - err
        else:
            f_gate *= 1.0 - err

    makespan = max(q_end, default=0.0)
    t2_ns = t2_us * 1_000.0
    f_dec = 1.0
    for q in active:
        idle = max(0.0, makespan - busy[q])
        f_dec *= math.exp(-idle / t2_ns)
    return f_gate * f_ro * f_dec


def test_unit_conversions_and_exact_estimated_fidelity() -> None:
    target = Target(
        num_qubits=2,
        qubit_properties=[
            QubitProperties(t1=150e-6, t2=100e-6, frequency=5.1e9),
            QubitProperties(t1=150e-6, t2=100e-6, frequency=5.2e9),
        ],
    )
    target.add_instruction(
        SXGate(),
        {
            (0,): InstructionProperties(duration=40e-9, error=1e-4),
            (1,): InstructionProperties(duration=40e-9, error=1e-4),
        },
    )
    target.add_instruction(
        RZGate(0),
        {
            (0,): InstructionProperties(duration=0.0, error=0.0),
            (1,): InstructionProperties(duration=0.0, error=0.0),
        },
    )
    target.add_instruction(
        CXGate(),
        {
            (0, 1): InstructionProperties(duration=300e-9, error=0.01),
            (1, 0): InstructionProperties(duration=300e-9, error=0.01),
        },
    )
    target.add_instruction(
        Measure(),
        {
            (0,): InstructionProperties(duration=800e-9, error=0.02),
            (1,): InstructionProperties(duration=800e-9, error=0.02),
        },
    )

    extracted = extract_target_from_qiskit_target(target, backend_name="unit_test_backend")
    assert extracted["source"] == "unit_test_backend"
    assert extracted["qubits"][0]["t1_us"] == pytest.approx(150.0, rel=1e-12)
    assert extracted["qubits"][0]["t2_us"] == pytest.approx(100.0, rel=1e-12)
    assert extracted["qubits"][0]["frequency_hz"] == pytest.approx(5.1e9, rel=1e-12)
    assert extracted["qubits"][0]["frequency_ghz"] == pytest.approx(5.1, rel=1e-12)
    assert extracted["qubits"][0]["readout_duration_ns"] == pytest.approx(800.0, rel=1e-12)
    assert extracted["qubits"][0]["readout_error"] == pytest.approx(0.02, rel=1e-12)

    tuple_map = {(t["op"], tuple(t["qubits"])): t for t in extracted["tuples"]}
    assert tuple_map[("cx", (0, 1))]["duration_ns"] == pytest.approx(300.0, rel=1e-12)
    assert tuple_map[("cx", (0, 1))]["error"] == pytest.approx(0.01, rel=1e-12)
    assert tuple_map[("sx", (0,))]["duration_ns"] == pytest.approx(40.0, rel=1e-12)
    assert tuple_map[("measure", (0,))]["duration_ns"] == pytest.approx(800.0, rel=1e-12)

    qc = QuantumCircuit(2, 2)
    qc.h(0)
    qc.cx(0, 1)
    qc.measure([0, 1], [0, 1])

    qcc_pass = QccTranspilePass(target=target, opt_level=2)
    phys_qc = PassManager([qcc_pass]).run(qc)
    res = qcc_pass.last_result
    assert res is not None
    assert res.estimated_fidelity is not None

    expected_f = _hand_calc_asap_fidelity(
        phys_qc,
        cx_error=0.01,
        sx_error=1e-4,
        ro_error=0.02,
        t2_us=100.0,
        cx_dur_ns=300.0,
        sx_dur_ns=40.0,
        meas_dur_ns=800.0,
    )
    assert res.estimated_fidelity == pytest.approx(expected_f, abs=1e-12)


def test_none_preservation_and_fail_closed_max_fidelity() -> None:
    partial_target = Target(
        num_qubits=2,
        qubit_properties=[
            QubitProperties(t1=150e-6, t2=None, frequency=None),
            QubitProperties(t1=None, t2=None, frequency=None),
        ],
    )
    partial_target.add_instruction(
        SXGate(),
        {
            (0,): InstructionProperties(duration=None, error=None),
            (1,): InstructionProperties(duration=40e-9, error=None),
        },
    )
    partial_target.add_instruction(RZGate(0), {(0,): None, (1,): None})
    partial_target.add_instruction(
        CXGate(),
        {
            (0, 1): InstructionProperties(duration=300e-9, error=None),
            (1, 0): InstructionProperties(duration=300e-9, error=None),
        },
    )

    extracted = extract_target_from_qiskit_target(partial_target)
    assert extracted["qubits"][0]["t1_us"] == pytest.approx(150.0, rel=1e-12)
    assert extracted["qubits"][0]["t2_us"] is None
    assert extracted["qubits"][0]["frequency_hz"] is None
    assert extracted["qubits"][0]["frequency_ghz"] is None
    assert extracted["qubits"][0]["readout_error"] is None
    assert extracted["qubits"][0]["readout_duration_ns"] is None
    assert 1 not in extracted["qubits"]

    tuple_map = {(t["op"], tuple(t["qubits"])): t for t in extracted["tuples"]}
    assert tuple_map[("cx", (0, 1))]["duration_ns"] == pytest.approx(300.0, rel=1e-12)
    assert tuple_map[("cx", (0, 1))]["error"] is None
    assert ("sx", (0,)) not in tuple_map

    qc = QuantumCircuit(2)
    qc.h(0)
    qc.cx(0, 1)

    # min-swaps succeeds truthfully with estimated_fidelity=None
    p_min = QccTranspilePass(target=partial_target, routing_objective="min-swaps")
    PassManager([p_min]).run(qc)
    assert p_min.last_result is not None
    assert p_min.last_result.estimated_fidelity is None

    # max-fidelity fails closed on partial target (missing CX errors)
    with pytest.raises(TranspilerError, match="max-fidelity|usable|calibration"):
        compile_with_qcc(qc, target=partial_target, routing_objective="max-fidelity")

    # Direct batched call without calibration fails closed
    with pytest.raises(ValueError, match="max-fidelity|calibration|usable"):
        compile_circuit_batched(
            2,
            [OP_H, OP_CX],
            [0, 1, 3],
            [0, 0, 1],
            [0, 0, 0],
            [],
            [-1, -1],
            [],
            [(0, 1)],
            2,
            routing_objective="max-fidelity",
        )

    # Uncalibrated compile_circuit returns estimated_fidelity=None
    uncal = compile_circuit(2, [("h", [0], []), ("cx", [0, 1], [])], [(0, 1)], 2)
    assert uncal.estimated_fidelity is None


def test_disabled_and_faulty_qubits_excluded() -> None:
    target = _make_calibrated_ring_target(6, edge_errors={})

    class _MockProperties:
        last_update_date = datetime(2026, 12, 19, 12, 0, tzinfo=timezone.utc)

        @staticmethod
        def faulty_qubits() -> list[int]:
            return [2]

    class _MockBackend:
        name = "mock_faulty_6q"

        def __init__(self, tgt: Target) -> None:
            self.target = tgt

        @staticmethod
        def properties() -> _MockProperties:
            return _MockProperties()

    extracted = extract_target_from_qiskit_backend(_MockBackend(target))
    assert extracted["source"] == "mock_faulty_6q"
    assert extracted["timestamp_utc"] == "2026-12-19T12:00:00+00:00"
    assert extracted["disabled_qubits"] == [2]
    assert 2 not in extracted["qubits"]
    assert all(2 not in e for e in extracted["coupling_edges"])
    assert all(2 not in t["qubits"] for t in extracted["tuples"])

    # Compile a 4-qubit circuit passing the extracted calibration (faulty qubit 2 excluded)
    qc = QuantumCircuit(4)
    qc.h(0)
    qc.cx(0, 1)
    qc.cx(1, 2)
    qc.cx(2, 3)
    qcc_pass = QccTranspilePass(target=target, calibration=extracted, opt_level=2)
    phys_qc = PassManager([qcc_pass]).run(qc)
    assert qcc_pass.last_result is not None
    assert 2 not in qcc_pass.last_result.initial_layout
    assert 2 not in qcc_pass.last_result.final_layout
    for inst in phys_qc.data:
        qs = [phys_qc.find_bit(q).index for q in inst.qubits]
        assert 2 not in qs
    _assert_unitary_statevector_equiv(qc, phys_qc, tol=1e-12)

    # Backend without .target fails closed
    class _NoTargetBackend:
        name = "broken"
        target = None

    with pytest.raises(ValueError, match="target"):
        extract_target_from_qiskit_backend(_NoTargetBackend())


def test_noisy_12q_target_max_fidelity_beats_min_swaps_and_matches_statevector() -> None:
    # 12-qubit ring matching Phase 100 asymmetry: qubits 0..4 are noisy, qubits 6..11 are clean.
    edge_errors: dict[tuple[int, int], float] = {}
    for i in range(12):
        j = (i + 1) % 12
        if i in {0, 1, 2, 3, 4}:
            edge_errors[(i, j)] = 0.08
        else:
            edge_errors[(i, j)] = 0.001
    ro_errors = {q: (0.12 if q in {0, 1, 2, 3, 4} else 0.002) for q in range(12)}

    noisy_target = _make_calibrated_ring_target(
        12,
        edge_errors=edge_errors,
        ro_errors=ro_errors,
        t1_s=150e-6,
        t2_s=100e-6,
    )

    # Unitary 6-qubit circuit verified by Qiskit Statevector (< 1e-12, ADR-0001 clean ancillas)
    qc = QuantumCircuit(6)
    qc.h(0)
    for i in range(5):
        qc.cx(i, i + 1)
    qc.cx(0, 5)
    qc.rz(0.37, 2)
    qc.cx(5, 2)
    qc.cx(1, 4)

    p_min = QccTranspilePass(
        target=noisy_target,
        opt_level=2,
        routing_candidates=1,
        routing_objective="min-swaps",
    )
    phys_min = PassManager([p_min]).run(qc)

    p_fid = QccTranspilePass(
        target=noisy_target,
        opt_level=2,
        routing_candidates=4,
        routing_objective="max-fidelity",
    )
    phys_fid = PassManager([p_fid]).run(qc)

    assert p_min.last_result is not None
    assert p_fid.last_result is not None
    f_min = p_min.last_result.estimated_fidelity
    f_fid = p_fid.last_result.estimated_fidelity
    assert f_min is not None and f_fid is not None
    assert f_fid > f_min, f"expected max-fidelity ({f_fid:.6f}) > min-swaps ({f_min:.6f})"

    err_min = _assert_unitary_statevector_equiv(qc, phys_min, tol=1e-12)
    err_fid = _assert_unitary_statevector_equiv(qc, phys_fid, tol=1e-12)
    print(
        f"\n[12q noisy ring] min-swaps F={f_min:.6f} (sv_err={err_min:.2e}) "
        f"vs max-fidelity(B=4) F={f_fid:.6f} (sv_err={err_fid:.2e}) "
        f"delta={f_fid - f_min:+.6f}"
    )

    # Also confirm B=1 single-candidate max-fidelity path activates fidelity_aware and stays exact
    p_fid1 = QccTranspilePass(
        target=noisy_target,
        opt_level=2,
        routing_candidates=1,
        routing_objective="max-fidelity",
    )
    phys_fid1 = PassManager([p_fid1]).run(qc)
    assert p_fid1.last_result is not None
    assert p_fid1.last_result.estimated_fidelity is not None
    assert p_fid1.last_result.estimated_fidelity > f_min
    _assert_unitary_statevector_equiv(qc, phys_fid1, tol=1e-12)


def test_malformed_calibration_rejected_with_value_error() -> None:
    base_ops = [("h", [0], []), ("cx", [0, 1], [])]
    bad_payloads = [
        {"tuples": [{"op": "cx", "qubits": [0, 1], "error": 1.5}]},
        {"tuples": [{"op": "cx", "qubits": [0, 1], "error": -0.01}]},
        {"tuples": [{"op": "cx", "qubits": [0, 1], "error": float("nan")}]},
        {"tuples": [{"op": "cx", "qubits": [0, 1], "duration_ns": -5.0}]},
        {"qubits": {0: {"t1_us": -10.0}}},
        {"qubits": {0: {"t2_us": 0.0}}},
        {"qubits": {0: {"readout_error": 1.2}}},
        {"zz_crosstalk_hz": {(0, 0): 100.0}},
        {"zz_crosstalk_hz": {(0, 1): float("inf")}},
        {"qubits": {9: {"t1_us": 100.0}}},
    ]
    for bad in bad_payloads:
        with pytest.raises(ValueError):
            compile_circuit(2, base_ops, [(0, 1)], 2, calibration=bad)


def test_global_qargs_none_and_zz_crosstalk_canonicalization() -> None:
    target = Target(num_qubits=4)
    target.add_instruction(SXGate(), {None: InstructionProperties(duration=40e-9, error=2e-4)})
    target.add_instruction(RZGate(0), {None: InstructionProperties(duration=0.0, error=0.0)})
    target.add_instruction(
        CXGate(),
        {
            (0, 1): InstructionProperties(duration=300e-9, error=0.005),
            (1, 2): InstructionProperties(duration=300e-9, error=0.005),
            (2, 3): InstructionProperties(duration=300e-9, error=0.005),
        },
    )
    extracted = extract_target_from_qiskit_target(
        target,
        zz_crosstalk_hz={(3, 1): 42_000.0},
    )
    assert extracted["zz_crosstalk_hz"] == {(1, 3): 42_000.0}
    sx_qubits = sorted(t["qubits"][0] for t in extracted["tuples"] if t["op"] == "sx")
    assert sx_qubits == [0, 1, 2, 3]


def test_python_dd_xy4_on_timed_target_matches_statevector() -> None:
    target = Target(
        num_qubits=4,
        qubit_properties=[
            QubitProperties(t1=150e-6, t2=100e-6, frequency=5.0e9 + 1e7 * q)
            for q in range(4)
        ],
    )
    target.add_instruction(
        SXGate(),
        {(q,): InstructionProperties(duration=40e-9, error=2e-4) for q in range(4)},
    )
    target.add_instruction(
        RZGate(0),
        {(q,): InstructionProperties(duration=0.0, error=0.0) for q in range(4)},
    )
    cx_map: dict[tuple[int, int], InstructionProperties] = {}
    for i in range(3):
        cx_map[(i, i + 1)] = InstructionProperties(duration=300e-9, error=0.005)
        cx_map[(i + 1, i)] = InstructionProperties(duration=300e-9, error=0.005)
    target.add_instruction(CXGate(), cx_map)

    qc = QuantumCircuit(4)
    qc.h(0)
    qc.cx(0, 1)
    qc.cx(1, 2)
    qc.rz(0.37, 2)
    qc.sx(2)
    qc.cx(2, 3)
    qc.rz(0.51, 3)
    qc.sx(3)
    qc.cx(2, 3)
    qc.cx(1, 2)
    qc.rz(0.29, 0)
    qc.cx(0, 1)

    p_dd = QccTranspilePass(target=target, opt_level=2, dd_sequence="xy4")
    phys_dd = PassManager([p_dd]).run(qc)
    res = p_dd.last_result
    assert res is not None
    assert res.dd_pulses_inserted > 0
    assert res.dd_suppressed_idle_ns is not None and res.dd_suppressed_idle_ns > 0.0
    max_err = _assert_unitary_statevector_equiv(qc, phys_dd, tol=1e-12)
    print(
        f"\n[P102 Py DD-XY4] pulses={res.dd_pulses_inserted}, "
        f"suppressed_idle_ns={res.dd_suppressed_idle_ns:.1f}, sv_err={max_err:.2e}"
    )

    # Untimed target must skip DD cleanly without fabricating durations or failing.
    untimed = Target(num_qubits=4)
    untimed.add_instruction(SXGate(), {(q,): None for q in range(4)})
    untimed.add_instruction(RZGate(0), {(q,): None for q in range(4)})
    untimed.add_instruction(
        CXGate(), {(i, i + 1): None for i in range(3)} | {(i + 1, i): None for i in range(3)}
    )
    p_untimed = QccTranspilePass(target=untimed, opt_level=2, dd_sequence="xy4")
    PassManager([p_untimed]).run(qc)
    assert p_untimed.last_result is not None
    assert p_untimed.last_result.dd_pulses_inserted == 0
    assert p_untimed.last_result.dd_suppressed_idle_ns is None

    # Invalid dd_sequence fails closed.
    with pytest.raises(TranspilerError, match="dd_sequence"):
        compile_with_qcc(qc, target=target, dd_sequence="invalid_dd")


def _build_noisy_qiskit_target_from_preset(
    preset: str,
    *,
    noisy_cutoff: int,
    include_t1_t2: bool = False,
) -> Target:
    import sys

    sys.path.insert(0, "tools/independent_oracle/benchmarks")
    import s09_suite
    from qiskit.circuit.library import CZGate, Measure, RZZGate, XGate

    num_q, edges, basis, is_heron = s09_suite._undirected_edges_for_preset(preset)
    qprops = (
        [QubitProperties(t1=150e-6, t2=100e-6, frequency=5.0e9 + 1e7 * q) for q in range(num_q)]
        if include_t1_t2
        else None
    )
    target = Target(num_qubits=num_q, qubit_properties=qprops)
    target.add_instruction(
        RZGate(0),
        {(q,): InstructionProperties(duration=0.0, error=None) for q in range(num_q)},
    )
    target.add_instruction(
        SXGate(),
        {
            (q,): InstructionProperties(
                duration=40e-9,
                error=0.005 if q < noisy_cutoff else 0.0003,
            )
            for q in range(num_q)
        },
    )
    target.add_instruction(
        XGate(),
        {
            (q,): InstructionProperties(
                duration=40e-9,
                error=0.005 if q < noisy_cutoff else 0.0003,
            )
            for q in range(num_q)
        },
    )
    target.add_instruction(
        Measure(),
        {
            (q,): InstructionProperties(
                duration=800e-9,
                error=0.08 if q < noisy_cutoff else 0.01,
            )
            for q in range(num_q)
        },
    )
    if is_heron:
        cz_map: dict[tuple[int, int], InstructionProperties] = {}
        rzz_map: dict[tuple[int, int], InstructionProperties] = {}
        for u, v in edges:
            err = 0.06 if (u < noisy_cutoff or v < noisy_cutoff) else 0.003
            cz_map[(u, v)] = InstructionProperties(duration=68e-9, error=err)
            cz_map[(v, u)] = InstructionProperties(duration=68e-9, error=err)
            rzz_map[(u, v)] = InstructionProperties(duration=68e-9, error=err)
            rzz_map[(v, u)] = InstructionProperties(duration=68e-9, error=err)
        target.add_instruction(CZGate(), cz_map)
        target.add_instruction(RZZGate(0.5), rzz_map)
    else:
        cx_map = {}
        for u, v in edges:
            err = 0.06 if (u < noisy_cutoff or v < noisy_cutoff) else 0.003
            cx_map[(u, v)] = InstructionProperties(duration=300e-9, error=err)
            cx_map[(v, u)] = InstructionProperties(duration=300e-9, error=err)
        target.add_instruction(CXGate(), cx_map)
    return target


def _compute_target_esp(qc: QuantumCircuit, target: Target) -> float:
    import math

    log_infid = 0.0
    for inst in qc.data:
        name = inst.operation.name
        if name in {"barrier", "rz"}:
            continue
        qargs = tuple(qc.find_bit(q).index for q in inst.qubits)
        props = target[name].get(qargs)
        if props is None and len(qargs) == 2:
            props = target[name].get((qargs[1], qargs[0]))
        if props is not None and props.error is not None:
            e = min(max(float(props.error), 0.0), 1.0 - 1e-12)
            log_infid += -math.log(1.0 - e)
    return math.exp(-log_infid)


def _assert_active_statevector_equiv(
    logical_qc: QuantumCircuit,
    phys_qc: QuantumCircuit,
    final_idx: list[int],
    *,
    tol: float = 1e-12,
) -> float:
    """Verify unitary statevector equivalence on active physical qubits (plus zero ops on ancillas)."""
    n_log = logical_qc.num_qubits
    active_set = sorted({phys_qc.find_bit(q).index for inst in phys_qc.data for q in inst.qubits})
    assert set(final_idx).issubset(set(active_set))
    assert len(active_set) <= 14, f"too many active qubits for dense SV check: {len(active_set)}"
    remap = {p: i for i, p in enumerate(active_set)}
    sub = QuantumCircuit(len(active_set))
    sub.global_phase = phys_qc.global_phase
    for inst in phys_qc.data:
        if inst.operation.name == "barrier":
            continue
        sub.append(inst.operation, [sub.qubits[remap[phys_qc.find_bit(q).index]] for q in inst.qubits])

    sv_log = Statevector.from_instruction(logical_qc).data
    sv_phys = Statevector.from_instruction(sub).data
    expected = np.zeros(1 << len(active_set), dtype=complex)
    for x in range(1 << n_log):
        p_idx = 0
        for q_i in range(n_log):
            if (x >> q_i) & 1:
                p_idx |= 1 << remap[int(final_idx[q_i])]
        expected[p_idx] = sv_log[x]

    overlap = np.vdot(expected, sv_phys)
    if abs(overlap) > 1e-15:
        sv_phys = sv_phys * (overlap.conjugate() / abs(overlap))
    err = float(np.max(np.abs(expected - sv_phys)))
    assert err < tol, f"active statevector mismatch: {err:.3e}"
    return err


def test_sprint4_noisy_heavy_hex_27_vf2_post_layout_and_measurement_layout() -> None:
    from qiskit.circuit.library import QFTGate

    target = _build_noisy_qiskit_target_from_preset("heavy_hex_27", noisy_cutoff=12)

    # 1. GHZ-6 with terminal measurements verifying TranspileLayout + bitstring probabilities
    qc_meas = QuantumCircuit(6, 6)
    qc_meas.h(0)
    for i in range(5):
        qc_meas.cx(i, i + 1)
    qc_meas.measure(range(6), range(6))

    p_hop = QccTranspilePass(target=target, opt_level=2, routing_objective="min-swaps")
    out_hop = PassManager([p_hop]).run(qc_meas)

    p_cal = QccTranspilePass(target=target, opt_level=2, routing_objective="max-fidelity")
    out_cal = PassManager([p_cal]).run(qc_meas)

    esp_hop = _compute_target_esp(out_hop, target)
    esp_cal = _compute_target_esp(out_cal, target)
    assert esp_cal > esp_hop, f"expected cal ESP {esp_cal:.6f} > hop ESP {esp_hop:.6f}"

    # Verify exact TranspileLayout mapping and ideal GHZ measurement probabilities
    init_layout = p_cal.property_set["layout"]
    final_layout = p_cal.property_set["final_layout"]
    assert init_layout is not None and final_layout is not None
    final_idx_ghz: list[int] = []
    for c_idx in range(6):
        p_init = init_layout[qc_meas.qubits[c_idx]]
        final_idx_ghz.append(int(final_layout[out_cal.qubits[p_init]]))
    for inst in out_cal.data:
        if inst.operation.name == "measure":
            p_idx = out_cal.find_bit(inst.qubits[0]).index
            c_idx = out_cal.find_bit(inst.clbits[0]).index
            assert p_idx >= 12, f"expected clean zone >=12, got q{p_idx}"
            assert final_idx_ghz[c_idx] == p_idx
    qc_ghz_u = qc_meas.remove_final_measurements(inplace=False)
    out_cal_u = out_cal.remove_final_measurements(inplace=False)
    _assert_active_statevector_equiv(qc_ghz_u, out_cal_u, final_idx_ghz, tol=1e-12)

    # 2. QFT-6 (SWAP-routed) beats min-swaps on ESP and matches exact Statevector
    qc_qft = QuantumCircuit(6)
    qc_qft.append(QFTGate(6), range(6))
    qc_qft = qc_qft.decompose()
    p_hop_q = QccTranspilePass(target=target, opt_level=2, routing_objective="min-swaps")
    out_hop_q = PassManager([p_hop_q]).run(qc_qft)
    p_cal_q = QccTranspilePass(target=target, opt_level=2, routing_objective="max-fidelity")
    out_cal_q = PassManager([p_cal_q]).run(qc_qft)
    assert _compute_target_esp(out_cal_q, target) > _compute_target_esp(out_hop_q, target)
    il_q = p_cal_q.property_set["layout"]
    fl_q = p_cal_q.property_set["final_layout"]
    final_idx_q = [int(fl_q[out_cal_q.qubits[il_q[qc_qft.qubits[i]]]]) for i in range(6)]
    _assert_active_statevector_equiv(qc_qft, out_cal_q, final_idx_q, tol=1e-12)


def test_sprint4_noisy_heron_133_target_cz_rzz_calibration_and_esp() -> None:
    import math

    target = _build_noisy_qiskit_target_from_preset("heavy_hex_133_fractional", noisy_cutoff=50)
    qc = QuantumCircuit(8, 8)
    qc.h(0)
    for i in range(7):
        qc.cx(i, i + 1)
    qc.measure(range(8), range(8))

    out_hop = compile_with_qcc(qc, target=target, opt_level=2, routing_objective="min-swaps")
    out_cal = compile_with_qcc(qc, target=target, opt_level=2, routing_objective="max-fidelity")
    esp_hop = _compute_target_esp(out_hop, target)
    esp_cal = _compute_target_esp(out_cal, target)
    assert esp_cal > esp_hop, f"Heron 133q cal ESP {esp_cal:.6f} must beat hop ESP {esp_hop:.6f}"
    for inst in out_cal.data:
        if inst.operation.name == "rzz":
            theta = float(inst.operation.params[0])
            assert 0.0 < theta <= math.pi / 2.0 + 1e-12

