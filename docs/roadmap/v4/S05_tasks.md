# QCC Roadmap v4.0 — Stage `V4-S05` Atomic Execution Backlog (`v0.8.0`, Phases `110–115`)

- **Parent Roadmap**: [`docs/roadmap/roadmap-v4.0.md`](../roadmap-v4.0.md)
- **Architecture Decision**: [`docs/decisions/ADR-0012-dynamic-circuits-control-flow.md`](../../decisions/ADR-0012-dynamic-circuits-control-flow.md)
- **Baseline**: `main` at `9eb9523` (`tag: v0.7.5`, Stage `V4-S04` complete, `1,739` Rust tests, `20` `pytest`, `0` `unsafe`)
- **Structure**: `6` phases × `6` atomic tasks = **`36` tasks** × `4` verifiable checks = **`144` checks**
- **Two-Tier Verification Policy**: Phases `110–114` use **Tier 1 Fast Iteration Gate** only; Phase `115` runs the full **Tier 2 Release Gate** once prior to tagging `v0.8.0`.

---

## Phase 110 — `ADR-0012` & Structured `ControlFlow` IR (`V4-S05.P110`)

### `V4-S05.P110.T01` — Author `ADR-0012` & Expand Stage `V4-S05` Backlog
- **Prerequisites**: `V4-S04` complete (`v0.7.5` / `9eb9523`).
- **Target Files / Crates**: `docs/decisions/ADR-0012-dynamic-circuits-control-flow.md`, `docs/roadmap/v4/S05_tasks.md`.
- **API / Invariant Contract**: Freeze structured nested-region `ControlFlowOp` (`IfElse`, `WhileLoop`, `SwitchCase`) over `Circuit` basic-block DAGs, little-endian `ClassicalCondition` semantics (`<= 64`-bit register width), branch-layout reconciliation & loop-invariant layout contracts, dynamic target capability contract, and trajectory simulation contract.
- **Tier 1 Command**: `test -f docs/decisions/ADR-0012-dynamic-circuits-control-flow.md && test -f docs/roadmap/v4/S05_tasks.md`
- **Rollback / Fallback**: Resolve contract ambiguities in `ADR-0012` before modifying `src/ir/`.
- **Verifiable Checks**:
  - `V4-S05.P110.T01.C01`: `ADR-0012` documents structured-region design rationale vs. flat CFG.
  - `V4-S05.P110.T01.C02`: `ADR-0012` freezes branch-layout reconciliation and loop-invariant contracts.
  - `V4-S05.P110.T01.C03`: `S05_tasks.md` contains exactly 36 atomic tasks and 144 verifiable checks.
  - `V4-S05.P110.T01.C04`: Zero invented scope outside `V4-S05` Phases 110–115.

### `V4-S05.P110.T02` — Implement `ClassicalCondition`, `ClassicalRegisterRef` & `ControlFlowOp`
- **Prerequisites**: `V4-S05.P110.T01`.
- **Target Files / Crates**: `src/ir/control_flow.rs`, `src/ir/serialize.rs`, `src/ir/mod.rs`, `src/lib.rs`.
- **API / Invariant Contract**: Define `ClassicalRegisterRef`, `ClassicalCondition` (`BitEquals`, `RegisterEquals`, `RegisterNotEquals`, `Not`, `And`, `Or`, `Xor`) with `evaluate(&self, clbits: &[bool])` and `referenced_clbits()`, `SwitchCaseArm`, and `ControlFlowOp` (`IfElse`, `WhileLoop`, `SwitchCase`) with deterministic `serde` serialization via `SerializedCircuit`, strict structural `PartialEq`, `touched_qubits()`, `read_clbits()`, `written_clbits()`, `max_nesting_depth()`, and `is_dynamic()`.
- **Tier 1 Command**: `cargo test --offline --test ir control_flow`
- **Rollback / Fallback**: Fail closed with `ControlFlowError` on out-of-bounds bit references or `> 64`-bit widths.
- **Verifiable Checks**:
  - `V4-S05.P110.T02.C01`: Little-endian unsigned register evaluation matches OpenQASM 3 / Qiskit `c == k`.
  - `V4-S05.P110.T02.C02`: Deterministic JSON `serde` round-trip preserves nested bodies, conditions, and phase.
  - `V4-S05.P110.T02.C03`: Strict `PartialEq` distinguishes conditions, widths, labels, bounds, and bodies.
  - `V4-S05.P110.T02.C04`: Zero `unsafe` and zero new external crates.

### `V4-S05.P110.T03` — Add `Operation::ControlFlow` & Fail-Closed Recursive Validation
- **Prerequisites**: `V4-S05.P110.T02`.
- **Target Files / Crates**: `src/ir/operation.rs`, `src/ir/error.rs`, `src/ir/validation.rs`.
- **API / Invariant Contract**: Add `Operation::ControlFlow { op: Box<ControlFlowOp>, qubits: Vec<QubitId> }` with barrier `WireEffects` (union of nested qubits + condition/body classical reads/writes, `is_barrier: true`, `is_unitary() == false`, `SemanticClass::ClassicalControl`) and `IrValidationError::InvalidControlFlow`. Validate bounds, `bits.len() in 1..=64`, `value < 2^k`, no duplicate/empty `SwitchCase` labels, `max_iterations != Some(0)`, `depth <= MAX_CONTROL_FLOW_DEPTH (16)`, exact `qubits == op.touched_qubits()`, and recursive inner-body validation.
- **Tier 1 Command**: `cargo test --offline --test ir control_flow`
- **Rollback / Fallback**: Reject invalid control-flow ops before DAG mutation.
- **Verifiable Checks**:
  - `V4-S05.P110.T03.C01`: Out-of-bounds qubit/clbit in condition or nested body fails closed.
  - `V4-S05.P110.T03.C02`: `> 64`-bit register predicate and `value >= 2^k` fail closed.
  - `V4-S05.P110.T03.C03`: Duplicate `SwitchCase` labels, empty `SwitchCase`, and `max_iterations == Some(0)` fail closed.
  - `V4-S05.P110.T03.C04`: Nesting depth `> 16` fails closed without stack overflow.

