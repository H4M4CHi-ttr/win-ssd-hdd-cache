"""Windows-only D01 check. Run with the x64 SDK compiler in PATH on local NTFS."""
from pathlib import Path
import os
import subprocess
import sys
import tempfile


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def audit(log, mode):
    # Check the externally visible order separately from the host gate.
    rows = []
    for line in log.splitlines():
        tick, name, key, status, count = line.split()
        rows.append((int(tick), name, int(key), int(status), int(count)))
    require(rows and all(0 < a[0] <= b[0] for a, b in zip(rows, rows[1:])), "clock")
    require(rows[0][1:4] == ("clock", 0, 0) and rows[0][4] > 0, "frequency")
    i = 1

    def take(name, key=0, codes=(0,), count=0):
        nonlocal i
        require(i < len(rows), "missing " + name)
        _, event, k, err, n = rows[i]
        require((event, k) == (name, key) and err in codes, f"record {i}: {name}/{key}")
        require(n == count if count is not None else n > 0, "length " + name)
        i += 1

    if mode == "two":
        sizes = {1: 4096, 3: 1 << 20}
        for key, size in sizes.items():
            take("read", key, (0, 997), size)
        take("stop")
        require(i < len(rows) and rows[i][2] in sizes, "first child")
        first = rows[i][2]
        last = 4 - first
        take("terminal", first, count=sizes[first])
        observed = i < len(rows) and rows[i][3] == 996
        take("probe", last, (996,) if observed else (0,))
        if observed:
            require(rows[1 if last == 1 else 2][3] == 997, "inline child")
        take("private", first, count=sizes[first])
        take("terminal", last, count=sizes[last])
        take("private", last, count=sizes[last])
        if observed:
            take("write", count=4096)
            take("fallback", count=4096)
        take("empty", 0, (258,))
        take("closed")
        require(i == len(rows), "extra operation")
        return observed
    if mode in ("inflight", "revoke-first"):
        take("read", 1, (0, 997), 1 << 20)
        take("stop")
        if mode == "revoke-first":
            take("revoke", 1)
        observed = rows[i][3] == 996 if i < len(rows) else False
        take("probe", 1, (996,) if observed else (0,))
        if observed:
            require(rows[1][3] == 997, "inline read claimed pending")
        take("terminal", 1, count=1 << 20)
        take("discard", 1, count=1 << 20)
        if observed:
            take("write", count=4096)
            take("fallback", count=4096)
        take("empty", 0, (258,))
        take("closed")
        require(i == len(rows), "unconsumed records")
        return observed
    if mode in ("drop-first", "drain-first", "committed"):
        take("waiting", 3, (997,))
        take("read", 1, (0, 997), 4096)
        take("signaled", 1)
        if mode == "committed":
            take("terminal", 1, count=4096)
            take("commit", 1, count=4096)
        take("stop")
        if mode != "committed":
            take("terminal", 1, count=4096)
        if mode == "drop-first":
            take("discard", 1, count=4096)
        take("cancel", 3)
        take("terminal", 3, (995,))
        if mode == "drain-first":
            take("discard", 1, count=4096)
        take("write", count=4096)
        take("readback", count=4096)
        take("snapshot" if mode == "committed" else "fallback", count=4096)
        take("empty", 0, (258,))
        take("closed")
        require(i == len(rows), "unexpected extra operation")
        return
    take("held")
    take("watch", 1)
    take("watch", 2)
    take("waiting", 3, (997,))  # ERROR_IO_PENDING
    take("empty", 0, (258,))    # WAIT_TIMEOUT without a packet
    if mode == "cancel":
        take("cancel", 3)
        take("terminal", 3, (995,))
    for key in ((2, 1) if mode == "reverse" else (1, 2)):
        if key == 1:
            take("cancel", 1)
            take("terminal", 1, (995,))  # ERROR_OPERATION_ABORTED with the right pointer
        else:
            take("signaled", 2)
            take("late_cancel", 2, (0, 1168))  # ERROR_NOT_FOUND is not completion
            take("terminal", 2, (0,), None)
        take("empty", 0, (258,))
    take("unlocked")
    if mode != "cancel":
        take("terminal", 3)
        take("query")
    take("verify", 0, (0,) if mode == "cancel" else (33,))
    take("empty", 0, (258,))
    take("closed")
    require(i == len(rows), "unconsumed records")


def run(source, modes):
    require(sys.platform == "win32", "requires Win32 on NTFS")
    with tempfile.TemporaryDirectory(prefix="d01-pending-") as tmp:
        work = Path(tmp)
        exe = work / "pending.exe"
        subprocess.run(["cl.exe", "/nologo", "/TC", "/std:c17", "/O2", "/W4", "/WX",
                        "/D_WIN32_WINNT=0x0A00", "/Fe:pending.exe", str(source)],
                       cwd=work, check=True, timeout=60)
        for mode in modes:
            case = work / mode
            case.mkdir()
            p = subprocess.run([str(exe), mode], cwd=case, timeout=20, capture_output=True)
            log = p.stdout.decode("ascii").replace("\r\n", "\n")
            print(mode, flush=True)
            print(log, end="", flush=True)
            if p.stderr:
                sys.stderr.buffer.write(p.stderr)
            require(p.returncode == 0 and not p.stderr, f"{mode}: exit {p.returncode}")
            observed = audit(log, mode)
            require(not any(case.iterdir()), "temporary objects remain")
            if observed is False:
                print("READ complete at probe, no overwrite")
                raise SystemExit(3)
            print(mode, "ok")


if __name__ == "__main__":
    require(sys.argv[1:] in ([], ["--inflight"], ["--revoke-first"], ["--two"]), "unknown mode")
    cases = ("drop-first", "drain-first", "committed", "forward", "reverse", "cancel")
    run(Path(__file__).resolve().with_name("pending.c"), (sys.argv[1][2:],) if sys.argv[1:] else cases)
