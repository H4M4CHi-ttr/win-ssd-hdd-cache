# Read a fixture image from a separate process

This opt-in Windows Cargo example serves ordinary buffered reads from one protected session. It opens the existing `origin.img` in the process's **current working directory** for read access. Choose a trusted local directory you control and a nonempty ordinary image whose length is a multiple of 512 bytes. The final origin component cannot be a reparse point. This is not a validator for untrusted directory trees, remote drive mappings or changing ancestor links.

The scratch file is `buffered-reader.tmp` in the current directory, or in the directory selected with `--cache-dir`. By default the reader must create it exclusively before `ready`. With `--start-cache-off` it waits for `CACHE-ON` before trying to create it. Both paths refuse to replace an existing entry, including a hard link to the origin. Windows deletes only the scratch file created by the reader when its handle closes. The reader never removes a file by name, opens `cache.img`, creates a directory or tries a different destination.

## Run

Build in the repository, using its pinned x64 MSVC Rust toolchain and a populated Cargo cache. From the repository root in PowerShell:

```powershell
cargo build --locked --offline -p cache-model --example buffered-image-reader
$reader = (Resolve-Path ./target/debug/examples/buffered-image-reader.exe).Path
```

In the trusted directory containing `origin.img`, run `& $reader --serve` and type one command per line, for example:

```text
READ 7 2
READ 7 2
QUIT
```

`--serve` defaults to an 8 KiB direct-mapped cache. `--serve 1048576 two-way` selects a 1 MiB, two-way LRU cache. The size is in bytes and follows the ordinary-file experiment's 4 KiB alignment and 4 GiB ceiling. `--help` prints usage without opening an image. To put the scratch file in another existing directory, append `--cache-dir` and its absolute drive-letter path. For example, from the directory containing the image:

```powershell
& $reader --serve --cache-dir 'D:\cache tests'
& $reader --serve 1048576 two-way --cache-dir 'D:\cache tests'
```

