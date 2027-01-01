"""Qiskit 2.6 TransformationPass and PassManagerStagePlugin backed in-process by QCC."""

from __future__ import annotations

import math
from collections.abc import Mapping
from typing import Any, Sequence

from qiskit import QuantumCircuit, QuantumRegister
from qiskit.circuit import Barrier, ControlFlowOp, Measure, Reset
from qiskit.circuit.library import (
    CCXGate,
    CXGate,
    CZGate,
    ECRGate,
    HGate,
    IGate,
    PhaseGate,
    RXGate,
    RXXGate,
    RYGate,
    RZGate,
    RZZGate,
    SdgGate,
    SGate,
    SwapGate,
    SXdgGate,
    SXGate,
    TdgGate,
    TGate,
    UGate,
    XGate,
    YGate,
    ZGate,
    iSwapGate,
)
from qiskit.dagcircuit import DAGCircuit
from qiskit.passmanager import ConditionalController
from qiskit.transpiler import CouplingMap, Layout, PassManager, Target, TransformationPass
from qiskit.transpiler.exceptions import TranspilerError
from qiskit.transpiler.passes import HighLevelSynthesis, SetLayout
from qiskit.transpiler.passmanager_config import PassManagerConfig
from qiskit.transpiler.preset_passmanagers import common
from qiskit.transpiler.preset_passmanagers.plugin import PassManagerStagePlugin

from ._qcc_py import (
    OP_BARRIER,
    OP_CCX,
    OP_CP,
    OP_CRZ,
    OP_CS,
    OP_CSDG,
    OP_CSX,
    OP_CUSTOM,
    OP_CX,
    OP_CY,
    OP_CZ,
    OP_DCX,
    OP_ECR,
    OP_H,
    OP_ID,
    OP_ISWAP,
    OP_MEASURE,
    OP_P,
    OP_RESET,
    OP_RX,
    OP_RXX,
    OP_RY,
    OP_RYY,
    OP_RZ,
    OP_RZZ,
    OP_S,
    OP_SDG,
    OP_SWAP,
    OP_SX,
    OP_SXDG,
    OP_T,
    OP_TDG,
    OP_U,
    OP_U1,
    OP_U3,
    OP_X,
    OP_Y,
    OP_Z,
    BatchedCompileResult,
    CompiledCircuitResult,
    compile_circuit_batched,
    compute_layout_batched,
    optimize_physical_circuit_batched,
    translate_circuit_batched,
)
from .dynamic_plugin import (
    compile_dynamic_with_qcc,
    extract_dynamic_capabilities_from_target,
    run_dynamic_dag_pass,
    simulate_dynamic_with_qcc,
)
from .target_bridge import (
    calibration_has_data,
    extract_target_from_qiskit_target,
)

# O(1) gate name -> compact u16 opcode table (matches crates/qcc-python/src/ffi_buffer.rs).
_GATE_NAME_TO_OPCODE: dict[str, int] = {
    "rz": OP_RZ,
    "sx": OP_SX,
    "sxdg": OP_SXDG,
    "rx": OP_RX,
    "ry": OP_RY,
    "x": OP_X,
    "y": OP_Y,
    "z": OP_Z,
    "h": OP_H,
    "s": OP_S,
    "sdg": OP_SDG,
    "t": OP_T,
    "tdg": OP_TDG,
    "u": OP_U,
    "u3": OP_U3,
    "p": OP_P,
    "u1": OP_U1,
    "cx": OP_CX,
    "cz": OP_CZ,
    "cy": OP_CY,
    "cs": OP_CS,
    "csdg": OP_CSDG,
    "csx": OP_CSX,
    "dcx": OP_DCX,
    "iswap": OP_ISWAP,
    "rxx": OP_RXX,
    "ryy": OP_RYY,
    "ecr": OP_ECR,
    "swap": OP_SWAP,
    "rzz": OP_RZZ,
    "cp": OP_CP,
    "crz": OP_CRZ,
    "ccx": OP_CCX,
    "toffoli": OP_CCX,
    "id": OP_ID,
    "i": OP_ID,
}

# Pre-allocated immutable singleton Qiskit gate instances to avoid per-gate construction.
_SINGLETON_SX = SXGate()
_SINGLETON_SXDG = SXdgGate()
_SINGLETON_X = XGate()
_SINGLETON_Y = YGate()
_SINGLETON_Z = ZGate()
_SINGLETON_H = HGate()
_SINGLETON_S = SGate()
_SINGLETON_SDG = SdgGate()
_SINGLETON_T = TGate()
_SINGLETON_TDG = TdgGate()
_SINGLETON_ID = IGate()
_SINGLETON_CX = CXGate()
_SINGLETON_CZ = CZGate()
_SINGLETON_ECR = ECRGate()
_SINGLETON_ISWAP = iSwapGate()
_SINGLETON_SWAP = SwapGate()
_SINGLETON_CCX = CCXGate()
_SINGLETON_MEASURE = Measure()
_SINGLETON_RESET = Reset()

_OPCODE_TO_SINGLETON: dict[int, Any] = {
    OP_SX: _SINGLETON_SX,
    OP_SXDG: _SINGLETON_SXDG,
    OP_X: _SINGLETON_X,
    OP_Y: _SINGLETON_Y,
    OP_Z: _SINGLETON_Z,
    OP_H: _SINGLETON_H,
    OP_S: _SINGLETON_S,
    OP_SDG: _SINGLETON_SDG,
    OP_T: _SINGLETON_T,
    OP_TDG: _SINGLETON_TDG,
    OP_ID: _SINGLETON_ID,
    OP_CX: _SINGLETON_CX,
    OP_CZ: _SINGLETON_CZ,
    OP_ECR: _SINGLETON_ECR,
    OP_ISWAP: _SINGLETON_ISWAP,
    OP_SWAP: _SINGLETON_SWAP,
    OP_CCX: _SINGLETON_CCX,
    OP_RESET: _SINGLETON_RESET,
}

