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

    def test_new_rw_open_is_not_proof_that_the_read_terminated(self):
        for mode, origin in [("share-read", "same"), ("share-separate", "separate")]:
            rows = [self.rows[0], "initial 0 0 1048576", "guard 2 0 0",
                    "conflict 2 32 0", f"{origin} 1 0 1048576", *self.rows[1:3],
                    "before_release 1 996 0", "release 2 0 0", "after_release 1 996 0",
                    "rw_open 2 0 0", *self.rows[3:6], "withheld 1 0 4096", *self.rows[8:]]
            self.assertIs(self.replay(rows, mode), True)
            for i in range(len(rows)):
                with self.subTest(mode=mode, missing=i), self.assertRaises(ValueError):
                    self.replay(rows[:i] + rows[i+1:], mode)
                with self.subTest(mode=mode, duplicate=i), self.assertRaises(ValueError):
                    self.replay(rows[:i] + [rows[i]] + rows[i:], mode)
            with self.assertRaises(ValueError):
                self.replay(rows[:10] + [rows[11], rows[10]] + rows[12:], mode)
            with self.assertRaises(ValueError):
                self.replay(rows[:14] + ["write 0 0 4096"] + rows[14:], mode)
            with self.assertRaises(ValueError):
                self.replay(rows, "share-read" if mode == "share-separate" else "share-separate")
            for i in (5, 7, 9):
                invalid = rows.copy()
                invalid[i] = invalid[i].replace("997", "0").replace("996", "0")
                with self.assertRaises(ValueError):
                    self.replay(invalid, mode)
            for i in (11, 9, 7, 5):
                rows[i] = rows[i].replace("997", "0").replace("996", "0")
                self.assertIs(self.replay(rows, mode), False)

    def test_write_open_requires_guard_release_but_cannot_attest_drain(self):
        common = [
            "clock 0 0 10000000", "initial 0 0 4096", "guard 2 0 0",
            "waiting 3 997 0", "read 1 997 4096", "signaled 1 0 0",
            "stop 0 0 0", "terminal 1 0 4096", "conflict 2 32 0", "probe 3 996 0",
        ]
        release = ["release 2 0 0", "rw_open 2 0 0"]
        cancel = ["cancel 3 0 0", "terminal 3 995 0"]
        drain = ["discard 1 0 4096", "withheld 1 0 4096", "unlocked 0 0 0"]
        tail = ["unchanged 0 0 4096", "empty 0 258 0", "closed 0 0 0"]
        early = common + release + ["probe 3 996 0"] + cancel + drain + tail
        late = common + cancel + ["conflict 2 32 0"] + drain + release + tail
        for mode, rows, other in [("share-early", early, late), ("share-drained", late, early)]:
            self.replay(rows, mode)
            with self.assertRaises(ValueError):
                self.replay(other, mode)
            for i in range(len(rows)):
                with self.subTest(mode=mode, missing=i), self.assertRaises(ValueError):
                    self.replay(rows[:i] + rows[i+1:], mode)
                with self.subTest(mode=mode, duplicate=i), self.assertRaises(ValueError):
                    self.replay(rows[:i] + [rows[i]] + rows[i:], mode)
            for original, bad in [("conflict 2 32 0", "conflict 2 5 0"),
                                  ("terminal 3 995 0", "terminal 1 995 0"),
                                  ("probe 3 996 0", "probe 3 0 0"),
                                  ("rw_open 2 0 0", "rw_open 2 32 0")]:
                i = len(rows) - 1 - rows[::-1].index(original)
                with self.subTest(mode=mode, bad=bad), self.assertRaises(ValueError):
                    self.replay(rows[:i] + [bad] + rows[i+1:], mode)

    def test_byte_lock_does_not_retire_a_shared_view(self):
        rows = [
            "clock 0 0 10000000", "initial 1 0 12288", "view_only 1 0 12288",
            "share_conflict 2 32 0", "locked 2 0 4096", "blocked 3 33 0",
            "mapped_change 1 0 4096", "owner_read 2 0 12288",
            "view_flush 1 0 4096", "blocked 3 33 0",
            "unmapped 1 0 0", "share_open 2 0 0", "unlocked 2 0 4096",
            "verified 3 0 12288", "closed 0 0 0",
        ]
        self.replay(rows, "mapped-lock")
        for i in range(len(rows)):
            with self.subTest(missing=i), self.assertRaises(ValueError):
                self.replay(rows[:i] + rows[i+1:], "mapped-lock")
            with self.subTest(duplicate=i), self.assertRaises(ValueError):
                self.replay(rows[:i] + [rows[i]] + rows[i:], "mapped-lock")
        for i, bad in [(3, "share_conflict 2 0 0"), (5, "blocked 3 32 0"),
                       (7, "owner_read 3 0 12288"), (9, "blocked 3 0 4096"),
                       (13, "verified 3 0 4096")]:
            with self.subTest(wrong=i), self.assertRaises(ValueError):
                self.replay(rows[:i] + [bad] + rows[i+1:], "mapped-lock")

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

    def test_cancel_tail_keeps_storage_until_matching_packet(self):
        head = ["read 1 997 4096", "read 3 997 1048576", "stop 0 0 0",
                "terminal 1 0 4096", "probe 3 996 0"]
        full = ["terminal 3 0 1048576", "private 3 0 1048576"]
        aborted = ["terminal 3 995 0", "aborted 3 995 0"]
        hold = ["held 3 0 0", "private 1 0 4096"]

        def check(body, prefix=head, write=True):
            return self.replay(self.rows[:1] + prefix + body + self.rows[6 if write else 8:],
                               "two-cancel")

        accepted = ["cancel_read 3 0 0"] + hold
        lost = ["cancel_read 3 1168 0"] + hold
        for action, outcome in [(accepted, aborted), (accepted, full), (lost, full)]:
            self.assertTrue(check(action + outcome))
        self.assertFalse(check(hold[1:] + full, head[:-1] + ["probe 3 0 0"], False))
        for bad in [lost + aborted, accepted + full[:1] + aborted[1:],
                    accepted + ["terminal 3 995 1", aborted[1]],
                    accepted + ["terminal 1 995 0", aborted[1]],
                    accepted + ["terminal 3 5 0", aborted[1]],
                    ["cancel_read 1 0 0"] + hold + full,
                    ["cancel_read 3 5 0"] + hold + full,
                    accepted + full + full, accepted + ["write 0 0 4096"] + full]:
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                check(bad)
        rows = accepted + aborted
        for i in range(len(rows)):
            with self.subTest(missing=i), self.assertRaises(ValueError):
                check(rows[:i] + rows[i+1:])

    def test_flush_race_requires_two_arrivals_and_one_owner(self):
        rows = ["writer 1 997 1048576", "hold 2 0 4096", "flush_request 3 0 0",
                "probe 1 996 0", "terminal 1 0 1048576", "apply 2 0 4096",
                "arrive 1 0 1", "arrive 2 0 3", "claim 1 0 3", "claim 2 0 7",
                "flush 1 0 0", "check_prior 1 0 1048576", "check_guard 0 0 4096",
                "changed 2 0 4096"]

        def check(body):
            return self.replay(self.rows[:1] + body + self.rows[8:], "flush-race")

        self.assertTrue(check(rows))
        reverse = rows[:6] + ["arrive 1 0 3", "arrive 2 0 2", "claim 1 0 7",
                              "claim 2 0 3", "flush 2 0 0"] + rows[11:]
        self.assertTrue(check(reverse))
        for i in range(len(rows)):
            with self.subTest(missing=i), self.assertRaises(ValueError):
                check(rows[:i] + rows[i+1:])
        for i, bad in [(5, "apply 2 0 0"), (6, "arrive 1 0 3"), (7, "arrive 2 0 2"),
                       (8, "claim 1 0 1"), (8, "claim 1 0 7"), (9, "claim 2 0 3"),
                       (10, "flush 2 0 0"), (10, "flush 1 5 0")]:
            with self.subTest(i=i, bad=bad), self.assertRaises(ValueError):
                check(rows[:i] + [bad] + rows[i+1:])
        with self.assertRaises(ValueError):
            check(rows[:10] + [rows[10]] + rows[10:])
        self.assertFalse(check(rows[:3] + ["probe 1 0 0", rows[4]]))

    def test_flush_waits_for_earlier_writer_and_held_change(self):
        start = ["writer 1 997 1048576", "hold 2 0 4096", "flush_request 3 0 0",
                 "probe 1 996 0"]
        end = ["flush 3 0 0", "check_prior 1 0 1048576", "check_guard 0 0 4096"]
        terminal = "terminal 1 0 1048576"
        for mode, decision, check in [
                ("flush-order", [terminal, "apply 2 0 4096"], "changed"),
                ("flush-withdraw", ["withdraw 2 0 0", terminal], "unchanged")]:
            def verify(items):
                return self.replay(self.rows[:1] + items + self.rows[8:], mode)
            rows = start + decision + end + [f"{check} 2 0 4096"]
            self.assertTrue(verify(rows))
            for i in range(len(rows)):
                with self.subTest(mode=mode, missing=i), self.assertRaises(ValueError):
                    verify(rows[:i] + rows[i+1:])
                with self.subTest(mode=mode, duplicate=i), self.assertRaises(ValueError):
                    verify(rows[:i] + [rows[i]] + rows[i:])
            for step in [3, 4, 5]:
                with self.subTest(mode=mode, early=step), self.assertRaises(ValueError):
                    verify(rows[:step] + [end[0]] + rows[step:6] + rows[7:])
            for bad in ["terminal 1 0 512", "terminal 1 995 0", "terminal 2 0 1048576"]:
                with self.assertRaises(ValueError):
                    verify([bad if row == terminal else row for row in rows])
            with self.assertRaises(ValueError):
                verify(["writer 1 0 1048576"] + rows[1:])
            with self.assertRaises(ValueError):
                verify(start + list(reversed(decision)) + rows[6:])
            self.assertFalse(verify(start[:3] + ["probe 1 0 0", terminal]))

    def test_wait_timeout_does_not_release_or_authorize_write(self):
        head = ["read 1 997 4096", "read 3 997 1048576", "stop 0 0 0",
                "terminal 1 0 4096", "probe 3 996 0"]
        tail = ["wait 3 258 0", "withdraw 0 0 0", "private 1 0 4096",
                "terminal 3 0 1048576", "private 3 0 1048576", "unchanged 0 0 1048576"]

        def check(body, prefix=head):
            return self.replay(self.rows[:1] + prefix + body + self.rows[8:], "two-expire")

        self.assertTrue(check(tail))
        self.assertFalse(check(["wait 3 0 0"] + tail[2:]))
        self.assertFalse(check(tail[2:], head[:-1] + ["probe 3 0 0"]))
        for i in range(len(tail)):
            with self.subTest(missing=i), self.assertRaises(ValueError):
                check(tail[:i] + tail[i+1:])
            with self.subTest(write=i), self.assertRaises(ValueError):
                check(tail[:i] + self.rows[6:7] + tail[i:])
        for bad in ["wait 3 0 0", "wait 1 258 0", "wait 3 4294967295 0"]:
            with self.assertRaises(ValueError):
                check([bad] + tail[1:])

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