Choose a trusted, caller-controlled local directory. The explicit path must start at a drive root and contain no parent components or alternate stream names. Each directory name must use ordinary Windows filename characters. Trailing spaces or dots, DOS device names (including extension forms), UNC and device namespace paths are rejected. See [Microsoft’s naming rules](https://learn.microsoft.com/en-us/windows/win32/fileio/naming-a-file#naming-conventions). The selected directory itself must be an ordinary directory. The caller must ensure the drive mapping and ancestors refer to trusted local storage and stay stable throughout the session. A drive letter alone does not establish which physical device backs it. The image always comes from the working directory. Two readers may share an origin with different scratch directories; only one reader can own a scratch name at a time.

## One-time reads

Use `READ-ONCE LBA COUNT` for a range you want to scan without displacing blocks used by normal `READ` commands. Both commands return the same data frame and accept 1–128 sectors. For example, with an 8 KiB cache and an image of at least 48 sectors:

```text
READ 0 1
READ 8 1
READ-ONCE 16 32
READ 0 1
READ 8 1
QUIT
```

The 16 KiB scan reads the requested range from the protected origin handle. It skips cache lookup, fill and replacement bookkeeping, even for a resident block. After the scan the final two reads still hit. An origin read failure ends the session without a data frame for that request. Each valid `READ-ONCE` counts one logical origin read attempt, independent of how many file-system operations it takes. Windows file buffering still applies. The command requests no synchronization or FUA.

For a cold sequential read, start a new session with a 65,536-byte cache and an image of at least 128 sectors. Send `READ 0 128` twice. With either mapping, the first request reads the entire 64 KiB from the origin in one logical attempt. The second checks all 16 cached lines independently. The cumulative counters are `(1, 0)` and `(1, 16)`. By default, a request that touches any occupied set still follows the per-line path. File buffering can change the number of underlying device operations.

## Group consecutive misses

Add `--coalesce-misses` to combine adjacent uncached lines into one origin read per run, up to 64 KiB. The ready frame includes `"coalesce_misses":true` only when selected. Use this order to combine options:

```powershell
& $reader --serve 65536 two-way --background-fill --coalesce-misses --cache-dir 'D:\cache tests'
```

For a reproducible comparison, use an image with at least 128 sectors. Launch one session with `--serve 65536 direct` and one with `--serve 65536 direct --coalesce-misses`. Send the following sequence to each.

```text
READ 0 1
READ 40 1
READ 80 1
READ 120 1
READ 0 128
READ 0 128
QUIT
```

| Request | Default origin attempts, cumulative | Grouped origin attempts, cumulative | Cache attempts, cumulative |
|---|---:|---:|---:|
| Four single sectors | 4 | 4 | 0 |
| First 64 KiB | 16 | 7 | 4 |
| Second 64 KiB | 16 | 7 | 20 |

The first full read has four hits and three groups of four misses. Each tag still requires a checksum check. For the same comparison with background fills, add `--background-fill` before `--coalesce-misses` and send `WAIT-FILL` after each read. A read while the worker owns the scratch file still goes directly to the origin. These counters describe logical reads within the example. They do not establish device command counts, latency or throughput.

## Group adjacent cache slots

Use `--coalesce-reads` in place of `--coalesce-misses` to group both misses and verified hits. The two options are mutually exclusive. The default layout, read limits and the previous modes' responses stay unchanged. For example, start with an image of at least 128 sectors.

```powershell
& $reader --serve 65536 two-way --coalesce-reads
```

```text
READ 0 128
READ 0 128
QUIT
```

The first read returns 64 KiB from the origin. With an intact cache, the second returns 16 verified lines with one logical cache file read in either layout. When using background fills, send `WAIT-FILL` after the first read to wait for publication.

| Mode | Cumulative origin reads | Cache file attempts | Verified hit lines reported |
|---|---:|---:|---:|
| Default or `--coalesce-misses` | 1 | 16 | Field omitted |
| `--coalesce-reads` | 1 | 1 | 16 |

Only the last mode reports `"coalesce_hits":true` alongside `"coalesce_misses":true` in the ready frame and `cache_hit_lines` in data frames. The line count includes only verified hits used to complete a successful sector request. A discarded read still counts as a file attempt. These are application-level counts. Filesystem caching and device splitting can change physical I/O.

A run covers at most 16 consecutive logical lines whose slots have no gaps. The reader verifies every complete logical line before copying any bytes from the run. A mismatch evicts the affected tags and retries lookup. A cache file read error stops caching, discards the partial response and unsent fills, and rereads the **entire requested range** from the origin. An origin failure produces no data frame. See the [layout and fault checks](../README.md#verified-cache-read-runs).

## Background fills

Use `--serve 65536 two-way --background-fill` to return a successful origin read without waiting for the cache write. Put the optional `--cache-dir` and its directory last. For an image with at least 128 sectors, send these commands in order.

```text
READ 0 128
WAIT-FILL
READ 0 128
QUIT
```

The first response reports one origin read and `"fill_pending":true`. The worker may already have finished. This flag means the session still owns a transfer whose result it has yet to collect. `WAIT-FILL` collects it and replies with `{"event":"fill_idle"}`. With a successful fill, the second read verifies 16 cached lines. The command is a cache work barrier only. It does not synchronize the origin or guarantee persistence.

A normal `READ` checks for completion without waiting. If the worker still owns the scratch file, the request reads the requested sectors from the origin and queues no further work. `READ-ONCE` always uses the origin and leaves any pending completion for a later command. One batch may skip lines when two fills compete for the same physical slot.

Combining `--background-fill` with `--coalesce-reads` also groups cache writes for consecutive reserved slots. The maximum per write is 64 KiB. A gap or a short tail starts a separate write. Visibility still waits for completion of the entire batch. A partly successful batch cannot publish even its completed prefix.

Only this mode adds `"background_fill":true` to the ready frame, adds `fill_pending` to data frames, and accepts `WAIT-FILL`. A failed background write stops cache use. The first successful response that collects the failure carries `"cache_off_reason":"write_error"`, including a `fill_idle`, `cache_off` or `closed` response. The earlier origin data remains valid. After cache use stops, `WAIT-FILL` is harmless.

If one of the optional background buffers cannot grow, the affected `data` frame includes `"fill_skipped":"allocation"` and `"fill_pending":false`. The origin read still succeeds, caching stays enabled and the next read can try to fill again. A failed origin read still produces no data frame.

`CACHE-OFF`, `QUIT` and clean EOF finish the pending work before acknowledging release. Malformed input or an output error also joins the worker during cleanup. A hung file operation can delay a wait or close indefinitely. This experiment makes no physical latency or device cancellation guarantee.

## Request a stop during a fill

With `--background-fill`, send `TRY-CACHE-OFF` to stop using cached data without waiting for an outstanding scratch write. It accepts no arguments.

| Response | Meaning |
|---|---|
| `{"event":"cache_draining"}` | The outstanding transfer still owns the scratch file. Reads use the origin. No hit, new fill, restart or release is allowed while the transfer is pending. |
| `{"event":"cache_off"}` | The reader released the scratch file. It still protects the same origin. |

A fill may have finished by the first poll. After `cache_draining`, poll again or use the existing blocking `CACHE-OFF` to obtain the release acknowledgement. A regular `READ` or `WAIT-FILL` can collect a late completion, but it cannot publish those lines or restart caching. A failed transfer reports `cache_off_reason` on the collecting response. Only an explicit, permitted `CACHE-ON` starts a fresh session. There is no automatic retry of a storage change and the reader accepts no command to modify the origin.

## Release the scratch file during a session

Use `CACHE-OFF` to finish using the scratch file and continue reading the same protected origin. The command takes no arguments. For example, start with an 8 KiB or larger image.

```text
READ 0 16
READ 0 16
CACHE-OFF
READ 0 16
QUIT
```

After the complete `cache_off` response the reader has closed its cache handle. It keeps the same origin handle and sharing restrictions until the session ends. In the example the counters are `(1, 0)`, `(1, 2)` and `(2, 2)`. By default each subsequent valid `READ` or `READ-ONCE` goes to the origin, even if another file appears at the old scratch path. Repeating `CACHE-OFF` is harmless. The command never authorizes changes to the protected origin or removal of a storage device.

## Start with the cache off

Use `--start-cache-off` instead of `--allow-cold-restart` to defer cache creation. The session still requires a readable, trusted directory for its identity check, a valid cache budget and an ordinary protected origin. It does not open the scratch name, allocate the cache tables or start a fill worker until you explicitly request `CACHE-ON`. There is no automatic fallback on a normal startup error.

```powershell
& $reader --serve 65536 two-way --background-fill --coalesce-reads --start-cache-off
```

The ready frame includes `"cache_active":false` and `"allow_cold_restart":true`. The size, layout and background option describe the next activation. Both read commands use the origin directly. `WAIT-FILL` in background mode has no work to collect.

If another reader holds the scratch name, a `CACHE-ON` attempt returns `cache_on_rejected` with reason `unavailable`. The active reader keeps its cache. When it exits, the waiting reader stays on the origin until you send a new `CACHE-ON`. Activation always starts empty.

## Restart with an empty cache

To allow a restart, put `--allow-cold-restart` after any `--background-fill` and grouping flags, before `--cache-dir`. Without either startup option, `CACHE-ON` remains an invalid command. The option also requires permission to open the scratch directory for reading and query its file ID.

```powershell
& $reader --serve 8192 two-way --background-fill --coalesce-misses --allow-cold-restart
```

With at least 16 sectors in the fixture, try this sequence.

```text
READ 0 16
WAIT-FILL
READ 0 16
CACHE-OFF
READ 0 16
CACHE-ON
READ 0 16
WAIT-FILL
READ 0 16
QUIT
```

The five reads report cumulative pairs of origin reads and cache attempts of `(1, 0)`, `(1, 2)`, `(2, 2)`, `(3, 2)` and `(3, 4)` when the scratch I/O succeeds. The first read after restart goes back to the protected origin. No data or replacement state survives the stop.

`CACHE-ON` accepts no arguments and never waits for or collects earlier work. First stop explicitly, or observe a cache I/O error that has left the session fully stopped. Each restart checks the still-open origin handle and its length, the selected directory's [volume and file identifier](https://learn.microsoft.com/en-us/windows/win32/api/winbase/ns-winbase-file_id_info), and the distinct new scratch handle. The directory is opened without delete sharing during scratch creation using the [Windows directory and reparse flags](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-createfilew). The original trusted path and drive-mapping assumptions still apply. File IDs are local checks, with no guarantee about physical storage or changes to ancestor directories.

An existing scratch name, directory mismatch or failure preparing the new cache leaves reads on the origin. The reader never adopts, truncates or removes an existing entry. It only retries on a new explicit command. A successful restart preserves the configured budget, layout, fill and read modes, counters and original sharing restriction.

## Protocol

Synchronous scratch I/O errors are reported once in the affected `data` frame as `"cache_off_reason":"read_error"` or `"cache_off_reason":"write_error"` if the origin supplies the data. In every read mode a cache read error discards all bytes assembled for that request. The reader returns data only if the origin supplies the entire requested range. A background write error is reported by the command that collects it, as described above. Subsequent reads use the origin until a successful explicit cold restart or a new session. A checksum mismatch on a readable file invalidates the affected line and permits a fresh fill. Any origin error ends the request without a data frame. A stalled device that never reports an error is outside this experiment.

Standard input is a stream of LF- or CRLF-terminated ASCII records, at most 64 bytes per record including the line ending. Command names are case sensitive. Use unsigned decimal integers; the first sector is zero-based and the count is 1–128. Stdout is one flushed JSON object per line:

| Event | Meaning |
|---|---|
| `ready` | The reader holds the protected origin. `sectors`, `cache_bytes` and `mapping` describe the session. Both restart options report `"allow_cold_restart":true`. Only `--start-cache-off` reports `"cache_active":false` and defers creating the cache. |
| `cache_off` | The cache handle is released. Origin reads remain available. |
| `cache_on` | `"cold":true` confirms a fresh scratch file and empty cache. |
| `cache_on_rejected` | `not_stopped` leaves the active or pending state unchanged. `unavailable` leaves the cache off. |
| `fill_idle` | Background mode only. The session has no outstanding fill. Check for `cache_off_reason` on this response. |
| `data` | `lba` and `count` echo the request. `hex` contains exactly 512 bytes per sector, encoded in lowercase hex. `origin_reads` and `cache_read_attempts` are cumulative backend counters; a failed cache read or CRC mismatch can count as an attempt. |
| `closed` | `QUIT` or EOF at a record boundary closed the session before this frame was sent. |

A malformed, overflowing, partial or out-of-range request terminates with exit code 2. Startup and transport errors may also terminate the program; inspect stderr and the exit status. A failing request produces no successful data frame. Earlier complete responses remain valid. Consume only complete frames if the transport breaks. The interface has no write, FUA, flush or disk-publication operation.

## Verify

```powershell
cargo test --locked --offline -p cache-model --test file_block_cache read_stream_checks::
python -B experiments/file-block-cache/client-stdio/check_example.py $reader
```

The second command launches the actual executable on synthetic fixtures. It checks response bytes, origin sharing, destination ownership and cleanup, including termination of one of its own children. It tests both layouts, two scratch directories on the same volume, replacement of a stopped directory, occupied names and hard links. In the multi-process case it verifies that an inactive reader does not displace the active cache owner and must explicitly start cold when the name becomes free.

## Repeat the read comparison

Run the separate A/B check with Python 3.9 or later on Windows. Use the built reader from this revision and the same PowerShell variable as in [Run](#run).

```powershell
$report = python -I -B experiments/file-block-cache/client-stdio/check_example.py $reader --compare-reads | ConvertFrom-Json
$report.totals_per_mode
```

The check creates a 259-sector image with a fixed input hash. It compares `--coalesce-misses` with `--coalesce-reads` with budgets of 3, 8, 16, 17 and 64 slots, in both layouts and with synchronous or background fills. The `requested_slots` field describes the budget. The image has 33 addressable 4 KiB lines, so the 64-slot budget uses 33 slots. Each of the 20 pairs runs the same 84 requests, including one-time reads, unaligned ranges and two explicit cache stops and restarts. Background runs wait for each fill. Each response must match the original bytes. The number of origin reads and verified hit lines must also agree on every request. Extra cache attempts on even one request fail the comparison.

On Windows x64 with Rust 1.99.1 at `45a49dc`, both modes returned 42,168,320 bytes across 1,680 reads each. Origin reads stayed at 948 and the number of verified hit lines stayed at 6,115. Cache file read attempts fell from 6,115 to 3,140. The JSON includes every pair and its response hash. The comparison does not measure elapsed time, physical access counts or performance under concurrent foreground reads.