### `V4-S05.P110.T04` — Propagate Opaque Barrier & Fail-Closed Exhaustive Matches
- **Prerequisites**: `V4-S05.P110.T03`.
- **Target Files / Crates**: `src/optimizer/`, `src/routing/`, `src/scheduler/`, `src/backend/openqasm/emitter.rs`, `src/simulator/executor.rs`, `src/verification/unitary.rs`, `src/cli/inspect.rs`, `src/compiler/pass_diagnostic.rs`, `src/synthesis/templates/mod.rs`, `src/target/cost.rs`, `crates/qcc-python/src/lib.rs`.
- **API / Invariant Contract**: All static optimizers (including `nonlocal` extractors) treat `Operation::ControlFlow` as an opaque quantum+classical barrier; static unitary verifier, simulator, OpenQASM emitter, routing, DD scheduler, and PyO3 bridge fail closed with explicit errors naming `"control_flow"`.
- **Tier 1 Command**: `cargo check --offline --all-targets && cargo check --offline --manifest-path crates/qcc-python/Cargo.toml`
- **Rollback / Fallback**: Never silently drop or skip a `ControlFlow` operation.
- **Verifiable Checks**:
  - `V4-S05.P110.T04.C01`: Zero compiler warnings across root and `crates/qcc-python/`.
  - `V4-S05.P110.T04.C02`: Static circuits remain 100% unchanged when no `ControlFlow` ops exist.
  - `V4-S05.P110.T04.C03`: Verifier, simulator, emitter, and PyO3 fail closed mentioning `"control_flow"`.
  - `V4-S05.P110.T04.C04`: `O1`/`O2`/`O3` optimizers treat `ControlFlow` as an opaque barrier.

### `V4-S05.P110.T05` — Add Comprehensive Control-Flow IR & Optimizer Barrier Tests
- **Prerequisites**: `V4-S05.P110.T04`.
- **Target Files / Crates**: `tests/ir_control_flow.rs` (or `tests/ir.rs` submodule).
- **API / Invariant Contract**: Verify construction, `serde` round-trip, strict `PartialEq`, `ClassicalCondition::evaluate` truth tables, every fail-closed validation rejection, teleportation/RUS nested skeletons, and `H -> IfElse -> H` preservation across `O1`/`O2`/`O3` (including `KakResynthesis`, `PhasePolynomialPass`, `PauliNetworkPass`, `ZxSimplifyPass`).
- **Tier 1 Command**: `PATH="$(pwd)/.venv/bin:$PATH" cargo test --offline --test ir`
- **Rollback / Fallback**: Fix any barrier-leakage or validation gap before Phase 111.
- **Verifiable Checks**:
  - `V4-S05.P110.T05.C01`: Truth-table tests pass for all 7 `ClassicalCondition` variants.
  - `V4-S05.P110.T05.C02`: All invalid control-flow validation cases return `InvalidControlFlow` / `Undeclared*`.
  - `V4-S05.P110.T05.C03`: `H -> ControlFlow -> H` is never cancelled/fused across `O1`/`O2`/`O3`.
  - `V4-S05.P110.T05.C04`: Static unitary verifier fails closed cleanly on `ControlFlow`.

### `V4-S05.P110.T06` — Phase 110 Tier 1 Verification Gate
- **Prerequisites**: `V4-S05.P110.T01`–`T05`.
- **Target Files / Crates**: Root crate + `crates/qcc-python/`.
- **API / Invariant Contract**: Pass `fmt`, `clippy -D warnings -W clippy::needless-late-init`, `--no-default-features`, `--test ir`, `--test optimizer`, and `0` `unsafe`.
- **Tier 1 Command**: `cargo fmt --check && cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init && cargo check --offline --no-default-features && PATH="$(pwd)/.venv/bin:$PATH" cargo test --offline --test ir && PATH="$(pwd)/.venv/bin:$PATH" cargo test --offline --test optimizer`
- **Rollback / Fallback**: Fix before starting Phase 111.
- **Verifiable Checks**:
  - `V4-S05.P110.T06.C01`: `fmt` and `clippy` clean on root and `crates/qcc-python/`.
  - `V4-S05.P110.T06.C02`: `--no-default-features` compiles cleanly.
  - `V4-S05.P110.T06.C03`: `ir` and `optimizer` suites pass with zero regressions.
  - `V4-S05.P110.T06.C04`: Zero `unsafe` in `src/` and `crates/qcc-python/src/`.

---

## Phase 111 — OpenQASM 3 Dynamic Control-Flow Frontend & Emitter (`V4-S05.P111`)

### `V4-S05.P111.T01` — Parse `if`/`else`, `while`, `switch` & Bounded `for` AST Nodes
- **Prerequisites**: `V4-S05.P110` complete.
- **Target Files / Crates**: `src/frontend/ast/statement.rs`, `src/frontend/parser/mod.rs`, `src/frontend/parser/expressions.rs`, `src/frontend/token.rs`.
- **API / Invariant Contract**: Parse OpenQASM 3 `if (cond) { ... } else { ... }`, `while (cond) { ... }`, `switch (reg) { case k { ... } default { ... } }`, and bounded integer `for` loops into structured AST nodes with exact source spans; retain fail-closed errors on unsupported dynamic features (`break`, `continue`, unbounded classical types).
- **Tier 1 Command**: `cargo test --offline --test qasm3 control_flow`
- **Rollback / Fallback**: Reject malformed predicates or unclosed braces with structured parser diagnostics.
- **Verifiable Checks**:
  - `V4-S05.P111.T01.C01`: Parses `if (c[0] == 1) x q[0];` and block `if { ... } else { ... }`.
  - `V4-S05.P111.T01.C02`: Parses `if (c == 3) { ... }` little-endian register predicates.
  - `V4-S05.P111.T01.C03`: Parses `while` and `switch` with `default`.
  - `V4-S05.P111.T01.C04`: Preserves 100% static OpenQASM 3 parsing compatibility.

