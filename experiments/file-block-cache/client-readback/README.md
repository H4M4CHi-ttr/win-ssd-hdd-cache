# Check the ordinary-file cache over a private WinSpd pipe

This opt-in Windows x64 test runs the ordinary-file cache from the chosen Git commit behind the official user-mode WinSpd DLL. A separate process reads two sectors starting at LBA 7 twice through a private named pipe. It compares the payload returned by its own `ReadFile` with a fixed 1,024-byte vector and checks the request hint, operation and SCSI status. The client inherits only standard I/O pipes. It opens the broker's local, GUID-named pipe and checks the server process ID and geometry.

| Case | Second read, as observed by the test client | Backend evidence |
|---|---|---|
| Clean | 1,024 bytes match | Both cached lines hit |
| Corrupt cache | 1,024 bytes match | One cache bit is flipped after the first read; only the bad line is reread from the origin and repaired |
| Corrupt cache and unreadable origin | CHECK CONDITION, sense 03/11, zero payload bytes | A handle with attribute-only access to the same origin file produces Windows error 5. The invalid cache line stays unpublished |
| Corrupt delivery | The client rejects exactly one wrong byte at offset 73 in an otherwise successful frame | The broker has already compared the correct SDK payload before changing that byte for the negative control |

For each case the client process returns its own comparison transcript and exit code. The broker verifies both. Exit 42 denotes mismatching data and 43 denotes the expected medium error. A protocol or process failure cannot stand in for either. The broker and each new test client query their own Windows process token and refuse to run if elevated. Both checks are included in each case receipt. The previous seven write-protection cases still run the unmodified official `stgtest` binary. The separate test client runs the per-line and grouped backend cases. The trial uses two temporary ordinary fixture files per case. It does not register an OS disk or require WinSpd Core.

## Grouped backend checks

The same four client verdicts also exercise the grouped backend. A cold request can read the two source lines together. On the next request an intact pair takes one cache file read and contributes two verified lines. The CRC test changes byte 8,191, outside the returned interval [3,584, 4,608). A correct payload alone would miss that fault. The harness also requires one mismatch, repair from the origin and the expected final cache bytes. If the origin read fails, the client must receive the medium error with no payload.

Two more cases shorten the cache to 4,113 bytes and deliberately alter the first requested byte in the remaining prefix. Both require one failed cache read, zero accepted hit lines and a stopped cache. The same peer compares the complete fallback data when the origin is readable and requires the medium error when it is unreadable. Short-read cases reuse the corresponding success or failure contract in the unchanged broker and client. All fault inputs belong to temporary test files.

The grouped pressure case rejects the first background publication allocation. The independent client must receive both exact replies. The first read submits no fill and leaves the two cache slots untouched. The second reads the origin again, completes a background fill and publishes the two lines. The receipt includes the skipped count, first submission state and final visible line count. This injects a reservation failure only in the Rust test process.

## Write invalidation on temporary files

Use the separate `--write-invalidate-fixture` switch to test writes. Without it the runner selects only the read-only cases above. The write fixture runs as a standard user. Its writer has no image path, drive name, disk number or device argument. Rust creates the origin (67,072 bytes) and cache (8,192 bytes) in a new private test directory for each case. The broker launches the pinned stock client on its own local pipe. The reader CLI remains read-only.