_CUSTOM_NAME_TO_SINGLETON: dict[str, Any] = {
    "sx": _SINGLETON_SX,
    "sxdg": _SINGLETON_SXDG,
    "x": _SINGLETON_X,
    "y": _SINGLETON_Y,
    "z": _SINGLETON_Z,
    "h": _SINGLETON_H,
    "s": _SINGLETON_S,
    "sdg": _SINGLETON_SDG,
    "t": _SINGLETON_T,
    "tdg": _SINGLETON_TDG,
    "id": _SINGLETON_ID,
    "i": _SINGLETON_ID,
    "cx": _SINGLETON_CX,
    "cz": _SINGLETON_CZ,
    "ecr": _SINGLETON_ECR,
    "iswap": _SINGLETON_ISWAP,
    "swap": _SINGLETON_SWAP,
    "ccx": _SINGLETON_CCX,
    "toffoli": _SINGLETON_CCX,
}


def _infer_basis_mode(
    target: Target | None,
    basis_mode: str | None,
    basis_gates: Sequence[str] | None = None,
) -> str | None:
    """Infer QCC target basis_mode from a Qiskit Target or basis_gates when not explicitly provided."""
    if basis_mode is not None:
        return str(basis_mode)
    if target is not None:
        op_names = {n.lower() for n in target.operation_names}
    elif basis_gates is not None:
        op_names = {str(n).lower() for n in basis_gates}
    else:
        return None
    if "cx" not in op_names:
        if "cz" in op_names:
            if "rzz" in op_names:
                return "heron_fractional"
            return "cz"
        if "ecr" in op_names:
            return "ecr"
        if "iswap" in op_names:
            return "iswap"
        if "rxx" in op_names:
            return "rxx"
        if "rzz" in op_names:
            return "rzz"
    return None


def _rebuild_dag_with_original_wires(
    compiled: BatchedCompileResult,
    orig_dag: DAGCircuit,
) -> DAGCircuit:
    """Reconstruct a DAG keeping `orig_dag`'s exact qubit/clbit wire objects for layout preservation."""
    out_dag = DAGCircuit()
    registered_qubits = set()
    for qreg in orig_dag.qregs.values():
        out_dag.add_qreg(qreg)
        registered_qubits.update(qreg)
    extra_qubits = [q for q in orig_dag.qubits if q not in registered_qubits]
    if extra_qubits:
        out_dag.add_qubits(extra_qubits)

    registered_clbits = set()
    for creg in orig_dag.cregs.values():
        out_dag.add_creg(creg)
        registered_clbits.update(creg)
    extra_clbits = [c for c in orig_dag.clbits if c not in registered_clbits]
    if extra_clbits:
        out_dag.add_clbits(extra_clbits)

    phys_qubits = tuple(out_dag.qubits)
    phys_clbits = tuple(out_dag.clbits)
    apply_op = out_dag.apply_operation_back

    op_codes = compiled.op_codes
    q0_arr = compiled.q0
    q1_arr = compiled.q1
    extra_q = compiled.qubits_extra
    extra_offs = compiled.extra_offsets
    param_offs = compiled.param_offsets
    params = compiled.params
    custom_names = compiled.custom_names
    custom_cursor = 0

    sx_gate = _SINGLETON_SX
    cx_gate = _SINGLETON_CX
    meas_gate = _SINGLETON_MEASURE
    rz_cls = RZGate
    rx_cls = RXGate
    ry_cls = RYGate
    rzz_cls = RZZGate
    u_cls = UGate
    p_cls = PhaseGate
    singleton_map = _OPCODE_TO_SINGLETON
    empty_cargs: tuple[Any, ...] = ()

    for i in range(len(op_codes)):
        code = op_codes[i]
        if code == OP_RZ:
            apply_op(rz_cls(params[param_offs[i]]), (phys_qubits[q0_arr[i]],), empty_cargs)
        elif code == OP_CX:
            apply_op(cx_gate, (phys_qubits[q0_arr[i]], phys_qubits[q1_arr[i]]), empty_cargs)
        elif code == OP_SX:
            apply_op(sx_gate, (phys_qubits[q0_arr[i]],), empty_cargs)
        elif code == OP_MEASURE:
            apply_op(meas_gate, (phys_qubits[q0_arr[i]],), (phys_clbits[q1_arr[i]],))
        elif code == OP_BARRIER:
            es, ee = extra_offs[i], extra_offs[i + 1]
            b_qubits = tuple(phys_qubits[extra_q[k]] for k in range(es, ee))
            apply_op(Barrier(len(b_qubits)), b_qubits, empty_cargs)
        elif code == OP_RX:
            apply_op(rx_cls(params[param_offs[i]]), (phys_qubits[q0_arr[i]],), empty_cargs)
        elif code == OP_RZZ:
            apply_op(
                rzz_cls(params[param_offs[i]]),
                (phys_qubits[q0_arr[i]], phys_qubits[q1_arr[i]]),
                empty_cargs,
            )
        elif code == OP_RXX:
            apply_op(
                RXXGate(params[param_offs[i]]),
                (phys_qubits[q0_arr[i]], phys_qubits[q1_arr[i]]),
                empty_cargs,
            )
        elif code == OP_RY:
            apply_op(ry_cls(params[param_offs[i]]), (phys_qubits[q0_arr[i]],), empty_cargs)
        elif code == OP_U or code == OP_U3:
            po = param_offs[i]
            apply_op(
                u_cls(params[po], params[po + 1], params[po + 2]),
                (phys_qubits[q0_arr[i]],),
                empty_cargs,
            )
        elif code == OP_P or code == OP_U1:
            apply_op(p_cls(params[param_offs[i]]), (phys_qubits[q0_arr[i]],), empty_cargs)
        elif code == OP_CUSTOM:
            name = custom_names[custom_cursor].lower()
            custom_cursor += 1
            inst = _CUSTOM_NAME_TO_SINGLETON.get(name)
            if inst is None:
                raise TranspilerError(f"Unexpected custom physical operation '{name}' emitted by QCC")
            qa = q0_arr[i]
            qb = q1_arr[i]
            if qb != 0xFFFFFFFF:
                apply_op(inst, (phys_qubits[qa], phys_qubits[qb]), empty_cargs)
            elif qa != 0xFFFFFFFF:
                apply_op(inst, (phys_qubits[qa],), empty_cargs)
            else:
                es, ee = extra_offs[i], extra_offs[i + 1]
                apply_op(inst, tuple(phys_qubits[extra_q[k]] for k in range(es, ee)), empty_cargs)
        else:
            inst = singleton_map.get(code)
            if inst is None:
                raise TranspilerError(f"Unexpected physical opcode {code} emitted by QCC")
            qa = q0_arr[i]
            qb = q1_arr[i]
            if qb != 0xFFFFFFFF:
                apply_op(inst, (phys_qubits[qa], phys_qubits[qb]), empty_cargs)
            elif qa != 0xFFFFFFFF:
                apply_op(inst, (phys_qubits[qa],), empty_cargs)
            else:
                es, ee = extra_offs[i], extra_offs[i + 1]
                apply_op(inst, tuple(phys_qubits[extra_q[k]] for k in range(es, ee)), empty_cargs)

    out_dag.global_phase = compiled.global_phase
    return out_dag