### `V4-S05.P111.T02` — Lower Dynamic Statements & Static `for` Unrolling into `QccIR`
- **Prerequisites**: `V4-S05.P111.T01`.
- **Target Files / Crates**: `src/frontend/lowering/mod.rs`, `src/frontend/lowering/operations.rs`, `src/frontend/semantic/`, `src/frontend/unsupported.rs`.
- **API / Invariant Contract**: Lower `if`/`else`, `while`, and `switch` directly to validated `Operation::ControlFlow` nodes referencing parent wire space; deterministically unroll bounded static `for int i in [a:b]` loops (with hard iteration cap).
- **Tier 1 Command**: `cargo test --offline --test qasm3 control_flow`
- **Rollback / Fallback**: Fail closed on unbound symbols or out-of-range loop bounds.
- **Verifiable Checks**:
  - `V4-S05.P111.T02.C01`: Teleportation QASM3 lowers to valid `Circuit` with `IfElse`.
  - `V4-S05.P111.T02.C02`: IQPE/RUS QASM3 lowers with nested `WhileLoop` / `IfElse`.
  - `V4-S05.P111.T02.C03`: Static `for` unrolls deterministically within cap.
  - `V4-S05.P111.T02.C04`: Invalid classical register names/widths fail semantically.

### `V4-S05.P111.T03` — Emit Structured OpenQASM 3 for `Operation::ControlFlow`
- **Prerequisites**: `V4-S05.P111.T02`.
- **Target Files / Crates**: `src/backend/openqasm/emitter.rs`.
- **API / Invariant Contract**: Emit valid indented OpenQASM 3.0 `if (...) { ... } else { ... }`, `while (...) { ... }`, and `switch (...) { case k { ... } default { ... } }` matching `qiskit.qasm3` import syntax; preserve exact byte-identical output for static circuits.
- **Tier 1 Command**: `cargo test --offline --test openqasm_emitter control_flow`
- **Rollback / Fallback**: Fail closed on malformed/unrepresentable conditions.
- **Verifiable Checks**:
  - `V4-S05.P111.T03.C01`: Round-trip `parse -> lower -> emit -> parse` preserves IR structurally.
  - `V4-S05.P111.T03.C02`: Emitted `if`/`else`/`while`/`switch` imports cleanly in `qiskit-qasm3-import`.
  - `V4-S05.P111.T03.C03`: Little-endian register comparison formatting matches `c == k`.
  - `V4-S05.P111.T03.C04`: Zero diff on all existing static emitter golden tests.

### `V4-S05.P111.T04` — Update `qcc compile` / `inspect` & Dynamic `Target` Capability
- **Prerequisites**: `V4-S05.P111.T03`.
- **Target Files / Crates**: `src/target/model.rs`, `src/target/legality.rs`, `src/cli/inspect.rs`, `src/cli/compile.rs`.
- **API / Invariant Contract**: Add explicit `supports_control_flow` / `supports_mid_circuit_measurement` capability flags on `Target` (default `false` for static-only targets so dynamic ops fail closed unless target declares support).
- **Tier 1 Command**: `cargo test --offline --test target_capabilities`
- **Rollback / Fallback**: Reject dynamic circuits cleanly on targets without control-flow capability.
- **Verifiable Checks**:
  - `V4-S05.P111.T04.C01`: Static-only targets reject `Operation::ControlFlow` with explicit error.
  - `V4-S05.P111.T04.C02`: Dynamic-enabled targets validate nested bodies recursively.
  - `V4-S05.P111.T04.C03`: `qcc inspect` renders nested control-flow summary cleanly.
  - `V4-S05.P111.T04.C04`: Existing target legality tests pass unchanged.

### `V4-S05.P111.T05` — Add Dynamic OpenQASM 3 Frontend & Emitter Test Suite
- **Prerequisites**: `V4-S05.P111.T03`–`T04`.
- **Target Files / Crates**: `tests/qasm3.rs`, `tests/openqasm_emitter.rs`.
- **API / Invariant Contract**: Test nested conditionals, multi-bit `c == k`, `while`, `switch`, `for` unrolling, mid-circuit `measure`/`reset`, and negative syntax/semantic error diagnostics.
- **Tier 1 Command**: `cargo test --offline --test qasm3 && cargo test --offline --test openqasm_emitter`
- **Rollback / Fallback**: Fix any round-trip or span discrepancy before Phase 112.
- **Verifiable Checks**:
  - `V4-S05.P111.T05.C01`: Teleportation, IQPE, and `switch` circuits round-trip cleanly.
  - `V4-S05.P111.T05.C02`: `for` loop unrolling cap rejects pathological bounds cleanly.
  - `V4-S05.P111.T05.C03`: Boolean compound predicates (`!`, `&&`, `||`) parse and emit accurately.
  - `V4-S05.P111.T05.C04`: Zero regressions on static QASM3 suites.

### `V4-S05.P111.T06` — Phase 111 Tier 1 Verification Gate
- **Prerequisites**: `V4-S05.P111.T01`–`T05`.
- **Target Files / Crates**: `src/frontend/`, `src/backend/openqasm/`, `src/target/`.
- **API / Invariant Contract**: Pass `fmt`, `clippy -D warnings -W clippy::needless-late-init`, `--no-default-features`, `qasm3`, `openqasm_emitter`, and `target_capabilities`.
- **Tier 1 Command**: `cargo fmt --check && cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init && cargo check --offline --no-default-features && cargo test --offline --test qasm3 && cargo test --offline --test openqasm_emitter`
- **Rollback / Fallback**: Fix before starting Phase 112.
- **Verifiable Checks**:
  - `V4-S05.P111.T06.C01`: `fmt` and `clippy` clean.
  - `V4-S05.P111.T06.C02`: `--no-default-features` clean.
  - `V4-S05.P111.T06.C03`: All targeted frontend/emitter tests pass.
  - `V4-S05.P111.T06.C04`: Zero `unsafe` in `src/`.

---

## Phase 112 — Control-Flow Routing & Branch-Layout Reconciliation (`V4-S05.P112`)

