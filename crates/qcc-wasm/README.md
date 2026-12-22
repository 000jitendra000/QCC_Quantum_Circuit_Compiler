# `qcc-wasm` — Isolated WebAssembly / JSON Facade for QCC

`crates/qcc-wasm/` is a standalone `[workspace]` depending strictly one-way on
`qcc = { path = "../..", default-features = false }` (zero `rayon`, zero
`unsafe`, zero Python/C/FTQC dependencies).

## Public Pure-Rust Entrypoints

- `qcc_wasm_version() -> &'static str`
- `list_target_presets_json() -> String`
- `compile_qasm_json(qasm: &str, target_preset: &str, opt_level: u8) -> String`
- `emit_mlir_json(qasm: &str, dialect: &str) -> String` (`"ref"` | `"value"`)
- `emit_qir_json(qasm: &str, profile: &str) -> String` (`"base"` | `"adaptive"`)

All functions are deterministic and **fail closed** with structured JSON
(`{"ok": false, "error": "..."}`) — never panicking on malformed OpenQASM 3,
unknown target presets, or invalid dialect/profile strings.

## Offline Toolchain Disclosure (`2026-12-22`)

The `wasm32-unknown-unknown` rustup target, `wasm-bindgen`, `wasm-pack`, and
Linux `node` are **absent** in this offline container. Offline verification
covers host-target `cargo check`, `cargo clippy -D warnings`, `cargo test`, and
`cargo tree` zero-`rayon` isolation. Native `wasm32-unknown-unknown`
compilation is checked in online CI via `.github/workflows/wasm.yml` (and
`.github/workflows/ci.yml`). No `.wasm` binary size or browser runtime numbers
are claimed until built on an online runner:

```bash
rustup target add wasm32-unknown-unknown
cargo check --target wasm32-unknown-unknown --lib --no-default-features
cargo check --target wasm32-unknown-unknown --manifest-path crates/qcc-wasm/Cargo.toml
```
