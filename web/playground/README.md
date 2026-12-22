# QCC Static Browser Playground

Lightweight, zero-bundler, zero-CDN HTML/CSS/JS frontend wired to the isolated
`crates/qcc-wasm/` JSON API (`qcc_wasm_version`, `list_target_presets_json`,
`compile_qasm_json`, `emit_mlir_json`, `emit_qir_json`).

## Building the WASM Bundle (Online Host Required)

The `wasm32-unknown-unknown` target, `wasm-bindgen`, and `wasm-pack` are
**absent** in the offline container where this UI was authored. Build `./pkg/`
on an online machine before serving:

```bash
rustup target add wasm32-unknown-unknown
wasm-pack build crates/qcc-wasm --target web --out-dir ../../web/playground/pkg
python3 -m http.server 8080 --directory web/playground
```

If `./pkg/qcc_wasm.js` is not yet present, the playground degrades gracefully
to a preview state displaying these build instructions.