### `V4-S05.P112.T01` — Implement Deterministic Token-Swapping Layout Reconciler
- **Prerequisites**: `V4-S05.P111` complete.
- **Target Files / Crates**: `src/routing/control_flow.rs`, `src/routing/mod.rs`.
- **API / Invariant Contract**: Given coupling graph $G$ and two injective layouts $L_{\text{src}}, L_{\text{dst}}$, emit a legal sequence of physical SWAPs transforming $L_{\text{src}} \to L_{\text{dst}}$ (shortest-path / greedy token-swapping with deterministic tie-breaking, leaving unused ancillas untouched unless needed as transit).
- **Tier 1 Command**: `cargo test --offline --test routing control_flow`
- **Rollback / Fallback**: Fail closed on disconnected coupling components.
- **Verifiable Checks**:
  - `V4-S05.P112.T01.C01`: Verified exact permutation composition $L_{\text{dst}}$ on linear, ring, grid, Heavy-Hex.
  - `V4-S05.P112.T01.C02`: Identity layout pair emits `0` SWAPs.
  - `V4-S05.P112.T01.C03`: Respects native SWAP/CX/CZ coupling legality.
  - `V4-S05.P112.T01.C04`: Deterministic across repeated runs.

### `V4-S05.P112.T02` — Route `IfElse` & `SwitchCase` with Exit-Layout Reconciliation
- **Prerequisites**: `V4-S05.P112.T01`.
- **Target Files / Crates**: `src/routing/control_flow.rs`, `src/routing/sabre/bidirectional.rs`.
- **API / Invariant Contract**: Route every branch body starting from the exact entry layout $L_{\text{entry}}$; reconcile every branch's exit layout to a single canonical target layout $L_{\text{join}}$ (selecting the minimum total reconciliation-SWAP candidate among branch exits + $L_{\text{entry}}$; when `else_body` is `None`, reconcile `then_body` back to $L_{\text{entry}}$!).
- **Tier 1 Command**: `cargo test --offline --test routing control_flow`
- **Rollback / Fallback**: Fall back to reconciling all branches back to $L_{\text{entry}}$ if candidate selection stalls.
- **Verifiable Checks**:
  - `V4-S05.P112.T02.C01`: All `IfElse`/`SwitchCase` arms exit with identical physical layout $L_{\text{join}}$.
  - `V4-S05.P112.T02.C02`: One-armed `IfElse` (`else_body: None`) restores $L_{\text{entry}}$.
  - `V4-S05.P112.T02.C03`: Recursive routing handles nested `IfElse` inside `SwitchCase`.
  - `V4-S05.P112.T02.C04`: Zero impact on static routing performance/output.

### `V4-S05.P112.T03` — Route `WhileLoop` with Loop-Invariant Entry/Exit Layout
- **Prerequisites**: `V4-S05.P112.T02`.
- **Target Files / Crates**: `src/routing/control_flow.rs`.
- **API / Invariant Contract**: Route `WhileLoop::body` starting from $L_{\text{entry}}$ and append reconciling SWAPs at the end of `body` restoring $L_{\text{entry}}$ exactly so iteration $t+1$ and post-loop execution observe one invariant physical layout.
- **Tier 1 Command**: `cargo test --offline --test routing control_flow`
- **Rollback / Fallback**: Fail closed if reconciliation cannot restore $L_{\text{entry}}$.
- **Verifiable Checks**:
  - `V4-S05.P112.T03.C01`: Loop body entry layout == exit layout unconditionally.
  - `V4-S05.P112.T03.C02`: Post-loop circuit receives exact invariant layout.
  - `V4-S05.P112.T03.C03`: Nested `IfElse` inside `WhileLoop` reconciles cleanly.
  - `V4-S05.P112.T03.C04`: All emitted physical gates pass `TargetLegalityValidator`.

### `V4-S05.P112.T04` — Integrate Dynamic Routing & Basis Lowering in `CompilerPipeline`
- **Prerequisites**: `V4-S05.P112.T03`.
- **Target Files / Crates**: `src/compiler/pipeline.rs`, `src/translation/engine.rs`.
- **API / Invariant Contract**: Recursively basis-translate, route/reconcile, direction-correct, and legally validate dynamic `ControlFlow` bodies inside `CompilerPipeline` when targeting dynamic-capable targets; keep static path untouched.
- **Tier 1 Command**: `cargo test --offline --test compiler_end_to_end dynamic`
- **Rollback / Fallback**: Reject dynamic circuits on targets lacking control-flow capability.
- **Verifiable Checks**:
  - `V4-S05.P112.T04.C01`: Dynamic teleportation compiles end-to-end on linear/ring dynamic targets.
  - `V4-S05.P112.T04.C02`: Reconciled physical SWAPs expand cleanly into legal native basis gates.
  - `V4-S05.P112.T04.C03`: Static Phase 70 outputs remain byte-identical.
  - `V4-S05.P112.T04.C04`: Parallel `--threads 1 == --threads 4` determinism preserved.

### `V4-S05.P112.T05` — Add Dynamic Routing & Reconciliation Stress Tests
- **Prerequisites**: `V4-S05.P112.T04`.
- **Target Files / Crates**: `tests/routing.rs`, `tests/routing/control_flow.rs`.
- **API / Invariant Contract**: Test asymmetric branches, non-local `IfElse`/`SwitchCase`, nested `WhileLoop` on `linear`, `ring`, `grid`, and `heavy_hex_27` asserting identical exit layouts and full target legality.
- **Tier 1 Command**: `cargo test --offline --test routing control_flow`
- **Rollback / Fallback**: Fix any layout-mismatch or direction-correction bug before Phase 113.
- **Verifiable Checks**:
  - `V4-S05.P112.T05.C01`: 100% exit-layout equality verified across all branch arms.
  - `V4-S05.P112.T05.C02`: 100% target legality across nested control-flow stress circuits.
  - `V4-S05.P112.T05.C03`: Classical conditions remain bound to exact original classical bits.
  - `V4-S05.P112.T05.C04`: Zero regression on static routing tests.

