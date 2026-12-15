"""Check the built Windows example from a separate process using generated files."""
import ctypes
from ctypes import wintypes
import hashlib
import json
import os
from pathlib import Path
import queue
import subprocess
import sys
import tempfile
import threading

ORIGIN = bytes((i * 31 + i // 512 * 19) % 251 for i in range(131 * 512))
SCRATCH = "buffered-reader.tmp"


class Peer:
    def __init__(self, exe, directory, *args):
        self.child = subprocess.Popen(
            [str(exe), *args], cwd=directory, stdin=subprocess.PIPE,
            stdout=subprocess.PIPE, stderr=subprocess.PIPE,
        )
        self.messages = queue.Queue()
        self.thread = threading.Thread(target=self._receive, daemon=True)
        self.thread.start()

    def _receive(self):
        for line in self.child.stdout:
            self.messages.put(line)
        self.messages.put(None)

    def __enter__(self):
        return self

    def __exit__(self, *_):
        if self.child.poll() is None:
            self.child.kill()
        self.child.wait(timeout=8)
        self.thread.join(timeout=3)
        for stream in (self.child.stdin, self.child.stdout, self.child.stderr):
            stream.close()

    def send(self, data):
        self.child.stdin.write(data)
        self.child.stdin.flush()

    def frame(self):
        line = self.messages.get(timeout=8)
        assert line is not None and line.endswith(b"\n"), "missing complete response"
        return json.loads(line)

    def finish(self, exit_code):
        assert self.child.wait(timeout=10) == exit_code, "unexpected exit status"
        assert self.messages.get(timeout=3) is None, "unexpected trailing response"


def write_access(path):
    """Request write access but do not truncate, write or delete by path."""
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel.CreateFileW.argtypes = [
        wintypes.LPCWSTR, wintypes.DWORD, wintypes.DWORD, ctypes.c_void_p,
        wintypes.DWORD, wintypes.DWORD, wintypes.HANDLE,
    ]
    kernel.CreateFileW.restype = wintypes.HANDLE
    kernel.CloseHandle.argtypes = [wintypes.HANDLE]
    handle = kernel.CreateFileW(str(path), 0x40000000, 7, None, 3, 0, None)
    if handle == ctypes.c_void_p(-1).value:
        return ctypes.get_last_error()
    assert kernel.CloseHandle(handle)
    return 0


def once(exe, directory, args, request):
    return subprocess.run([str(exe), *args], input=request, cwd=directory, capture_output=True, timeout=12)


def free_scratch(path):
    """An exclusive create proves that the name is available again."""
    with path.open("xb") as stream:
        stream.write(b"new owner")
    path.unlink()


def check_reparse(exe, directory):
    target = directory / "other.img"
    target.write_bytes(ORIGIN)
    for name in (SCRATCH, "origin.img"):
        link = directory / name
        if name == "origin.img":
            link.unlink()
        try:
            os.symlink(target, link)
        except OSError as exc:
            if exc.winerror != 1314:  # Symlink creation privilege missing.
                raise
            return "not exercised: symlink creation unavailable (1314)"
        try:
            response = once(exe, directory, ["--serve"], b"READ 0 1\n")
            assert response.returncode != 0 and not response.stdout
            assert link.is_symlink() and target.read_bytes() == ORIGIN
        finally:
            link.unlink()
    return "final origin and scratch symlinks rejected"



def check_separate_cache(exe, directory):
    # The two roots live on the same test volume. A sentinel catches fallback to cwd.
    cache = directory / "作業 cache"
    cache.mkdir()
    decoy = cache / "origin.img"
    decoy.write_bytes(b"unused origin")
    source_scratch = directory / SCRATCH
    chosen_scratch = cache / SCRATCH
    source_scratch.write_bytes(b"keep at source")
    args = ["--serve", "--cache-dir", str(cache)]
    with Peer(exe, directory, *args) as peer:
        assert peer.frame() == {"event": "ready", "sectors": 131, "cache_bytes": 8192, "mapping": "direct"}
        assert write_access(chosen_scratch) == 32
        for expected in ((2, 0), (2, 2)):
            peer.send(b"READ 7 2\n")
            frame = peer.frame()
            assert (frame["event"], frame["lba"], frame["count"]) == ("data", 7, 2)
            assert bytes.fromhex(frame["hex"]) == ORIGIN[3584:4608]
            assert (frame["origin_reads"], frame["cache_read_attempts"]) == expected
        other = once(exe, directory, args, b"")
        assert other.returncode != 0 and not other.stdout
        with tempfile.TemporaryDirectory(dir=directory) as second:
            with Peer(exe, directory, "--serve", "16384", "two-way", "--cache-dir", second) as independent:
                assert independent.frame() == {"event": "ready", "sectors": 131, "cache_bytes": 16384, "mapping": "two-way"}
                assert write_access(Path(second) / SCRATCH) == 32
                peer.send(b"QUIT\n")
                assert peer.frame() == {"event": "closed"}
                peer.finish(0)
                free_scratch(chosen_scratch)
                assert write_access(directory / "origin.img") == 32
                independent.child.stdin.close()
                assert independent.frame() == {"event": "closed"}
                independent.finish(0)
            free_scratch(Path(second) / SCRATCH)
    assert write_access(directory / "origin.img") == 0
    assert source_scratch.read_bytes() == b"keep at source" and decoy.read_bytes() == b"unused origin"
    source_scratch.unlink()  # A fallback to the now free name would succeed.
    for target in (cache / "absent", decoy):
        child = once(exe, directory, ["--serve", "--cache-dir", str(target)], b"QUIT\n")
        assert child.returncode != 0 and not child.stdout and not source_scratch.exists()
    assert not (cache / "absent").exists()
    for suffix in (".", " "):
        response = once(exe, directory, ["--serve", "--cache-dir", str(cache) + suffix], b"QUIT\n")
        assert response.returncode == 2 and not response.stdout
        assert not chosen_scratch.exists() and not source_scratch.exists()
    os.link(directory / "origin.img", chosen_scratch)
    child = once(exe, directory, args, b"QUIT\n")
    assert child.returncode != 0 and not child.stdout and not source_scratch.exists()
    assert chosen_scratch.samefile(directory / "origin.img") and chosen_scratch.read_bytes() == ORIGIN
    chosen_scratch.unlink()
    # At maximum valid arity an extra argument must still reach the parser.
    child = once(exe, directory, ["--serve", "8192", "direct", "--cache-dir", str(cache), "extra"], b"")
    assert child.returncode == 2 and not child.stdout
    child = once(exe, directory, args, b"BAD\n")
    assert child.returncode == 2 and [json.loads(r)["event"] for r in child.stdout.splitlines()] == ["ready"]
    free_scratch(chosen_scratch)
    link = directory / "linked cache"
    try:
        os.symlink(cache, link, target_is_directory=True)
    except OSError as exc:
        if exc.winerror != 1314:
            raise
        directory_link = "not exercised (1314)"
    else:
        try:
            for value in (str(link), str(link) + os.sep + "."):
                response = once(exe, directory, ["--serve", "--cache-dir", value], b"")
                assert response.returncode == 2 and not response.stdout
            directory_link = "rejected"
        finally:
            link.rmdir()
    return {"directory_symlink": directory_link, "bytes_per_read": 1024, "origin_then_cache": [[2, 0], [2, 2]],
            "shared_destination_rejected": True, "independent_destinations_active": 2,
            "source_sentinel_preserved": True, "failed_destination_no_fallback": True}



def check_cache_off(exe, directory):
    """Release the scratch file but retain the protected origin in the same process."""
    origin = directory / "origin.img"
    report = {}
    for mapping in ("direct", "two-way"):
        with tempfile.TemporaryDirectory(dir=directory) as folder:
            scratch = Path(folder) / SCRATCH
            args = ["--serve", "8192", mapping, "--cache-dir", folder]
            with Peer(exe, directory, *args) as peer:
                assert peer.frame()["event"] == "ready"
                for counts in [(1, 0), (1, 2)]:
                    peer.send(b"READ 0 16\n")
                    row = peer.frame()
                    assert bytes.fromhex(row["hex"]) == ORIGIN[:8192]
                    assert (row["origin_reads"], row["cache_read_attempts"]) == counts
                assert write_access(scratch) == 32
                peer.send(b"CACHE-OFF\r\n")
                assert peer.frame() == {"event": "cache_off"}
                # Another owner can immediately create this name. This reader
                # must never reopen it or remove it at shutdown.
                with scratch.open("xb") as other:
                    other.write(b"other owner")
                assert write_access(origin) == 32
                peer.send(b"READ 0 16\nCACHE-OFF\nREAD-ONCE 130 1\nREAD 0 16\nQUIT\n")
                for reads, expected in [(2, ORIGIN[:8192]), (3, ORIGIN[-512:]), (4, ORIGIN[:8192])]:
                    row = peer.frame()
                    assert bytes.fromhex(row["hex"]) == expected
                    assert (row["origin_reads"], row["cache_read_attempts"]) == (reads, 2)
                    if reads == 2:
                        assert peer.frame() == {"event": "cache_off"}
                assert peer.frame() == {"event": "closed"}
                peer.finish(0)
            assert write_access(origin) == 0 and origin.read_bytes() == ORIGIN
            assert scratch.read_bytes() == b"other owner"
            scratch.unlink()
            # A new session must go cold, then warm its own two lines.
            fresh = once(exe, directory, args, b"READ 0 16\nREAD 0 16\nQUIT\n")
            rows = [json.loads(line) for line in fresh.stdout.splitlines()]
            assert fresh.returncode == 0 and [r["event"] for r in rows] == ["ready", "data", "data", "closed"]
            assert [(r["origin_reads"], r["cache_read_attempts"]) for r in rows[1:3]] == [(1, 0), (1, 2)]
            assert all(bytes.fromhex(r["hex"]) == ORIGIN[:8192] for r in rows[1:3])
            free_scratch(scratch)
            report[mapping] = {"released": True, "origin_write_held": True, "resumed_cold": True,
                               "off_reads": 3, "off_cache_attempts": 0, "new_owner_intact": True}
    return report


def check_cold_range(exe, directory):
    """Use one full 64 KiB request, then read all 16 independently cached lines."""
    result = {}
    for mapping in ("direct", "two-way"):
        request = b"READ 0 128\nREAD 0 128\nQUIT\n"
        child = once(exe, directory, ["--serve", "65536", mapping], request)
        rows = [json.loads(line) for line in child.stdout.splitlines()]
        assert child.returncode == 0 and [r["event"] for r in rows] == ["ready", "data", "data", "closed"]
        for row in rows[1:3]:
            assert (row["lba"], row["count"]) == (0, 128)
            assert bytes.fromhex(row["hex"]) == ORIGIN[:65536]
        totals = [(r["origin_reads"], r["cache_read_attempts"]) for r in rows[1:3]]
        assert totals == [(1, 0), (1, 16)], (mapping, totals)
        result[mapping] = {"origin_reads": totals[0][0], "warm_cache_attempts": totals[1][1], "bytes": 65536}
        free_scratch(directory / SCRATCH)
    return result


def check_mixed_read(exe, directory):
    """A leading miss must not evict later hits in this same request."""
    result = {}
    for mapping in ("direct", "two-way"):
        trace = [(16, 1), (8, 1), (7, 10)]
        request = "".join(f"READ {lba} {count}\n" for lba, count in trace) + "QUIT\n"
        child = once(exe, directory, ["--serve", "8192", mapping], request.encode("ascii"))
        rows = [json.loads(line) for line in child.stdout.splitlines()]
        assert child.returncode == 0 and [r["event"] for r in rows] == ["ready", "data", "data", "data", "closed"]
        for (lba, count), frame in zip(trace, rows[1:-1], strict=True):
            assert (frame["lba"], frame["count"]) == (lba, count)
            assert bytes.fromhex(frame["hex"]) == ORIGIN[lba * 512:(lba + count) * 512]
        before, after = rows[-3:-1]
        reads = [after[key] - before[key] for key in ("origin_reads", "cache_read_attempts")]
        assert reads == [1, 2], (mapping, reads)
        result[mapping] = {"origin_reads": reads[0], "cache_read_attempts": reads[1], "bytes": 5120}
        free_scratch(directory / SCRATCH)
    return result


def check_read_once(exe, directory):
    result = {}
    for mapping in ("direct", "two-way"):
        for command, expected in (
            ("READ", [(1, 0), (2, 0), (6, 0), (7, 0), (8, 0)]),
            ("READ-ONCE", [(1, 0), (2, 0), (3, 0), (3, 1), (3, 2)]),
        ):
            trace = [("READ", 0, 1), ("READ", 8, 1), (command, 16, 32), ("READ", 0, 1), ("READ", 8, 1)]
            request = "".join(f"{op} {lba} {count}\n" for op, lba, count in trace) + "QUIT\n"
            child = once(exe, directory, ["--serve", "8192", mapping], request.encode("ascii"))
            rows = [json.loads(line) for line in child.stdout.splitlines()]
            assert child.returncode == 0 and [r["event"] for r in rows] == ["ready", *["data"] * 5, "closed"]
            observed = []
            for row, (_, lba, count) in zip(rows[1:-1], trace, strict=True):
                assert (row["lba"], row["count"]) == (lba, count)
                assert bytes.fromhex(row["hex"]) == ORIGIN[lba * 512:(lba + count) * 512]
                observed.append((row["origin_reads"], row["cache_read_attempts"]))
            assert observed == expected
            result[f"{mapping}/{command}"] = observed
    max_read = once(exe, directory, ["--serve"], b"READ-ONCE 3 128\nQUIT\n")
    rows = [json.loads(line) for line in max_read.stdout.splitlines()]
    assert max_read.returncode == 0 and [r["event"] for r in rows] == ["ready", "data", "closed"]
    assert bytes.fromhex(rows[1]["hex"]) == ORIGIN[1536:] and rows[1]["origin_reads"] == 1
    for request in (b"READ-ONCE 0 129\n", b"READ-ONCE 130 2\n", b"READ-ONCE 0 0\n", b"READ-ONCE 0 1"):
        child = once(exe, directory, ["--serve"], request)
        assert child.returncode == 2 and [json.loads(r)["event"] for r in child.stdout.splitlines()] == ["ready"]
        free_scratch(directory / SCRATCH)
    return result


def check_background_fill(exe, directory):
    """Read real data frames from both layouts. WAIT-FILL makes cache use reproducible."""
    origin = directory / "origin.img"
    results = {}
    with tempfile.TemporaryDirectory(prefix="cache fill ", dir=directory) as work:
        scratch = Path(work) / SCRATCH
        for mapping in ("direct", "two-way"):
            args = ["--serve", "69632", mapping, "--background-fill", "--cache-dir", work]
            with Peer(exe, directory, *args) as peer:
                assert peer.frame() == {"event": "ready", "sectors": 131, "cache_bytes": 69632,
                                        "mapping": mapping, "background_fill": True}
                assert write_access(origin) == 32 and write_access(scratch) == 32
                observed = []

                def request(cmd, first, count, reads, probes, pending):
                    peer.send(f"{cmd} {first} {count}\n".encode("ascii"))
                    data = peer.frame()
                    assert (data["event"], data["lba"], data["count"]) == ("data", first, count)
                    assert bytes.fromhex(data["hex"]) == ORIGIN[first * 512:(first + count) * 512]
                    assert data["fill_pending"] is pending and "cache_off_reason" not in data
                    assert (data["origin_reads"], data["cache_read_attempts"]) == (reads, probes)
                    observed.append([reads, probes, pending])

                request("READ", 3, 128, 17, 0, True)
                peer.send(b"WAIT-FILL\nWAIT-FILL\n")
                assert peer.frame() == peer.frame() == {"event": "fill_idle"}
                request("READ", 3, 128, 17, 17, False)
                request("READ-ONCE", 1, 12, 18, 17, False)
                request("READ", 130, 1, 18, 18, False)
                peer.send(b"CACHE-OFF\n")
                assert peer.frame() == {"event": "cache_off"}
                assert write_access(origin) == 32
                free_scratch(scratch)
                request("READ", 3, 128, 19, 18, False)
                peer.send(b"WAIT-FILL\nQUIT\n")
                assert peer.frame() == {"event": "fill_idle"}
                assert peer.frame() == {"event": "closed"}
                peer.finish(0)
                assert not peer.child.stderr.read()
            assert write_access(origin) == 0 and origin.read_bytes() == ORIGIN
            assert not scratch.exists() and not (directory / SCRATCH).exists()
            # The new process must re-read every byte from the origin on its first miss.
            for tail in (b"QUIT\n", b"", b"WAIT-FILL 0\n", b"WRITE 0 1\n", b"READ 130 2\n"):
                result = once(exe, directory, args, b"READ 0 128\n" + tail)
                rows = [json.loads(line) for line in result.stdout.splitlines()]
                ok = tail in (b"QUIT\n", b"")
                assert result.returncode == (0 if ok else 2)
                assert [r["event"] for r in rows] == (["ready", "data", "closed"] if ok else ["ready", "data"])
                assert bytes.fromhex(rows[1]["hex"]) == ORIGIN[:65536]
                assert rows[1]["fill_pending"] and (rows[1]["origin_reads"], rows[1]["cache_read_attempts"]) == (1, 0)
                assert b"panicked" not in result.stderr
                free_scratch(scratch)
            # This form ends at the directory. A trailing argument must be rejected.
            reject = once(exe, directory, args + ["trailing"], b"QUIT\n")
            assert reject.returncode == 2 and not reject.stdout and not scratch.exists()
            results[mapping] = {"trace": observed, "restart_samples": 5, "compared_bytes": (128*3+12+1+128*5)*512}
    return results


def check_coalesced(exe, directory):
    """Count contiguous origin runs without relying on fill timing."""
    report = {}
    with tempfile.TemporaryDirectory(prefix="grouped misses ", dir=directory) as work:
        scratch = Path(work) / SCRATCH
        for mapping in ("direct", "two-way"):
            for background in (False, True):
                args = ["--serve", "65536", mapping]
                if background:
                    args.append("--background-fill")
                args.extend(["--coalesce-misses", "--cache-dir", work])
                with Peer(exe, directory, *args) as peer:
                    ready = peer.frame()
                    assert ready["coalesce_misses"] is True and ready["mapping"] == mapping
                    assert ready.get("background_fill", False) is background
                    assert write_access(directory / "origin.img") == 32 and write_access(scratch) == 32

                    def read(lba, count, once=False):
                        op = "READ-ONCE" if once else "READ"
                        peer.send(f"{op} {lba} {count}\n".encode("ascii"))
                        row = peer.frame()
                        assert (row["event"], row["lba"], row["count"]) == ("data", lba, count)
                        assert bytes.fromhex(row["hex"]) == ORIGIN[lba * 512:(lba + count) * 512]
                        if background:
                            peer.send(b"WAIT-FILL\n")
                            assert peer.frame() == {"event": "fill_idle"}
                        return row["origin_reads"], row["cache_read_attempts"]

                    for index, lba in enumerate((0, 40, 80, 120), 1):
                        assert read(lba, 1) == (index, 0)
                    assert read(0, 128) == (7, 4)
                    assert read(0, 128) == (7, 20)
                    assert read(2, 127, once=True) == (8, 20)
                    peer.send(b"CACHE-OFF\n")
                    assert peer.frame() == {"event": "cache_off"}
                    free_scratch(scratch)
                    assert read(3, 128) == (9, 20)
                    peer.send(b"QUIT\n")
                    assert peer.frame() == {"event": "closed"}
                    peer.finish(0)
                assert not scratch.exists()
                assert not (directory / SCRATCH).exists()
                assert (directory / "origin.img").read_bytes() == ORIGIN
                for bad in (args + ["extra"], args[:-2] + ["--coalesce-misses"]):
                    reject = once(exe, directory, bad, b"QUIT\n")
                    assert reject.returncode == 2 and not reject.stdout and not scratch.exists()
                report[f"{mapping}-{background}"] = {"mixed_origin_reads": 3, "mixed_hits": 4, "warm_hits": 16}
    return report


def check_grouped_hits(exe, directory):
    """Exercise the complete counter contract at the process boundary."""
    results = {}
    for mapping in ("direct", "two-way"):
        for background in (False, True):
            args = ["--serve", "65536", mapping]
            if background:
                args.append("--background-fill")
            args.extend(["--coalesce-reads", "--allow-cold-restart", "--cache-dir", str(directory)])
            with Peer(exe, directory, *args) as peer:
                ready = peer.frame()
                assert ready["coalesce_hits"] is True and ready["coalesce_misses"] is True
                assert ready["allow_cold_restart"] is True and ready["mapping"] == mapping

                def read(first, count, want, command="READ"):
                    peer.send(f"{command} {first} {count}\n".encode("ascii"))
                    row = peer.frame()
                    assert (row["event"], row["lba"], row["count"]) == ("data", first, count)
                    assert bytes.fromhex(row["hex"]) == ORIGIN[512 * first:512 * (first + count)]
                    assert (row["origin_reads"], row["cache_read_attempts"], row["cache_hit_lines"]) == want
                    if background:
                        peer.send(b"WAIT-FILL\n")
                        assert peer.frame() == {"event": "fill_idle"}

                read(0, 128, (1, 0, 0))
                read(0, 128, (1, 1, 16))
                read(1, 126, (1, 2, 32))
                read(128, 3, (2, 2, 32), "READ-ONCE")
                read(0, 128, (2, 3, 48))
                peer.send(b"CACHE-OFF\n")
                assert peer.frame() == {"event": "cache_off"}
                read(0, 128, (3, 3, 48))
                peer.send(b"CACHE-ON\n")
                assert peer.frame() == {"event": "cache_on", "cold": True}
                read(0, 128, (4, 3, 48))
                read(0, 128, (4, 4, 64))
                peer.send(b"QUIT\n")
                assert peer.frame() == {"event": "closed"}
                peer.finish(0)
            assert not (directory / SCRATCH).exists()
            assert (directory / "origin.img").read_bytes() == ORIGIN
            results[f"{mapping}-{background}"] = {"cache_file_reads": 4, "verified_hit_lines": 64}
    return results


def check_poll_stop(exe, directory):
    """A worker may finish before the command arrives. Only cache_off confirms release."""
    verdicts = {}
    scratch = directory / "buffered-reader.tmp"
    for layout in ("direct", "two-way"):
        with Peer(exe, directory, "--serve", "65536", layout, "--background-fill",
                  "--coalesce-reads", "--allow-cold-restart") as peer:
            assert peer.frame()["background_fill"] is True
            peer.send(b"READ 0 128\nTRY-CACHE-OFF\n")
            row = peer.frame()
            assert row["fill_pending"] and bytes.fromhex(row["hex"]) == ORIGIN[:65536]
            first = peer.frame()
            assert first in ({"event": "cache_draining"}, {"event": "cache_off"})
            peer.send(b"WAIT-FILL\nTRY-CACHE-OFF\nREAD 0 1\n")
            assert peer.frame() == {"event": "fill_idle"}
            assert peer.frame() == {"event": "cache_off"}
            row = peer.frame()
            assert not row["fill_pending"] and row["origin_reads"] == 2
            assert row["cache_read_attempts"] == 0 and bytes.fromhex(row["hex"]) == ORIGIN[:512]
            assert write_access(directory / "origin.img") == 32
            free_scratch(scratch)
            peer.send(b"CACHE-ON\nREAD 0 128\nWAIT-FILL\nREAD 0 128\nQUIT\n")
            assert peer.frame() == {"event": "cache_on", "cold": True}
            cold = peer.frame()
            assert peer.frame() == {"event": "fill_idle"}
            hit = peer.frame()
            assert bytes.fromhex(cold["hex"]) == bytes.fromhex(hit["hex"]) == ORIGIN[:65536]
            assert (cold["origin_reads"], cold["cache_hit_lines"]) == (3, 0)
            assert (hit["origin_reads"], hit["cache_hit_lines"]) == (3, 16)
            assert peer.frame() == {"event": "closed"}
            peer.finish(0)
            verdicts[layout] = {"initial": first["event"], "released": True, "cold_then_hits": 16}
    return verdicts


def check_cold_restart(exe, directory):
    """Keep the origin protected across failed and successful explicit restarts."""
    origin = directory / "origin.img"
    results = {}
    with tempfile.TemporaryDirectory(prefix="cold restart ", dir=directory) as temp:
        root = Path(temp)
        cache = root / "scratch"
        cache.mkdir()
        scratch = cache / SCRATCH
        saved = root / "original location"
        alias = root / "alias"
        os.link(origin, alias)
        for mapping in ("direct", "two-way"):
            for background in (False, True):
                args = ["--serve", "8192", mapping]
                if background:
                    args.append("--background-fill")
                args.extend(["--coalesce-misses", "--allow-cold-restart", "--cache-dir", str(cache)])
                reject = once(exe, directory, args + ["extra"], b"QUIT\n")
                assert reject.returncode == 2 and not reject.stdout and not scratch.exists()
                with Peer(exe, directory, *args) as peer:
                    ready = peer.frame()
                    assert ready["allow_cold_restart"] is True and ready["mapping"] == mapping
                    assert ready["cache_bytes"] == 8192 and ready["coalesce_misses"] is True
                    assert ready.get("background_fill", False) is background

                    def control(command, event, **fields):
                        peer.send((command + "\n").encode("ascii"))
                        assert peer.frame() == {"event": event, **fields}
                        assert write_access(origin) == write_access(alias) == 32

                    def read(start, count, expected):
                        peer.send(f"READ {start} {count}\n".encode("ascii"))
                        frame = peer.frame()
                        assert (frame["event"], frame["lba"], frame["count"]) == ("data", start, count)
                        assert bytes.fromhex(frame["hex"]) == ORIGIN[512 * start:512 * (start + count)]
                        assert (frame["origin_reads"], frame["cache_read_attempts"]) == expected
                        if background:
                            control("WAIT-FILL", "fill_idle")

                    read(0, 16, (1, 0))
                    control("CACHE-ON", "cache_on_rejected", reason="not_stopped")
                    read(0, 16, (1, 2))
                    control("CACHE-OFF", "cache_off")
                    assert not scratch.exists()
                    with scratch.open("xb") as f:
                        f.write(b"other owner's data")
                    control("CACHE-ON", "cache_on_rejected", reason="unavailable")
                    read(0, 16, (2, 2))
                    assert scratch.read_bytes() == b"other owner's data"
                    scratch.unlink()
                    alias.rename(scratch)
                    try:
                        peer.send(b"CACHE-ON\n")
                        assert peer.frame() == {"event": "cache_on_rejected", "reason": "unavailable"}
                        assert write_access(origin) == 32 and scratch.samefile(origin)
                        assert scratch.read_bytes() == ORIGIN
                    finally:
                        scratch.rename(alias)
                    # A different ordinary directory can occupy the same absolute path.
                    cache.rename(saved)
                    cache.mkdir()
                    control("CACHE-ON", "cache_on_rejected", reason="unavailable")
                    assert not scratch.exists() and not (saved / SCRATCH).exists()
                    cache.rmdir()
                    saved.rename(cache)
                    read(0, 16, (3, 2))
                    assert not scratch.exists()  # There is no automatic retry.
                    control("CACHE-ON", "cache_on", cold=True)
                    assert write_access(scratch) == 32
                    read(1, 14, (4, 2))  # Two partial lines still form one grouped miss.
                    read(0, 16, (4, 4))
                    control("CACHE-OFF", "cache_off")
                    control("CACHE-ON", "cache_on", cold=True)
                    # On the two-way layout, block 2 must not evict block 0.
                    read(0, 1, (5, 4))
                    read(16, 1, (6, 4))
                    last = (7, 4) if mapping == "direct" else (6, 5)
                    read(0, 1, last)
                    peer.send(b"QUIT\n")
                    assert peer.frame() == {"event": "closed"}
                    peer.finish(0)
                    assert not scratch.exists() and not (directory / SCRATCH).exists()
                    assert write_access(origin) == 0 and origin.read_bytes() == ORIGIN
                    results[f"{mapping}-{background}"] = {"denied": 4, "cold_starts": 2, "counters": last}
    return results


def check_start_cache_off(exe, directory):
    """A reader waiting for a busy cache name must never displace the active reader."""
    origin = directory / "origin.img"
    with tempfile.TemporaryDirectory(prefix="cache owner ", dir=directory) as folder:
        scratch = Path(folder) / SCRATCH
        active = ["--serve", "65536", "two-way", "--coalesce-reads", "--cache-dir", folder]
        off = ["--serve", "65536", "two-way", "--background-fill", "--coalesce-reads",
               "--start-cache-off", "--cache-dir", folder]

        def read(peer, expected, pending=False):
            peer.send(b"READ 0 128\n")
            row = peer.frame()
            assert row["event"] == "data" and bytes.fromhex(row["hex"]) == ORIGIN[:65536]
            assert (row["origin_reads"], row["cache_read_attempts"], row["cache_hit_lines"]) == expected
            assert row.get("fill_pending", False) is pending

        # Starting off must leave even an available scratch name untouched.
        with Peer(exe, directory, *off) as standby:
            assert standby.frame()["cache_active"] is False
            read(standby, (1, 0, 0))
            assert not scratch.exists() and write_access(origin) == 32
            with Peer(exe, directory, *active) as first:
                assert first.frame()["event"] == "ready"
                read(first, (1, 0, 0))
                assert write_access(scratch) == 32
                blocked = once(exe, directory, active, b"QUIT\n")
                assert blocked.returncode != 0 and not blocked.stdout
                # A second inactive process can still start with the same destination.
                with Peer(exe, directory, *off) as other:
                    assert other.frame()["cache_active"] is False
                    read(other, (1, 0, 0))
                    other.send(b"QUIT\n")
                    assert other.frame() == {"event": "closed"}
                    other.finish(0)
                standby.send(b"CACHE-ON\n")
                assert standby.frame() == {"event": "cache_on_rejected", "reason": "unavailable"}
                read(standby, (2, 0, 0))
                read(first, (1, 1, 16))
                first.send(b"QUIT\n")
                assert first.frame() == {"event": "closed"}
                first.finish(0)
            assert not scratch.exists() and write_access(origin) == 32
            read(standby, (3, 0, 0))
            assert not scratch.exists()
            standby.send(b"CACHE-ON\n")
            assert standby.frame() == {"event": "cache_on", "cold": True}
            read(standby, (4, 0, 0), pending=True)
            standby.send(b"WAIT-FILL\n")
            assert standby.frame() == {"event": "fill_idle"}
            read(standby, (4, 1, 16))
            standby.send(b"QUIT\n")
            assert standby.frame() == {"event": "closed"}
            standby.finish(0)
        assert not scratch.exists() and write_access(origin) == 0 and origin.read_bytes() == ORIGIN
    return {"busy_name_rejected": True, "owner_hot_lines": 16, "inactive_reads": 3,
            "first_new_read_hits": 0, "second_new_read_hits": 16}


def compare_reads(exe):
    """Paired logical I/O counts, with a separate byte oracle for every request."""
    import random

    source = random.Random(13052026).randbytes(259 * 512)
    assert hashlib.sha256(source).hexdigest() == "fe3f2e079ccaf75401ae7cb339caeafb6949181ba30cd5f2a894a5bb963a7d94"
    schedule = []
    sizes = (128, 127, 16, 8, 9, 64, 1, 7, 23, 31, 2, 96)
    for index in range(24):
        count = sizes[index % len(sizes)]
        first = (index * 109 + 3) % (260 - count)
        schedule.extend([("READ", first, count)] * 3)
        if index % 4 == 0:
            schedule.append(("READ-ONCE", index, 128))
        if index in (9, 19):
            schedule.extend([("CACHE-OFF", 0, 0), ("READ", 1, 8), ("CACHE-ON", 0, 0)])
    schedule.extend([("READ", 128, 128)] * 2 + [("READ", 256, 3)] * 2)

    def measure(directory, slots, mapping, background, grouped):
        args = ["--serve", str(slots * 4096), mapping]
        if background:
            args.append("--background-fill")
        args.extend(["--coalesce-reads" if grouped else "--coalesce-misses", "--allow-cold-restart"])
        previous = (0, 0, 0)
        deltas = []
        returned = 0
        output = hashlib.sha256()
        with Peer(exe, directory, *args) as peer:
            ready = peer.frame()
            assert ready["event"] == "ready" and ready["sectors"] == 259
            assert ready["mapping"] == mapping and ready["cache_bytes"] == slots * 4096
            assert ready.get("background_fill", False) is background
            assert ready["coalesce_misses"] is True and ready.get("coalesce_hits", False) is grouped
            assert ready["allow_cold_restart"] is True
            for command, lba, count in schedule:
                if not count:
                    peer.send((command + "\n").encode("ascii"))
                    expected = {"event": "cache_off"} if command == "CACHE-OFF" else {"event": "cache_on", "cold": True}
                    assert peer.frame() == expected
                    continue
                peer.send(f"{command} {lba} {count}\n".encode("ascii"))
                row = peer.frame()
                assert (row["event"], row["lba"], row["count"]) == ("data", lba, count)
                assert "cache_off_reason" not in row and ("cache_hit_lines" in row) is grouped
                payload = bytes.fromhex(row["hex"])
                assert payload == source[lba * 512:(lba + count) * 512]
                output.update(payload)
                returned += len(payload)
                # With intact files the per-line mode makes one attempt per hit.
                attempts = row["cache_read_attempts"]
                total = (row["origin_reads"], attempts, row.get("cache_hit_lines", attempts))
                assert all(type(n) is int and n >= prior for n, prior in zip(total, previous))
                deltas.append(tuple(n - prior for n, prior in zip(total, previous)))
                previous = total
                if background:
                    peer.send(b"WAIT-FILL\n")
                    assert peer.frame() == {"event": "fill_idle"}
            peer.send(b"QUIT\n")
            assert peer.frame() == {"event": "closed"}
            peer.finish(0)
        assert not (directory / SCRATCH).exists() and (directory / "origin.img").read_bytes() == source
        return output.hexdigest(), returned, deltas, previous

    rows = []
    with tempfile.TemporaryDirectory(prefix="read-attempts-") as temp:
        directory = Path(temp)
        with (directory / "origin.img").open("xb") as f:
            f.write(source)
        for slots in (3, 8, 16, 17, 64):
            for mapping in ("direct", "two-way"):
                for background in (False, True):
                    old = measure(directory, slots, mapping, background, False)
                    new = measure(directory, slots, mapping, background, True)
                    assert old[:2] == new[:2] and len(old[2]) == len(new[2]) == 84
                    for (a, calls, hits), (b, grouped_calls, verified) in zip(old[2], new[2]):
                        assert a == b and hits == verified and calls >= grouped_calls
                    rows.append({"requested_slots": slots, "mapping": mapping, "background": background,
                                 "bytes": new[1], "reads": len(new[2]), "output_sha256": new[0],
                                 "origin_reads": new[3][0], "per_line_attempts": old[3][1],
                                 "grouped_attempts": new[3][1], "hit_lines": new[3][2]})
    keys = ("bytes", "reads", "origin_reads", "per_line_attempts", "grouped_attempts", "hit_lines")
    totals = {k: sum(row[k] for row in rows) for k in keys}
    assert totals["per_line_attempts"] == totals["hit_lines"] > totals["grouped_attempts"]
    return {"totals_per_mode": totals, "pairs": rows}


def main():
    compare = sys.argv[2:] == ["--compare-reads"]
    if not __debug__ or os.name != "nt" or (len(sys.argv) != 2 and not compare):
        raise SystemExit("usage: python check_example.py <built Windows buffered-image-reader.exe> [--compare-reads] (no -O)")
    exe = Path(sys.argv[1]).resolve(strict=True)
    if compare:
        print(json.dumps(compare_reads(exe)))
        return
    results = {}
    with tempfile.TemporaryDirectory(prefix="read-consumer-") as temp:
        directory = Path(temp)
        origin = directory / "origin.img"
        origin.write_bytes(ORIGIN)
        legacy = directory / "cache.img"
        legacy.write_bytes(b"legacy sentinel")
        scratch = directory / SCRATCH
        for policy in ("direct", "two-way"):
            with Peer(exe, directory, "--serve", "8192", policy) as peer:
                assert peer.frame() == {"event": "ready", "sectors": 131, "cache_bytes": 8192, "mapping": policy}
                assert write_access(origin) == 32
                other = once(exe, directory, ["--serve"], b"QUIT\n")
                assert other.returncode != 0 and not other.stdout
                counters = []
                for _ in range(2):
                    peer.send(b"READ 7 2\r\n")
                    frame = peer.frame()
                    assert (frame["event"], frame["lba"], frame["count"]) == ("data", 7, 2)
                    assert len(frame["hex"]) == 2048 and bytes.fromhex(frame["hex"]) == ORIGIN[3584:4608]
                    counters.append([frame["origin_reads"], frame["cache_read_attempts"]])
                assert counters == [[2, 0], [2, 2]]
                if policy == "direct":
                    peer.send(b"QUIT\n")
                else:
                    peer.child.stdin.close()
                assert peer.frame() == {"event": "closed"}
                assert write_access(origin) == 0
                free_scratch(scratch)
                peer.finish(0)
                results[policy] = {"data_bytes_checked": 2048, "counters": counters,
                                   "active_writer_error": 32, "after_close_writer_error": 0,
                                   "concurrent_start_rejected": True, "closed_and_name_reusable": True}

        results["separate_cache"] = check_separate_cache(exe, directory)

        results["read_once"] = check_read_once(exe, directory)
        results["mixed_read"] = check_mixed_read(exe, directory)
        results["cold_range"] = check_cold_range(exe, directory)
        results["cache_off"] = check_cache_off(exe, directory)
        results["background_fill"] = check_background_fill(exe, directory)
        results["coalesced"] = check_coalesced(exe, directory)
        results["grouped_hits"] = check_grouped_hits(exe, directory)
        results["cold_restart"] = check_cold_restart(exe, directory)
        results["start_cache_off"] = check_start_cache_off(exe, directory)
        results["poll_stop"] = check_poll_stop(exe, directory)

        layout_counts = {}
        for size, policy, wanted in (("8192", "direct", (4, 0)), ("8192", "two-way", (2, 2)), ("16384", "direct", (2, 2))):
            request = b"READ 0 1\nREAD 16 1\nREAD 0 1\nREAD 16 1\nQUIT\n"
            child = once(exe, directory, ["--serve", size, policy], request)
            rows = [json.loads(line) for line in child.stdout.splitlines()]
            assert child.returncode == 0 and [r["event"] for r in rows] == ["ready", "data", "data", "data", "data", "closed"]
            for record, offset in zip(rows[1:5], (0, 8192, 0, 8192)):
                assert bytes.fromhex(record["hex"]) == ORIGIN[offset:offset + 512]
            counts = (rows[4]["origin_reads"], rows[4]["cache_read_attempts"])
            assert counts == wanted
            layout_counts[size + "/" + policy] = counts
        results["layout_conflict_trace"] = layout_counts

        with scratch.open("xb") as stream:
            stream.write(b"keep me")
        assert once(exe, directory, ["--serve"], b"").returncode != 0 and scratch.read_bytes() == b"keep me"
        scratch.unlink()
        os.link(origin, scratch)
        assert once(exe, directory, ["--serve"], b"").returncode != 0 and scratch.read_bytes() == ORIGIN
        scratch.unlink()
        results["existing_name_and_hard_link_preserved"] = True

        for request in (b"READ 0 0\n", b"READ 131 1\n", b"QUIT", b"READ 0 1" + b" " * 56 + b"\n"):
            response = once(exe, directory, ["--serve"], request)
            assert response.returncode == 2
            assert [json.loads(line)["event"] for line in response.stdout.splitlines()] == ["ready"]
            free_scratch(scratch)

        # The peer must reject the 65th byte even if neither LF nor EOF ever arrives.
        with Peer(exe, directory, "--serve") as peer:
            assert peer.frame()["event"] == "ready"
            peer.send(b"X" * 65)
            peer.finish(2)
        free_scratch(scratch)
        response = once(exe, directory, ["--serve"], b"READ 0 128" + b" " * 53 + b"\nQUIT\n")
        frames = [json.loads(line) for line in response.stdout.splitlines()]
        assert response.returncode == 0 and len(frames) == 3 and bytes.fromhex(frames[1]["hex"]) == ORIGIN[:65536]
        free_scratch(scratch)
        results["invalid_inputs_and_64k_read"] = True

        with Peer(exe, directory, "--serve") as peer:
            assert peer.frame()["event"] == "ready" and write_access(origin) == 32
            peer.child.kill()
            peer.child.wait(timeout=8)
        assert write_access(origin) == 0
        free_scratch(scratch)
        results["terminated_child_released_handles"] = True
        assert origin.read_bytes() == ORIGIN and legacy.read_bytes() == b"legacy sentinel"
        results["origin_sha256"] = hashlib.sha256(ORIGIN).hexdigest()
        results["legacy_cache_preserved"] = True
        results["symlinks"] = check_reparse(exe, directory)
    print(json.dumps(results))


if __name__ == "__main__":
    main()