def _extract_coupling(
    coupling_map: CouplingMap | Sequence[tuple[int, int]] | None,
    target: Target | None,
    num_logical: int,
    disabled_qubits: set[int] | None = None,
) -> tuple[list[tuple[int, int]], int, bool]:
    """Extract coupling edges, physical qubit count, and directionality fail-closed."""
    disabled = disabled_qubits or set()
    if target is not None:
        num_physical = num_logical if target.num_qubits is None else int(target.num_qubits)
        if num_physical < num_logical:
            raise TranspilerError(
                f"Target has {num_physical} physical qubits, fewer than {num_logical} circuit qubits"
            )
        cm = target.build_coupling_map()
        if cm is None:
            edges = [
                (i, j)
                for i in range(num_physical)
                if i not in disabled
                for j in range(i + 1, num_physical)
                if j not in disabled
            ]
            return edges, num_physical, False
        raw_edges = [
            (int(e[0]), int(e[1]))
            for e in cm.get_edges()
            if int(e[0]) not in disabled and int(e[1]) not in disabled and int(e[0]) != int(e[1])
        ]
        edge_set = set(raw_edges)
        is_undirected = all((v, u) in edge_set for u, v in raw_edges)
        if is_undirected:
            canon = sorted({(min(u, v), max(u, v)) for u, v in raw_edges if u != v})
            return canon, num_physical, False
        return raw_edges, num_physical, True

    if coupling_map is not None:
        if isinstance(coupling_map, CouplingMap):
            num_physical = int(coupling_map.size())
            raw_edges = [tuple(map(int, e)) for e in coupling_map.get_edges()]
        else:
            raw_edges = [(int(u), int(v)) for u, v in coupling_map]
            max_idx = max((max(u, v) for u, v in raw_edges), default=-1)
            num_physical = max(max_idx + 1, num_logical)

        if num_physical < num_logical:
            raise TranspilerError(
                f"CouplingMap has {num_physical} physical qubits, fewer than {num_logical} circuit qubits"
            )
        edge_set = set(raw_edges)
        is_undirected = all((v, u) in edge_set for u, v in raw_edges)
        if is_undirected:
            canon = sorted({(min(u, v), max(u, v)) for u, v in raw_edges if u != v})
            return canon, num_physical, False
        return raw_edges, num_physical, True

    num_physical = max(num_logical, 1)
    edges = [(i, j) for i in range(num_physical) for j in range(i + 1, num_physical)]
    return edges, num_physical, False


def _dag_to_batched_arrays(
    dag: DAGCircuit,
) -> tuple[
    int,
    int,
    list[int],
    list[int],
    list[int],
    list[int],
    list[float],
    list[int],
    list[str],
    float,
]:
    """Convert a Qiskit DAGCircuit directly into flat batched opcode buffers (fail-closed)."""
    dag_qubits = dag.qubits
    dag_clbits = dag.clbits
    num_qubits = len(dag_qubits)
    num_clbits = len(dag_clbits)
    if num_qubits == 0:
        raise TranspilerError("QccTranspilePass requires at least 1 qubit")

    try:
        global_phase = float(dag.global_phase)
    except (TypeError, ValueError) as exc:
        raise TranspilerError(
            f"Symbolic or non-numeric global_phase '{dag.global_phase}' is unsupported by QCC"
        ) from exc
    if not math.isfinite(global_phase):
        raise TranspilerError(f"Non-finite global_phase: {global_phase}")

    # Build integer lookup tables once per circuit (avoids expensive per-operand `find_bit`).
    qubit_index = {q: i for i, q in enumerate(dag_qubits)}
    clbit_index = {c: i for i, c in enumerate(dag_clbits)}

    op_codes: list[int] = []
    qubit_offsets: list[int] = [0]
    qubits: list[int] = []
    param_offsets: list[int] = [0]
    params: list[float] = []
    clbit_targets: list[int] = []
    custom_names: list[str] = []

    append_op = op_codes.append
    append_qoff = qubit_offsets.append
    append_q = qubits.append
    extend_q = qubits.extend
    append_poff = param_offsets.append
    append_p = params.append
    append_c = clbit_targets.append
    gate_lookup = _GATE_NAME_TO_OPCODE.get
    isfinite = math.isfinite

    q_len = 0
    p_len = 0

    for node in dag.topological_op_nodes():
        op = node.op
        raw_name = op.name
        code = gate_lookup(raw_name)

        if code is not None:
            if node.cargs:
                if getattr(op, "condition", None) is not None:
                    raise TranspilerError(
                        f"Classically conditioned operation '{raw_name}' is unsupported by QCC"
                    )
                raise TranspilerError(
                    f"Unitary gate '{raw_name}' cannot carry classical bit operands"
                )
            if getattr(op, "condition", None) is not None:
                raise TranspilerError(
                    f"Classically conditioned operation '{raw_name}' is unsupported by QCC"
                )

            qargs = node.qargs
            n_q = len(qargs)
            if n_q == 1:
                append_q(qubit_index[qargs[0]])
            elif n_q == 2:
                append_q(qubit_index[qargs[0]])
                append_q(qubit_index[qargs[1]])
            else:
                extend_q(qubit_index[q] for q in qargs)
            q_len += n_q

            op_params = op.params
            if op_params:
                for p in op_params:
                    try:
                        fval = float(p)
                    except (TypeError, ValueError) as exc:
                        raise TranspilerError(
                            f"Unbound symbolic or non-numeric parameter '{p}' on gate '{raw_name}'"
                        ) from exc
                    if not isfinite(fval):
                        raise TranspilerError(
                            f"Non-finite parameter value '{fval}' on gate '{raw_name}'"
                        )
                    append_p(fval)
                p_len += len(op_params)

            append_op(code)
            append_qoff(q_len)
            append_poff(p_len)
            append_c(-1)
            continue

        # Slow path: Measure, Reset, Barrier, case-variants, ControlFlowOp, or unsupported ops.
        if isinstance(op, ControlFlowOp) or hasattr(op, "blocks"):
            raise TranspilerError(
                f"Dynamic control-flow operation '{raw_name}' is unsupported by QCC"
            )
        if getattr(op, "condition", None) is not None:
            raise TranspilerError(
                f"Classically conditioned operation '{raw_name}' is unsupported by QCC"
            )

        lname = str(raw_name).lower()
        if isinstance(op, Measure) or lname == "measure":
            if len(node.qargs) != 1 or len(node.cargs) != 1:
                raise TranspilerError(
                    f"Unsupported multi-bit measure arity: qargs={len(node.qargs)}, cargs={len(node.cargs)}"
                )
            append_q(qubit_index[node.qargs[0]])
            q_len += 1
            append_op(OP_MEASURE)
            append_qoff(q_len)
            append_poff(p_len)
            append_c(clbit_index[node.cargs[0]])
            continue

        if isinstance(op, Reset) or lname == "reset":
            for q in node.qargs:
                append_q(qubit_index[q])
                q_len += 1
                append_op(OP_RESET)
                append_qoff(q_len)
                append_poff(p_len)
                append_c(-1)
            continue

        if isinstance(op, Barrier) or lname == "barrier":
            for q in node.qargs:
                append_q(qubit_index[q])
            q_len += len(node.qargs)
            append_op(OP_BARRIER)
            append_qoff(q_len)
            append_poff(p_len)
            append_c(-1)
            continue

        lowered_code = gate_lookup(lname)
        if lowered_code is None:
            raise TranspilerError(
                f"Unsupported gate or instruction '{raw_name}' cannot be lowered by QCC"
            )
        if node.cargs:
            raise TranspilerError(
                f"Unitary gate '{raw_name}' cannot carry classical bit operands"
            )
        for q in node.qargs:
            append_q(qubit_index[q])
        q_len += len(node.qargs)
        for p in getattr(op, "params", ()):
            try:
                fval = float(p)
            except (TypeError, ValueError) as exc:
                raise TranspilerError(
                    f"Unbound symbolic or non-numeric parameter '{p}' on gate '{raw_name}'"
                ) from exc
            if not isfinite(fval):
                raise TranspilerError(f"Non-finite parameter value '{fval}' on gate '{raw_name}'")
            append_p(fval)
            p_len += 1
        append_op(lowered_code)
        append_qoff(q_len)
        append_poff(p_len)
        append_c(-1)

    return (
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
    )


