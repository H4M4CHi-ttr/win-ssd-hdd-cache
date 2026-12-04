# Verify bytes received from the WinSpd read-only pipe

This opt-in Windows x64 test runs the ordinary-file cache from the chosen Git commit behind the official user-mode WinSpd DLL. A separate process reads two sectors starting at LBA 7 twice through a private named pipe. It compares the payload returned by its own `ReadFile` with a fixed 1,024-byte vector and checks the request hint, operation and SCSI status. The client inherits only standard I/O pipes. It opens the broker's local, GUID-named pipe and checks the server process ID and geometry.

| Case | Second read, as observed by the test client | Backend evidence |
|---|---|---|
| Clean | 1,024 bytes match | Both cached lines hit |
| Corrupt cache | 1,024 bytes match | One cache bit is flipped after the first read; only the bad line is reread from the origin and repaired |
| Corrupt cache and unreadable origin | CHECK CONDITION, sense 03/11, zero payload bytes | A handle with attribute-only access to the same origin file produces Windows error 5. The invalid cache line stays unpublished |
| Corrupt delivery | The client rejects exactly one wrong byte at offset 73 in an otherwise successful frame | The broker has already compared the correct SDK payload before changing that byte for the negative control |

For each of the four cases the client process returns its own comparison transcript and exit code. The broker verifies both. Exit 42 denotes mismatching data and 43 denotes the expected medium error. A protocol or process failure cannot stand in for either. The broker and each new test client query their own Windows process token and refuse to run if elevated. Both checks are included in each case receipt. The previous seven write-protection cases still run the unmodified official `stgtest` binary. Only the four new cases use the test client. The trial uses two temporary ordinary fixture files per case. It does not register an OS disk or require WinSpd Core.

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

`--revision` selects committed candidate bytes; it defaults to HEAD. A separately prepared offline project tool bundle can be passed with `--tool-root` in place of `--rust-bin`. The experiment builds in a temporary checkout, applies the small test patch only to the pinned transport source and uses one dispatcher. The evidence file records the candidate and transport commits, source and binary hashes, the seven official-client summaries and all four client/backend transcripts. Ordinary Cargo tests on CI do not run this external-package experiment.

The result covers the synthetic read-only payload and specified fault schedules in user mode. It does not qualify a storage driver, real media, power-loss recovery, performance or the official client's in-memory read buffer.
