# ADR-0012: Structured Dynamic Control-Flow IR, Layout Reconciliation, MCMR Reuse & Trajectory Verification

- **Status**: Accepted & Implemented (Stage `V4-S05`, `v0.8.0` — Phases 110–115 complete)
- **Date**: 2026-12-20
- **Deciders**: QCC Core Engineering
- **Extends**: `QccIR` basic-block DAGs (`src/ir/`), `ADR-0001` (clean ancillas), `ADR-0010` (`Operation::BoxBoundary`), and `ADR-0011` (non-local optimization boundary).

---

## 1. Context

Through `v0.7.5` (`Stage V4-S04`), `QccIR` models strictly straight-line basic-block dependency DAGs (`Circuit`). Dynamic quantum programs—such as quantum teleportation, iterative quantum phase estimation (IQPE), repeat-until-success (RUS) loops, active feedback (`if`/`else`, `switch`), and mid-circuit measurement & reset (`MCMR`)—require representing classical branching and looping directly inside the compiler without degrading static-circuit latency or breaking established optimization/verification contracts.

Two architectural options exist:
1. **Flat arbitrary CFG (`ProgramCfg` with `goto`/arbitrary edges)**: Requires dominance frontiers, phi-nodes, and complex cycle handling across every optimizer, router, emitter, and verifier pass.
2. **Structured nested-region `ControlFlowOp` inside `Operation`**: Stores branch and loop bodies as recursive validated `Circuit` basic-block DAGs embedded inside the parent DAG.

---

## 2. Decisions

### 2.1 Structured Nested-Region `ControlFlow` IR (Over Flat CFG)

- We embed structured control-flow directly inside `Operation::ControlFlow { op: Box<ControlFlowOp>, qubits: Vec<QubitId> }` where each nested body is a standard `Box<Circuit>` sharing the **parent circuit's flat qubit/clbit index space** (`nested.num_qubits() <= parent.num_qubits()`, `nested.num_classical_bits() <= parent.num_classical_bits()`).
- **Rationale**:
  1. Preserves deterministic topological order and Kahn's scheduling inside every basic-block DAG with zero overhead for static circuits (byte-identical `O0`–`O3` outputs).
  2. Maps 1-to-1 onto OpenQASM 3.0 structured control flow (`if`/`else`, `while`, `switch`) and Qiskit `ControlFlowOp` (`IfElseOp`, `WhileLoopOp`, `SwitchCaseOp`).
  3. Enforces lexical wire scoping and eliminates arbitrary irreducible CFG cycles.
  4. Acts as a strict **opaque quantum+classical barrier** (`wire_effects().is_barrier = true`, `is_unitary() = false`, `SemanticClass::ClassicalControl`) with `qubits` holding the sorted deduplicated union of all qubits touched anywhere in any nested body, and `classical_reads`/`classical_writes` covering all predicate bits plus nested reads/writes.

### 2.2 Frozen `ClassicalCondition` Semantics (Little-Endian, `<= 64`-Bit)

`ClassicalCondition` represents pure boolean predicates over declared classical bits:
- `BitEquals { bit: ClassicalBitId, expected: bool }`
- `RegisterEquals { bits: Vec<ClassicalBitId>, value: u64 }`
- `RegisterNotEquals { bits: Vec<ClassicalBitId>, value: u64 }`
- `Not(Box<ClassicalCondition>)`
- `And(Box<ClassicalCondition>, Box<ClassicalCondition>)`
- `Or(Box<ClassicalCondition>, Box<ClassicalCondition>)`
- `Xor(Box<ClassicalCondition>, Box<ClassicalCondition>)`

**Endianness & Width Rules**:
- Multi-bit register values use **little-endian unsigned integer ordering** matching OpenQASM 3 and Qiskit `c == k`: `bits[0]` is LSB (weight `2^0`), `bits[i]` has weight `2^i`.
- Register bit slices MUST satisfy `1 <= bits.len() <= 64`.
- Constant comparison targets MUST fit the register width: when `bits.len() < 64`, `value < (1u64 << bits.len())` is enforced fail-closed.
- Pure deterministic evaluation: `ClassicalCondition::evaluate(&self, clbits: &[bool]) -> Result<bool, IrValidationError>`.