def _batched_result_to_dag(compiled: BatchedCompileResult, orig_dag: DAGCircuit) -> DAGCircuit:
    """Reconstruct a Qiskit physical DAGCircuit from compact flat arrays using singleton gates."""
    phys_dag = DAGCircuit()
    phys_qreg = QuantumRegister(compiled.num_physical_qubits, "q")
    phys_dag.add_qreg(phys_qreg)

    registered_clbits = set()
    for creg in orig_dag.cregs.values():
        phys_dag.add_creg(creg)
        registered_clbits.update(creg)
    extra_clbits = [c for c in orig_dag.clbits if c not in registered_clbits]
    if extra_clbits:
        phys_dag.add_clbits(extra_clbits)

    phys_qubits = tuple(phys_dag.qubits)
    phys_clbits = tuple(phys_dag.clbits)
    apply_op = phys_dag.apply_operation_back

    op_codes = compiled.op_codes
    q0_arr = compiled.q0
    q1_arr = compiled.q1
    extra_q = compiled.qubits_extra
    extra_offs = compiled.extra_offsets
    param_offs = compiled.param_offsets
    params = compiled.params
    custom_names = compiled.custom_names
    custom_cursor = 0

    sx_gate = _SINGLETON_SX
    cx_gate = _SINGLETON_CX
    meas_gate = _SINGLETON_MEASURE
    rz_cls = RZGate
    rx_cls = RXGate
    ry_cls = RYGate
    rzz_cls = RZZGate
    u_cls = UGate
    p_cls = PhaseGate
    singleton_map = _OPCODE_TO_SINGLETON
    empty_cargs: tuple[Any, ...] = ()

    n = len(op_codes)
    for i in range(n):
        code = op_codes[i]
        # Hot path: native {rz, cx, sx} accounts for >99% of emitted physical ops.
        if code == OP_RZ:
            po = param_offs[i]
            apply_op(rz_cls(params[po]), (phys_qubits[q0_arr[i]],), empty_cargs)
        elif code == OP_CX:
            apply_op(cx_gate, (phys_qubits[q0_arr[i]], phys_qubits[q1_arr[i]]), empty_cargs)
        elif code == OP_SX:
            apply_op(sx_gate, (phys_qubits[q0_arr[i]],), empty_cargs)
        elif code == OP_MEASURE:
            apply_op(meas_gate, (phys_qubits[q0_arr[i]],), (phys_clbits[q1_arr[i]],))
        elif code == OP_BARRIER:
            es, ee = extra_offs[i], extra_offs[i + 1]
            b_qubits = tuple(phys_qubits[extra_q[k]] for k in range(es, ee))
            apply_op(Barrier(len(b_qubits)), b_qubits, empty_cargs)
        elif code == OP_RX:
            apply_op(rx_cls(params[param_offs[i]]), (phys_qubits[q0_arr[i]],), empty_cargs)
        elif code == OP_RZZ:
            apply_op(
                rzz_cls(params[param_offs[i]]),
                (phys_qubits[q0_arr[i]], phys_qubits[q1_arr[i]]),
                empty_cargs,
            )
        elif code == OP_RXX:
            apply_op(
                RXXGate(params[param_offs[i]]),
                (phys_qubits[q0_arr[i]], phys_qubits[q1_arr[i]]),
                empty_cargs,
            )
        elif code == OP_RY:
            apply_op(ry_cls(params[param_offs[i]]), (phys_qubits[q0_arr[i]],), empty_cargs)
        elif code == OP_U or code == OP_U3:
            po = param_offs[i]
            apply_op(
                u_cls(params[po], params[po + 1], params[po + 2]),
                (phys_qubits[q0_arr[i]],),
                empty_cargs,
            )
        elif code == OP_P or code == OP_U1:
            apply_op(p_cls(params[param_offs[i]]), (phys_qubits[q0_arr[i]],), empty_cargs)
        elif code == OP_CUSTOM:
            name = custom_names[custom_cursor].lower()
            custom_cursor += 1
            inst = _CUSTOM_NAME_TO_SINGLETON.get(name)
            if inst is None:
                raise TranspilerError(f"Unexpected custom physical operation '{name}' emitted by QCC")
            qa = q0_arr[i]
            qb = q1_arr[i]
            if qb != 0xFFFFFFFF:
                apply_op(inst, (phys_qubits[qa], phys_qubits[qb]), empty_cargs)
            elif qa != 0xFFFFFFFF:
                apply_op(inst, (phys_qubits[qa],), empty_cargs)
            else:
                es, ee = extra_offs[i], extra_offs[i + 1]
                apply_op(inst, tuple(phys_qubits[extra_q[k]] for k in range(es, ee)), empty_cargs)
        else:
            inst = singleton_map.get(code)
            if inst is None:
                raise TranspilerError(f"Unexpected physical opcode {code} emitted by QCC")
            qa = q0_arr[i]
            qb = q1_arr[i]
            if qb != 0xFFFFFFFF:
                apply_op(inst, (phys_qubits[qa], phys_qubits[qb]), empty_cargs)
            elif qa != 0xFFFFFFFF:
                apply_op(inst, (phys_qubits[qa],), empty_cargs)
            else:
                es, ee = extra_offs[i], extra_offs[i + 1]
                apply_op(inst, tuple(phys_qubits[extra_q[k]] for k in range(es, ee)), empty_cargs)

    phys_dag.global_phase = compiled.global_phase
    return phys_dag


