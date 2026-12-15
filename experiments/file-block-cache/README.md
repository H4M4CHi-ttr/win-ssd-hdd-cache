# Ordinary-file clean read cache experiment

The integration tests exercise a write-invalidate cache with a 4 KiB line over temporary ordinary files. The origin remains authoritative. Opening a new session starts with no visible lines. A cache hit verifies the complete logical line before returning any requested bytes.

The Rust experiment's `FileCache::new` defaults to two slots (8 KiB). Use `FileCache::with_cache_bytes(origin, cache, bytes)` when opening a session to specify its cache extent. Budgets must consist of complete 4 KiB lines, from 4 KiB to 4 GiB. At the upper limit, 1,048,576 slots require up to 20 MiB of tag and checksum elements on x64. Two-way mode adds up to 512 KiB for replacement information, for a maximum of 20.5 MiB of requested element storage. A smaller origin needs only enough slots for its reachable blocks. Opening a session does not resize, truncate or trust the existing cache file. Successful fills may grow it on demand; all cache writes stay inside the configured extent. A different budget takes effect on a new, cold session. Supply distinct, caller-controlled local ordinary files. All session constructors compare the two open files before allocating slots or performing data I/O; cloned handles, independent opens and hard links to the same file are rejected. Unix compares device and inode from the open files. Windows uses the volume serial number and 128-bit file ID from the open handles. An OS query failure or a zero/unsupported file ID prevents starting the session. Paths, file size and contents are not used as proof of distinctness. The comparison applies to the supplied handles; it does not undo earlier truncation by a caller, establish exclusive access, or determine whether two files reside on the same physical disk.

The default mapping selects the physical slot by origin block number modulo slot count. For the optional comparison, call `FileCache::with_mapping(origin, cache, bytes, Mapping::TwoWayLru)`. The same data extent is partitioned into pairs of slots, with a final singleton for an odd count. The origin block selects its set by modulo; an empty way is preferred, then the least recently used way. Verified cache reads and published fills update this choice. A held fill retains the physical way selected at capture. Two-way mode uses up to one additional metadata byte per set (512 KiB at the experiment maximum), with no replacement metadata needed for a one-slot session.

During a normal multi-line sector read, a miss can select a slot whose tag covers a later part of the same request. In that case the reader returns the missing bytes from the origin and skips that fill. The later line still has to pass its full checksum when reached. With an 8 KiB cache, try `READ 16 1`, `READ 8 1`, then `READ 7 10` in the [Windows reader](client-stdio/README.md). The final 5,120-byte request takes one logical origin read and two verified hits in both layouts when the cache is intact. A subsequent overlapping write still invalidates the protected line.

An ordinary sector read covering two or more complete 4 KiB lines uses one logical origin read when every way in the affected sets is empty and no fill is pending. The existing 128-sector limit bounds that read to 64 KiB. A short or failed origin read publishes no part of the batch. Once all bytes arrive, each line uses the usual slot selection, checksum and best-effort cache write in order. The request can wrap the cache. By default, unaligned reads, occupied sets and pending fills keep the per-line path. This changes the logical origin read count reported by the Windows reader. It does not measure hardware commands or latency.

The mapping tests compare all returned bytes and actual origin file positions for two colliding lines, three competing lines and a permuted working set. Pairing slots can also make existing lines compete, so two-way placement is opt-in. To reproduce the comparison, run `cargo test --locked --offline -p cache-model --test file_block_cache mapping_checks:: -- --nocapture`.

The CRC input is the little-endian 64-bit origin block index, the little-endian 32-bit logical byte count and exactly that many source bytes. A successful, publishable fill sets a volatile CRC and block tag under the same exclusive borrow. On a mismatch or a cache read failure, the tag is cleared before reading the origin. A delayed fill invalidated by a write cannot publish, even if the checksum of the old data is internally consistent.

The slicing-by-8 CRC-32 calculation uses an 8 KiB table and one 32-bit checksum per slot. It detects accidental changes in the exercised cases; the test suite does not establish collision resistance, freshness of a matching stale entry, crash durability or performance on physical devices.

Run the portable experiment from the repository root with its pinned toolchain:

```text
cargo test --locked --offline -p cache-model --test file_block_cache
```

The ignored restart helper is started by its parent test. This target needs no WinSpd package, VM, raw device or new dependency.

For an opt-in Windows test that inspects the read buffer in a separate user-mode process, see the [private-pipe client readback experiment](client-readback/README.md).

## Consecutive misses in mixed reads

