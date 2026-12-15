"""Windows x64 regular-file experiment using two pinned repository trees and an existing WinSpd package."""
import argparse
import hashlib
import io
import json
import os
import re
from pathlib import Path
import shutil
import subprocess
import tempfile
import zipfile

HERE = Path(__file__).resolve().parent
TRANSPORT = "dc2a0f166d30d057b4eb483dbceef89d10f4bf66"
CACHE = Path("experiments/file-block-cache")
WIRE = CACHE / "winspd"
FILES = ("pipe_broker.c", "winspd_sdk.c", "winspd_sdk.h", "run.ps1", "readonly_checks.rs",
         "pipe_checks.rs", "abrupt_checks.rs", "recovery_checks.rs")
PACKAGE = "f1157eef805dcbec78a477f2b4ee5abc0049c8a9329444e5d18cab01d3604265"
GOLDEN = "d0e4089f8b93652d08ed0bcba687e03424bdda35a2d286f78e23a550034bfce5"
PARTIAL_GOLDEN = "5d55d89e927ac65776c7f4f97c5bd40b02309d345f88ffa49857d5139bc00489"
CASES = {
    "ro-client-clean": ("1 data exact payload=1024", 0, 2, 0),
    "ro-client-repair": ("1 data exact payload=1024", 0, 3, 1),
    "ro-client-origin-error": ("1 medium_error 03/11 payload=0", 43, 3, 1),
    "ro-client-bad-delivery": ("1 data differences=1 first=73 payload=1024", 42, 2, 0),
}


# The client sees the same two READs. A short cache must either fall back
# completely or return the expected medium error with no data.
EXACT = "1 data exact payload=1024"
MEDIUM_ERROR = "1 medium_error 03/11 payload=0"
# second read, client exit, origin reads, file attempts, hit lines, CRC failures, read errors
GROUPED = {
    "grouped-clean": (EXACT, 0, 1, 1, 2, 0, 0),
    "grouped-repair": (EXACT, 0, 2, 2, 1, 1, 0),
    "grouped-origin-error": (MEDIUM_ERROR, 43, 2, 2, 0, 1, 0),
    "grouped-bad-delivery": ("1 data differences=1 first=73 payload=1024", 42, 1, 1, 2, 0, 0),
    "grouped-short": (EXACT, 0, 2, 1, 0, 0, 1),
    "grouped-short-error": (MEDIUM_ERROR, 43, 2, 1, 0, 0, 1),
    "grouped-pressure": (EXACT, 0, 2, 0, 0, 0, 0),
}


def verify_grouped(receipts):
    expected = []
    for name, (second, code, origins, attempts, hits, crc, errors) in GROUPED.items():
        extra = " skipped=1 first_submitted=0 second_published=2" if name == "grouped-pressure" else ""
        expected.extend([
            f"CLIENT {name} RECEIVED 0 data exact payload=1024",
            f"CLIENT {name} RECEIVED {second}",
            f"CLIENT {name} RECEIVER_REAPED code={code}",
            f"BACKEND {name} origin_reads={origins} cache_attempts={attempts} hit_lines={hits} "
            f"mismatches={crc} read_errors={errors} stopped={errors} "
            f"origin_unchanged=1 broker_elevated=0 client_elevated=0{extra}",
        ])
    if receipts != expected:
        raise ValueError("grouped client, exit or backend receipts differ")


def verify_invalidation(lines):
    """The ordered receipts are scoped to only the opt-in disposable write fixture."""
    expected = []
    for mapping in ("direct", "two-way"):
        for mode, late in (("resident", 0), ("late", 2)):
            expected += [
                f"WI {mapping} {mode} lba=7 count=2 invalid_lines=2 late_lines={late} miss_reads=1 hits=2",
                f"WI {mapping} {mode} lba=9 count=2 invalid_lines=1 late_lines=0 miss_reads=1 hits=1",
                f"WI {mapping} {mode} requests=8 callbacks=8 explicit_syncs=2 close_syncs=1 "
                "client_exit=0 origin_exact=1 cache_exact=1",
                f"WI {mapping} {mode} partial=513 requested=1024 fua=1 write_syncs=0 "
                f"writer_exit=1117 late_lines={late} reader_exit=0 exact_reads=2 hits=2 read_close_syncs=1",
            ]
    records = [line for line in lines if line.startswith("WI ")]
    if (records != expected or lines.count("FILE_CACHE_WRITE_INVALIDATE_OK") != 1
            or any(s.startswith(("READ_ONLY ", "CLIENT ", "BACKEND ", "FILE_CACHE_READ_ONLY_OK"))
                   for s in lines)):
        raise ValueError("incomplete or inconsistent write-invalidate results")
    return records