### `V4-S05.P112.T06` — Phase 112 Tier 1 Verification Gate
- **Prerequisites**: `V4-S05.P112.T01`–`T05`.
- **Target Files / Crates**: `src/routing/`, `src/compiler/`, `src/translation/`.
- **API / Invariant Contract**: Pass `fmt`, `clippy -D warnings -W clippy::needless-late-init`, `--no-default-features`, `--test routing`, and `--test compiler_end_to_end`.
- **Tier 1 Command**: `cargo fmt --check && cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init && cargo check --offline --no-default-features && cargo test --offline --test routing && cargo test --offline --test compiler_end_to_end`
- **Rollback / Fallback**: Fix before starting Phase 113.
- **Verifiable Checks**:
  - `V4-S05.P112.T06.C01`: `fmt` and `clippy` clean.
  - `V4-S05.P112.T06.C02`: `--no-default-features` clean.
  - `V4-S05.P112.T06.C03`: `routing` and `compiler_end_to_end` pass.
  - `V4-S05.P112.T06.C04`: Zero `unsafe` in `src/`.

---

## Phase 113 — Causal-Cone MCMR Active Qubit Reuse (`V4-S05.P113`)

### `V4-S05.P113.T01` — Build Causal-Cone Lifetime & Disjointness Analyzer
- **Prerequisites**: `V4-S05.P112` complete.
- **Target Files / Crates**: `src/optimizer/passes/mcmr_reuse.rs`, `src/optimizer/passes/mod.rs`.
- **API / Invariant Contract**: Compute per-qubit birth (first op) and terminal death (`Measure` followed by no further quantum ops on that wire) plus full causal ancestor/descendant reachability in `QccIR` DAG; exclude any qubit referenced inside `ControlFlow` / `BoxBoundary` regions unless provably isolated.
- **Tier 1 Command**: `cargo test --offline --test optimizer mcmr_reuse`
- **Rollback / Fallback**: Conservative exclusion guarantees zero false reuse.
- **Verifiable Checks**:
  - `V4-S05.P113.T01.C01`: Correctly identifies terminal-measured reusable qubits.
  - `V4-S05.P113.T01.C02`: Rejects qubits with subsequent quantum ops or `BoxBoundary`.
  - `V4-S05.P113.T01.C03`: Computes exact transitive causal cones deterministically.
  - `V4-S05.P113.T01.C04`: Zero `unsafe` and zero new crates.

### `V4-S05.P113.T02` — Implement Opt-In `McmrQubitReusePass` with Dual Safety Guards
- **Prerequisites**: `V4-S05.P113.T01`.
- **Target Files / Crates**: `src/optimizer/passes/mcmr_reuse.rs`, `src/optimizer/config.rs`.
- **API / Invariant Contract**: Merge reusable pair `(q_src -> q_dst)` by inserting `Reset(q_src)` after `q_src`'s terminal `Measure` and redirecting `q_dst` to `q_src` ONLY when BOTH `(1)` execution intervals are disjoint AND `(2)` adding the `Measure(q_src) -> Reset(q_src) -> birth(q_dst)` edge preserves strict DAG acyclicity (`!has_path(birth(q_dst), death(q_src))`). Default `false` (opt-in `--mcmr-reuse`).
- **Tier 1 Command**: `cargo test --offline --test optimizer mcmr_reuse`
- **Rollback / Fallback**: Roll back any candidate merge that introduces a cycle or breaks validation.
- **Verifiable Checks**:
  - `V4-S05.P113.T02.C01`: Reduces GHZ/QAOA/Bernstein-Vazirani width via valid `Measure; Reset; reuse`.
  - `V4-S05.P113.T02.C02`: Strictly rejects cyclic causal-cone pairs (`has_path` guard).
  - `V4-S05.P113.T02.C03`: Preserves exact classical measurement bit destinations.
  - `V4-S05.P113.T02.C04`: Disabled by default so static `O0`–`O3` outputs remain unchanged.

### `V4-S05.P113.T03` — Add Optional Dual-Circuit Time-Reversal Reuse Heuristic
- **Prerequisites**: `V4-S05.P113.T02`.
- **Target Files / Crates**: `src/optimizer/passes/mcmr_reuse.rs`.
- **API / Invariant Contract**: Support comparing forward vs. reversed-schedule greedy reuse order (picking strictly lower final active qubit width, breaking ties by fewer inserted `Reset`s).
- **Tier 1 Command**: `cargo test --offline --test optimizer mcmr_reuse`
- **Rollback / Fallback**: Keep forward result on tie or invalid reverse candidate.
- **Verifiable Checks**:
  - `V4-S05.P113.T03.C01`: Achieves `<=` width of forward-only pass on every fixture.
  - `V4-S05.P113.T03.C02`: Deterministic tie-breaking.
  - `V4-S05.P113.T03.C03`: Preserves DAG validity and classical bit order.
  - `V4-S05.P113.T03.C04`: Respects `BoxBoundary` and `Barrier` regions.

### `V4-S05.P113.T04` — Expose `--mcmr-reuse` CLI & Python Kwarg + Reuse Mapping
- **Prerequisites**: `V4-S05.P113.T02`–`T03`.
- **Target Files / Crates**: `src/cli/compile.rs`, `src/compiler/config.rs`, `crates/qcc-python/src/lib.rs`, `crates/qcc-python/python/qcc_py/qiskit_plugin.py`.
- **API / Invariant Contract**: Plumb opt-in `mcmr_reuse: bool` (`default: false`) and report `McmrReuseStats { qubits_before, qubits_after, resets_inserted, merges_rejected_cycle }`.
- **Tier 1 Command**: `cargo test --offline --test cli -- mcmr`
- **Rollback / Fallback**: Keep default `false` for 100% backward compatibility.
- **Verifiable Checks**:
  - `V4-S05.P113.T04.C01`: CLI `--mcmr-reuse` lowers BV/dynamic-QFT qubit count cleanly.
  - `V4-S05.P113.T04.C02`: Stats accurately report before/after width and cycle rejections.
  - `V4-S05.P113.T04.C03`: Root `qcc` remains pure Rust.
  - `V4-S05.P113.T04.C04`: Existing CLI/Python defaults unchanged.