### 2.3 Frozen `ControlFlowOp` Variants & Fail-Closed Validation

```rust
pub struct ClassicalRegisterRef {
    pub name: String,
    pub bits: Vec<ClassicalBitId>, // LSB-first, 1..=64 bits
}

pub struct SwitchCaseArm {
    pub labels: Vec<u64>, // non-empty, unique across all arms in SwitchCase
    pub body: Box<Circuit>,
}

pub enum ControlFlowOp {
    IfElse {
        condition: ClassicalCondition,
        then_body: Box<Circuit>,
        else_body: Option<Box<Circuit>>,
    },
    WhileLoop {
        condition: ClassicalCondition,
        body: Box<Circuit>,
        max_iterations: Option<u32>, // None -> simulator safety cap (default 1024); Some(0) rejected
    },
    SwitchCase {
        register: ClassicalRegisterRef,
        cases: Vec<SwitchCaseArm>,
        default_body: Option<Box<Circuit>>,
    },
}
```

**Fail-Closed Validation Rules (`validate_circuit`)**:
1. Nesting depth MUST NOT exceed `MAX_CONTROL_FLOW_DEPTH = 16`.
2. Every referenced qubit/clbit (in predicates, `SwitchCase::register`, or nested bodies) MUST be in bounds for the parent `Circuit`.
3. Nested bodies MUST declare qubit/clbit counts `<=` parent counts and pass recursive `validate_circuit`.
4. `Operation::ControlFlow::qubits` MUST equal `op.touched_qubits()` (sorted, deduplicated union).
5. `RegisterEquals` / `RegisterNotEquals` / `ClassicalRegisterRef`: `1 <= bits.len() <= 64`; if `bits.len() < 64`, `value` and every switch label must satisfy `< (1u64 << bits.len())`.
6. `SwitchCase`: must contain at least one arm or a `default_body`; every arm must have non-empty `labels`; no duplicate labels across arms.
7. `WhileLoop`: `max_iterations == Some(0)` is rejected.
8. Strict structural `PartialEq` compares every condition, register name/bits, labels, loop bound, and nested `Circuit`.
9. Deterministic JSON serialization (`serde`) encodes every nested `Circuit` via `SerializedCircuit` (topological node order + sorted edges).

### 2.4 Branch-Layout Reconciliation & Loop-Invariant Layout Contract (Phase 112)

To guarantee a single well-defined physical layout after every dynamic control-flow join:
- **`IfElse` / `SwitchCase` Join Rule**: Every branch arm is routed starting from the exact entry layout $L_{\text{entry}}$. Before exiting the branch, reconciling physical SWAPs MUST map the branch's exit layout to one single shared join layout $L_{\text{join}}$ (for one-armed `IfElse` with `else_body: None`, `then_body` MUST reconcile back to $L_{\text{entry}}$).
- **`WhileLoop` Invariant Rule**: `body` is routed starting from $L_{\text{entry}}$ and MUST exit with the exact same physical layout $L_{\text{entry}}$ (reconciling SWAPs appended before loop-back), ensuring both repeated iterations and post-loop instructions observe one invariant layout.

### 2.5 Dynamic Target Capability & Trajectory Simulation Contracts (Phases 111 & 114)

- **Target Capability**: Hardware targets must explicitly declare `supports_control_flow` / `supports_mid_circuit_measurement` (default `false` for existing static targets). Targets lacking dynamic capability fail closed cleanly.
- **Trajectory Simulation**: Dynamic execution uses a deterministic seeded PRNG with Born-rule mid-circuit projective collapse, active `Reset` to $|0\rangle$, exact `ClassicalCondition::evaluate`, and a default `WhileLoop` iteration safety cap (`1024`) when `max_iterations` is `None`. Behavioral verification compares full outcome distributions via `1 - TVD` (never static unitary equivalence alone).
- **Phase 110 Quarantine**: Until Phases 111–114 wire dynamic lowering, routing, emission, and simulation, all static optimizers treat `ControlFlow` as an opaque barrier, while static unitary verifiers, static simulators, static OpenQASM emission, routing, scheduling, and `crates/qcc-python/` fail closed with explicit errors mentioning `"control_flow"`.

