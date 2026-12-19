"""Qiskit BackendV2 / Target calibration extraction bridge for QCC (`V4-S03.P101`).

Unit Conversion Contract (STRICT):
- Qiskit `QubitProperties.t1` (seconds)        -> QCC `t1_us` (microseconds, `x * 1e6`)
- Qiskit `QubitProperties.t2` (seconds)        -> QCC `t2_us` (microseconds, `x * 1e6`)
- Qiskit `QubitProperties.frequency` (Hz)      -> `frequency_hz` (Hz) and `frequency_ghz` (`x * 1e-9`)
- Qiskit `InstructionProperties.duration` (s)  -> QCC `duration_ns` (nanoseconds, `x * 1e9`)
- Qiskit `InstructionProperties.error`         -> QCC `error` (dimensionless probability in `[0, 1]`)

Explicit Unknown Principle:
- Missing (`None`) Qiskit `t1`, `t2`, `frequency`, `readout_error`, `duration`, or `error`
  fields are preserved strictly as `None` and NEVER coerced to `0.0`.
"""

from __future__ import annotations

from collections.abc import Iterable, Mapping
from typing import Any

from qiskit.transpiler import Target

_SEC_TO_US = 1e6
_SEC_TO_NS = 1e9
_HZ_TO_GHZ = 1e-9


def _infer_basis_mode_from_target(target: Target) -> str | None:
    """Infer QCC native two-qubit basis mode from a Qiskit Target."""
    op_names = {str(n).lower() for n in target.operation_names}
    if "cx" not in op_names and "cz" in op_names:
        if "rzz" in op_names:
            return "heron_fractional"
        return "cz"
    return None


def _is_qubit_marked_disabled(qprop: Any) -> bool:
    """Return True if a QubitProperties-like object explicitly marks a qubit non-operational."""
    if qprop is None:
        return False
    operational = getattr(qprop, "operational", None)
    if operational is False:
        return True
    faulty = getattr(qprop, "faulty", None)
    if faulty is True:
        return True
    return False


def _scale_optional(value: Any, factor: float) -> float | None:
    """Scale a numeric value when present, preserving `None` strictly."""
    if value is None:
        return None
    return float(value) * factor


def _optional_float(value: Any) -> float | None:
    """Convert a value to float when present, preserving `None` strictly."""
    if value is None:
        return None
    return float(value)


def _extract_coupling_edges(
    target: Target,
    num_physical: int,
    disabled_qubits: set[int],
) -> tuple[list[tuple[int, int]], bool]:
    """Extract coupling edges from a Qiskit Target while excluding disabled qubits."""
    cm = target.build_coupling_map()
    if cm is None:
        edges = [
            (i, j)
            for i in range(num_physical)
            if i not in disabled_qubits
            for j in range(i + 1, num_physical)
            if j not in disabled_qubits
        ]
        return edges, False

    raw_edges = [
        (int(u), int(v))
        for u, v in cm.get_edges()
        if int(u) not in disabled_qubits and int(v) not in disabled_qubits and int(u) != int(v)
    ]
    edge_set = set(raw_edges)
    is_undirected = all((v, u) in edge_set for u, v in raw_edges)
    if is_undirected:
        canon = sorted({(min(u, v), max(u, v)) for u, v in raw_edges})
        return canon, False
    return sorted(edge_set), True


