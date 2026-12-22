"""Offline integrity tests for `web/playground/` static assets and WASM CI workflows."""

from __future__ import annotations

import pathlib
import unittest

REPO_ROOT = pathlib.Path(__file__).resolve().parents[3]
PLAYGROUND_DIR = REPO_ROOT / "web" / "playground"
WASM_WF = REPO_ROOT / ".github" / "workflows" / "wasm.yml"
CI_WF = REPO_ROOT / ".github" / "workflows" / "ci.yml"


class TestWasmPlaygroundAndWorkflows(unittest.TestCase):
    """Checks static zero-CDN playground assets, API alignment, and WASM32 CI hooks."""

    def test_playground_assets_zero_cdn_and_api_parity(self) -> None:
        for fname in ("index.html", "styles.css", "app.js", "README.md"):
            self.assertTrue((PLAYGROUND_DIR / fname).is_file(), f"Missing {fname}")

        html = (PLAYGROUND_DIR / "index.html").read_text(encoding="utf-8")
        js = (PLAYGROUND_DIR / "app.js").read_text(encoding="utf-8")
        readme = (PLAYGROUND_DIR / "README.md").read_text(encoding="utf-8")

        for blob in (html, js):
            self.assertNotIn("https://", blob, "Playground must have zero external CDN deps")
            self.assertNotIn("http://", blob, "Playground must have zero external CDN deps")

        for sym in (
            "qcc_wasm_version",
            "list_target_presets_json",
            "compile_qasm_json",
            "emit_mlir_json",
            "emit_qir_json",
            "./pkg/qcc_wasm.js",
        ):
            self.assertIn(sym, js, f"app.js missing API binding: {sym}")

        self.assertIn("absent", readme.lower())

    def test_wasm_workflows_configured(self) -> None:
        wasm_txt = WASM_WF.read_text(encoding="utf-8")
        ci_txt = CI_WF.read_text(encoding="utf-8")
        for blob in (wasm_txt, ci_txt):
            self.assertIn("wasm32-unknown-unknown", blob)
            self.assertIn("--no-default-features", blob)
            self.assertIn("crates/qcc-wasm/Cargo.toml", blob)


if __name__ == "__main__":
    unittest.main()
