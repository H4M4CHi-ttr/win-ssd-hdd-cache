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


def main():
    if not __debug__ or os.name != "nt" or len(sys.argv) != 2:
        raise SystemExit("usage: python check_example.py <built Windows buffered-image-reader.exe> (no -O)")
    exe = Path(sys.argv[1]).resolve(strict=True)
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