def extract_target_from_qiskit_target(
    qiskit_target: Target,
    *,
    backend_name: str | None = None,
    timestamp_utc: str | None = None,
    faulty_qubits: Iterable[int] | None = None,
    zz_crosstalk_hz: Mapping[tuple[int, int], float] | None = None,
) -> dict[str, Any]:
    """Extract hardware topology and calibration metrics from a Qiskit `Target`.

    Preserves missing fields strictly as `None`, converts seconds to QCC's expected units
    (`t1`/`t2` in µs, gate/readout durations in ns), and excludes faulty/disabled qubits
    and their incident edges without inventing missing metrics.
    """
    if qiskit_target is None:
        raise ValueError("qiskit_target must not be None")
    num_physical = int(qiskit_target.num_qubits)
    if num_physical <= 0:
        raise ValueError(f"qiskit_target must have >= 1 physical qubit, got {num_physical}")

    disabled: set[int] = set()
    if faulty_qubits is not None:
        for q in faulty_qubits:
            qi = int(q)
            if qi < 0 or qi >= num_physical:
                raise ValueError(
                    f"faulty qubit index {qi} out of bounds for {num_physical} physical qubits"
                )
            disabled.add(qi)

    raw_qprops = getattr(qiskit_target, "qubit_properties", None)
    if raw_qprops is not None:
        for q_idx in range(min(len(raw_qprops), num_physical)):
            if _is_qubit_marked_disabled(raw_qprops[q_idx]):
                disabled.add(q_idx)

    qubits_dict: dict[int, dict[str, float | None]] = {}

    def _ensure_qubit_entry(q_idx: int) -> dict[str, float | None]:
        entry = qubits_dict.get(q_idx)
        if entry is None:
            entry = {
                "t1_us": None,
                "t2_us": None,
                "readout_error": None,
                "readout_duration_ns": None,
                "frequency_hz": None,
                "frequency_ghz": None,
            }
            qubits_dict[q_idx] = entry
        return entry

    if raw_qprops is not None:
        for q_idx in range(min(len(raw_qprops), num_physical)):
            if q_idx in disabled:
                continue
            qp = raw_qprops[q_idx]
            if qp is None:
                continue
            t1_us = _scale_optional(getattr(qp, "t1", None), _SEC_TO_US)
            t2_us = _scale_optional(getattr(qp, "t2", None), _SEC_TO_US)
            freq_hz = _optional_float(getattr(qp, "frequency", None))
            freq_ghz = _scale_optional(freq_hz, _HZ_TO_GHZ)
            if t1_us is not None or t2_us is not None or freq_hz is not None:
                entry = _ensure_qubit_entry(q_idx)
                entry["t1_us"] = t1_us
                entry["t2_us"] = t2_us
                entry["frequency_hz"] = freq_hz
                entry["frequency_ghz"] = freq_ghz

    tuples_list: list[dict[str, Any]] = []
    for raw_op_name in qiskit_target.operation_names:
        op_name = str(raw_op_name).lower()
        op_map = qiskit_target[raw_op_name]
        if not isinstance(op_map, Mapping):
            continue

        for qargs, props in op_map.items():
            if props is None:
                continue
            duration_ns = _scale_optional(getattr(props, "duration", None), _SEC_TO_NS)
            error = _optional_float(getattr(props, "error", None))

            # Global instruction entry (`qargs is None`): expand only for 1Q ops on active qubits.
            if qargs is None:
                if op_name in {"measure", "reset", "rz", "sx", "sxdg", "x", "y", "z", "h", "rx", "ry", "u", "u3", "p", "u1", "id"}:
                    if duration_ns is None and error is None:
                        continue
                    for q_idx in range(num_physical):
                        if q_idx in disabled:
                            continue
                        if op_name == "measure":
                            entry = _ensure_qubit_entry(q_idx)
                            if error is not None:
                                entry["readout_error"] = error
                            if duration_ns is not None:
                                entry["readout_duration_ns"] = duration_ns
                        tuples_list.append(
                            {
                                "op": op_name,
                                "qubits": [q_idx],
                                "duration_ns": duration_ns,
                                "error": error,
                            }
                        )
                continue

            q_tuple = [int(q) for q in qargs]
            if any(q < 0 or q >= num_physical for q in q_tuple):
                continue
            if any(q in disabled for q in q_tuple):
                continue
            if op_name == "measure" and len(q_tuple) == 1:
                if error is not None or duration_ns is not None:
                    entry = _ensure_qubit_entry(q_tuple[0])
                    if error is not None:
                        entry["readout_error"] = error
                    if duration_ns is not None:
                        entry["readout_duration_ns"] = duration_ns

            if duration_ns is not None or error is not None:
                tuples_list.append(
                    {
                        "op": op_name,
                        "qubits": q_tuple,
                        "duration_ns": duration_ns,
                        "error": error,
                    }
                )

    crosstalk_dict: dict[tuple[int, int], float] = {}
    if zz_crosstalk_hz is not None:
        for pair, val in zz_crosstalk_hz.items():
            if val is None:
                continue
            a, b = int(pair[0]), int(pair[1])
            if a in disabled or b in disabled:
                continue
            if a == b:
                raise ValueError(f"zz_crosstalk_hz self-pair ({a}, {b}) is invalid")
            if a < 0 or a >= num_physical or b < 0 or b >= num_physical:
                raise ValueError(
                    f"zz_crosstalk_hz pair ({a}, {b}) out of bounds for {num_physical} physical qubits"
                )
            key = (min(a, b), max(a, b))
            crosstalk_dict[key] = float(val)

    coupling_edges, directed_coupling = _extract_coupling_edges(
        qiskit_target, num_physical, disabled
    )
    basis_mode = _infer_basis_mode_from_target(qiskit_target)

    return {
        "source": backend_name if backend_name is not None else "qiskit_target",
        "timestamp_utc": timestamp_utc,
        "num_physical_qubits": num_physical,
        "disabled_qubits": sorted(disabled),
        "coupling_edges": coupling_edges,
        "directed_coupling": directed_coupling,
        "basis_mode": basis_mode,
        "qubits": qubits_dict,
        "tuples": tuples_list,
        "zz_crosstalk_hz": crosstalk_dict,
    }


def extract_target_from_qiskit_backend(
    backend: Any,
    *,
    timestamp_utc: str | None = None,
) -> dict[str, Any]:
    """Extract hardware topology and calibration metrics from a Qiskit `BackendV2`."""
    if backend is None:
        raise ValueError("backend must not be None")
    qiskit_target = getattr(backend, "target", None)
    if qiskit_target is None:
        raise ValueError("Qiskit backend does not expose a non-None `target` attribute")

    backend_name = getattr(backend, "name", None)
    if callable(backend_name):
        backend_name = backend_name()
    if backend_name is None:
        backend_name = type(backend).__name__

    faulty_qubits: list[int] | None = None
    inferred_ts = timestamp_utc
    props_fn = getattr(backend, "properties", None)
    if callable(props_fn):
        try:
            props = props_fn()
        except Exception:
            props = None
        if props is not None:
            fq_fn = getattr(props, "faulty_qubits", None)
            if callable(fq_fn):
                try:
                    fq = fq_fn()
                    if fq is not None:
                        faulty_qubits = [int(q) for q in fq]
                except Exception:
                    faulty_qubits = None
            if inferred_ts is None:
                lud = getattr(props, "last_update_date", None)
                if lud is not None and hasattr(lud, "isoformat"):
                    inferred_ts = str(lud.isoformat())

    return extract_target_from_qiskit_target(
        qiskit_target,
        backend_name=str(backend_name),
        timestamp_utc=inferred_ts,
        faulty_qubits=faulty_qubits,
    )


def calibration_has_data(extracted: Mapping[str, Any] | None) -> bool:
    """Return True when an extracted calibration dict carries any known metric."""
    if not extracted:
        return False
    if extracted.get("qubits"):
        return True
    if extracted.get("tuples"):
        return True
    if extracted.get("zz_crosstalk_hz"):
        return True
    return False