---

## 3. Consequences

### Positive
- Zero architectural rewrite of `QccIR`'s `CircuitGraph` and zero performance/output impact on static `O0`–`O3` circuits.
- Clean recursive correspondence with OpenQASM 3.0 and Qiskit `ControlFlowOp`.
- Explicit fail-closed safety guarantees prevent silent dropping of dynamic semantics or optimizer reordering across branches.

### Trade-offs
- Static peephole/non-local optimizers cannot currently hoist gates across `ControlFlow` boundaries (intra-branch optimization remains legal inside Phase 112+ recursive passes).
- Loop-invariant layout reconciliation in `WhileLoop` and branch joins can insert extra physical SWAPs, which Phase 115 will benchmark honestly.

---

## 4. `v0.8.0` Implementation & Empirical Evidence (Phases 110–115)

- **Layout Reconciliation Stress (`src/routing/reconcile.rs`, `tests/routing/dynamic_routing.rs`)**:
  - `100` random permutations each: `linear_6` (`total_swaps = 790`, `avg = 7.90`), `ring_6` (`total_swaps = 597`, `avg = 5.97`), `heavy_hex_27` (`total_swaps = 6,534`, `avg = 65.34`); plus `20` permutations on `heron_line_5` (`total_swaps = 106`, exact `+1.5π` global phase per SWAP).
- **Dynamic Oracle & Fault Injection (`tools/independent_oracle/tests/test_dynamic_oracle.py`)**:
  - Reference simulation runs strictly on Qiskit `2.6.2` `Statevector` (`measure`/`reset` with seeded NumPy RNG; `qiskit_aer` not installed).
  - Teleportation (`|0⟩`, `|1⟩`, `|+⟩`, `ry(0.7);rz(1.1)` on `eagle_5` & `heron_5`): `1 - TVD` **`0.9850–1.0000`**; RUS `WhileLoop`, 2-branch `IfElse`, little-endian `SwitchCase`, and `5q → 2q` MCMR BV: **`1 - TVD = 1.0000`**.
  - Dynamic fault-injection probes caught: **`4/4`** (flipped branch condition, missing reset before reuse in BV, dropped branch reconciliation SWAP, infinite `while` loop hitting `max_while_iterations`).
- **MCMR Qubit Reuse (`src/optimizer/passes/mcmr_reuse.rs`, `target/v4_s05_v080_bench/v080_results.json`)**:
  - BV `5q`: `5 → 2` qubits (`resets=3`, `cycle_rej=1`), `CX: 6 → 3` (`-50.0%`), `1 - TVD = 1.0000`.
  - BV `10q`: `10 → 2` qubits (`resets=8`, `cycle_rej=1`), `CX: 24 → 6` (`-75.0%`), `legal=true`.
  - BV `16q`: `16 → 2` qubits (`resets=14`, `cycle_rej=1`), `CX: 70 → 10` (`-85.7%`), `legal=true`.
- **Upstream OpenQASM 3 Compatibility Note**:
  - Pinned `qiskit-qasm3-import 0.6.0` imports QCC-emitted `IfElseOp` (`if (c[i] == true)`) and `WhileLoopOp` (`while (c[i] == false)`) natively, while rejecting `SwitchStatement` (`QASM3ImporterError: node of type SwitchStatement is not supported`). Standard OpenQASM 3.0 `switch` is verified via `openqasm3 1.0.1` + QCC round-trip, and Qiskit `SwitchCaseOp` is bridged structurally via `crates/qcc-python/`.
