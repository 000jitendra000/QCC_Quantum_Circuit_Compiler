"""Qiskit 2.6 dynamic ControlFlowOp bridge (`IfElseOp`, `WhileLoopOp`, `SwitchCaseOp`)."""

from __future__ import annotations

from collections.abc import Mapping
from typing import Any

from qiskit import ClassicalRegister, QuantumCircuit, QuantumRegister
from qiskit.circuit import (
    Barrier,
    Clbit,
    ControlFlowOp,
    ForLoopOp,
    IfElseOp,
    Measure,
    Reset,
    SwitchCaseOp,
    WhileLoopOp,
)
from qiskit.circuit.classical import expr
from qiskit.circuit.controlflow import CASE_DEFAULT
from qiskit.circuit.library import (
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
from qiskit.transpiler import CouplingMap, Layout, Target
from qiskit.transpiler.exceptions import TranspilerError

from ._qcc_py import compile_dynamic_circuit, simulate_dynamic_circuit_spec


def extract_dynamic_capabilities_from_target(
    target: Target | None,
) -> dict[str, Any] | None:
    """Detect dynamic control-flow capabilities from a Qiskit `Target`.

    Returns `None` for static targets (fail-closed per ADR-0012).
    """
    if target is None:
        return None
    ops = set(target.operation_names)
    has_if = "if_else" in ops
    has_while = "while_loop" in ops
    has_switch = "switch_case" in ops
    if not (has_if or has_while or has_switch):
        return None
    return {
        "mid_circuit_measurement": "measure" in ops,
        "reset": "reset" in ops,
        "if_else": has_if,
        "while_loop": has_while,
        "switch_case": has_switch,
        "max_nesting_depth": 16,
    }


def _convert_condition_to_spec(
    cond: Any, clbit_index: Mapping[Clbit, int]
) -> dict[str, Any]:
    """Convert Qiskit `(Clbit|ClassicalRegister, int)` or `expr.Expr` condition to QCC spec dict."""
    if isinstance(cond, tuple) and len(cond) == 2:
        target, val = cond
        if isinstance(target, Clbit):
            return {"kind": "bit_eq", "bit": clbit_index[target], "expected": bool(val)}
        if isinstance(target, ClassicalRegister):
            return {
                "kind": "reg_eq",
                "bits": [clbit_index[b] for b in target],
                "value": int(val),
            }
        raise ValueError(f"unsupported condition tuple target: {type(target).__name__}")

    if isinstance(cond, expr.Var):
        var = cond.var
        if isinstance(var, Clbit):
            return {"kind": "bit_eq", "bit": clbit_index[var], "expected": True}
        raise ValueError(f"unsupported expr.Var target: {type(var).__name__}")

    if isinstance(cond, expr.Unary):
        if cond.op == expr.Unary.Op.LOGIC_NOT:
            return {
                "kind": "not",
                "inner": _convert_condition_to_spec(cond.operand, clbit_index),
            }
        raise ValueError(f"unsupported unary expr op: {cond.op}")

    if isinstance(cond, expr.Binary):
        if cond.op in (expr.Binary.Op.EQUAL, expr.Binary.Op.NOT_EQUAL):
            is_eq = cond.op == expr.Binary.Op.EQUAL
            lhs, rhs = cond.left, cond.right
            if isinstance(rhs, expr.Var) and isinstance(lhs, expr.Value):
                lhs, rhs = rhs, lhs
            if isinstance(lhs, expr.Var) and isinstance(rhs, expr.Value):
                if isinstance(lhs.var, Clbit):
                    v = bool(rhs.value)
                    return {
                        "kind": "bit_eq",
                        "bit": clbit_index[lhs.var],
                        "expected": v if is_eq else (not v),
                    }
                if isinstance(lhs.var, ClassicalRegister):
                    return {
                        "kind": "reg_eq" if is_eq else "reg_ne",
                        "bits": [clbit_index[b] for b in lhs.var],
                        "value": int(rhs.value),
                    }
            raise ValueError(f"unsupported comparison expr: {cond}")

        op_map = {
            expr.Binary.Op.LOGIC_AND: "and",
            expr.Binary.Op.LOGIC_OR: "or",
            expr.Binary.Op.BIT_AND: "and",
            expr.Binary.Op.BIT_OR: "or",
            expr.Binary.Op.BIT_XOR: "xor",
        }
        if cond.op in op_map:
            return {
                "kind": op_map[cond.op],
                "lhs": _convert_condition_to_spec(cond.left, clbit_index),
                "rhs": _convert_condition_to_spec(cond.right, clbit_index),
            }
        raise ValueError(f"unsupported binary expr op: {cond.op}")

    raise ValueError(f"unsupported Qiskit condition type: {type(cond).__name__}")


def _body_ops_to_spec(
    block: QuantumCircuit,
    parent_qubits: Sequence_Like,
    parent_clbits: Sequence_Like,
    qubit_index: Mapping[Any, int],
    clbit_index: Mapping[Any, int],
) -> list[dict[str, Any]]:
    local_q = {q: qubit_index[pq] for q, pq in zip(block.qubits, parent_qubits)}
    local_c = {c: clbit_index[pc] for c, pc in zip(block.clbits, parent_clbits)}
    return _qc_instructions_to_spec(block, local_q, local_c)


Sequence_Like = Any


MAX_FOR_UNROLL_ITERATIONS = 4096


def _qc_instructions_to_spec(
    qc: QuantumCircuit,
    qubit_index: Mapping[Any, int],
    clbit_index: Mapping[Any, int],
    _for_iter_budget: list[int] | None = None,
) -> list[dict[str, Any]]:
    ops: list[dict[str, Any]] = []
    for inst in qc.data:
        op = inst.operation
        q_idx = [qubit_index[q] for q in inst.qubits]
        c_idx = [clbit_index[c] for c in inst.clbits]

        if isinstance(op, IfElseOp):
            cond_spec = _convert_condition_to_spec(op.condition, clbit_index)
            then_ops = _body_ops_to_spec(
                op.blocks[0], inst.qubits, inst.clbits, qubit_index, clbit_index
            )
            else_ops = (
                _body_ops_to_spec(
                    op.blocks[1], inst.qubits, inst.clbits, qubit_index, clbit_index
                )
                if len(op.blocks) > 1 and op.blocks[1] is not None
                else None
            )
            ops.append(
                {
                    "kind": "if_else",
                    "condition": cond_spec,
                    "then_ops": then_ops,
                    "else_ops": else_ops,
                }
            )
        elif isinstance(op, WhileLoopOp):
            cond_spec = _convert_condition_to_spec(op.condition, clbit_index)
            body_ops = _body_ops_to_spec(
                op.blocks[0], inst.qubits, inst.clbits, qubit_index, clbit_index
            )
            ops.append(
                {
                    "kind": "while_loop",
                    "condition": cond_spec,
                    "body_ops": body_ops,
                    "max_iterations": None,
                }
            )
        elif isinstance(op, SwitchCaseOp):
            target = op.target
            if isinstance(target, ClassicalRegister):
                bits = [clbit_index[b] for b in target]
                reg_name = target.name
            elif isinstance(target, Clbit):
                bits = [clbit_index[target]]
                reg_name = "c"
            elif isinstance(target, expr.Var) and isinstance(target.var, ClassicalRegister):
                bits = [clbit_index[b] for b in target.var]
                reg_name = target.var.name
            else:
                raise ValueError(f"unsupported SwitchCaseOp target: {type(target).__name__}")

            cases_spec: list[dict[str, Any]] = []
            default_ops: list[dict[str, Any]] | None = None
            for labels, blk in op.cases_specifier():
                blk_ops = _body_ops_to_spec(
                    blk, inst.qubits, inst.clbits, qubit_index, clbit_index
                )
                if labels == CASE_DEFAULT or (
                    isinstance(labels, tuple) and CASE_DEFAULT in labels
                ):
                    default_ops = blk_ops
                elif isinstance(labels, int):
                    cases_spec.append({"labels": [int(labels)], "ops": blk_ops})
                else:
                    cases_spec.append(
                        {"labels": [int(lbl) for lbl in labels], "ops": blk_ops}
                    )
            ops.append(
                {
                    "kind": "switch_case",
                    "register_name": reg_name,
                    "bits": bits,
                    "cases": cases_spec,
                    "default_ops": default_ops,
                }
            )
        elif isinstance(op, ForLoopOp):
            budget = _for_iter_budget if _for_iter_budget is not None else [0]
            indexset, loop_param, body = op.params
            outer_q = list(inst.qubits)
            outer_c = list(inst.clbits)
            q_map = {inner_q: outer_q[i] for i, inner_q in enumerate(body.qubits)}
            c_map = {inner_c: outer_c[i] for i, inner_c in enumerate(body.clbits)}
            for val in indexset:
                budget[0] += 1
                if budget[0] > MAX_FOR_UNROLL_ITERATIONS:
                    raise ValueError(
                        f"ForLoopOp unrolling exceeded MAX_FOR_UNROLL_ITERATIONS ({MAX_FOR_UNROLL_ITERATIONS})"
                    )
                if loop_param is not None:
                    bound_body = body.assign_parameters({loop_param: val}, inplace=False)
                else:
                    bound_body = body
                local_q_idx = {iq: qubit_index[q_map[iq]] for iq in bound_body.qubits}
                local_c_idx = {ic: clbit_index[c_map[ic]] for ic in bound_body.clbits}
                ops.extend(
                    _qc_instructions_to_spec(
                        bound_body, local_q_idx, local_c_idx, _for_iter_budget=budget
                    )
                )
        elif isinstance(op, Measure):
            ops.append({"kind": "measure", "qubit": q_idx[0], "clbit": c_idx[0]})
        elif isinstance(op, Reset):
            ops.append({"kind": "reset", "qubit": q_idx[0]})
        elif isinstance(op, Barrier):
            ops.append({"kind": "barrier", "qubits": q_idx})
        elif isinstance(op, ControlFlowOp):
            raise ValueError(f"unsupported Qiskit ControlFlowOp: {op.name}")
        else:
            params = [float(p) for p in op.params]
            ops.append(
                {
                    "kind": "gate",
                    "name": op.name.lower(),
                    "qubits": q_idx,
                    "params": params,
                }
            )
    return ops


def qiskit_circuit_to_dynamic_spec(qc: QuantumCircuit) -> dict[str, Any]:
    """Convert a Qiskit `QuantumCircuit` (including `ControlFlowOp`) into a QCC dynamic spec dict."""
    q_idx = {q: i for i, q in enumerate(qc.qubits)}
    c_idx = {c: i for i, c in enumerate(qc.clbits)}
    ops = _qc_instructions_to_spec(qc, q_idx, c_idx)
    return {
        "num_qubits": qc.num_qubits,
        "num_clbits": qc.num_clbits,
        "global_phase": float(qc.global_phase),
        "ops": ops,
    }


def _spec_cond_to_qiskit(
    cond: Mapping[str, Any], creg: ClassicalRegister
) -> Any:
    kind = cond["kind"]
    if kind == "bit_eq":
        b = creg[int(cond["bit"])]
        expected = bool(cond["expected"])
        return (b, 1 if expected else 0)
    if kind == "reg_eq":
        bits = [int(i) for i in cond["bits"]]
        if bits == list(range(len(creg))):
            return (creg, int(cond["value"]))
        val = int(cond["value"])
        acc = None
        for idx, b_i in enumerate(bits):
            bit_val = bool((val >> idx) & 1)
            term = expr.equal(expr.Var(creg[b_i], expr.types.Bool()), expr.Value(bit_val, expr.types.Bool()))
            acc = term if acc is None else expr.logic_and(acc, term)
        return acc
    if kind == "reg_ne":
        inner = _spec_cond_to_qiskit({"kind": "reg_eq", "bits": cond["bits"], "value": cond["value"]}, creg)
        if isinstance(inner, tuple):
            return expr.not_equal(
                expr.Var(creg, expr.types.Uint(len(creg))),
                expr.Value(int(cond["value"]), expr.types.Uint(len(creg))),
            )
        return expr.logic_not(inner)
    if kind == "not":
        inner = _spec_cond_to_qiskit(cond["inner"], creg)
        if isinstance(inner, tuple):
            tgt, v = inner
            if isinstance(tgt, Clbit):
                return (tgt, 0 if v else 1)
            return expr.not_equal(
                expr.Var(tgt, expr.types.Uint(len(tgt))),
                expr.Value(int(v), expr.types.Uint(len(tgt))),
            )
        return expr.logic_not(inner)
    if kind in ("and", "or", "xor"):
        lhs = _to_expr(_spec_cond_to_qiskit(cond["lhs"], creg))
        rhs = _to_expr(_spec_cond_to_qiskit(cond["rhs"], creg))
        if kind == "and":
            return expr.logic_and(lhs, rhs)
        if kind == "or":
            return expr.logic_or(lhs, rhs)
        return expr.bit_xor(lhs, rhs)
    raise ValueError(f"unsupported condition spec kind: {kind}")


def _to_expr(cond: Any) -> expr.Expr:
    if isinstance(cond, expr.Expr):
        return cond
    if isinstance(cond, tuple):
        tgt, v = cond
        if isinstance(tgt, Clbit):
            return expr.equal(
                expr.Var(tgt, expr.types.Bool()),
                expr.Value(bool(v), expr.types.Bool()),
            )
        return expr.equal(
            expr.Var(tgt, expr.types.Uint(len(tgt))),
            expr.Value(int(v), expr.types.Uint(len(tgt))),
        )
    raise ValueError(f"cannot lift condition {cond!r} to expr.Expr")


def _instantiate_gate(name: str, params: list[float]) -> Any:
    match name:
        case "rz":
            return RZGate(params[0])
        case "sx":
            return SXGate()
        case "sxdg":
            return SXdgGate()
        case "rx":
            return RXGate(params[0])
        case "ry":
            return RYGate(params[0])
        case "x":
            return XGate()
        case "y":
            return YGate()
        case "z":
            return ZGate()
        case "h":
            return HGate()
        case "s":
            return SGate()
        case "sdg":
            return SdgGate()
        case "t":
            return TGate()
        case "tdg":
            return TdgGate()
        case "id" | "i":
            return IGate()
        case "p" | "u1":
            return PhaseGate(params[0])
        case "u" | "u3":
            return UGate(params[0], params[1], params[2])
        case "cx":
            return CXGate()
        case "cz":
            return CZGate()
        case "ecr":
            return ECRGate()
        case "iswap":
            return iSwapGate()
        case "rxx":
            return RXXGate(params[0])
        case "rzz":
            return RZZGate(params[0])
        case "swap":
            return SwapGate()
        case other:
            raise ValueError(f"unsupported gate in dynamic reconstruction: {other}")


def _append_ops_to_qc(
    qc: QuantumCircuit,
    ops: list[dict[str, Any]],
    qreg: QuantumRegister,
    creg: ClassicalRegister | None,
) -> None:
    for op in ops:
        kind = op["kind"]
        if kind == "gate":
            q_args = [qreg[int(i)] for i in op["qubits"]]
            qc.append(_instantiate_gate(op["name"], [float(p) for p in op["params"]]), q_args)
        elif kind == "measure":
            assert creg is not None
            qc.measure(qreg[int(op["qubit"])], creg[int(op["clbit"])])
        elif kind == "reset":
            qc.reset(qreg[int(op["qubit"])])
        elif kind == "barrier":
            q_args = [qreg[int(i)] for i in op["qubits"]] if op["qubits"] else list(qreg)
            qc.barrier(*q_args)
        elif kind == "if_else":
            assert creg is not None
            cond = _spec_cond_to_qiskit(op["condition"], creg)
            then_qc = QuantumCircuit(qreg, creg)
            _append_ops_to_qc(then_qc, op["then_ops"], qreg, creg)
            else_qc = None
            if op.get("else_ops") is not None:
                else_qc = QuantumCircuit(qreg, creg)
                _append_ops_to_qc(else_qc, op["else_ops"], qreg, creg)
            qc.append(IfElseOp(cond, then_qc, else_qc), list(qreg), list(creg))
        elif kind == "while_loop":
            assert creg is not None
            cond = _spec_cond_to_qiskit(op["condition"], creg)
            body_qc = QuantumCircuit(qreg, creg)
            _append_ops_to_qc(body_qc, op["body_ops"], qreg, creg)
            qc.append(WhileLoopOp(cond, body_qc), list(qreg), list(creg))
        elif kind == "switch_case":
            assert creg is not None
            bits = [int(i) for i in op["bits"]]
            target = creg if bits == list(range(len(creg))) else creg[bits[0]]
            cases_spec: list[tuple[Any, QuantumCircuit]] = []
            for arm in op["cases"]:
                arm_qc = QuantumCircuit(qreg, creg)
                _append_ops_to_qc(arm_qc, arm["ops"], qreg, creg)
                labels = tuple(int(l) for l in arm["labels"])
                cases_spec.append((labels, arm_qc))
            if op.get("default_ops") is not None:
                def_qc = QuantumCircuit(qreg, creg)
                _append_ops_to_qc(def_qc, op["default_ops"], qreg, creg)
                cases_spec.append((CASE_DEFAULT, def_qc))
            qc.append(SwitchCaseOp(target, cases_spec), list(qreg), list(creg))
        else:
            raise ValueError(f"unsupported dynamic op kind during Qiskit reconstruction: {kind}")


def dynamic_spec_to_qiskit_circuit(
    spec: Mapping[str, Any],
) -> QuantumCircuit:
    """Reconstruct a Qiskit `QuantumCircuit` from a compiled QCC dynamic result dict."""
    num_q = int(spec["num_physical_qubits"])
    num_c = int(spec["num_clbits"])
    qreg = QuantumRegister(num_q, "q")
    if num_c > 0:
        creg = ClassicalRegister(num_c, "c")
        qc = QuantumCircuit(qreg, creg, global_phase=float(spec.get("global_phase", 0.0)))
    else:
        creg = None
        qc = QuantumCircuit(qreg, global_phase=float(spec.get("global_phase", 0.0)))
    _append_ops_to_qc(qc, spec["ops"], qreg, creg)
    return qc


def compile_dynamic_with_qcc(
    circuit: QuantumCircuit,
    *,
    coupling_map: CouplingMap | list[tuple[int, int]] | None = None,
    target: Target | None = None,
    dynamic_capabilities: Mapping[str, Any] | None = None,
    basis_mode: str | None = None,
    opt_level: int = 2,
    kak_resynthesis: bool | None = None,
    simulate_shots: int | None = None,
    seed: int = 42,
    max_while_iterations: int = 1024,
) -> tuple[QuantumCircuit, dict[str, Any]]:
    """Compile a Qiskit dynamic `QuantumCircuit` (`IfElseOp`/`WhileLoopOp`/`SwitchCaseOp`) via QCC."""
    spec = qiskit_circuit_to_dynamic_spec(circuit)

    caps = dict(dynamic_capabilities) if dynamic_capabilities is not None else None
    if caps is None and target is not None:
        caps = extract_dynamic_capabilities_from_target(target)

    if target is not None:
        cm = target.build_coupling_map()
        num_phys = target.num_qubits
        edges = [(int(u), int(v)) for u, v in cm.get_edges()] if cm is not None else []
        directed = True
    elif isinstance(coupling_map, CouplingMap):
        edges = [(int(u), int(v)) for u, v in coupling_map.get_edges()]
        num_phys = max(coupling_map.size(), circuit.num_qubits)
        directed = True
    elif coupling_map is not None:
        edges = [(int(u), int(v)) for u, v in coupling_map]
        max_p = max((max(u, v) for u, v in edges), default=circuit.num_qubits - 1)
        num_phys = max(max_p + 1, circuit.num_qubits)
        directed = True
    else:
        raise TranspilerError("compile_dynamic_with_qcc requires either `target` or `coupling_map`")

    try:
        effective_basis_mode = basis_mode
        if effective_basis_mode is None and target is not None:
            op_names = {n.lower() for n in target.operation_names}
            if "cx" not in op_names:
                if "cz" in op_names:
                    effective_basis_mode = (
                        "heron_fractional" if "rzz" in op_names else "cz"
                    )
                elif "ecr" in op_names:
                    effective_basis_mode = "ecr"
                elif "iswap" in op_names:
                    effective_basis_mode = "iswap"
                elif "rxx" in op_names:
                    effective_basis_mode = "rxx"
                elif "rzz" in op_names:
                    effective_basis_mode = "rzz"
        res = compile_dynamic_circuit(
            spec,
            edges,
            num_phys,
            directed=directed,
            dynamic_capabilities=caps,
            basis_mode=effective_basis_mode,
            opt_level=opt_level,
            kak_resynthesis=kak_resynthesis,
            simulate_shots=simulate_shots,
            seed=seed,
            max_while_iterations=max_while_iterations,
        )
    except ValueError as exc:
        raise TranspilerError(f"Dynamic control-flow rejected by QCC: {exc}") from exc

    compiled_qc = dynamic_spec_to_qiskit_circuit(res)
    return compiled_qc, res


def simulate_dynamic_with_qcc(
    circuit: QuantumCircuit,
    *,
    shots: int = 1024,
    seed: int = 42,
    max_while_iterations: int = 1024,
) -> dict[str, int]:
    """Run QCC's seeded Rust dynamic trajectory simulator directly on a Qiskit `QuantumCircuit`."""
    spec = qiskit_circuit_to_dynamic_spec(circuit)
    return simulate_dynamic_circuit_spec(
        spec, shots=shots, seed=seed, max_while_iterations=max_while_iterations
    )


def run_dynamic_dag_pass(
    dag: DAGCircuit,
    *,
    coupling_map: CouplingMap | list[tuple[int, int]] | None,
    target: Target | None,
    basis_mode: str | None,
    opt_level: int,
    kak_resynthesis: bool | None,
) -> tuple[DAGCircuit, dict[str, Any]]:
    """Run dynamic QCC compilation inside `QccTranspilePass.run` when `dag` contains `ControlFlowOp`."""
    from qiskit.converters import circuit_to_dag, dag_to_circuit

    qc = dag_to_circuit(dag)
    compiled_qc, res = compile_dynamic_with_qcc(
        qc,
        coupling_map=coupling_map,
        target=target,
        basis_mode=basis_mode,
        opt_level=opt_level,
        kak_resynthesis=kak_resynthesis,
    )
    out_dag = circuit_to_dag(compiled_qc)
    return out_dag, res
