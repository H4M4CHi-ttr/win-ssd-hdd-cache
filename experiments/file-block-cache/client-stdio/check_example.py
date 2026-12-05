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
