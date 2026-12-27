"""In-process Python bindings and optional Qiskit 2.6 transpiler plugin for QCC."""

from __future__ import annotations

from importlib import metadata as _metadata
from typing import TYPE_CHECKING, Any

try:
    __version__: str = _metadata.version("qcc-py")
except _metadata.PackageNotFoundError:
    __version__ = "1.5.0"

from ._qcc_py import (
    BatchedCompileResult,
    CompiledCircuitResult,
    compile_circuit,
    compile_circuit_batched,
    compile_dynamic_circuit,
    compile_qasm,
    compute_layout_batched,
    enumerate_dynamic_qasm,
    optimize_physical_circuit_batched,
    simulate_dynamic_circuit_spec,
    simulate_dynamic_qasm,
    translate_circuit_batched,
)

if TYPE_CHECKING:
    from .qiskit_plugin import (
        QccLayoutPass,
        QccLayoutStagePlugin,
        QccOptimizationPass,
        QccOptimizationStagePlugin,
        QccRoutingStagePlugin,
        QccTranslationPass,
        QccTranslationStagePlugin,
        QccTranspilePass,
        compile_dynamic_with_qcc,
        compile_with_qcc,
        extract_dynamic_capabilities_from_target,
        simulate_dynamic_with_qcc,
    )
    from .target_bridge import (
        extract_target_from_qiskit_backend,
        extract_target_from_qiskit_target,
    )

_OPTIONAL_QISKIT_EXPORTS: dict[str, str] = {
    "QccLayoutPass": ".qiskit_plugin",
    "QccLayoutStagePlugin": ".qiskit_plugin",
    "QccOptimizationPass": ".qiskit_plugin",
    "QccOptimizationStagePlugin": ".qiskit_plugin",
    "QccRoutingStagePlugin": ".qiskit_plugin",
    "QccTranslationPass": ".qiskit_plugin",
    "QccTranslationStagePlugin": ".qiskit_plugin",
    "QccTranspilePass": ".qiskit_plugin",
    "compile_dynamic_with_qcc": ".qiskit_plugin",
    "compile_with_qcc": ".qiskit_plugin",
    "extract_dynamic_capabilities_from_target": ".qiskit_plugin",
    "simulate_dynamic_with_qcc": ".qiskit_plugin",
    "extract_target_from_qiskit_backend": ".target_bridge",
    "extract_target_from_qiskit_target": ".target_bridge",
}


def __getattr__(name: str) -> Any:
    """Lazily import optional Qiskit integration symbols so blank venvs work cleanly."""
    mod_name = _OPTIONAL_QISKIT_EXPORTS.get(name)
    if mod_name is None:
        raise AttributeError(f"module {__name__!r} has no attribute {name!r}")
    import importlib

    try:
        mod = importlib.import_module(mod_name, __name__)
    except ModuleNotFoundError as exc:
        if exc.name == "qiskit" or (exc.name and exc.name.startswith("qiskit.")):
            raise ImportError(
                f"{name!r} requires optional dependency 'qiskit>=2.0'. "
                "Install Qiskit or use pure-Rust qcc_py functions (`compile_qasm`, "
                "`compile_circuit`, `compile_circuit_batched`)."
            ) from exc
        raise
    value = getattr(mod, name)
    globals()[name] = value
    return value


__all__ = [
    "BatchedCompileResult",
    "CompiledCircuitResult",
    "QccLayoutPass",
    "QccLayoutStagePlugin",
    "QccOptimizationPass",
    "QccOptimizationStagePlugin",
    "QccRoutingStagePlugin",
    "QccTranslationPass",
    "QccTranslationStagePlugin",
    "QccTranspilePass",
    "compile_circuit",
    "compile_circuit_batched",
    "compile_dynamic_circuit",
    "compile_dynamic_with_qcc",
    "compile_qasm",
    "compile_with_qcc",
    "compute_layout_batched",
    "enumerate_dynamic_qasm",
    "extract_dynamic_capabilities_from_target",
    "extract_target_from_qiskit_backend",
    "extract_target_from_qiskit_target",
    "optimize_physical_circuit_batched",
    "simulate_dynamic_circuit_spec",
    "simulate_dynamic_qasm",
    "simulate_dynamic_with_qcc",
    "translate_circuit_batched",
]
