"""Qiskit 2.6 TransformationPass and PassManagerStagePlugin backed in-process by QCC."""

from __future__ import annotations

import math
from typing import Any, Sequence

from qiskit import QuantumCircuit, QuantumRegister
from qiskit.circuit import Barrier, ControlFlowOp, Measure, Reset
from qiskit.circuit.library import (
    CCXGate,
    CXGate,
    CZGate,
    HGate,
    IGate,
    PhaseGate,
    RXGate,
    RYGate,
    RZGate,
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
)
from qiskit.dagcircuit import DAGCircuit
from qiskit.transpiler import CouplingMap, Layout, PassManager, Target, TransformationPass
from qiskit.transpiler.exceptions import TranspilerError
from qiskit.transpiler.preset_passmanagers.plugin import PassManagerStagePlugin

from ._qcc_py import CompiledCircuitResult, compile_circuit

_SUPPORTED_QISKIT_GATES = frozenset(
    {
        "id",
        "i",
        "x",
        "y",
        "z",
        "h",
        "s",
        "sdg",
        "t",
        "tdg",
        "sx",
        "sxdg",
        "rx",
        "ry",
        "rz",
        "p",
        "u1",
        "u",
        "u3",
        "cx",
        "cz",
        "swap",
        "cp",
        "crz",
        "ccx",
        "toffoli",
    }
)


def _extract_coupling(
    coupling_map: CouplingMap | Sequence[tuple[int, int]] | None,
    target: Target | None,
    num_logical: int,
) -> tuple[list[tuple[int, int]], int, bool]:
    """Extract coupling edges, physical qubit count, and directionality fail-closed."""
    if target is not None:
        num_physical = int(target.num_qubits)
        if num_physical < num_logical:
            raise TranspilerError(
                f"Target has {num_physical} physical qubits, fewer than {num_logical} circuit qubits"
            )
        cm = target.build_coupling_map()
        if cm is None:
            edges = [(i, j) for i in range(num_physical) for j in range(i + 1, num_physical)]
            return edges, num_physical, False
        raw_edges = [tuple(map(int, e)) for e in cm.get_edges()]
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


def _dag_to_qcc_ops(
    dag: DAGCircuit,
) -> tuple[int, int, list[tuple[str, list[int], list[float]]], float]:
    """Convert a Qiskit DAGCircuit to chronological QCC structured ops tuples (fail-closed)."""
    num_qubits = len(dag.qubits)
    num_clbits = len(dag.clbits)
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

    ops: list[tuple[str, list[int], list[float]]] = []
    for node in dag.topological_op_nodes():
        op = node.op
        if isinstance(op, ControlFlowOp) or hasattr(op, "blocks"):
            raise TranspilerError(
                f"Dynamic control-flow operation '{op.name}' is unsupported by QCC"
            )
        if getattr(op, "condition", None) is not None:
            raise TranspilerError(
                f"Classically conditioned operation '{op.name}' is unsupported by QCC"
            )

        name = str(op.name).lower()
        q_indices = [int(dag.find_bit(q).index) for q in node.qargs]
        c_indices = [int(dag.find_bit(c).index) for c in node.cargs]

        if isinstance(op, Measure) or name == "measure":
            if len(q_indices) != 1 or len(c_indices) != 1:
                raise TranspilerError(
                    f"Unsupported multi-bit measure arity: qargs={q_indices}, cargs={c_indices}"
                )
            ops.append(("measure", [q_indices[0], c_indices[0]], []))
            continue

        if isinstance(op, Reset) or name == "reset":
            for q_idx in q_indices:
                ops.append(("reset", [q_idx], []))
            continue

        if isinstance(op, Barrier) or name == "barrier":
            ops.append(("barrier", q_indices, []))
            continue

        if name not in _SUPPORTED_QISKIT_GATES:
            raise TranspilerError(
                f"Unsupported gate or instruction '{op.name}' cannot be lowered by QCC"
            )
        if c_indices:
            raise TranspilerError(f"Unitary gate '{op.name}' cannot carry classical bit operands")

        params: list[float] = []
        for p in getattr(op, "params", ()):
            try:
                fval = float(p)
            except (TypeError, ValueError) as exc:
                raise TranspilerError(
                    f"Unbound symbolic or non-numeric parameter '{p}' on gate '{op.name}'"
                ) from exc
            if not math.isfinite(fval):
                raise TranspilerError(
                    f"Non-finite parameter value '{fval}' on gate '{op.name}'"
                )
            params.append(fval)

        ops.append((name, q_indices, params))

    return num_qubits, num_clbits, ops, global_phase