### `V4-S05.P113.T05` — Add Adversarial Cycle-Prevention & Reuse Correctness Tests
- **Prerequisites**: `V4-S05.P113.T04`.
- **Target Files / Crates**: `tests/optimizer/mcmr_reuse.rs`, `tests/optimizer.rs`.
- **API / Invariant Contract**: Test classic cyclic MCMR counterexample (entangled qubit chain creating causal loop), Bernstein-Vazirani 5q→2q reuse, and `proptest` verifying DAG acyclicity and valid reset insertion.
- **Tier 1 Command**: `cargo test --offline --test optimizer mcmr_reuse`
- **Rollback / Fallback**: Tighten causal guard on any counterexample.
- **Verifiable Checks**:
  - `V4-S05.P113.T05.C01`: Cyclic counterexample explicitly rejected (`merges_rejected_cycle >= 1`).
  - `V4-S05.P113.T05.C02`: BV 5q collapses to 2q with identical output distribution.
  - `V4-S05.P113.T05.C03`: 200-case `proptest` produces zero DAG cycles.
  - `V4-S05.P113.T05.C04`: `BoxBoundary` and `ControlFlow` wires never unsafely merged.

### `V4-S05.P113.T06` — Phase 113 Tier 1 Verification Gate
- **Prerequisites**: `V4-S05.P113.T01`–`T05`.
- **Target Files / Crates**: `src/optimizer/`, `src/cli/`, `crates/qcc-python/`.
- **API / Invariant Contract**: Pass `fmt`, `clippy -D warnings -W clippy::needless-late-init`, `--no-default-features`, `--test optimizer`, and `qcc-python` check.
- **Tier 1 Command**: `cargo fmt --check && cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init && cargo check --offline --no-default-features && cargo test --offline --test optimizer`
- **Rollback / Fallback**: Fix before starting Phase 114.
- **Verifiable Checks**:
  - `V4-S05.P113.T06.C01`: `fmt` and `clippy` clean (root + `qcc-python`).
  - `V4-S05.P113.T06.C02`: `--no-default-features` clean.
  - `V4-S05.P113.T06.C03`: `optimizer` suite passes.
  - `V4-S05.P113.T06.C04`: Zero `unsafe` in `src/`.

---

## Phase 114 — Trajectory Simulator, Exact Branch Enumerator & TVD Oracle (`V4-S05.P114`)

### `V4-S05.P114.T01` — Implement Seeded Dynamic Trajectory Simulator
- **Prerequisites**: `V4-S05.P113` complete.
- **Target Files / Crates**: `src/simulator/dynamic.rs`, `src/simulator/mod.rs`, `src/simulator/executor.rs`.
- **API / Invariant Contract**: Execute dynamic `Circuit`s with Born-rule mid-circuit projective `Measure` collapse, active `Reset` to $|0\rangle$, `ClassicalCondition` evaluation, `IfElse`/`SwitchCase`/`WhileLoop` (enforcing `max_iterations` safety cap default e.g. `1024`), deterministic seeded PRNG, and per-shot classical bitstring histogram.
- **Tier 1 Command**: `cargo test --offline --test sampling dynamic`
- **Rollback / Fallback**: Fail closed cleanly if `WhileLoop` hits safety cap without terminating.
- **Verifiable Checks**:
  - `V4-S05.P114.T01.C01`: Teleportation transfers arbitrary probe state to bob qubit with fidelity `1.0` (`< 1e-12`).
  - `V4-S05.P114.T01.C02`: `WhileLoop` RUS hits exact expected success distribution and respects `max_iterations`.
  - `V4-S05.P114.T01.C03`: Seeded runs are 100% bit-reproducible.
  - `V4-S05.P114.T01.C04`: Static `execute_circuit` remains untouched and fast.

### `V4-S05.P114.T02` — Implement Exact Tiny-Circuit Branch-Tree Enumerator
- **Prerequisites**: `V4-S05.P114.T01`.
- **Target Files / Crates**: `src/simulator/dynamic.rs`.
- **API / Invariant Contract**: Deterministically enumerate all weighted Kraus/Born measurement outcome branches (for `<= 8` qubits and bounded branch count/depth) yielding exact classical outcome probability distribution and post-selected statevector amplitudes without Monte-Carlo noise.
- **Tier 1 Command**: `cargo test --offline --test sampling dynamic`
- **Rollback / Fallback**: Reject oversized branch trees with structured limit error.
- **Verifiable Checks**:
  - `V4-S05.P114.T02.C01`: Branch probabilities sum to `1.0` within `1e-12`.
  - `V4-S05.P114.T02.C02`: Exact match on 3q teleportation, 4q dynamic GHZ, and 2-bit `SwitchCase`.
  - `V4-S05.P114.T02.C03`: Exact match on MCMR-reused circuits vs. original un-reused distribution.
  - `V4-S05.P114.T02.C04`: Rejects exceeding branch budget cleanly.

### `V4-S05.P114.T03` — Wire Dynamic Simulation & `ControlFlow` PyO3/Qiskit Bridge
- **Prerequisites**: `V4-S05.P114.T02`.
- **Target Files / Crates**: `crates/qcc-python/src/lib.rs`, `crates/qcc-python/python/qcc_py/qiskit_plugin.py`.
- **API / Invariant Contract**: Support dynamic QASM3 / `ControlFlowOp` compilation and `simulate_dynamic(shots, seed)` in `qcc-py` (keeping existing static batched FFI untouched).
- **Tier 1 Command**: `PYTHONPATH="$(pwd)/crates/qcc-python/python:$(pwd)/.venv/lib/python3.12/site-packages" /home/ronanki_jitendra/.local/bin/pytest crates/qcc-python/tests/test_dynamic.py -v`
- **Rollback / Fallback**: Fail closed cleanly on unsupported dynamic Qiskit instructions.
- **Verifiable Checks**:
  - `V4-S05.P114.T03.C01`: Dynamic Qiskit teleportation/IQPE round-trips via `qcc-py`.
  - `V4-S05.P114.T03.C02`: GIL released during dynamic Rust compilation/simulation.
  - `V4-S05.P114.T03.C03`: Root `qcc` remains 100% pure Rust.
  - `V4-S05.P114.T03.C04`: Existing 20 `pytest` cases remain green.