class QccTranspilePass(TransformationPass):
    """Qiskit TransformationPass invoking QCC in-memory via batched PyO3 FFI."""

    def __init__(
        self,
        coupling_map: CouplingMap | Sequence[tuple[int, int]] | None = None,
        target: Target | None = None,
        *,
        opt_level: int = 2,
        elide_swaps: bool = True,
        kak_resynthesis: bool | None = None,
        routing_candidates: int = 1,
        routing_objective: str = "min-swaps",
        verification_enabled: bool = True,
        routing_stage_mode: bool = False,
        threads: int | None = None,
        use_vf2_layout: bool | None = None,
        vf2_post_layout: bool = False,
        score_after_kak: bool = False,
        post_kak_top_k: int = 4,
        basis_mode: str | None = None,
        target_preset: str | None = None,
        calibration: Mapping[str, Any] | None = None,
        dd_sequence: str | None = None,
        enable_phase_polynomial: bool | None = None,
        enable_pauli_network: bool | None = None,
        enable_zx_opt: bool | None = None,
        mcmr_reuse: bool = False,
    ) -> None:
        super().__init__()
        self.coupling_map = coupling_map
        self.target = target
        self.opt_level = int(opt_level)
        self.elide_swaps = bool(elide_swaps)
        self.kak_resynthesis = None if kak_resynthesis is None else bool(kak_resynthesis)
        self.routing_candidates = int(routing_candidates)
        self.routing_objective = str(routing_objective)
        self.verification_enabled = bool(verification_enabled)
        self.routing_stage_mode = bool(routing_stage_mode)
        self.threads = None if threads is None else int(threads)
        self.use_vf2_layout = None if use_vf2_layout is None else bool(use_vf2_layout)
        self.vf2_post_layout = bool(vf2_post_layout)
        self.score_after_kak = bool(score_after_kak)
        self.post_kak_top_k = int(post_kak_top_k)
        self.basis_mode = basis_mode
        self.target_preset = target_preset
        self.calibration = calibration
        self.dd_sequence = dd_sequence
        self.enable_phase_polynomial = enable_phase_polynomial
        self.enable_pauli_network = enable_pauli_network
        self.enable_zx_opt = enable_zx_opt
        self.mcmr_reuse = bool(mcmr_reuse)
        self.last_result: BatchedCompileResult | CompiledCircuitResult | None = None

    def run(self, dag: DAGCircuit) -> DAGCircuit:
        """Compile `dag` with QCC via batched FFI and populate Qiskit TranspileLayout keys."""
        if any(isinstance(node.op, ControlFlowOp) for node in dag.op_nodes()):
            out_dag, dyn_res = run_dynamic_dag_pass(
                dag,
                coupling_map=self.coupling_map,
                target=self.target,
                basis_mode=_infer_basis_mode(self.target, self.basis_mode),
                opt_level=self.opt_level,
                kak_resynthesis=self.kak_resynthesis,
            )
            self.last_result = dyn_res  # type: ignore[assignment]
            return out_dag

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

        effective_calibration: Mapping[str, Any] | None = self.calibration
        disabled_qubits: set[int] = set()
        if effective_calibration is None and self.target is not None:
            extracted = extract_target_from_qiskit_target(self.target)
            disabled_qubits = set(extracted.get("disabled_qubits", ()))
            if calibration_has_data(extracted):
                effective_calibration = extracted
        elif effective_calibration is not None:
            disabled_qubits = set(effective_calibration.get("disabled_qubits", ()))

        edges, num_physical, directed = _extract_coupling(
            self.coupling_map, self.target, num_qubits, disabled_qubits=disabled_qubits
        )
        effective_basis_mode = _infer_basis_mode(self.target, self.basis_mode)

        existing_layout = self.property_set.get("layout") if self.routing_stage_mode else None
        explicit_init_layout: list[int] | None = None
        if self.routing_stage_mode and existing_layout is not None:
            existing_virt_bits = existing_layout.get_virtual_bits()
            if num_qubits == num_physical:
                explicit_init_layout = list(range(num_qubits))
            elif all(q in existing_virt_bits for q in dag.qubits):
                cand_init = [int(existing_virt_bits[q]) for q in dag.qubits]
                if len(set(cand_init)) == num_qubits and all(0 <= p < num_physical for p in cand_init):
                    explicit_init_layout = cand_init

        try:
            compiled = compile_circuit_batched(
                num_qubits,
                op_codes,
                qubit_offsets,
                qubits,
                param_offsets,
                params,
                clbit_targets,
                custom_names,
                edges,
                num_physical,
                opt_level=self.opt_level,
                elide_swaps=self.elide_swaps,
                kak_resynthesis=self.kak_resynthesis,
                routing_candidates=self.routing_candidates,
                routing_objective=self.routing_objective,
                global_phase=global_phase,
                num_clbits=num_clbits,
                directed_coupling=directed,
                verification_enabled=self.verification_enabled,
                threads=self.threads,
                use_vf2_layout=(False if explicit_init_layout is not None else self.use_vf2_layout),
                vf2_post_layout=self.vf2_post_layout,
                score_after_kak=self.score_after_kak,
                post_kak_top_k=self.post_kak_top_k,
                basis_mode=effective_basis_mode,
                target_preset=self.target_preset,
                calibration=effective_calibration,
                dd_sequence=self.dd_sequence,
                enable_phase_polynomial=self.enable_phase_polynomial,
                enable_pauli_network=self.enable_pauli_network,
                enable_zx_opt=self.enable_zx_opt,
                mcmr_reuse=self.mcmr_reuse,
                initial_layout=explicit_init_layout,
            )
        except ValueError as exc:
            raise TranspilerError(f"QCC compilation rejected input: {exc}") from exc

        self.last_result = compiled
        phys_dag = _batched_result_to_dag(compiled, dag)
        phys_qubits = list(phys_dag.qubits)

        l_init = list(compiled.initial_layout)
        l_final = list(compiled.final_layout)
        effective_num_physical = int(compiled.num_physical_qubits)
        unused_init = [p for p in range(effective_num_physical) if p not in set(l_init)]
        unused_final = [p for p in range(effective_num_physical) if p not in set(l_final)]

        if self.routing_stage_mode and existing_layout is not None:
            existing_virt_bits = existing_layout.get_virtual_bits()
            existing_final = self.property_set.get("final_layout")
            dag_q_index = {q: i for i, q in enumerate(dag.qubits)}
            routing_map = {l_init[i]: l_final[i] for i in range(len(l_init))}
            for p_init, p_final in zip(unused_init, unused_final):
                routing_map[p_init] = p_final

            def _compose_final_layout() -> Layout:
                if existing_final is not None:
                    composed: dict[Any, int] = {}
                    for virt, p_mid in existing_final.get_virtual_bits().items():
                        v_idx = dag_q_index.get(virt)
                        if v_idx is not None and v_idx < effective_num_physical:
                            composed[phys_qubits[v_idx]] = routing_map.get(int(p_mid), int(p_mid))
                    if len(composed) == effective_num_physical:
                        return Layout(composed)
                fallback_map: dict[Any, int] = {
                    phys_qubits[l_init[i]]: l_final[i] for i in range(len(l_init))
                }
                for p_init, p_final in zip(unused_init, unused_final):
                    fallback_map[phys_qubits[p_init]] = p_final
                return Layout(fallback_map)

            if num_qubits == effective_num_physical:
                self.property_set["layout"] = Layout(
                    {virt: l_init[int(phys_idx)] for virt, phys_idx in existing_virt_bits.items()}
                )
                self.property_set["final_layout"] = _compose_final_layout()
                return phys_dag

            # Ancilla-padded circuit: preserve upstream virtual -> physical mapping and extend
            # with unused physical qubits without wiping virtual_permutation_layout.
            orig_indices = dict(
                self.property_set.get("original_qubit_indices")
                or {q: i for i, q in enumerate(dag.qubits)}
            )
            if explicit_init_layout is not None:
                init_map: dict[Any, int] = dict(existing_virt_bits)
            else:
                init_map = {}
                for virt, phys_idx in existing_virt_bits.items():
                    if virt in dag_q_index:
                        init_map[virt] = l_init[dag_q_index[virt]]
                    else:
                        init_map[virt] = int(phys_idx)
            assigned = set(init_map.values())
            remaining_phys = [p for p in range(effective_num_physical) if p not in assigned]
            if remaining_phys:
                anc_reg = QuantumRegister(len(remaining_phys), "ancilla")
                next_idx = max(orig_indices.values(), default=-1) + 1
                for j, aq in enumerate(anc_reg):
                    orig_indices[aq] = next_idx + j
                    init_map[aq] = remaining_phys[j]
            self.property_set["original_qubit_indices"] = orig_indices
            if self.property_set.get("num_input_qubits") is None:
                self.property_set["num_input_qubits"] = len(dag.qubits)
            self.property_set["layout"] = Layout(init_map)
            self.property_set["final_layout"] = _compose_final_layout()
            return phys_dag

        orig_virt = list(dag.qubits)
        orig_indices = dict(
            self.property_set.get("original_qubit_indices")
            or {q: i for i, q in enumerate(orig_virt)}
        )
        init_map = {orig_virt[q]: l_init[q] for q in range(num_qubits)}

        if effective_num_physical > num_qubits:
            anc_reg = QuantumRegister(effective_num_physical - num_qubits, "ancilla")
            for j, aq in enumerate(anc_reg):
                orig_indices[aq] = num_qubits + j
                init_map[aq] = unused_init[j]

        self.property_set["original_qubit_indices"] = orig_indices
        if self.property_set.get("num_input_qubits") is None:
            self.property_set["num_input_qubits"] = len(orig_virt)
        self.property_set["layout"] = Layout(init_map)

        final_map = {phys_qubits[l_init[q]]: l_final[q] for q in range(num_qubits)}
        for p_init, p_final in zip(unused_init, unused_final):
            final_map[phys_qubits[p_init]] = p_final
        self.property_set["final_layout"] = Layout(final_map)

        return phys_dag