def _instantiate_qiskit_op(name: str, qubits: list[int], params: list[float]) -> Any:
    """Instantiate a Qiskit Gate/Instruction matching QCC's physical operation tuple."""
    lname = name.lower()
    if lname == "rz":
        return RZGate(params[0])
    if lname == "sx":
        return SXGate()
    if lname == "cx":
        return CXGate()
    if lname == "rx":
        return RXGate(params[0])
    if lname == "ry":
        return RYGate(params[0])
    if lname in ("u", "u3"):
        return UGate(params[0], params[1], params[2])
    if lname in ("p", "u1"):
        return PhaseGate(params[0])
    if lname in ("id", "i"):
        return IGate()
    if lname == "x":
        return XGate()
    if lname == "y":
        return YGate()
    if lname == "z":
        return ZGate()
    if lname == "h":
        return HGate()
    if lname == "s":
        return SGate()
    if lname == "sdg":
        return SdgGate()
    if lname == "t":
        return TGate()
    if lname == "tdg":
        return TdgGate()
    if lname == "sxdg":
        return SXdgGate()
    if lname == "cz":
        return CZGate()
    if lname == "swap":
        return SwapGate()
    if lname in ("ccx", "toffoli"):
        return CCXGate()
    if lname == "reset":
        return Reset()
    if lname == "barrier":
        return Barrier(len(qubits))
    raise TranspilerError(f"Unexpected physical operation '{name}' emitted by QCC")


def _qcc_result_to_dag(compiled: CompiledCircuitResult, orig_dag: DAGCircuit) -> DAGCircuit:
    """Reconstruct a Qiskit physical DAGCircuit from a QCC CompiledCircuitResult."""
    phys_dag = DAGCircuit()
    phys_qreg = QuantumRegister(compiled.num_physical_qubits, "q")
    phys_dag.add_qreg(phys_qreg)

    # Preserve classical register structure from original DAG so bit indices align identically.
    registered_clbits = set()
    for creg in orig_dag.cregs.values():
        phys_dag.add_creg(creg)
        registered_clbits.update(creg)
    extra_clbits = [c for c in orig_dag.clbits if c not in registered_clbits]
    if extra_clbits:
        phys_dag.add_clbits(extra_clbits)

    phys_qubits = list(phys_dag.qubits)
    phys_clbits = list(phys_dag.clbits)

    for name, qubits, params in compiled.physical_ops:
        lname = name.lower()
        if lname == "measure":
            q_idx, c_idx = qubits[0], qubits[1]
            phys_dag.apply_operation_back(
                Measure(), qargs=[phys_qubits[q_idx]], cargs=[phys_clbits[c_idx]]
            )
            continue
        inst = _instantiate_qiskit_op(lname, qubits, params)
        phys_dag.apply_operation_back(inst, qargs=[phys_qubits[i] for i in qubits], cargs=[])

    phys_dag.global_phase = compiled.global_phase
    return phys_dag


