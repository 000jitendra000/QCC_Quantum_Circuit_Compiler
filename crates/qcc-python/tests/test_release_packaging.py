"""Offline verification tests for OIDC PyPI publishing, wheel/sdist metadata, and cargo package hygiene."""

from __future__ import annotations

import email.parser
import os
import pathlib
import subprocess
import tarfile
import unittest
import zipfile

REPO_ROOT = pathlib.Path(__file__).resolve().parents[3]
WHEELS_WORKFLOW = REPO_ROOT / ".github" / "workflows" / "wheels.yml"
WHEEL_DIR = pathlib.Path(os.environ.get("QCC_WHEEL_DIR", str(REPO_ROOT / "target" / "wheels")))


def _parse_headers(raw: str) -> dict[str, str]:
    msg = email.parser.Parser().parsestr(raw)
    return {k: v for k, v in msg.items()}


class TestReleasePackaging(unittest.TestCase):
    """Validates OIDC Trusted Publishing invariants, sdist/wheel parity, and crate tarball hygiene."""

    def test_wheels_workflow_oidc_trusted_publishing_and_no_tokens(self) -> None:
        self.assertTrue(WHEELS_WORKFLOW.is_file())
        text = WHEELS_WORKFLOW.read_text(encoding="utf-8")

        # Forbidden long-lived token secrets.
        for forbidden in ("PYPI_API_TOKEN", "TWINE_PASSWORD", "secrets.PYPI", "__token__"):
            self.assertNotIn(forbidden, text, f"Forbidden secret pattern found: {forbidden}")

        # Required OIDC Trusted Publishing invariants.
        for required in (
            "pypa/gh-action-pypi-publish@release/v1",
            "id-token: write",
            "attestations: true",
            "name: testpypi",
            "name: pypi",
            "publish-testpypi:",
            "publish-pypi:",
            "startsWith(github.ref, 'refs/tags/v')",
            "needs: [linux, macos, windows, sdist, smoke-test]",
            "command: sdist",
        ):
            self.assertIn(required, text, f"Missing OIDC/publish requirement: {required}")

    def test_sdist_and_wheel_metadata_match(self) -> None:
        wheels = sorted(WHEEL_DIR.glob("qcc_py-*-cp310-abi3-*.whl"))
        sdists = sorted(WHEEL_DIR.glob("qcc_py-*.tar.gz"))
        self.assertTrue(wheels, f"No cp310-abi3 wheel in {WHEEL_DIR}")
        self.assertTrue(sdists, f"No sdist tar.gz in {WHEEL_DIR}")

        whl = wheels[-1]
        sdist = sdists[-1]

        with zipfile.ZipFile(whl, "r") as zf:
            meta_name = [n for n in zf.namelist() if n.endswith(".dist-info/METADATA")][0]
            record_names = [n for n in zf.namelist() if n.endswith(".dist-info/RECORD")]
            self.assertEqual(len(record_names), 1)
            record = zf.read(record_names[0]).decode("utf-8")
            self.assertTrue(len(record.splitlines()) >= 4)
            whl_meta = _parse_headers(zf.read(meta_name).decode("utf-8"))
            ep_name = [n for n in zf.namelist() if n.endswith(".dist-info/entry_points.txt")][0]
            ep_text = zf.read(ep_name).decode("utf-8")
            norm_ep = ep_text.replace(" ", "")
            for section, spec in (
                ("[qiskit.transpiler.layout]", "qcc=qcc_py.qiskit_plugin:QccLayoutStagePlugin"),
                ("[qiskit.transpiler.routing]", "qcc=qcc_py.qiskit_plugin:QccRoutingStagePlugin"),
                (
                    "[qiskit.transpiler.translation]",
                    "qcc=qcc_py.qiskit_plugin:QccTranslationStagePlugin",
                ),
                (
                    "[qiskit.transpiler.optimization]",
                    "qcc=qcc_py.qiskit_plugin:QccOptimizationStagePlugin",
                ),
            ):
                self.assertIn(section, ep_text)
                self.assertIn(spec, norm_ep)

        with tarfile.open(sdist, "r:gz") as tf:
            pkg_info_members = [m for m in tf.getmembers() if m.name.endswith("/PKG-INFO")]
            self.assertEqual(len(pkg_info_members), 1)
            fobj = tf.extractfile(pkg_info_members[0])
            assert fobj is not None
            sdist_meta = _parse_headers(fobj.read().decode("utf-8"))

        for field in ("Name", "Version", "Requires-Python", "Provides-Extra", "Requires-Dist"):
            self.assertEqual(whl_meta.get(field), sdist_meta.get(field), f"Mismatch on {field}")
        self.assertEqual(whl_meta.get("Name"), "qcc-py")
        self.assertEqual(whl_meta.get("Requires-Python"), ">=3.10")
        self.assertEqual(whl_meta.get("Provides-Extra"), "qiskit")
        req_dist = whl_meta.get("Requires-Dist") or ""
        norm_req = req_dist.replace(" ", "").replace('"', "'")
        self.assertIn(
            norm_req,
            {
                "qiskit>=2.0,<3;extra=='qiskit'",
                "qiskit<3,>=2.0;extra=='qiskit'",
            },
        )

    def test_cargo_package_list_hygiene_root_and_ftqc(self) -> None:
        root_proc = subprocess.run(
            ["cargo", "package", "--offline", "--allow-dirty", "--list"],
            cwd=REPO_ROOT,
            capture_output=True,
            text=True,
            check=True,
        )
        root_files = [ln.strip() for ln in root_proc.stdout.splitlines() if ln.strip()]
        self.assertIn("Cargo.toml", root_files)
        self.assertIn("LICENSE", root_files)
        self.assertIn("README.md", root_files)
        self.assertIn("src/lib.rs", root_files)
        for prefix in (
            "crates/",
            "tools/",
            "docs/",
            "target/",
            ".venv/",
            ".github/",
            ".agents/",
            "experiments/",
            "examples/c_api/",
            "tests/fuzz/",
        ):
            leaked = [f for f in root_files if f.startswith(prefix)]
            self.assertEqual(leaked, [], f"Root qcc package leaked {prefix}: {leaked[:5]}")

        ftqc_proc = subprocess.run(
            [
                "cargo",
                "package",
                "--offline",
                "--allow-dirty",
                "--no-verify",
                "--list",
                "--manifest-path",
                "crates/qcc-ftqc/Cargo.toml",
            ],
            cwd=REPO_ROOT,
            capture_output=True,
            text=True,
            check=True,
        )
        ftqc_files = [ln.strip() for ln in ftqc_proc.stdout.splitlines() if ln.strip()]
        self.assertIn("Cargo.toml", ftqc_files)
        self.assertIn("README.md", ftqc_files)
        self.assertIn("src/lib.rs", ftqc_files)
        self.assertEqual([f for f in ftqc_files if f.startswith("target/")], [])


if __name__ == "__main__":
    unittest.main()
