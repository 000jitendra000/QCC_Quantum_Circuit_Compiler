"""Clean-room blank-venv verification for `qcc-py` `cp310-abi3` wheels (stdlib only)."""

from __future__ import annotations

import os
import pathlib
import subprocess
import tempfile
import unittest
import venv
import zipfile

REPO_ROOT = pathlib.Path(__file__).resolve().parents[3]
DEFAULT_WHEEL_DIR = REPO_ROOT / "target" / "wheels"
WORKFLOW_PATH = REPO_ROOT / ".github" / "workflows" / "wheels.yml"


def _find_abi3_wheel(wheel_dir: pathlib.Path) -> pathlib.Path:
    wheels = sorted(wheel_dir.glob("qcc_py-*-cp310-abi3-*.whl"))
    if not wheels:
        raise FileNotFoundError(
            f"No qcc_py cp310-abi3 wheel found in {wheel_dir}. "
            "Build one with: CARGO_NET_OFFLINE=true maturin build --release "
            "--manifest-path crates/qcc-python/Cargo.toml --out target/wheels"
        )
    return wheels[-1]


class TestAbi3WheelCleanRoom(unittest.TestCase):
    """Validates wheel metadata, ABI3 tag, workflow matrix, and zero-Rust blank-venv import."""

    def test_wheel_metadata_and_abi3_tag_integrity(self) -> None:
        wheel_dir = pathlib.Path(os.environ.get("QCC_WHEEL_DIR", str(DEFAULT_WHEEL_DIR)))
        whl = _find_abi3_wheel(wheel_dir)
        self.assertIn("cp310-abi3-", whl.name)

        with zipfile.ZipFile(whl, "r") as zf:
            names = zf.namelist()
            self.assertFalse(
                any(n.endswith(".rs") or n.endswith("Cargo.toml") for n in names),
                "Wheel must not bundle Rust source files or Cargo.toml",
            )
            meta_files = [n for n in names if n.endswith(".dist-info/METADATA")]
            self.assertEqual(len(meta_files), 1)
            metadata = zf.read(meta_files[0]).decode("utf-8")
            self.assertIn("Name: qcc-py", metadata)
            self.assertIn("Requires-Python: >=3.10", metadata)
            self.assertIn("Provides-Extra: qiskit", metadata)
            req_lines = [ln for ln in metadata.splitlines() if ln.startswith("Requires-Dist:")]
            self.assertEqual(len(req_lines), 1, f"Unexpected Requires-Dist lines: {req_lines}")
            norm_req = req_lines[0].replace(" ", "").replace('"', "'")
            self.assertIn(
                norm_req,
                {
                    "Requires-Dist:qiskit>=2.0,<3;extra=='qiskit'",
                    "Requires-Dist:qiskit<3,>=2.0;extra=='qiskit'",
                },
            )

            wheel_files = [n for n in names if n.endswith(".dist-info/WHEEL")]
            self.assertEqual(len(wheel_files), 1)
            wheel_tag = zf.read(wheel_files[0]).decode("utf-8")
            self.assertIn("Tag: cp310-abi3-", wheel_tag)

            ep_files = [n for n in names if n.endswith(".dist-info/entry_points.txt")]
            self.assertEqual(len(ep_files), 1)
            entry_points = zf.read(ep_files[0]).decode("utf-8")
            normalized_ep = entry_points.replace(" ", "")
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
                self.assertIn(section, entry_points)
                self.assertIn(spec, normalized_ep)

    def test_blank_venv_zero_rust_import_and_bell_compile(self) -> None:
        wheel_dir = pathlib.Path(os.environ.get("QCC_WHEEL_DIR", str(DEFAULT_WHEEL_DIR)))
        whl = _find_abi3_wheel(wheel_dir)

        with tempfile.TemporaryDirectory(prefix="qcc_abi3_blank_venv_") as tmp:
            venv_dir = pathlib.Path(tmp) / "venv"
            venv.EnvBuilder(with_pip=False, clear=True).create(venv_dir)

            # Locate site-packages inside the blank venv (POSIX & Windows).
            sp_candidates = list(venv_dir.glob("lib/python*/site-packages")) + list(
                venv_dir.glob("Lib/site-packages")
            )
            self.assertTrue(sp_candidates, f"site-packages missing in {venv_dir}")
            site_packages = sp_candidates[0]

            with zipfile.ZipFile(whl, "r") as zf:
                zf.extractall(site_packages)

            py_exe = (
                venv_dir / "Scripts" / "python.exe"
                if os.name == "nt"
                else venv_dir / "bin" / "python"
            )
            self.assertTrue(py_exe.exists(), f"Missing venv python at {py_exe}")

            clean_env = {
                "PATH": os.path.dirname(str(py_exe)),
                "CARGO_HOME": "/nonexistent-cargo-home",
                "RUSTUP_HOME": "/nonexistent-rustup-home",
                "PYTHONNOUSERSITE": "1",
            }
            if "SYSTEMROOT" in os.environ:
                clean_env["SYSTEMROOT"] = os.environ["SYSTEMROOT"]

            probe = (
                "import qcc_py\n"
                "assert isinstance(qcc_py.__version__, str) and len(qcc_py.__version__) > 0\n"
                "assert not hasattr(qcc_py, '__rust_test_leak__')\n"
                "qasm = 'OPENQASM 3.0;\\ninclude \"stdgates.inc\";\\nqubit[2] q;\\nh q[0];\\ncx q[0], q[1];\\n'\n"
                "out, res = qcc_py.compile_qasm(qasm, target='linear', opt_level=2, verification_enabled=True)\n"
                "assert res.is_legal, 'expected legal compilation'\n"
                "assert res.num_physical_qubits == 2\n"
                "assert 'cx ' in out\n"
                "assert res.cx_count == 1\n"
                "try:\n"
                "    _ = qcc_py.QccTranspilePass\n"
                "    raise AssertionError('expected ImportError without qiskit')\n"
                "except ImportError as exc:\n"
                "    assert 'qiskit>=2.0' in str(exc), str(exc)\n"
                "print('BLANK_VENV_ABI3_OK', res.cx_count, res.depth)\n"
            )
            proc = subprocess.run(
                [str(py_exe), "-I", "-c", probe],
                env=clean_env,
                cwd=tmp,
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(
                proc.returncode,
                0,
                f"Blank venv smoke failed:\nSTDOUT: {proc.stdout}\nSTDERR: {proc.stderr}",
            )
            self.assertIn("BLANK_VENV_ABI3_OK", proc.stdout)

    def test_wheels_workflow_matrix_and_isolation(self) -> None:
        self.assertTrue(WORKFLOW_PATH.is_file(), f"Missing {WORKFLOW_PATH}")
        text = WORKFLOW_PATH.read_text(encoding="utf-8")
        for token in (
            "PyO3/maturin-action@v1",
            "manylinux",
            "x86_64",
            "aarch64",
            "macos-15-intel",
            "macos-15",
            "windows-latest",
            "x64",
            "test_wheel_smoke.py",
            "python-version: '3.10'",
            "CARGO_HOME: /nonexistent-cargo-home",
            "RUSTUP_HOME: /nonexistent-rustup-home",
        ):
            self.assertIn(token, text, f"Missing expected workflow token: {token}")


if __name__ == "__main__":
    unittest.main()
