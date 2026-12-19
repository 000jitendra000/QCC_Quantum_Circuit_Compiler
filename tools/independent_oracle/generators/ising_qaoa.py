"""Deterministic canonical generators for QAOA, Ising Trotter, and controlled-phase cases.

Constructs neutral operation tuples independently of QCC output so the Qiskit
2.6.2 reference simulator never shares code or assumptions with QCC's compiler.
"""

from __future__ import annotations

from dataclasses import dataclass
import math
import random
from typing import Sequence

from qiskit import QuantumCircuit

OpTuple = tuple[str, tuple[int, ...], tuple[float, ...]]


@dataclass(frozen=True)
class FractionalOracleCase:
    """Neutral canonical test case for independent fractional-gate verification."""

    case_id: str
    family: str
    num_qubits: int
    ops: tuple[OpTuple, ...]
    target_preset: str = "heron_line_5_fractional"
    seed: int = 0

    def to_openqasm3(self) -> str:
        """Render the neutral logical case to standard OpenQASM 3 for QCC CLI ingestion.

        For `rzz` logical steps, expands to `cx; rz(theta); cx` so QCC's strict MVP
        OpenQASM 3 parser ingests it while keeping the neutral op sequence independent.
        """
        lines = [
            "OPENQASM 3.0;",
            'include "stdgates.inc";',
            "",
            f"qubit[{self.num_qubits}] q;",
            "",
        ]
        for name, qs, ps in self.ops:
            if name == "h":
                lines.append(f"h q[{qs[0]}];")
            elif name == "x":
                lines.append(f"x q[{qs[0]}];")
            elif name == "z":
                lines.append(f"z q[{qs[0]}];")
            elif name == "rx":
                lines.append(f"rx({ps[0]:.17g}) q[{qs[0]}];")
            elif name == "ry":
                lines.append(f"ry({ps[0]:.17g}) q[{qs[0]}];")
            elif name == "rz":
                lines.append(f"rz({ps[0]:.17g}) q[{qs[0]}];")
            elif name == "cx":
                lines.append(f"cx q[{qs[0]}], q[{qs[1]}];")
            elif name == "cz":
                lines.append(f"cz q[{qs[0]}], q[{qs[1]}];")
            elif name == "rzz":
                theta = ps[0]
                lines.append(f"cx q[{qs[0]}], q[{qs[1]}];")
                lines.append(f"rz({theta:.17g}) q[{qs[1]}];")
                lines.append(f"cx q[{qs[0]}], q[{qs[1]}];")
            else:
                raise ValueError(f"Unsupported canonical generator op: {name}")
        lines.append("")
        return "\n".join(lines)


def build_qiskit_logical_circuit(case: FractionalOracleCase) -> QuantumCircuit:
    """Independently build the logical Qiskit QuantumCircuit directly from `case`."""
    qc = QuantumCircuit(case.num_qubits)
    for name, qs, ps in case.ops:
        if name == "h":
            qc.h(qs[0])
        elif name == "x":
            qc.x(qs[0])
        elif name == "z":
            qc.z(qs[0])
        elif name == "rx":
            qc.rx(ps[0], qs[0])
        elif name == "ry":
            qc.ry(ps[0], qs[0])
        elif name == "rz":
            qc.rz(ps[0], qs[0])
        elif name == "cx":
            qc.cx(qs[0], qs[1])
        elif name == "cz":
            qc.cz(qs[0], qs[1])
        elif name == "rzz":
            qc.rzz(ps[0], qs[0], qs[1])
        else:
            raise ValueError(f"Unsupported canonical reference op: {name}")
    return qc


def generate_qaoa_maxcut_cases(seed: int = 9601) -> list[FractionalOracleCase]:
    """Generate deterministic QAOA MaxCut cases on 3q-5q graphs."""
    rng = random.Random(seed)
    cases: list[FractionalOracleCase] = []
    specs: Sequence[tuple[int, list[tuple[int, int]], int]] = [
        (3, [(0, 1), (1, 2)], 1),
        (3, [(0, 1), (1, 2), (0, 2)], 2),
        (4, [(0, 1), (1, 2), (2, 3)], 2),
        (4, [(0, 1), (1, 2), (2, 3), (0, 3)], 2),
        (5, [(0, 1), (1, 2), (2, 3), (3, 4)], 2),
        (5, [(0, 1), (1, 2), (2, 3), (3, 4), (0, 2)], 1),
    ]
    for idx, (nq, edges, layers) in enumerate(specs):
        ops: list[OpTuple] = [("h", (i,), ()) for i in range(nq)]
        for _ in range(layers):
            gamma = rng.uniform(0.1, math.pi * 0.9)
            beta = rng.uniform(0.1, math.pi * 0.8)
            for u, v in edges:
                ops.append(("cx", (u, v), ()))
                ops.append(("rz", (v,), (gamma,)))
                ops.append(("cx", (u, v), ()))
            for i in range(nq):
                ops.append(("rx", (i,), (2.0 * beta,)))
        cases.append(
            FractionalOracleCase(
                case_id=f"qaoa_maxcut_{idx:02d}_{nq}q_p{layers}",
                family="qaoa_maxcut",
                num_qubits=nq,
                ops=tuple(ops),
                seed=seed + idx,
            )
        )
    return cases


def generate_ising_trotter_cases(seed: int = 9650) -> list[FractionalOracleCase]:
    """Generate 1D/2D Ising Trotter cases covering negative, >pi/2, and pi/2 boundary angles."""
    rng = random.Random(seed)
    cases: list[FractionalOracleCase] = []
    angle_sets: list[tuple[str, int, list[tuple[int, int]], list[float]]] = [
        ("neg_angles_4q", 4, [(0, 1), (1, 2), (2, 3)], [-0.41, -0.73, -1.12]),
        ("obtuse_angles_4q", 4, [(0, 1), (1, 2), (2, 3)], [2.1, 2.75, -2.3]),
        ("half_pi_boundary_4q", 4, [(0, 1), (1, 2), (2, 3)], [math.pi / 2.0, -math.pi / 2.0, 0.45]),
        ("near_zero_snap_3q", 3, [(0, 1), (1, 2)], [1e-15, 0.62]),
        ("mixed_2d_5q", 5, [(0, 1), (1, 2), (2, 3), (3, 4)], [0.33, -1.9, math.pi / 2.0, 2.4]),
        ("seeded_trotter_5q", 5, [(0, 1), (1, 2), (2, 3), (3, 4)], [rng.uniform(-3.0, 3.0) for _ in range(4)]),
    ]
    for idx, (label, nq, edges, gammas) in enumerate(angle_sets):
        ops: list[OpTuple] = [("h", (i,), ()) for i in range(nq)]
        for (u, v), g in zip(edges, gammas):
            ops.append(("rzz", (u, v), (g,)))
        for i in range(nq):
            ops.append(("rx", (i,), (rng.uniform(0.1, 1.4),)))
        cases.append(
            FractionalOracleCase(
                case_id=f"ising_trotter_{idx:02d}_{label}",
                family="ising_trotter",
                num_qubits=nq,
                ops=tuple(ops),
                seed=seed + idx,
            )
        )
    return cases


def generate_controlled_phase_cases(seed: int = 9700) -> list[FractionalOracleCase]:
    """Generate controlled-phase / CRZ / random 2Q fractional cases."""
    rng = random.Random(seed)
    cases: list[FractionalOracleCase] = []
    for idx in range(6):
        nq = 3 if idx < 3 else 4
        ops: list[OpTuple] = [("h", (i,), ()) for i in range(nq)]
        for step in range(3):
            u = step % (nq - 1)
            v = u + 1
            theta = rng.uniform(-2.8, 2.8)
            if (idx + step) % 2 == 0:
                # CRZ(theta) = rz(theta/2) cx rz(-theta/2) cx
                ops.append(("rz", (v,), (0.5 * theta,)))
                ops.append(("cx", (u, v), ()))
                ops.append(("rz", (v,), (-0.5 * theta,)))
                ops.append(("cx", (u, v), ()))
            else:
                # Random local + 2Q interaction block
                ops.append(("ry", (u,), (rng.uniform(-1.5, 1.5),)))
                ops.append(("cx", (u, v), ()))
                ops.append(("rz", (v,), (theta,)))
                ops.append(("cx", (v, u), ()))
                ops.append(("rx", (u,), (rng.uniform(-1.5, 1.5),)))
        cases.append(
            FractionalOracleCase(
                case_id=f"ctrl_phase_rand2q_{idx:02d}_{nq}q",
                family="controlled_phase_and_random_2q",
                num_qubits=nq,
                ops=tuple(ops),
                seed=seed + idx,
            )
        )
    return cases


def generate_fractional_suite() -> list[FractionalOracleCase]:
    """Return the full deterministic fractional-gate oracle suite (18 cases)."""
    return (
        generate_qaoa_maxcut_cases()
        + generate_ising_trotter_cases()
        + generate_controlled_phase_cases()
    )