### `V4-S05.P114.T04` — Build Independent Dynamic `1 - TVD` Oracle & Fault Injections
- **Prerequisites**: `V4-S05.P114.T02`–`T03`.
- **Target Files / Crates**: `tools/independent_oracle/tests/test_dynamic_oracle.py`.
- **API / Invariant Contract**: Independently simulate logical and QCC-compiled dynamic OpenQASM 3 circuits (using Qiskit Aer if installed, or exact Qiskit statevector/trajectory fallback—no QCC internal verifier calls!) checking `TVD` / `1 - TVD >= 0.99` (and `< 1e-12` exact branch-tree parity) plus 4 dynamic fault injections (flipped branch condition, dropped mid-circuit `reset`, wrong post-branch layout, wrong classical bit endianness).
- **Tier 1 Command**: `.venv/bin/python3 -m unittest tools/independent_oracle/tests/test_dynamic_oracle.py -v`
- **Rollback / Fallback**: Report missing optional dependency candidly if Aer unavailable; use exact independent reference.
- **Verifiable Checks**:
  - `V4-S05.P114.T04.C01`: Teleportation, IQPE, dynamic GHZ, `switch`, and MCMR-BV pass `1 - TVD`.
  - `V4-S05.P114.T04.C02`: `4/4` dynamic fault injections caught cleanly.
  - `V4-S05.P114.T04.C03`: Little-endian register comparison (`c == k`) verified independently.
  - `V4-S05.P114.T04.C04`: Clean ancilla check passes on spare physical qubits.

### `V4-S05.P114.T05` — Add Dynamic Simulator & Exact Distribution Tests
- **Prerequisites**: `V4-S05.P114.T01`–`T02`.
- **Target Files / Crates**: `tests/sampling.rs`, `tests/measurement.rs`.
- **API / Invariant Contract**: Test Monte-Carlo TVD convergence to exact branch-tree probabilities, `WhileLoop` max-iteration bailout, `SwitchCase` default arm, and MCMR reuse equivalence.
- **Tier 1 Command**: `cargo test --offline --test sampling && cargo test --offline --test measurement`
- **Rollback / Fallback**: Fix any Born-normalization or reset-phase bug before Phase 115.
- **Verifiable Checks**:
  - `V4-S05.P114.T05.C01`: Trajectory histogram matches exact branch tree within statistical bound.
  - `V4-S05.P114.T05.C02`: `WhileLoop` cap triggers cleanly with explicit error.
  - `V4-S05.P114.T05.C03`: `SwitchCase` default executes iff no case label matches.
  - `V4-S05.P114.T05.C04`: Zero regression on static sampling/measurement tests.

### `V4-S05.P114.T06` — Phase 114 Tier 1 Verification Gate
- **Prerequisites**: `V4-S05.P114.T01`–`T05`.
- **Target Files / Crates**: `src/simulator/`, `crates/qcc-python/`, `tools/independent_oracle/`.
- **API / Invariant Contract**: Pass `fmt`, `clippy -D warnings -W clippy::needless-late-init`, `--no-default-features`, `sampling`, `measurement`, `pytest`, and `test_dynamic_oracle.py`.
- **Tier 1 Command**: `cargo fmt --check && cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init && cargo check --offline --no-default-features && cargo test --offline --test sampling`
- **Rollback / Fallback**: Fix before starting Phase 115.
- **Verifiable Checks**:
  - `V4-S05.P114.T06.C01`: `fmt` and `clippy` clean (root + `qcc-python`).
  - `V4-S05.P114.T06.C02`: `--no-default-features` clean.
  - `V4-S05.P114.T06.C03`: `sampling`, `test_dynamic.py`, and `test_dynamic_oracle.py` pass.
  - `V4-S05.P114.T06.C04`: Zero `unsafe` in `src/`.

---

## Phase 115 — Dynamic Benchmarks, Bump to `0.8.0`, Tier 2 Gate & Tag `v0.8.0` (`V4-S05.P115`)

### `V4-S05.P115.T01` — Run Uncontended Dynamic Benchmarks (`QFT`, `IQPE`, Teleportation, MCMR)
- **Prerequisites**: `V4-S05.P114` complete.
- **Target Files / Crates**: `target/v4_s05_v080_bench/` (untracked).
- **API / Invariant Contract**: Benchmark dynamic `teleportation`, `IQPE`, dynamic `GHZ`/measurement-based `QFT`, `RUS while`, and MCMR-reused circuits (compile ms, routed/reconciled SWAPs, width before/after MCMR, `1 - TVD` fidelity) plus static Phase 70 regression check.
- **Tier 1 Command**: `.venv/bin/python3 target/v4_s05_v080_bench/run_dynamic_bench.py`
- **Rollback / Fallback**: Document any reconciliation SWAP overhead honestly.
- **Verifiable Checks**:
  - `V4-S05.P115.T01.C01`: All dynamic workloads reconciled, legal, and TVD-verified.
  - `V4-S05.P115.T01.C02`: MCMR reuse width reductions recorded accurately.
  - `V4-S05.P115.T01.C03`: Static Phase 70 `O2` (`293 CX / d 601`) and `O3` regression clean.
  - `V4-S05.P115.T01.C04`: JSON saved untracked under `target/v4_s05_v080_bench/`.

### `V4-S05.P115.T02` — Bump Versions to `0.8.0` & Rebuild Release Artifacts
- **Prerequisites**: `V4-S05.P115.T01`.
- **Target Files / Crates**: `Cargo.toml`, `Cargo.lock`, `crates/qcc-python/Cargo.toml`, `crates/qcc-python/Cargo.lock`, `crates/qcc-python/pyproject.toml`.
- **API / Invariant Contract**: Align versions to `0.8.0` and rebuild `./target/release/qcc` + `.venv` `qcc-py` offline.
- **Tier 1 Command**: `cargo build --release --offline && ./target/release/qcc --version`
- **Rollback / Fallback**: Revert bump if lockfile sync fails.
- **Verifiable Checks**:
  - `V4-S05.P115.T02.C01`: `./target/release/qcc --version` prints `qcc 0.8.0`.
  - `V4-S05.P115.T02.C02`: `qcc-py` reports `0.8.0`.
  - `V4-S05.P115.T02.C03`: Offline `maturin develop --release` succeeds.
  - `V4-S05.P115.T02.C04`: Zero hardcoded `0.7.5` assertions left.