def compile_with_qcc(
    circuit: QuantumCircuit,
    *,
    coupling_map: CouplingMap | Sequence[tuple[int, int]] | None = None,
    target: Target | None = None,
    opt_level: int = 2,
    elide_swaps: bool = True,
    kak_resynthesis: bool | None = None,
    routing_candidates: int = 1,
    routing_objective: str = "min-swaps",
    verification_enabled: bool = True,
    threads: int | None = None,
    use_vf2_layout: bool | None = None,
    vf2_post_layout: bool = False,
    score_after_kak: bool = False,
    post_kak_top_k: int = 4,
    basis_mode: str | None = None,
    target_preset: str | None = None,
    calibration: Mapping[str, Any] | None = None,
    dd_sequence: str | None = None,
    enable_phase_polynomial: bool | None = None,
    enable_pauli_network: bool | None = None,
    enable_zx_opt: bool | None = None,
    mcmr_reuse: bool = False,
) -> QuantumCircuit:
    """Compile a Qiskit QuantumCircuit in-memory using QCC via batched PyO3 FFI."""
    qcc_pass = QccTranspilePass(
        coupling_map=coupling_map,
        target=target,
        opt_level=opt_level,
        elide_swaps=elide_swaps,
        kak_resynthesis=kak_resynthesis,
        routing_candidates=routing_candidates,
        routing_objective=routing_objective,
        verification_enabled=verification_enabled,
        threads=threads,
        use_vf2_layout=use_vf2_layout,
        vf2_post_layout=vf2_post_layout,
        score_after_kak=score_after_kak,
        post_kak_top_k=post_kak_top_k,
        basis_mode=basis_mode,
        target_preset=target_preset,
        calibration=calibration,
        dd_sequence=dd_sequence,
        enable_phase_polynomial=enable_phase_polynomial,
        enable_pauli_network=enable_pauli_network,
        enable_zx_opt=enable_zx_opt,
        mcmr_reuse=mcmr_reuse,
    )
    pm = PassManager([qcc_pass])
    return pm.run(circuit)


