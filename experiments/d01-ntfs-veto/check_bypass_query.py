"""Bounded D01 file-query audit. Never echo diagnostic strings or input bytes."""
import hashlib
import json
from pathlib import Path
import struct
import subprocess
import sys
import tempfile

HEADER = struct.Struct("<IIQQIII")
OUTPUT_SIZE = 352
SIZE = HEADER.size + OUTPUT_SIZE


def audit(raw):
    if len(raw) != SIZE:
        raise ValueError("receipt_size")
    operation, flags, r1, r2, ok, error, count = HEADER.unpack_from(raw)
    if (operation, flags, r1, r2) != (3, 1, 0, 0):
        raise ValueError("not_filter_only_query")
    if ok not in (0, 1) or bool(ok) == bool(error):
        raise ValueError("call_status")
    result = dict(result="call_failed", win32_error=error, returned=count,
                  op_status=None, out_flags=None, driver_chars=None, reason_chars=None,
                  storage_route_proven=False, enabled_proven=False,
                  sha256=hashlib.sha256(raw).hexdigest())
    if not ok:
        # Output including the returned count is not evidence of a veto.
        result["returned"] = None
        return result
    if count != OUTPUT_SIZE:
        raise ValueError("incomplete_sdk_output")
    output = memoryview(raw)[HEADER.size:]
    echoed, out_flags, r1, r2, status, driver = struct.unpack_from("<IIQQIH", output)
    reason, = struct.unpack_from("<H", output, 94)
    if echoed != operation or r1 or r2 or out_flags & ~0xF:
        raise ValueError("unexpected_sdk_header")
    if driver > 32 or reason > 128 or (status == 0 and (driver or reason)):
        raise ValueError("unexpected_diagnostics")
    result.update(result="query_status_nonzero" if status else "query_status_zero",
                  op_status=status, out_flags=out_flags, driver_chars=driver, reason_chars=reason)
    return result


def query_once():
    if sys.platform != "win32":
        raise ValueError("windows_required")
    src = Path(__file__).resolve().with_name("bypass_query.c")
    with tempfile.TemporaryDirectory(prefix="d01-query-") as temp:
        root = Path(temp)
        exe = root / "query.exe"
        subprocess.run(["cl.exe", "/nologo", "/W4", "/WX", "/std:c17", "/TC", "/O2",
                        "/D_WIN32_WINNT=0x0A00", "/Fe:query.exe", str(src)],
                       cwd=root, check=True, capture_output=True, timeout=60)
        case = root / "one"
        case.mkdir()
        child = subprocess.run([str(exe)], cwd=case, stdin=subprocess.DEVNULL,
                               capture_output=True, timeout=20)
        if child.returncode or child.stderr or any(case.iterdir()):
            raise ValueError("query_or_cleanup_failed")
        return audit(child.stdout)


if __name__ == "__main__":
    try:
        if sys.argv[1:] == ["--audit-stdin"]:
            report = audit(sys.stdin.buffer.read(SIZE + 1))
        elif sys.argv[1:] == ["--query-new-temp-file"]:
            report = query_once()
        else:
            raise ValueError("explicit_mode_required")
    except (ValueError, OSError, subprocess.SubprocessError) as exc:
        print(str(exc) if type(exc) is ValueError else "host_check_failed", file=sys.stderr)
        sys.exit(2)
    print(json.dumps(report, sort_keys=True))
    sys.exit(4)  # Unqualified report, regardless of API or operation status.