### `V4-S05.P115.T03` — Update `README.md`, `ADR-0012`, `S05_tasks.md` & `progress.md`
- **Prerequisites**: `V4-S05.P115.T01`–`T02`.
- **Target Files / Crates**: `README.md`, `docs/decisions/ADR-0012-dynamic-circuits-control-flow.md`, `docs/roadmap/v4/S05_tasks.md`, `docs/project-state/progress.md`.
- **API / Invariant Contract**: Record verified `V4-S05` commit ledger, dynamic benchmark metrics, MCMR trade-offs, and Tier 2 evidence honestly.
- **Tier 1 Command**: `git diff --stat`
- **Rollback / Fallback**: Sync docs with final Tier 2 output before committing.
- **Verifiable Checks**:
  - `V4-S05.P115.T03.C01`: `README.md` matches benchmark JSON verbatim.
  - `V4-S05.P115.T03.C02`: `ADR-0012` records final `v0.8.0` status and evidence.
  - `V4-S05.P115.T03.C03`: `S05_tasks.md` marks `P110–P115` completed with hashes.
  - `V4-S05.P115.T03.C04`: `progress.md` updated only with verified evidence.

### `V4-S05.P115.T04` — Run Full Tier 2 Release Gate
- **Prerequisites**: `V4-S05.P115.T02`–`T03`.
- **Target Files / Crates**: Entire repository + `crates/qcc-python/` + `tools/independent_oracle/`.
- **API / Invariant Contract**: Pass `fmt`, `clippy` (root + `qcc-python`), `--no-default-features`, `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps`, full `cargo test --offline`, full `pytest`, fractional + `O3` + dynamic oracles, `ci_check.py --stage core`, `ci_check.py --stage campaign`, and `0` `unsafe`.
- **Tier 1 Command**: `cargo fmt --check && cargo clippy --offline --all-targets -- -D warnings -W clippy::needless-late-init && cargo test --offline`
- **Rollback / Fallback**: Hold `v0.8.0` tag on any failure.
- **Verifiable Checks**:
  - `V4-S05.P115.T04.C01`: Zero failures across all Rust test binaries + doc-tests.
  - `V4-S05.P115.T04.C02`: `cargo doc --no-deps` clean with zero warnings.
  - `V4-S05.P115.T04.C03`: `pytest`, all 3 independent oracles, and `ci_check.py` `core`/`campaign` pass.
  - `V4-S05.P115.T04.C04`: Zero `unsafe` in `src/` and `crates/qcc-python/src/`.

### `V4-S05.P115.T05` — Clean-Tree Audit & Root Pure-Rust Isolation Check
- **Prerequisites**: `V4-S05.P115.T04`.
- **Target Files / Crates**: `Cargo.toml`, `git status`.
- **API / Invariant Contract**: Confirm root `Cargo.toml` has zero Python/PyO3/Qiskit deps, zero new external crates added across `V4-S05`, and no `target/` artifacts staged.
- **Tier 1 Command**: `git status -s && (grep -nE "pyo3|python|qiskit" Cargo.toml || echo "ROOT_PURE_RUST")`
- **Rollback / Fallback**: Unstage any stray file before commit.
- **Verifiable Checks**:
  - `V4-S05.P115.T05.C01`: Root `Cargo.toml` pure Rust.
  - `V4-S05.P115.T05.C02`: Zero unauthorized external crates added.
  - `V4-S05.P115.T05.C03`: Zero `target/` artifacts tracked.
  - `V4-S05.P115.T05.C04`: Clean `git diff --check`.

### `V4-S05.P115.T06` — Local Release Commit & Annotated Tag `v0.8.0`
- **Prerequisites**: `V4-S05.P115.T05`.
- **Target Files / Crates**: Git metadata (local only; no unrequested push).
- **API / Invariant Contract**: Commit `v0.8.0` locally, create annotated tag `v0.8.0`, verify clean `git status`, and stop for review.
- **Tier 1 Command**: `git status -s && git show v0.8.0 --no-patch`
- **Rollback / Fallback**: Hold tag if any check fails.
- **Verifiable Checks**:
  - `V4-S05.P115.T06.C01`: Working tree clean after commit.
  - `V4-S05.P115.T06.C02`: Annotated tag `v0.8.0` points to release commit.
  - `V4-S05.P115.T06.C03`: Commit/tag messages accurately summarize `V4-S05`.
  - `V4-S05.P115.T06.C04`: No unrequested `git push` executed.

---

## Stage `V4-S05` Completion Ledger (`v0.8.0`)

- **Phase 110 (`4a22f67`)**: Structured `ControlFlow` IR (`ADR-0012`) + opaque barrier guards
- **Phase 111 (`d35d153`)**: `DynamicCapabilities`, recursive legality, OpenQASM 3 dynamic frontend & emitter
- **Phase 112 (`ab1770e`)**: `reconcile_layout_swaps`, `DynamicCircuitRouter`, recursive Stage 2/4/4.5 compilation
- **Phase 113 (`e6b6c21`)**: Causal-cone `McmrQubitReusePass` (`--mcmr-reuse`, default `false`)
- **Phase 114 (`a177738`)**: Seeded trajectory simulator, exact branch enumerator, Qiskit `ControlFlowOp` bridge, independent `1 - TVD` oracle (`4/4` fault injections)
- **Phase 115 (`v0.8.0`)**: Version bump, uncontended dynamic/MCMR/static benchmarks, docs refresh, Tier 2 Release Gate & local annotated tag `v0.8.0`
- **Status**: **Completed & Verified Locally (`1,769/0/0` Rust across 48 entries, `27/27` pytest, `13/13` fractional/`O3`/dynamic oracles, `ci_check` `core` + `campaign`, `0` `unsafe`, pure-Rust root — annotated tag `v0.8.0`)**