class QccLayoutPass(TransformationPass):
    """Qiskit TransformationPass selecting a logical-to-physical layout via QCC without rewriting gates."""

    def __init__(
        self,
        coupling_map: CouplingMap | Sequence[tuple[int, int]] | None = None,
        target: Target | None = None,
        *,
        opt_level: int = 2,
        use_vf2_layout: bool | None = None,
        basis_mode: str | None = None,
        calibration: Mapping[str, Any] | None = None,
        threads: int | None = None,
    ) -> None:
        super().__init__()
        self.coupling_map = coupling_map
        self.target = target
        self.opt_level = int(opt_level)
        self.use_vf2_layout = None if use_vf2_layout is None else bool(use_vf2_layout)
        self.basis_mode = basis_mode
        self.calibration = calibration
        self.threads = None if threads is None else int(threads)

    def run(self, dag: DAGCircuit) -> DAGCircuit:
        """Compute `property_set['layout']` without modifying `dag`."""
        num_qubits = len(dag.qubits)
        if num_qubits == 0:
            return dag
        if any(isinstance(node.op, ControlFlowOp) for node in dag.op_nodes()):
            self.property_set["layout"] = Layout({q: i for i, q in enumerate(dag.qubits)})
            return dag

        effective_calibration: Mapping[str, Any] | None = self.calibration
        disabled_qubits: set[int] = set()
        if effective_calibration is None and self.target is not None:
            extracted = extract_target_from_qiskit_target(self.target)
            disabled_qubits = set(extracted.get("disabled_qubits", ()))
            if calibration_has_data(extracted):
                effective_calibration = extracted
        elif effective_calibration is not None:
            disabled_qubits = set(effective_calibration.get("disabled_qubits", ()))

        edges, num_physical, directed = _extract_coupling(
            self.coupling_map, self.target, num_qubits, disabled_qubits=disabled_qubits
        )
        effective_basis_mode = _infer_basis_mode(self.target, self.basis_mode)

        try:
            (
                n_q,
                n_c,
                op_codes,
                qubit_offsets,
                qubits,
                param_offsets,
                params,
                clbit_targets,
                custom_names,
                global_phase,
            ) = _dag_to_batched_arrays(dag)
            mapping = compute_layout_batched(
                n_q,
                op_codes,
                qubit_offsets,
                qubits,
                param_offsets,
                params,
                clbit_targets,
                custom_names,
                edges,
                num_physical,
                opt_level=self.opt_level,
                global_phase=global_phase,
                num_clbits=n_c,
                directed_coupling=directed,
                use_vf2_layout=self.use_vf2_layout,
                basis_mode=effective_basis_mode,
                calibration=effective_calibration,
                threads=self.threads,
            )
        except (TranspilerError, ValueError):
            mapping = list(range(num_qubits))

        self.property_set["layout"] = Layout({dag.qubits[i]: int(mapping[i]) for i in range(num_qubits)})
        return dag


class QccTranslationPass(TransformationPass):
    """Qiskit TransformationPass performing in-place basis translation via QCC with zero SWAPs."""

    def __init__(
        self,
        coupling_map: CouplingMap | Sequence[tuple[int, int]] | None = None,
        target: Target | None = None,
        basis_gates: Sequence[str] | None = None,
        *,
        basis_mode: str | None = None,
        calibration: Mapping[str, Any] | None = None,
        verify_local_equivalence: bool = True,
    ) -> None:
        super().__init__()
        self.coupling_map = coupling_map
        self.target = target
        self.basis_gates = None if basis_gates is None else list(basis_gates)
        self.basis_mode = basis_mode
        self.calibration = calibration
        self.verify_local_equivalence = bool(verify_local_equivalence)
        self.last_result: BatchedCompileResult | None = None

    def run(self, dag: DAGCircuit) -> DAGCircuit:
        """Translate `dag` in-place to target native basis and directions without permuting qubits."""
        if len(dag.qubits) == 0:
            return dag
        if self.target is None and not self.basis_gates and self.basis_mode is None:
            return dag
        if any(isinstance(node.op, ControlFlowOp) for node in dag.op_nodes()):
            return dag

        # Synthesize composite / high-level gates that QCC does not ingest directly before
        # running batched Rust translation (leaving standard gates like `u`, `h`, `rx`, `ry`
        # to QCC so HighLevelSynthesis never fails on them).
        known_ops = set(_GATE_NAME_TO_OPCODE.keys()) | {"measure", "reset", "barrier"}
        if any(str(node.op.name).lower() not in known_ops for node in dag.op_nodes()):
            hls = HighLevelSynthesis(
                coupling_map=self.coupling_map,
                target=self.target,
                basis_gates=self.basis_gates,
            )
            dag = hls.run(dag)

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

        edges, num_physical, directed = _extract_coupling(
            self.coupling_map, self.target, num_qubits
        )
        effective_basis_mode = _infer_basis_mode(self.target, self.basis_mode, self.basis_gates)

        try:
            compiled = translate_circuit_batched(
                num_qubits,
                op_codes,
                qubit_offsets,
                qubits,
                param_offsets,
                params,
                clbit_targets,
                custom_names,
                edges,
                num_physical,
                global_phase=global_phase,
                num_clbits=num_clbits,
                directed_coupling=directed,
                basis_mode=effective_basis_mode,
                verify_local_equivalence=self.verify_local_equivalence,
            )
        except ValueError as exc:
            raise TranspilerError(f"QCC translation rejected input: {exc}") from exc

        self.last_result = compiled
        return _rebuild_dag_with_original_wires(compiled, dag)


