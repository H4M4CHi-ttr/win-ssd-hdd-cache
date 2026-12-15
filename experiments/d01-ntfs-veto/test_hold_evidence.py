"""Replay the recorded control order and adverse ownership schedules without any I/O."""
from copy import deepcopy
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
from hold_evidence import check_window


def forward():
    # Trial EB2E6753. Preserve all event intervals. Replace the local matching
    # value, both derived lengths and the counter origin together.
    app = dict(
        CallStartQpc=60_516_125, CallEndQpc=60_582_984, QpcFrequency=10_000_000,
        Hold=dict(
            Cookie=1, WatchBytes=4100, QueryBytes=24576, ResultBytes=128,
            WatchIntent=60_568_752, WatchReturned=60_570_445,
            OfferIntent=60_570_453, OfferReturned=60_570_643,
            CancelIntent=60_570_646, CancelReturned=60_574_042,
            WatchReceived=60_574_053, QueryReceived=60_574_928,
            QueryStartError=997, WatchError=995, QueryError=0, CancelResult=0,
            ExtentCalls=1, WatchCalls=1, QueryCalls=1, CancelCalls=1, CleanupCalls=0,
            EventsCreated=3, EventsClosed=3, Outstanding=0,
            CleanupCodes=[-1, -1, -1], TerminalCodes=[995, 0, 0],
            Bound=True, Pending=True, EmptyBefore=True, EmptyHeld=True, EmptyAfter=True,
            SameVolume=True, Ok=True, Closed=True, FilesClosed=True, PortClosed=True,
            Retained=False, CleanupMismatch=False,
        ),
    )
    rows = [
        (1, 1848035), (2, 46733024), (3, 48746937), (3, 48843933),
        (3, 48912324), (7, 60570388), (8, 60570623), (9, 60570639),
        (10, 60573315), (11, 60574123), (12, 60574129), (13, 60574197),
        (3, 104576701), (3, 104675112), (3, 105157354), (3, 105230007),
        (3, 105301768), (5, 107216009), (6, 107216493),
    ]
    return app, _decisions(rows)


def _decisions(rows):
    events = []
    for seq, (kind, tick) in enumerate(rows, 1):
        code = 0
        if kind == 3:
            code = 0x90064 if seq in (5, len(rows) - 2) else 0x90260
        elif kind in (7, 10):
            code = 4100
        elif kind >= 8:
            code = 0x90064
        elif kind == 5:
            code = 2
        events.append(dict(
            id=3, version=2, size=40, cookie=1, seq=seq, tick=tick, kind=kind, code=code,
            minor=2 if kind in (7, 10) else 0, status=0xC0000120 if kind in (10, 14) else 0,
            bytes=128 if kind == 13 else 0,
        ))
    return events


def recorded_cancel():
    # Trial 9CEF6AF8. The only substitutions are the same three kinds of
    # normalization as forward(). These are not times from the host fake.
    app = dict(
        CallStartQpc=62_628_435, CallEndQpc=62_701_161, QpcFrequency=10_000_000,
        Hold=dict(
            Cookie=1, WatchBytes=4100, QueryBytes=24576, ResultBytes=0, WatchResultBytes=0,
            WatchIntent=62_682_561, WatchReturned=62_684_738,
            OfferIntent=62_684_750, OfferReturned=62_684_950,
            QueryCancelIntent=62_684_952, QueryCancelReturned=62_688_232,
            QueryReceived=62_688_246, CancelIntent=62_688_249,
            CancelReturned=62_688_413, WatchReceived=62_688_416,
            QueryStartError=997, WatchError=995, QueryError=995,
            QueryCancelResult=0, QueryCancelCalls=1, CancelResult=0, CancelCalls=1,
            ExtentCalls=1, WatchCalls=1, QueryCalls=1, CleanupCalls=0,
            EventsCreated=3, EventsClosed=3, Outstanding=0,
            CleanupCodes=[-1, -1, -1], TerminalCodes=[995, 995, 0],
            Bound=True, Pending=True, EmptyBefore=True, EmptyHeld=True, EmptyBetween=True,
            EmptyAfter=True, ConfirmedPair=True, BeforeUnloadOutstanding=0,
            Deferred=False, AfterUnloadFinished=False, Ok=True, Closed=True,
            FilesClosed=True, PortClosed=True, Retained=False, CleanupMismatch=False,
        ),
    )
    return app, _decisions([
        (1, 3200461), (2, 49129527), (3, 51102093), (3, 51186509), (3, 51253605),
        (7, 62684620), (8, 62684920), (9, 62684944), (14, 62687985), (10, 62688270),
        (3, 106765639), (3, 106844033), (3, 107313424), (3, 107405995),
        (3, 107459248), (5, 109364508), (6, 109364806),
    ])


