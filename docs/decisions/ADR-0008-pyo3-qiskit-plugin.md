# ADR-0008: Isolated PyO3 FFI Bridge & Qiskit 2.6 Plugin Architecture

- **Status**: Accepted (WP7b — Post-v0.3.0)
- **Date**: 2026-12-17
- **Deciders**: QCC Core Engineering

---

## 1. Context

QCC (`v0.3.0` + WP6 KAK resynthesis + WP7a Grid/Heavy-Hex 27q–127q scaling) currently exposes compilation only through its Rust library API and the `qcc` CLI subprocess. Calling the CLI per circuit in Python benchmarks or Qiskit workflows incurs ~10–15 ms of process-startup, OpenQASM 3 serialization/parsing, and manifest file I/O overhead per call, masking QCC's true in-memory compilation speed.

To integrate cleanly with Qiskit `2.6` (`2.6.2`) for in-process benchmarking, `TransformationPass` embedding, and `PassManagerStagePlugin` execution while keeping the core QCC Rust compiler dependency-free, QCC needs a structured FFI boundary.

---

## 2. Decision

### 2.1 Strict Crate Isolation Boundary

- Create a separate standalone crate at `crates/qcc-python/` containing:
  - `Cargo.toml` with an empty `[workspace]` table (opting out of root discovery), `[lib] name = "_qcc_py"`, `crate-type = ["cdylib"]`, `qcc = { path = "../.." }`, and `pyo3 = { version = "0.29.0", features = ["extension-module"] }`.
  - `pyproject.toml` configured for `maturin` PEP 517 builds into the `qcc_py` Python package (`python-source = "python"`, `module-name = "qcc_py._qcc_py"`), exposing Qiskit's `qiskit.transpiler.routing` entry point `qcc = "qcc_py.qiskit_plugin:QccRoutingStagePlugin"`.
- **Root `qcc` stays 100% pure Rust**: Zero Python, `pyo3`, or Qiskit dependencies or build scripts may be added to root `/Cargo.toml`, `/Cargo.lock`, or `/src/`. Root `cargo test --offline` and `cargo clippy` continue to compile and pass identically on environments without Python headers or `.venv` tooling.

### 2.2 Zero-Subprocess Structured FFI API (`qcc_py._qcc_py`)

Expose two primary Rust functions via PyO3 (no CLI spawning, no temp files, no stdout parsing):

1. `compile_circuit(...)` (chronological structured AST/DAG tuple boundary):
   - **Signature**:
     ```python
     compile_circuit(
         num_qubits: int,
         ops: Sequence[tuple[str, Sequence[int], Sequence[float]]],
         coupling_edges: Sequence[tuple[int, int]],
         num_physical_qubits: int,
         *,
         opt_level: int = 2,
         elide_swaps: bool = True,
         kak_resynthesis: bool = False,
         routing_candidates: int = 1,
         routing_objective: str = "min-swaps",
         global_phase: float = 0.0,
         num_clbits: int = 0,
         directed_coupling: bool = False,
         verification_enabled: bool = True,
     ) -> CompiledCircuitResult
     ```
   - **Chronological `ops` Representation**: Preserves exact chronological instruction order across quantum gates (`"rx"`, `"cx"`, ...), `"measure"` (`qubits = [q, clbit]`), `"reset"` (`qubits = [q]`), and `"barrier"` (`qubits = [...]`). Classical registers (`num_clbits`) are declared when `num_clbits > 0` or when `measure` operations target classical indices.
   - **Input Semantics**: Constructs `CircuitBuilder` directly in memory (`q0` = LSB little-endian), maps `ops` through QCC's unitary and non-unitary constructors (failing closed with `ValueError` on unsupported/unknown gates, duplicate/out-of-bounds operands, arity mismatches, or non-finite parameters), and constructs an uncalibrated `{rz, sx, cx}` (plus `measure`/`reset`) `Target` matching `coupling_edges` and `directed_coupling` (explicit `None` for unknown durations/calibrations).
   - **Return Payload (`CompiledCircuitResult` `#[pyclass]`)**:
     - `physical_ops`: `list[tuple[str, list[int], list[float]]]` (chronological physical instructions where `"measure"` encodes `[phys_q, clbit]`)
     - `num_logical_qubits`: `int`
     - `num_physical_qubits`: `int`
     - `initial_layout`: `list[int]` (`logical q -> physical p` at $t = 0$)
     - `final_layout`: `list[int]` (`logical q -> physical p` at $t = T$)
     - `global_phase`: `float` (radians)
     - `gate_count`, `cx_count`, `router_swaps_inserted`, `depth`: `int`
     - `is_legal`: `bool`
     - `verification_status`: `str` (`"verified_equivalent"`, `"skipped_exceeds_qubit_limit"`, `"skipped_non_unitary"`, `"disabled"`, or `"verified_not_equivalent"`)
     - `is_equivalent`: `bool` (strictly `False` unless statevector verification actually ran and passed)
     - `compile_time_ms`: `float` (measured strictly in-Rust via `Instant::now()`)