The two layouts each run once with old lines resident and once with their background write held. The [stock client](https://github.com/winfsp/winspd/blob/55c53bc454afbbba38bd1692f52beb77ed59142f/src/stgtest/stgtest.c#L576-L675) sends WRITE, READ, READ, FLUSH twice. Its first WRITE spans sectors 7 and 8, crossing the 4 KiB boundary. The second affects only sectors 9 and 10. The test checks each write against four [independently fixed pattern words](https://github.com/winfsp/winspd/blob/55c53bc454afbbba38bd1692f52beb77ed59142f/src/stgtest/stgtest.c#L423-L459) and compares both complete files at the relevant boundaries.

| Check | Required observation |
|---|---|
| First WRITE | Neither of the two old lines can supply a hit. |
| Delayed fill | Only after the first post-WRITE READ reaches Rust may the old 8,192 bytes reach the cache file. Both tags stay invalid and the cache remains active. |
| Second WRITE | Line 0 keeps its valid tag. Line 1 loses its tag before its next READ. |
| Each read pair | One origin read supplies the new data, then a single cache file read supplies the same bytes after CRC checks. |
| Each case | Eight ordered requests and SDK callbacks, two explicit origin syncs, one separate SDK shutdown sync, client success and process cleanup. |

The test inspects tags after the write operation and before its reply. The ordering of invalidation before the origin file operation is visible in [the Rust write path](../cache.rs) and exercised by the [failed-write tests](../background_checks.rs). The stock client uses a synchronous request sequence. This test checks the Rust responses and the broker's record of the stock client's result. It does not inspect the stock client's internal buffer, emulate power loss, publish a disk or test a product filter.

The Windows x64 run on 2026-12-13 JST used Rust 1.99.1, the cache at `9f0c707` and the harness at `2f49e88`. Both layouts passed with resident and delayed fills. The original seven protection cases and ten receiver cases also passed. In isolated build copies, the assertions caught three incorrect behaviors, namely keeping old visible tags, publishing a revoked late fill and discarding both lines on the second write.

### A failed write with a real prefix

Each combination of layout and fill timing has a separate failure case. The stock client issues a 1,024-byte FUA WRITE across two lines. The fixture writes exactly 513 bytes to its ordinary origin and injects an error at that point. The WRITE returns CHECK CONDITION (sense 03/0C) to the broker, the stock client exits with error 1117, and the failed path performs zero FUA syncs. A failed write may have changed the origin.

A new read-only peer connects to the same Rust cache after the writer exits. In the delayed case, the old fill completes only when that peer's first READ has reached Rust. The old bytes must reach the file without making either line visible. The peer compares two replies to an independently generated 1,024-byte vector consisting of 513 new bytes and 511 original bytes. The first read must come from the origin, the second from two verified hits. The reader's shutdown sync is counted separately.

On Windows x64, the cache at `c9569cd` passed the four failure cases and the original successful writes using this harness. The injected failure describes an ordinary-file test schedule only. It predicts neither the length of an actual partial device write nor the bytes that would survive loss of power.

## Run on a prepared host

Use Windows x64 with Python 3.9+, PowerShell 7.2+, 7-Zip, a configured x64 MSVC developer environment, and the project's preinstalled Rust 1.99.1 MSVC toolchain with a populated offline Cargo cache. Supply the real Rust toolchain `bin` directory. The runner does not use rustup proxies. The WinSpd input is the official v1.0B1 `winspd-1.0.20357.msi` (SHA-256 `f1157eef805dcbec78a477f2b4ee5abc0049c8a9329444e5d18cab01d3604265`). The runner extracts the client, DLL and headers without invoking the installer.

The harness reuses the existing transport files from repository commit `dc2a0f166d30d057b4eb483dbceef89d10f4bf66`. If this object is missing from a shallow or single-branch clone, fetch it from this repository first:

```text
git fetch --no-tags origin dc2a0f166d30d057b4eb483dbceef89d10f4bf66
```

From the repository root in PowerShell, set `$RustBin` and `$Package` to the existing toolchain directory and MSI file. Use a new output filename for each run.

```powershell
python -B experiments/file-block-cache/client-readback/run.py `
    --repo . --revision HEAD --rust-bin $RustBin --package $Package `
    --pwsh (Get-Command pwsh.exe).Source --archiver (Get-Command 7z.exe).Source `
    --result client-readback-result.json
```

For the separate write fixture, append `--write-invalidate-fixture` to the command above and use a different result file. `write_invalidate_receipts` covers four successful-write cases and four partial-failure cases. The records distinguish explicit syncs, a failed FUA write and the subsequent reader shutdown.

`--revision` selects committed candidate bytes; it defaults to HEAD. A separately prepared offline project tool bundle can be passed with `--tool-root` in place of `--rust-bin`. The experiment builds in a temporary checkout, applies the small test patch only to the pinned transport source and uses one dispatcher. Both modes record the candidate and transport commits and source and binary hashes. The read-only result also records the seven official-client summaries and the four original transcripts in `test_peer_receipts` and seven additional transcripts in `grouped_peer_receipts`. Use this checkout with a candidate that supports grouped reads and the fill reservation failure test. The cache source comes from `--revision` and the client test files come from this directory. Ordinary Cargo tests on CI do not run this external-package experiment.

The result covers only the chosen synthetic workload in user mode. It does not qualify a storage driver, real media, power-loss recovery, performance or the official client's in-memory read buffer.