class QccOptimizationPass(TransformationPass):
    """Qiskit TransformationPass running topology-preserving QCC optimization with zero SWAPs."""

    def __init__(
        self,
        coupling_map: CouplingMap | Sequence[tuple[int, int]] | None = None,
        target: Target | None = None,
        basis_gates: Sequence[str] | None = None,
        *,
        opt_level: int = 2,
        kak_resynthesis: bool | None = None,
        basis_mode: str | None = None,
        calibration: Mapping[str, Any] | None = None,
        enable_phase_polynomial: bool | None = None,
        enable_pauli_network: bool | None = None,
        enable_zx_opt: bool | None = None,
    ) -> None:
        super().__init__()
        self.coupling_map = coupling_map
        self.target = target
        self.basis_gates = None if basis_gates is None else list(basis_gates)
        self.opt_level = int(opt_level)
        self.kak_resynthesis = None if kak_resynthesis is None else bool(kak_resynthesis)
        self.basis_mode = basis_mode
        self.calibration = calibration
        self.enable_phase_polynomial = enable_phase_polynomial
        self.enable_pauli_network = enable_pauli_network
        self.enable_zx_opt = enable_zx_opt
        self.last_result: BatchedCompileResult | None = None

    def run(self, dag: DAGCircuit) -> DAGCircuit:
        """Optimize `dag` on physical qubits preserving topology legality and layout metadata."""
        if self.opt_level == 0 or len(dag.qubits) == 0:
            return dag
        if any(isinstance(node.op, ControlFlowOp) for node in dag.op_nodes()):
            return dag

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

        edges, num_physical, directed = _extract_coupling(
            self.coupling_map, self.target, num_qubits
        )
        effective_basis_mode = _infer_basis_mode(self.target, self.basis_mode, self.basis_gates)

        try:
            compiled = optimize_physical_circuit_batched(
                num_qubits,
                op_codes,
                qubit_offsets,
                qubits,
                param_offsets,
                params,
                clbit_targets,
                custom_names,
                edges,
                num_physical,
                opt_level=self.opt_level,
                kak_resynthesis=self.kak_resynthesis,
                global_phase=global_phase,
                num_clbits=num_clbits,
                directed_coupling=directed,
                basis_mode=effective_basis_mode,
                enable_phase_polynomial=self.enable_phase_polynomial,
                enable_pauli_network=self.enable_pauli_network,
                enable_zx_opt=self.enable_zx_opt,
            )
        except ValueError as exc:
            raise TranspilerError(f"QCC optimization rejected input: {exc}") from exc

        self.last_result = compiled
        return _rebuild_dag_with_original_wires(compiled, dag)


class QccLayoutStagePlugin(PassManagerStagePlugin):
    """Qiskit PassManagerStagePlugin exposing QCC under `layout_method='qcc'`."""

    def pass_manager(
        self,
        pass_manager_config: PassManagerConfig,
        optimization_level: int | None = None,
    ) -> PassManager:
        opt = 2 if optimization_level is None else int(optimization_level)
        coupling_or_target = (
            pass_manager_config.target
            if pass_manager_config.target is not None
            else pass_manager_config.coupling_map
        )
        layout = PassManager()
        layout.append(SetLayout(pass_manager_config.initial_layout))
        if coupling_or_target is not None:
            layout.append(
                ConditionalController(
                    QccLayoutPass(
                        coupling_map=pass_manager_config.coupling_map,
                        target=pass_manager_config.target,
                        opt_level=opt,
                    ),
                    condition=lambda property_set: not property_set["layout"],
                )
            )
        layout += common.generate_embed_passmanager(coupling_or_target)
        return layout


class QccRoutingStagePlugin(PassManagerStagePlugin):
    """Qiskit PassManagerStagePlugin exposing QCC under `routing_method='qcc'`."""

    def pass_manager(
        self,
        pass_manager_config: PassManagerConfig,
        optimization_level: int | None = None,
    ) -> PassManager:
        opt = 2 if optimization_level is None else int(optimization_level)
        kak = opt >= 1
        return PassManager(
            [
                QccTranspilePass(
                    coupling_map=pass_manager_config.coupling_map,
                    target=pass_manager_config.target,
                    opt_level=opt,
                    elide_swaps=True,
                    kak_resynthesis=kak,
                    routing_candidates=1,
                    routing_objective="min-swaps",
                    verification_enabled=False,
                    routing_stage_mode=True,
                )
            ]
        )


class QccTranslationStagePlugin(PassManagerStagePlugin):
    """Qiskit PassManagerStagePlugin exposing QCC under `translation_method='qcc'`."""

    def pass_manager(
        self,
        pass_manager_config: PassManagerConfig,
        optimization_level: int | None = None,
    ) -> PassManager:
        target = pass_manager_config.target
        basis_gates = pass_manager_config.basis_gates
        if target is None and basis_gates is None:
            return PassManager([])
        return PassManager(
            [
                QccTranslationPass(
                    coupling_map=pass_manager_config.coupling_map,
                    target=target,
                    basis_gates=basis_gates,
                ),
            ]
        )


class QccOptimizationStagePlugin(PassManagerStagePlugin):
    """Qiskit PassManagerStagePlugin exposing QCC under `optimization_method='qcc'`."""

    def pass_manager(
        self,
        pass_manager_config: PassManagerConfig,
        optimization_level: int | None = None,
    ) -> PassManager | None:
        opt = 2 if optimization_level is None else int(optimization_level)
        if opt == 0:
            return None
        return PassManager(
            [
                QccOptimizationPass(
                    coupling_map=pass_manager_config.coupling_map,
                    target=pass_manager_config.target,
                    basis_gates=pass_manager_config.basis_gates,
                    opt_level=opt,
                    kak_resynthesis=True,
                )
            ]
        )