The [Windows reader](client-stdio/README.md#group-consecutive-misses) can opt in with `--coalesce-misses`. A normal read stops each origin run at the first resident tag. The reader checks that line's full CRC before using any requested bytes. A bad CRC invalidates the line and uses the existing origin fallback. A run cannot evict a later hit in the same request.

A run reads at most 16 lines (64 KiB) into a private buffer. It includes the unrequested parts of its first and last line for checksum and fill, and stops at the actual origin length. A misaligned request can touch 17 lines, which need at least two runs if all are missing. Only requested bytes enter the response. A short origin read fails the request without publishing any bytes of the incomplete run. Earlier completed synchronous runs can remain cached. Background mode submits a batch only after the whole foreground read succeeds.

Slot selection, line checksums and replacement order are still applied one line at a time. Pending test fills retain the original per-line path. A busy background worker, one-time reads, forced reads and a stopped cache keep their existing bypass behavior. Invalidation applies to all intersecting lines, including queued copies that have yet to become visible.

Run `cargo test --locked --offline -p cache-model --test file_block_cache coalesce -- --nocapture` for deterministic mixed reads, partial writes, blocked fills and error cases. The comparison checks both the returned bytes against an independent image and the final file and tag state against the default mode.

## Verified cache read runs

The [Windows reader](client-stdio/README.md#group-adjacent-cache-slots) can opt into `--coalesce-reads`. This includes miss grouping. The reader looks ahead up to 16 resident blocks for the longest prefix that occupies a continuous span of cache slots. Slots 0 and 2 alone require separate reads. Slots 0, 2, 1 can be read together and returned in logical order. A short final line must be the highest physical slot in a group to avoid reading its padding. The maximum read is 64 KiB, even when an unaligned request touches 17 lines.

Block number, logical length and the full line contents still enter each CRC. Only after every CRC in a group passes does the reader use that group and update replacement state in logical order. On a mismatch it invalidates the bad tags before another lookup. A reported cache read error, including a short read, switches to the protected origin for the complete request and drops all queued but unsubmitted work. Busy fills, forced reads, `READ-ONCE` and a stopped cache keep their previous paths.

When a verified run exactly matches the entire request and its slots are in logical order, the reader returns the cache-file buffer directly. This avoids one allocation and a copy of up to 64 KiB in the ordinary-file reader. Mixed reads, slices and permuted runs still assemble a separate reply. This change does not remove copies in the client transport or measure device performance.

Run `cargo test --locked --offline -p cache-model --test file_block_cache coalesce -- --nocapture`. The mixed workload compares all three modes over 1,792 requests with interleaved writes. It checks the bytes against an independent image, then compares tags, checksums, replacement choices and final files. It drains each background batch before the next operation. Separate failure tests inject a wrong prefix with a matching checksum to detect incomplete origin retries. They also cover origin failure, CRC damage outside the returned slice and an unaligned maximum request.

## Background fills over ordinary files

The [Windows reader](client-stdio/README.md#background-fills) has an opt-in `--background-fill` mode. The default is synchronous. On a miss, the foreground still reads the origin. A single worker can then write cache lines while the reader returns the origin data. This moves only the optional cache write off the response path.

The exclusive session borrow covers the origin sample and the handoff. One request can intersect at most 17 lines, so the worker owns at most 68 KiB of line payload. A batch reserves a physical slot at most once. A collision can skip a fill, and a resident line needed later in the request stays available for verification. The worker takes the existing cache file and private copies of the lines. While the transfer is outstanding, ordinary reads go directly to the origin. No second batch can start.

The first eligible miss reserves room for the remaining transfers, capped by the slot count and 17 lines. If the line list, private bytes or publication records cannot grow, the reader skips the entire optional batch for that request. No slot is evicted for that batch. A later request can try again. The tests force a capacity error at the final reservation without exhausting the host. This covers fill storage only. Memory for the origin result, response and worker startup is separate.

After a successful write the worker returns the file and empty buffers. The foreground reuses their capacity, publishes only the still-valid reservations in request order and clears the reservation list. Capacity can stay allocated between reads until the cache stops. An aborted read drops its unsent batch. Only new bytes enter a subsequent transfer, including a short final line.

When both `--coalesce-reads` and `--background-fill` are enabled, the worker reorders its own full lines in place by physical slot. Each uninterrupted run uses one logical file write of at most 64 KiB. An unaligned request can need a second write for the seventeenth line. A short final line is written separately at its own offset without padding. The foreground retains the original logical order for publication and replacement. Other modes keep the per-line writes.

Run `cargo test --locked --offline -p cache-model --test file_block_cache fill_run_checks:: -- --nocapture` to compare the calls to the file writer, the final bytes and visibility. A cold 64 KiB read into 16 slots produced one fill call in the combined mode and 16 in the other background modes. This comparison also covers wrapped placement in both layouts. One logical call can require multiple OS writes.

The foreground keeps the publication permissions. An overlapping write through the low-level experiment revokes the affected permissions before attempting any origin I/O. This also covers a completion already queued for collection. Only a successful whole batch can publish its remaining lines. On a cache write error the session drops all cache state and continues from the origin. Stopping revokes publication and waits for the worker before releasing the cache. A permanently stalled file operation can still delay shutdown.

Run `cargo test --locked --offline -p cache-model --test file_block_cache background_checks:: -- --nocapture`. The tests pause a worker before or after an ordinary file write, overwrite two intersecting lines in a disposable origin and compare returned bytes independently. The original copies really reach the cache file, but neither can hit. A third line stays eligible. Windows stream tests also check that the reader returns data while that write is held and that shutdown keeps the origin protected. The public reader remains read-only. These checks cover a host thread and synchronous file operations, leaving driver cancellation, DMA lifetime, hardware faults and performance open.

## Stop cache use while retaining the origin

`FileCache::stop_cache()` turns off hits and new fills. Synchronous requests hold the exclusive borrow until their result is ready. A pending test fill keeps its backing file and slot, loses permission to publish and makes the stop return `WouldBlock`. Its owner must call `complete_fill()` and check the result before requesting the stop again. Even a successful late cache write stays invisible. Once stopped, the cache file and per-slot metadata are released. Reads use the original handle, writes and barriers keep their origin semantics, and unsupported commands remain unsupported. Reopening creates a cold session.

The tests exercise an ordinary-file change through a second handle after the stop and compare the returned bytes with an independent image. A Windows sharing check verifies that the cache handle stays held through the delayed completion. The delay is controlled by the host test. These results leave real child I/O, cancellation, physical lease release and the product's pre-forward barrier open.

The Windows buffered reader requests the same stop on the first cache-file seek, read or write error, including an unexpected end of file. On a cache read error, all three read modes discard the partial reply, its hit count and any unsent fills. They reread the exact requested sector range from the origin in one logical read. This also applies if the earlier lines passed their CRCs. A short or failed origin read propagates the error. A failed fill keeps the successful origin result. The rest of the request and subsequent requests skip cache I/O. A complete line with an invalid CRC still follows the existing per-line repair policy. The lower-level caller-managed constructors retain per-line recovery by default. These paths handle reported errors. An I/O operation that never completes needs a separate solution.

The Windows stdio example also has an [explicit cold restart](client-stdio/README.md#restart-with-an-empty-cache) option. After all previous work has ended and the scratch file has been released, the reader can create a fresh backing while holding the same read-only origin. Failure preserves origin-only reads. The existing-file constructor offers no restart. This ordinary-file experiment does not establish physical device ownership or a Windows driver restart protocol.

The [polling stop](client-stdio/README.md#request-a-stop-during-a-fill) separates a stop request from release. The `stop_before_change` tests hold an actual worker before or after its file write. Two pending polls issue no origin change. A read can collect the worker's reply without resuming hits or fills. Only an explicit attempt after release invokes the test change. A separate case applies 513 bytes before returning an error and checks that the test caller never replays the operation. Run `cargo test --locked --offline -p cache-model --test file_block_cache stop_before_change` for these cases.

The negative control `an_unseen_origin_change` deliberately writes one byte through another handle to a temporary origin, outside the caller-managed cache. The old line still passes its CRC. This demonstrates why a stop helps only when a caller can intercept a change **before** it takes effect. It says nothing about which commands a particular Windows adapter accepts. The experiment continues to reject `Unmap`.

To [start without a scratch file](client-stdio/README.md#start-with-the-cache-off), pass `--start-cache-off` to the Windows reader. This lets an inactive reader serve origin data while a different reader owns the cache name. It must request a fresh cache explicitly after the other reader has released it.

## Buffered reads with a stable origin on Windows

Holding a read-only file handle alone does not prevent a different handle from writing the origin. A CRC over the cached copy cannot detect a change to the origin behind that copy.

For the caller-controlled local fixture directory, `buffered_read::BufferedReadSession::open_in(dir, cache_bytes, mapping)` opens the existing `origin.img` once for read access and requests only `FILE_SHARE_READ`. This same data handle stays in the cache for the entire session. A pre-existing data writer or a conflicting DELETE-access handle on the selected origin name prevents the session from starting. While it is active, independent write and DELETE-access opens on that name are denied. Opening a hard-link alias for data writes is also denied. A DELETE-access open on an alternate link can succeed; it is a separate directory entry and this session does not promise to preserve every name. The test records that access request without deleting or renaming an alias while the session is active. Compatible readers can still open the origin. The existing `cache.img` is opened for reading and writing with the same sharing flags, and the usual distinct-file check runs before any data is cached. A constructor error releases any handles acquired so far.

Use `read_sectors(first, count)` for ordinary buffered reads. Calling `stop_cache()` keeps the origin open under the same sharing restriction. Reopening starts cold and sees changes made after the preceding session ended. The session does not expose writes, FUA, flush or its underlying cache. The separate WinSpd experiment still uses its own barrier for FUA and shutdown flush. The original handle-based constructors keep their caller-managed coherence contract. This Windows sharing-mode experiment covers ordinary opens on controlled local files. It does not establish protection against writable mappings, raw I/O or filesystem/volume failures.

```text
cargo test --locked --offline -p cache-model --test file_block_cache buffered_read_checks:: -- --nocapture
```

The parent test starts its ignored helper as a second process. The helper probes independent write and delete opens without truncating or deleting by name. A post-release update writes one byte via an explicitly inherited fixture handle. See [Windows file sharing](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-createfilew) and [Rust OpenOptionsExt](https://doc.rust-lang.org/std/os/windows/fs/trait.OpenOptionsExt.html#tymethod.share_mode).

For a standalone consumer, see the [Windows buffered image reader](client-stdio/README.md). It serves multiple sector reads over standard input and output and uses a newly created scratch file for one session.
