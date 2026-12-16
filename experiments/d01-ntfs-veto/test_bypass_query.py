"""Only synthetic SDK outputs. No Windows calls or real driver names."""
import struct
import sys
import unittest
from unittest.mock import patch
from subprocess import CompletedProcess
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from check_bypass_query import audit, query_once


def sample():
    # FS_BPIO_INPUT, Win32 call receipt, full FS_BPIO_OUTPUT.
    return bytearray(struct.pack("<IIQQIIIIIQQ", 3, 1, 0, 0, 1, 0, 352, 3, 8, 0, 0)
                     + bytes(328))


class Query(unittest.TestCase):
    @patch("check_bypass_query.subprocess.run")
    @patch("check_bypass_query.sys.platform", "win32")
    def test_wrapper_uses_one_fresh_directory_and_no_retry(self, run):
        def invoke(argv, **options):
            if argv[0] == "cl.exe":
                return CompletedProcess(argv, 0)
            self.assertEqual(len(argv), 1)
            self.assertEqual(Path(argv[0]).parent, options["cwd"].parent)
            self.assertFalse(any(options["cwd"].iterdir()))
            return CompletedProcess(argv, 0, sample(), b"")

        run.side_effect = invoke
        self.assertEqual(query_once()["result"], "query_status_zero")
        self.assertEqual(run.call_count, 2)
        run.reset_mock()
        run.side_effect = [CompletedProcess([], 0), CompletedProcess([], 5, sample(), b"")]
        with self.assertRaises(ValueError):
            query_once()
        self.assertEqual(run.call_count, 2)

    def test_compatible_flag_does_not_prove_a_storage_query(self):
        data = sample()
        result = audit(data)
        self.assertEqual(result["out_flags"], 8)
        self.assertEqual(result["op_status"], 0)
        self.assertEqual(result["result"], "query_status_zero")
        self.assertFalse(result["storage_route_proven"])
        self.assertFalse(result["enabled_proven"])

    def test_failed_call_ignores_even_plausible_output(self):
        data = sample()
        struct.pack_into("<III", data, 24, 0, 50, 0)
        result = audit(data)
        self.assertEqual(result["result"], "call_failed")
        self.assertEqual(result["win32_error"], 50)
        self.assertIsNone(result["op_status"])
        self.assertIsNone(result["out_flags"])

    def test_successful_call_with_embedded_refusal(self):
        data = sample()
        struct.pack_into("<IH", data, 60, 0xC00000BB, 32)
        data[66:130] = ("x" * 32).encode("utf-16le")
        struct.pack_into("<H", data, 130, 128)
        data[132:] = ("y" * 128).encode("utf-16le")
        result = audit(data)
        self.assertEqual(result["result"], "query_status_nonzero")
        self.assertEqual(result["driver_chars"], 32)
        self.assertEqual(result["reason_chars"], 128)
        self.assertNotIn("xxx", str(result))
        self.assertNotIn("yyy", str(result))

    def test_reject_other_operations_truncation_and_contradictions(self):
        for size in range(388):
            with self.assertRaises(ValueError):
                audit(sample()[:size])
        with self.assertRaises(ValueError):
            audit(sample() + b"\0")
        for offset, bad in [(0, 1), (4, 0), (8, 1), (16, 2), (24, 2), (24, 0),
                            (28, 5), (32, 351), (32, 353), (36, 1), (40, 16),
                            (44, 1), (52, 1), (64, 1), (130, 1)]:
            data = sample()
            struct.pack_into("<I", data, offset, bad)
            with self.subTest(offset=offset, bad=bad), self.assertRaises(ValueError):
                audit(data)
        for offset, bad in [(64, 33), (130, 129)]:
            data = sample()
            struct.pack_into("<I", data, 60, 0xC00000BB)
            struct.pack_into("<H", data, offset, bad)
            with self.assertRaises(ValueError):
                audit(data)


if __name__ == "__main__":
    unittest.main()