def sha(p):
    return hashlib.sha256(p.read_bytes()).hexdigest()


def verify_readonly(lines):
    if any(s.startswith(("WI ", "FILE_CACHE_WRITE_INVALIDATE_OK")) for s in lines):
        raise ValueError("unexpected write fixture in read-only run")
    stock = [s for s in lines if s.startswith("READ_ONLY ")]
    expected_stock = {"ro-write", "ro-warm", "ro-unmap", "ro-fua", "ro-flush", "ro-nocache-flush", "ro-fua-write"}
    if (len(stock) != 7 or {s.split()[1] for s in stock} != expected_stock or "FILE_CACHE_READ_ONLY_OK" not in lines
            or not all("backend_mutations=0" in s and "final_origin_verified=1" in s for s in stock)):
        raise ValueError("official-client regression missing")
    raw = [s for s in lines if s.startswith(("CLIENT ", "BACKEND "))]
    required = []
    for name, (second, code, origins, mismatches) in CASES.items():
        required.extend([f"CLIENT {name} RECEIVED 0 data exact payload=1024", f"CLIENT {name} RECEIVED {second}",
                         f"CLIENT {name} RECEIVER_REAPED code={code}",
                         f"BACKEND {name} origin_reads={origins} cache_attempts=2 mismatches={mismatches} origin_unchanged=1 broker_elevated=0 client_elevated=0"])
    if raw[:len(required)] != required:
        raise ValueError("client, exit or backend receipts differ")
    grouped = raw[len(required):]
    verify_grouped(grouped)
    return {"scope": "four per-line and seven grouped cases on synthetic data over private local pipes",
            "official_client_cases": stock, "test_peer_receipts": raw[:len(required)],
            "grouped_peer_receipts": grouped}