def cancelled():
    # Synthetic schedule. Cancel the held query first. Only then cancel the watch.
    app, events = forward()
    q = app["Hold"]
    del q["SameVolume"]
    q.update(QueryCancelIntent=60_570_650, QueryCancelReturned=60_571_050,
             QueryCancelCalls=1, QueryCancelResult=0, QueryReceived=60_571_100,
             QueryError=995, TerminalCodes=[995, 995, 0], ResultBytes=0,
             CancelIntent=60_571_300, WatchResultBytes=0, EmptyBetween=True,
             ConfirmedPair=True, Deferred=False, BeforeUnloadOutstanding=0,
             AfterUnloadFinished=False)
    local = dict(events[7], kind=14, tick=60_571_000, status=0xC0000120)
    events[8:12] = [local, events[8]]
    return app, [dict(e, seq=i) for i, e in enumerate(events, 1)]


class HoldTest(unittest.TestCase):
    def test_forward_is_not_queued_cancel(self):
        app, events = forward()
        self.assertEqual(check_window(app, events, "forward"), 3490)
        self.assertRaises(ValueError, check_window, app, events, "cancel")
        app["Hold"]["QueryReceived"] = 60_574_800
        app["Hold"]["WatchReceived"] = 60_574_890
        self.assertEqual(check_window(app, events, "forward"), 3490)

    def test_recorded_local_cancel_and_distinct_terminal_receipts(self):
        app, events = recorded_cancel()
        self.assertIsNone(check_window(app, events, "cancel"))
        self.assertRaises(ValueError, check_window, app, events, "forward")
        self.assertEqual(events[8]["tick"] - events[7]["tick"], 3041)
        self.assertEqual(app["Hold"]["CancelIntent"] - app["Hold"]["QueryReceived"], 3)
        for offset in (-1, 0, 1):
            bad = deepcopy(app)
            bad["Hold"]["CancelIntent"] = bad["Hold"]["QueryReceived"] + offset
            self.assertRaises(ValueError, check_window, bad, events, "cancel")
        # Local/995 after worker removal is not a cancellation won in CBDQ.
        bad = deepcopy(events)
        bad.insert(8, dict(events[7], kind=11, tick=62_685_000))
        for i, row in enumerate(bad, 1):
            row["seq"] = i
        self.assertRaises(ValueError, check_window, app, bad, "cancel")

    def test_two_cancelled_packets_are_not_enough(self):
        app, events = cancelled()
        self.assertIsNone(check_window(app, events, "cancel"))
        self.assertRaises(ValueError, check_window, app, events, "forward")
        for kind in (11, 12, 13, 14, 15):
            with self.subTest(extra=kind):
                extra = dict(events[7], kind=kind, tick=60_570_840)
                mixed = events[:8] + [extra] + events[8:]
                mixed = [dict(e, seq=i) for i, e in enumerate(mixed, 1)]
                self.assertRaises(ValueError, check_window, app, mixed, "cancel")

    def test_incomplete_or_ambiguous_cancellation(self):
        app, events = cancelled()
        for key, value in (
            ("Deferred", True), ("BeforeUnloadOutstanding", 1),
            ("ConfirmedPair", False), ("AfterUnloadFinished", True),
            ("QueryCancelResult", 1168), ("CancelResult", 1168), ("WatchResultBytes", 1),
            ("QueryCancelCalls", 2), ("ResultBytes", 128), ("CleanupMismatch", True),
            ("EmptyBetween", False), ("CancelIntent", 60_571_100),
            ("QueryReceived", 60_571_001), ("QueryError", 0),
            ("EventsClosed", 2), ("TerminalCodes", [995, 0, 0]), ("Outstanding", 1),
        ):
            with self.subTest(key=key):
                bad = deepcopy(app)
                bad["Hold"][key] = value
                self.assertRaises(ValueError, check_window, bad, events, "cancel")
        for i, field, value in (
            (8, "status", 0xC00000B5), (8, "code", 0x90018), (8, "tick", 60_570_649),
            (9, "tick", 60_571_301), (9, "bytes", 1), (9, "kind", 15), (9, "minor", 4),
        ):
            with self.subTest(index=i, field=field):
                bad = deepcopy(events)
                bad[i][field] = value
                self.assertRaises(ValueError, check_window, app, bad, "cancel")

    def test_entire_provider_stream_is_required(self):
        for case, fixture in [("forward", forward), ("cancel", cancelled), ("cancel", recorded_cancel)]:
            app, events = fixture()
            for i, event in enumerate(events):
                with self.subTest(case=case, index=i):
                    for replacement in ([], [event, event], [dict(event, cookie=2)],
                                        [dict(event, version=1)], [dict(event, kind=True)]):
                        bad = events[:i] + replacement + events[i + 1:]
                        self.assertRaises(ValueError, check_window, app, bad, case)


if __name__ == "__main__":
    unittest.main()
