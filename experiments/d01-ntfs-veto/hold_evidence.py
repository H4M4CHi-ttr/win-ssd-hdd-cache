"""Audit decoded D01 hold v2 events and caller receipts. No driver access.

This check consumes one decoder-validated, loss-free stream for the bound
instance. The caller must independently verify image/target, ETL ownership,
clock identity, native boundaries, stable NTFS samples and recovery.
"""

QUERY = 0x90064
CANCELLED = 0xC0000120
FIELDS = {"id", "version", "size", "seq", "tick", "cookie", "kind", "minor", "code", "status", "bytes"}


def _require(value, reason):
    if not value:
        raise ValueError(reason)


def _between(start, event, end):
    # Timestamp comparisons across threads cannot resolve a one-tick tie.
    return start + 1 < event < end - 1


def _number(obj, name):
    value = obj.get(name)
    _require(type(value) is int and 0 <= value < 1 << 63, name)
    return value


def _equal(obj, fields, value):
    for name in fields.split():
        _require(_number(obj, name) == value, name)


def _numbers(actual, expected):
    return actual == expected and all(type(n) is int for n in actual)


def check_window(app, events, case):
    """Return QPC ticks from queued to forward, or None on verified local cancellation.

    Require a declared case. In particular, do not accept cancellation after
    worker removal as a cancellation that won ownership inside the queue.
    """
    _require(case in ("forward", "cancel"), "unknown case")
    cancel = case == "cancel"
    _require(isinstance(app, dict) and isinstance(app.get("Hold"), dict), "caller")
    q = app["Hold"]
    tag = _number(q, "Cookie")
    _require(0 < tag < 1 << 24 and _number(app, "QpcFrequency") > 0, "trial or clock")
    _equal(q, "WatchBytes", 4096 + 4 * (tag & 4095))
    _equal(q, "QueryBytes", 24576 + 4 * (tag >> 12))
    _equal(q, "ExtentCalls WatchCalls QueryCalls CancelCalls", 1)
    _equal(q, "EventsCreated EventsClosed", 3)
    _equal(q, "CancelResult CleanupCalls Outstanding", 0)
    _equal(q, "WatchError", 995)
    _equal(q, "QueryStartError", 997)
    _equal(q, "QueryError", 995 if cancel else 0)
    _require(_numbers(q.get("CleanupCodes"), [-1, -1, -1]), "cleanup")
    _require(_numbers(q.get("TerminalCodes"), [995, q["QueryError"], 0]), "terminal packets")
    flags = "Bound Pending EmptyBefore EmptyHeld EmptyAfter Ok Closed FilesClosed PortClosed"
    _require(all(q.get(k) is True for k in flags.split()) and q.get("Retained") is False
             and q.get("CleanupMismatch") is False, "ownership")
    result = _number(q, "ResultBytes")
    start, end = _number(app, "CallStartQpc"), _number(app, "CallEndQpc")
    wi, wr, oi, ore, ci, cr, wc, qc = [
        _number(q, k) for k in ("WatchIntent", "WatchReturned", "OfferIntent", "OfferReturned",
                                "CancelIntent", "CancelReturned", "WatchReceived", "QueryReceived")
    ]
    _require(0 < start <= wi < wr <= oi < ore <= ci < cr <= wc <= end, "caller order")
    if cancel:
        _equal(q, "QueryCancelCalls", 1)
        _equal(q, "QueryCancelResult ResultBytes WatchResultBytes BeforeUnloadOutstanding", 0)
        _require(q.get("ConfirmedPair") is True and q.get("Deferred") is False and
                 q.get("AfterUnloadFinished") is False, "recovery is not a measured completion")
        before, after = _number(q, "QueryCancelIntent"), _number(q, "QueryCancelReturned")
        _require(ore <= before < after <= qc and qc + 1 < ci and q.get("EmptyBetween") is True,
                 "cancel query first")
    else:
        _require(cr <= qc <= end and q.get("SameVolume") is True and
                 96 <= result <= q["QueryBytes"] and "QueryCancelCalls" not in q, "query result")

    _require(isinstance(events, list) and 1 <= len(events) <= 1025, "event bound")
    for e in events:
        _require(isinstance(e, dict) and set(e) == FIELDS and
                 all(type(v) is int and 0 <= v < 1 << 63 for v in e.values()), "event shape")
        _require((e["id"], e["version"], e["size"], e["cookie"]) == (3, 2, 40, tag)
                 and e["tick"] > 0 and e["minor"] <= 255, "event identity")
    rows = sorted(events, key=lambda e: e["seq"])
    _require([e["seq"] for e in rows] == list(range(1, len(rows) + 1)), "loss or repeat")
    expected = [7, 8, 9, 14, 10] if cancel else [7, 8, 9, 10, 11, 12, 13]
    distinct = [e for e in rows if e["kind"] != 3]
    _require([e["kind"] for e in distinct] == [1, 2, *expected, 5, 6], "ownership path")
    _require(rows[:2] == distinct[:2] and rows[-2:] == distinct[-2:], "lifetime")
    _require(rows[0]["tick"] < rows[1]["tick"] < start < end < rows[-2]["tick"]
             <= rows[-1]["tick"], "instance clock")
    samples = []
    for e in rows:
        k = e["kind"]
        if k == 3:
            _require(not e["status"] and not e["bytes"] and e["code"] not in (0x90018, 0x90020)
                     and rows[1]["tick"] <= e["tick"] < rows[-2]["tick"], "unexpected pass")
            if e["code"] == QUERY:
                _require(e["tick"] + 1 < start or end + 1 < e["tick"], "extra query")
                samples.append(e["tick"])
            continue
        watch = k in (7, 10)
        code = q["WatchBytes"] if watch else QUERY if k >= 7 else 2 if k == 5 else 0
        _require(e["code"] == code and e["minor"] == (2 if watch else 0), "control")
        _require(e["status"] == (CANCELLED if k in (10, 14) else 0), "status")
        if k == 12:
            _require(e["bytes"] < 10_000_000, "late decision")
        else:
            _require(e["bytes"] == (result if k == 13 else 0), "information")
    _require(any(t < start for t in samples) and any(t > end for t in samples), "sample pair")

    times = {e["kind"]: e["tick"] for e in distinct}
    _require(_between(wi, times[7], wr) and _between(oi, times[8], ore)
             and _between(oi, times[9], ore) and times[8] <= times[9], "entry")
    _require(_between(ci, times[10], wc), "notification post")
    if cancel:
        _require(_between(before, times[14], qc) and times[9] + 1 < times[14]
                 and times[14] + 1 < times[10], "local completion")
        return None
    _require(times[9] + 1 < times[10] and times[10] + 1 < times[11] <= times[12] <= times[13]
             and _between(times[10], times[13], qc), "forward order")
    return times[12] - times[9]
