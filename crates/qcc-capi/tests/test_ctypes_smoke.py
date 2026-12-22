"""Stdlib `ctypes` smoke test verifying `libqcc_capi.so` ABI portability (`V4-S07.P126.T05`)."""

from __future__ import annotations

import ctypes
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[3]
SO_PATH = REPO_ROOT / "crates" / "qcc-capi" / "target" / "release" / "libqcc_capi.so"


class QccCompileOptions(ctypes.Structure):
    _fields_ = [
        ("opt_level", ctypes.c_uint32),
        ("kak_resynthesis", ctypes.c_bool),
        ("elide_swaps", ctypes.c_bool),
        ("score_after_kak", ctypes.c_bool),
        ("use_vf2_layout", ctypes.c_bool),
        ("vf2_post_layout", ctypes.c_bool),
        ("routing_candidates", ctypes.c_uint32),
        ("threads", ctypes.c_uint32),
        ("seed", ctypes.c_uint64),
        ("verify", ctypes.c_bool),
        ("verify_max_qubits", ctypes.c_uint32),
    ]


class QccCompileMetrics(ctypes.Structure):
    _fields_ = [
        ("initial_gates", ctypes.c_size_t),
        ("final_gates", ctypes.c_size_t),
        ("cx_count", ctypes.c_size_t),
        ("cz_count", ctypes.c_size_t),
        ("rzz_count", ctypes.c_size_t),
        ("router_swaps_inserted", ctypes.c_size_t),
        ("initial_depth", ctypes.c_size_t),
        ("final_depth", ctypes.c_size_t),
        ("global_phase", ctypes.c_double),
        ("compile_time_ms", ctypes.c_double),
        ("is_legal", ctypes.c_bool),
        ("is_verified", ctypes.c_bool),
    ]


class TestQccCapiCtypes(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        if not SO_PATH.exists():
            raise RuntimeError(
                f"Release shared library missing at {SO_PATH}; run "
                "cargo build --release --offline --manifest-path crates/qcc-capi/Cargo.toml"
            )
        lib = ctypes.CDLL(str(SO_PATH))
        lib.qcc_version.restype = ctypes.c_void_p
        lib.qcc_last_error_message.restype = ctypes.c_void_p
        lib.qcc_string_free.argtypes = [ctypes.c_void_p]
        lib.qcc_compile_options_default.restype = QccCompileOptions

        lib.qcc_circuit_new.argtypes = [
            ctypes.c_char_p,
            ctypes.c_size_t,
            ctypes.c_size_t,
            ctypes.POINTER(ctypes.c_void_p),
        ]
        lib.qcc_circuit_new.restype = ctypes.c_int
        lib.qcc_circuit_free.argtypes = [ctypes.c_void_p]
        lib.qcc_circuit_add_gate.argtypes = [
            ctypes.c_void_p,
            ctypes.c_char_p,
            ctypes.POINTER(ctypes.c_size_t),
            ctypes.c_size_t,
            ctypes.POINTER(ctypes.c_double),
            ctypes.c_size_t,
        ]
        lib.qcc_circuit_add_gate.restype = ctypes.c_int

        lib.qcc_target_preset.argtypes = [ctypes.c_char_p, ctypes.POINTER(ctypes.c_void_p)]
        lib.qcc_target_preset.restype = ctypes.c_int
        lib.qcc_target_free.argtypes = [ctypes.c_void_p]

        lib.qcc_compile.argtypes = [
            ctypes.c_void_p,
            ctypes.c_void_p,
            ctypes.POINTER(QccCompileOptions),
            ctypes.POINTER(ctypes.c_void_p),
        ]
        lib.qcc_compile.restype = ctypes.c_int
        lib.qcc_result_free.argtypes = [ctypes.c_void_p]
        lib.qcc_result_metrics.argtypes = [ctypes.c_void_p, ctypes.POINTER(QccCompileMetrics)]
        lib.qcc_result_metrics.restype = ctypes.c_int
        cls.lib = lib

    def _take_str(self, ptr: int) -> str:
        self.assertTrue(ptr)
        text = ctypes.string_at(ptr).decode("utf-8")
        self.lib.qcc_string_free(ptr)
        return text

    def test_ctypes_version_and_bell_compile(self) -> None:
        ver = self._take_str(self.lib.qcc_version())
        self.assertEqual(ver, "0.9.8")

        c = ctypes.c_void_p()
        self.assertEqual(self.lib.qcc_circuit_new(b"bell_ct", 2, 0, ctypes.byref(c)), 0)
        q0 = (ctypes.c_size_t * 1)(0)
        pair = (ctypes.c_size_t * 2)(0, 1)
        self.assertEqual(self.lib.qcc_circuit_add_gate(c, b"h", q0, 1, None, 0), 0)
        self.assertEqual(self.lib.qcc_circuit_add_gate(c, b"cx", pair, 2, None, 0), 0)

        t = ctypes.c_void_p()
        self.assertEqual(self.lib.qcc_target_preset(b"linear:2", ctypes.byref(t)), 0)

        opts = self.lib.qcc_compile_options_default()
        self.assertEqual(opts.opt_level, 2)
        self.assertTrue(opts.kak_resynthesis)
        self.assertEqual(opts.routing_candidates, 1)
        opts.threads = 1

        res = ctypes.c_void_p()
        self.assertEqual(self.lib.qcc_compile(c, t, ctypes.byref(opts), ctypes.byref(res)), 0)

        metrics = QccCompileMetrics()
        self.assertEqual(self.lib.qcc_result_metrics(res, ctypes.byref(metrics)), 0)
        self.assertEqual(metrics.cx_count, 1)
        self.assertTrue(metrics.is_legal)
        self.assertTrue(metrics.is_verified)

        self.lib.qcc_result_free(res)
        self.lib.qcc_target_free(t)
        self.lib.qcc_circuit_free(c)

    def test_ctypes_invalid_preset_error_reporting(self) -> None:
        t = ctypes.c_void_p()
        self.assertEqual(self.lib.qcc_target_preset(b"unknown_chip_99", ctypes.byref(t)), 4)
        msg = self._take_str(self.lib.qcc_last_error_message())
        self.assertIn("unknown_chip_99", msg)


if __name__ == "__main__":
    unittest.main()