def main():
    ap = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    ap.add_argument("--write-invalidate-fixture", action="store_true",
                    help="only the fixed writer on generated temporary files, no caller image")
    ap.add_argument("--revision", default="HEAD", help="current candidate commit in the local repository")
    compiler = ap.add_mutually_exclusive_group(required=True)
    compiler.add_argument("--rust-bin", type=Path, help="real Rust x64 toolchain bin in an MSVC x64 developer environment")
    compiler.add_argument("--tool-root", type=Path, help="existing offline project Rust/MSVC/SDK bundle")
    for arg in ("repo", "package", "pwsh", "archiver", "result"):
        ap.add_argument("--" + arg, required=True, type=Path)
    a = ap.parse_args()
    if os.name != "nt" or a.result.exists() or sha(a.package) != PACKAGE:
        raise ValueError("requires Windows, the pinned MSI and a new evidence file")
    repo = a.repo.resolve()
    rev = subprocess.check_output(["git", "rev-parse", "--verify", "--end-of-options", a.revision + "^{commit}"],
                                  cwd=repo, text=True).strip()
    prebuilt = a.tool_root.resolve() if a.tool_root else None
    if prebuilt:
        bins = prebuilt / "rustup/toolchains/1.99.1-x86_64-pc-windows-msvc/bin"
        msvc = prebuilt / "vs-tools/bin/Hostx64/x64"
    else:
        bins = a.rust_bin.resolve()
        compiler_path = shutil.which("cl.exe")
        if not compiler_path or not os.environ.get("INCLUDE") or not os.environ.get("LIB"):
            raise ValueError("expected an existing x64 MSVC developer environment")
        msvc = Path(compiler_path).resolve().parent
    if (not next(bins.glob("rustc_driver-*.dll"), None)
            or not all(p.is_file() for p in (bins / "cargo.exe", bins / "rustc.exe", bins / "rustdoc.exe",
                                            msvc / "cl.exe", msvc / "link.exe"))):
        raise ValueError("real installed x64 Rust/MSVC binaries required; rustup proxy directories are not supported")
    rust_version = subprocess.check_output([str(bins / "rustc.exe"), "-vV"], text=True).splitlines()
    if "host: x86_64-pc-windows-msvc" not in rust_version or "release: 1.99.1" not in rust_version:
        raise ValueError("expected x86_64-pc-windows-msvc Rust 1.99.1")
    with tempfile.TemporaryDirectory(prefix="cache-read-peer-") as tmp:
        root = Path(tmp)
        packed = subprocess.check_output(["git", "archive", "--format=zip", rev], cwd=repo, timeout=60)
        with zipfile.ZipFile(io.BytesIO(packed)) as z:
            if not all((root / n).resolve().is_relative_to(root.resolve()) for n in z.namelist()):
                raise ValueError("invalid archive member")
            z.extractall(root)
        wire = root / WIRE
        wire.mkdir()
        for n in FILES:
            data = subprocess.check_output(["git", "show", TRANSPORT + ":" + (WIRE / n).as_posix()], cwd=repo)
            (wire / n).write_bytes(data)
        if sha(wire / "run.ps1") != "e54637e060d26b07f4bc883cc7be1e48c9922e75d06f6938c290bc72d86f5709":
            raise ValueError("unexpected staging script")
        # The checkout supplies the peer harness. The selected commit supplies the cache.
        harness_files = ("run.py", "crc_receiver.h", "receiver_cases.rs", "receiver.patch")
        if a.write_invalidate_fixture:
            harness_files += ("write_cases.rs", "write-invalidate.patch")
        harness = {name: sha(HERE / name) for name in harness_files}
        # The reviewed main does not build or run the external pipe suite by default.
        with (root / CACHE / "checks.rs").open("a", encoding="utf8", newline="\n") as f:
            f.write('\n#[path = "winspd/pipe_checks.rs"]\nmod winspd;\n')
        patches = ["receiver.patch"]
        sources = ["crc_receiver.h", "receiver_cases.rs"]
        if a.write_invalidate_fixture:
            patches.append("write-invalidate.patch")
            sources.append("write_cases.rs")
        for name in patches:
            patch = (HERE / name).read_bytes()
            if hashlib.sha256(patch).hexdigest() != harness[name]:
                raise ValueError("test patch changed before staging")
            for flags in (["--check"], []):
                subprocess.run(["git", "apply", "--no-index", "--unidiff-zero", *flags, "-"],
                               input=patch, cwd=root, check=True)
        for n in sources:
            shutil.copyfile(HERE / n, wire / n)
            if sha(wire / n) != harness[n]:
                raise ValueError("staged receiver differs from the selected test")
        # Build a separate expected buffer for the peer. No fixture file or backend response is an oracle input.
        start = 7 * 512
        expected = bytes((i % 251 + (i // 512) * 47) % 256 for i in range(start, start + 1024))
        if hashlib.sha256(expected).hexdigest() != GOLDEN:
            raise ValueError("golden vector changed")
        if a.write_invalidate_fixture:
            # The client independently expects 512 bytes from sector 7, one new
            # byte from sector 8, and the original suffix. No request is an input.
            expected = bytes.fromhex("87c6a393a5ccab46") * 64 + b"\xd5" + expected[513:]
            if hashlib.sha256(expected).hexdigest() != PARTIAL_GOLDEN:
                raise ValueError("partial-write comparison vector changed")
        values = [", ".join(f"0x{v:02x}" for v in expected[i:i + 16]) for i in range(0, len(expected), 16)]
        (wire / "crc_expected.h").write_text("static const BYTE crc_expected[1024] = {\n"
                                          + ",\n".join(values) + "\n};\n", encoding="ascii")
        ru = root / "temporary"
        ru.mkdir()
        env = os.environ.copy()
        for k in ("CL", "_CL_", "LINK", "_LINK_", "RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS",
                  "RUSTC_WRAPPER", "RUSTC_WORKSPACE_WRAPPER", "CARGO_BUILD_TARGET"):
            env.pop(k, None)
        if prebuilt:
            env.update(INCLUDE=os.pathsep.join(str(prebuilt / p) for p in (
                           "vs-tools/include", "sdk-headers/ucrt", "sdk-headers/shared", "sdk-headers/um")),
                       LIB=os.pathsep.join(str(prebuilt / p) for p in ("msvc-libs", "sdk-libs")),
                       CARGO_HOME=str(prebuilt / "cargo-home"), RUSTUP_HOME=str(prebuilt / "rustup"))
        env.update(PATH=os.pathsep.join((str(bins), str(msvc), env["PATH"])),
                   RUSTC=str(bins / "rustc.exe"), RUSTDOC=str(bins / "rustdoc.exe"),
                   CARGO_NET_OFFLINE="true", CARGO_BUILD_JOBS="2", CARGO_INCREMENTAL="0",
                   CARGO_TARGET_DIR=str(root / "target"), CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER=str(msvc / "link.exe"),
                   TEMP=str(ru), TMP=str(ru), VSLANG="1033")
        transport = "WriteInvalidate" if a.write_invalidate_fixture else "ReadOnly"
        command = [str(a.pwsh.resolve()), "-NoProfile", "-NonInteractive", "-File", str(wire / "run.ps1"),
                   "-Package", str(a.package.resolve()), "-SevenZip", str(a.archiver.resolve()), "-Transport", transport]
        r = subprocess.run(command, cwd=root, env=env, capture_output=True, text=True, encoding="utf8",
                           errors="replace", timeout=270)
        if r.returncode:
            msg = (r.stdout + "\n" + r.stderr).replace(str(root), "<stage>").replace(str(Path.home()), "<home>")
            raise RuntimeError(f"{transport} fixture failed:\n" + msg[-5500:])
        lines = r.stdout.splitlines()
        if a.write_invalidate_fixture:
            raw = verify_invalidation(lines)
            results = {"scope": "fixed writes and reads to generated ordinary files over private local pipes",
                       "write_invalidate_receipts": raw}
        else:
            results = verify_readonly(lines)
            raw = results["test_peer_receipts"] + results["grouped_peer_receipts"]
        binary, = (root / "target/debug/deps").glob("file_block_cache-*.exe")
        binary_pair, = [m.groups() for line in lines if (m := re.fullmatch(
            r"PIPE_BINARY_SHA256 broker=([0-9a-f]{64}) test=([0-9a-f]{64})", line))]
        if binary_pair[1] != sha(binary):
            raise ValueError("Rust executable in staging differs from the compiled test binary")
        if any(sha(HERE / name) != value for name, value in harness.items()):
            raise ValueError("client inputs changed during the run")
        result = {**results,
                  "candidate_commit": rev, "cache_rs_sha256": sha(root / CACHE / "cache.rs"), "transport_commit": TRANSPORT, "official_package_sha256": PACKAGE,
                  "source_sha256": harness,
                  "hit_runs_sha256": sha(root / CACHE / "hit_runs.rs"),
                  "compiled_broker_source_sha256": sha(wire / "pipe_broker.c"), "broker_and_peer_binary_sha256": binary_pair[0],
                  "rust_test_binary_sha256": binary_pair[1],
                  "staged_launcher_sha256": sha(wire / "run.ps1"),
                  "background_rs_sha256": sha(root / CACHE / "background.rs"),
                  "rustc": rust_version[0]}
        result["fixture_golden_sha256"] = PARTIAL_GOLDEN if a.write_invalidate_fixture else GOLDEN
    with a.result.open("x", encoding="utf8", newline="\n") as f:
        json.dump(result, f, indent=2)
        f.write("\n")
    print("\n".join(raw))
    if not a.write_invalidate_fixture:
        print("Official read-only regression cases:", len(results["official_client_cases"]))


if __name__ == "__main__":
    main()