class QccTranspilePass(TransformationPass):
    """Qiskit TransformationPass invoking QCC in-memory via PyO3."""

    def __init__(
        self,
        coupling_map: CouplingMap | Sequence[tuple[int, int]] | None = None,
        target: Target | None = None,
        *,
        opt_level: int = 2,
        elide_swaps: bool = True,
        kak_resynthesis: bool = False,
        routing_candidates: int = 1,
        routing_objective: str = "min-swaps",
        verification_enabled: bool = True,
        routing_stage_mode: bool = False,
    ) -> None:
        super().__init__()
        self.coupling_map = coupling_map
        self.target = target
        self.opt_level = int(opt_level)
        self.elide_swaps = bool(elide_swaps)
        self.kak_resynthesis = bool(kak_resynthesis)
        self.routing_candidates = int(routing_candidates)
        self.routing_objective = str(routing_objective)
        self.verification_enabled = bool(verification_enabled)
        self.routing_stage_mode = bool(routing_stage_mode)
        self.last_result: CompiledCircuitResult | None = None

    def run(self, dag: DAGCircuit) -> DAGCircuit:
        """Compile `dag` with QCC and populate Qiskit TranspileLayout property_set keys."""
        num_qubits, num_clbits, ops, global_phase = _dag_to_qcc_ops(dag)
        edges, num_physical, directed = _extract_coupling(
            self.coupling_map, self.target, num_qubits
        )

        try:
            compiled = compile_circuit(
                num_qubits,
                ops,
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
            )
        except ValueError as exc:
            raise TranspilerError(f"QCC compilation rejected input: {exc}") from exc

        self.last_result = compiled
        phys_dag = _qcc_result_to_dag(compiled, dag)
        phys_qubits = list(phys_dag.qubits)

        l_init = list(compiled.initial_layout)
        l_final = list(compiled.final_layout)
        unused_init = [p for p in range(num_physical) if p not in set(l_init)]
        unused_final = [p for p in range(num_physical) if p not in set(l_final)]

        existing_layout = self.property_set.get("layout") if self.routing_stage_mode else None
        if self.routing_stage_mode and existing_layout is not None and num_qubits == num_physical:
            # In a staged pass manager routing step, the incoming DAG already sits on physical wires
            # `0..num_physical` placed by Qiskit's layout stage. Compose QCC's initial permutation
            # into `property_set["layout"]` and preserve full physical final routing permutation.
            existing_virt_bits = existing_layout.get_virtual_bits()
            self.property_set["layout"] = Layout(
                {virt: l_init[int(phys_idx)] for virt, phys_idx in existing_virt_bits.items()}
            )
            self.property_set["virtual_permutation_layout"] = None
            self.property_set["final_layout"] = Layout(
                {phys_qubits[l_init[i]]: l_final[i] for i in range(num_physical)}
            )
            return phys_dag

        orig_virt = list(dag.qubits)
        orig_indices = dict(
            self.property_set.get("original_qubit_indices")
            or {q: i for i, q in enumerate(orig_virt)}
        )
        init_map: dict[Any, int] = {orig_virt[q]: l_init[q] for q in range(num_qubits)}

        if num_physical > num_qubits:
            anc_reg = QuantumRegister(num_physical - num_qubits, "ancilla")
            for j, aq in enumerate(anc_reg):
                orig_indices[aq] = num_qubits + j
                init_map[aq] = unused_init[j]

        self.property_set["original_qubit_indices"] = orig_indices
        self.property_set["num_input_qubits"] = len(orig_virt)
        self.property_set["layout"] = Layout(init_map)
        self.property_set["virtual_permutation_layout"] = None

        final_map: dict[Any, int] = {phys_qubits[l_init[q]]: l_final[q] for q in range(num_qubits)}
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
    kak_resynthesis: bool = False,
    routing_candidates: int = 1,
    routing_objective: str = "min-swaps",
    verification_enabled: bool = True,
) -> QuantumCircuit:
    """Compile a Qiskit QuantumCircuit in-memory using QCC via PyO3."""
    qcc_pass = QccTranspilePass(
        coupling_map=coupling_map,
        target=target,
        opt_level=opt_level,
        elide_swaps=elide_swaps,
        kak_resynthesis=kak_resynthesis,
        routing_candidates=routing_candidates,
        routing_objective=routing_objective,
        verification_enabled=verification_enabled,
    )
    pm = PassManager([qcc_pass])
    return pm.run(circuit)


class QccRoutingStagePlugin(PassManagerStagePlugin):
    """Qiskit PassManagerStagePlugin exposing QCC under `routing_method='qcc'`."""

    def pass_manager(
        self,
        pass_manager_config: Any,
        optimization_level: int | None = None,
    ) -> PassManager:
        opt = 2 if optimization_level is None else int(optimization_level)
        kak = opt >= 3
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
                    verification_enabled=True,
                    routing_stage_mode=True,
                )
            ]
        )
