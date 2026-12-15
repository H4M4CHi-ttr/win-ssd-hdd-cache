"""Offline negative controls for the opt-in NTFS read receipt."""
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
from check_pending import audit


class PendingRead(unittest.TestCase):
    # The observed event order with normalized ticks, not elapsed time.
    rows = [
        "clock 0 0 10000000", "read 1 997 1048576", "stop 0 0 0", "probe 1 996 0",
        "terminal 1 0 1048576", "discard 1 0 1048576", "write 0 0 4096",
        "fallback 0 0 4096", "empty 0 258 0", "closed 0 0 0",
    ]

    def replay(self, rows, mode="inflight"):
        return audit("\n".join(f"{i} {row}" for i, row in enumerate(rows, 1)), mode)

    def test_revocation_is_not_retirement(self):
        rows = self.rows[:3] + ["revoke 1 0 0"] + self.rows[3:]
        self.assertTrue(self.replay(rows, "revoke-first"))
        for i in range(3, 7):
            with self.subTest(before=i), self.assertRaises(ValueError):
                self.replay(rows[:i] + ["write 0 0 4096"] + rows[i:], "revoke-first")
            with self.subTest(missing=i), self.assertRaises(ValueError):
                self.replay(rows[:i] + rows[i+1:], "revoke-first")
        rows[4] = "probe 1 0 0"
        with self.assertRaises(ValueError):
            self.replay(rows, "revoke-first")
        self.assertIs(self.replay(rows[:7] + rows[9:], "revoke-first"), False)

    def test_two_private_reads(self):
        rows = ["read 1 0 4096", "read 3 997 1048576", "stop 0 0 0",
                "terminal 1 0 4096", "probe 3 996 0", "private 1 0 4096",
                "terminal 3 0 1048576", "private 3 0 1048576"]
        def check(body, write=True):
            return self.replay(self.rows[:1] + body + self.rows[6 if write else 8:], "two")
        self.assertTrue(check(rows))
        reverse = [rows[0].replace("1 0 ", "1 997 "), *rows[1:3], rows[6],
                   "probe 1 996 0", rows[7], rows[3], rows[5]]
        self.assertTrue(check(reverse))
        for i in range(len(rows)):
            with self.subTest(i=i), self.assertRaises(ValueError):
                check(rows[:i] + rows[i+1:])
        for i, bad in [(1, "read 3 0 1048576"), (4, "probe 1 996 0"),
                       (5, "commit 1 0 4096"), (6, rows[3]), (6, "terminal 3 0 4096")]:
            with self.subTest(i=i), self.assertRaises(ValueError):
                check(rows[:i] + [bad] + rows[i+1:])
        with self.assertRaises(ValueError):
            check(rows[:6] + self.rows[6:7] + rows[6:], False)
        rows[4] = "probe 3 0 0"
        self.assertIs(check(rows, False), False)
        with self.assertRaises(ValueError):
            check(rows)

    def test_incomplete_after_stop(self):
        self.assertTrue(self.replay(self.rows))

    def test_fast_read_is_inconclusive(self):
        for submit in (0, 997):
            rows = list(self.rows)
            rows[1] = f"read 1 {submit} 1048576"
            rows[3] = "probe 1 0 0"
            with self.assertRaises(ValueError):
                self.replay(rows)
            del rows[6:8]
            self.assertIs(self.replay(rows), False)

    def test_refuse_mismatched_or_premature_delivery(self):
        for i, value in [(1, "read 1 0 1048576"), (3, "probe 1 997 0"),
                         (4, "terminal 2 0 1048576"), (4, "terminal 1 0 4096"),
                         (4, "terminal 1 995 0"), (5, "commit 1 0 1048576"),
                         (7, "snapshot 0 0 4096")]:
            rows = list(self.rows)
            rows[i] = value
            with self.subTest(value=value), self.assertRaises(ValueError):
                self.replay(rows)
        for i in (3, 4, 5, 6, 7):
            rows = list(self.rows)
            rows.insert(i, self.rows[6])
            with self.subTest(early_or_duplicate=i), self.assertRaises(ValueError):
                self.replay(rows)
            with self.subTest(missing=i), self.assertRaises(ValueError):
                self.replay(self.rows[:i] + self.rows[i+1:])


if __name__ == "__main__":
    unittest.main()