2. `compile_qasm(...)` (convenience OpenQASM 3 string entry point):
   - Parses OpenQASM 3 in memory via `qcc::frontend::lower_qasm_source`, compiles via `CompilerPipeline` against a named topology preset (`"linear"`, `"ring"`, `"grid:RxC"`, `"heavy_hex_27"`, `"heavy_hex_65"`, `"heavy_hex_127"`) or explicit `coupling_edges`, and returns `(qasm_out: str, result: CompiledCircuitResult)`.

### 2.3 Qiskit 2.6 Integration Layer (`python/qcc_py/qiskit_plugin.py`)

Provide three composable Qiskit 2.6 entry points cleanly separated from core QCC semantics:

1. **`QccTranspilePass(TransformationPass)`**:
   - Extracts coupling edges (from `CouplingMap` or `Target`, preserving directionality if asymmetric), converts supported `DAGCircuit` instructions into chronological `(name, qubit_indices, float_params)` tuples, **fails closed** (`TranspilerError`) on unsupported dynamic/control-flow/opaque instructions or unbound symbolic `ParameterExpression`s (never silently drops phase, gates, or measurements), invokes `compile_circuit` in-process, and rebuilds the physical `DAGCircuit` with `{rz, sx, cx}` (plus `measure`/`reset`/`barrier` if present) and exact `global_phase`.
   - Sets Qiskit 2.6 `property_set` invariants truthfully: allocates `QuantumRegister(num_physical - num_logical, "ancilla")` in `original_qubit_indices` when needed and populates `property_set["layout"]` (`L_initial`), `property_set["num_input_qubits"]`, `property_set["virtual_permutation_layout"] = None`, and `property_set["final_layout"]` mapping `phys_dag.qubits[L_initial[q]] -> L_final[q]` (plus unused ancilla permutation).
2. **`compile_with_qcc(circuit, coupling_map=None, target=None, ...)`**:
   - Runs `PassManager([QccTranspilePass(...)])` directly on a `QuantumCircuit` and returns the transpiled `QuantumCircuit` with `.layout` (`TranspileLayout`) populated.
3. **`QccRoutingStagePlugin(PassManagerStagePlugin)`**:
   - Registered under `[project.entry-points."qiskit.transpiler.routing"] qcc = "qcc_py.qiskit_plugin:QccRoutingStagePlugin"`.
   - Supports `qiskit.transpiler.transpile(..., routing_method="qcc")` on embedded physical DAGs (already expanded to `num_physical` qubits by Qiskit's layout stage) by routing via `compile_circuit`, updating `property_set["final_layout"]`, and composing cleanly with any prior Qiskit layout.

### 2.4 Verification & Benchmark Plan (WP7b-2 / WP8)

1. **Qiskit Statevector Equivalence Suite (`pytest`)**:
   - Verify `QccTranspilePass` / `compile_with_qcc` across all 18 Phase 70 workloads (`B=1`, `B=4`, and `kak_resynthesis` on/off) plus targets with spare ancillas and global phase: reconstruct expected full physical statevector from `Statevector.from_instruction(qc)` mapped through `tqc.layout.final_index_layout()` with unused ancillas constrained to $|0\rangle$ (ADR-0001), asserting max amplitude error $< 10^{-12}$.
   - Verify `PassManagerStagePlugin` (`transpile(..., routing_method="qcc")`) discovery via `list_stage_plugins("routing")` and `Statevector` equivalence (`max_err < 1e-12`).
   - Verify fail-closed rejection (`TranspilerError` / `ValueError`) on unsupported gates, dynamic control flow (`if_test`), unbound `Parameter`s, and under-sized coupling maps.
2. **In-Process Apples-to-Apples Latency & Quality Benchmark**:
   - Measure wall-clock compile latency in-process comparing `compile_with_qcc` (`B=1`, `B=4`, with/without KAK) vs. `qiskit.transpile(..., optimization_level=2)` across the 18 Phase 70 workloads and 27q / 65q / 127q Heavy-Hex circuits.
```,Overwrite:true,Path: