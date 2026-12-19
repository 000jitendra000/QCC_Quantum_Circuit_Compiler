"""In-process Python bindings and Qiskit 2.6 transpiler plugin for QCC."""

from ._qcc_py import (
    BatchedCompileResult,
    CompiledCircuitResult,
    compile_circuit,
    compile_circuit_batched,
    compile_qasm,
)
from .qiskit_plugin import QccRoutingStagePlugin, QccTranspilePass, compile_with_qcc
from .target_bridge import (
    extract_target_from_qiskit_backend,
    extract_target_from_qiskit_target,
)

__all__ = [
    "BatchedCompileResult",
    "CompiledCircuitResult",
    "QccRoutingStagePlugin",
    "QccTranspilePass",
    "compile_circuit",
    "compile_circuit_batched",
    "compile_qasm",
    "compile_with_qcc",
    "extract_target_from_qiskit_backend",
    "extract_target_from_qiskit_target",
]
