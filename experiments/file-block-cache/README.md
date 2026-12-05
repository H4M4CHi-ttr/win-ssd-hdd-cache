# Ordinary-file clean read cache experiment

The integration tests exercise a write-invalidate cache with a 4 KiB line over temporary ordinary files. The origin remains authoritative. Opening a new session starts with no visible lines. A cache hit verifies the complete logical line before returning any requested bytes.

The Rust experiment's `FileCache::new` defaults to two slots (8 KiB). Use `FileCache::with_cache_bytes(origin, cache, bytes)` when opening a session to specify its cache extent. Budgets must consist of complete 4 KiB lines, from 4 KiB to 4 GiB. At the upper limit, 1,048,576 slots require up to 20 MiB of tag and checksum elements on x64. Two-way mode adds up to 512 KiB for replacement information, for a maximum of 20.5 MiB of requested element storage. A smaller origin needs only enough slots for its reachable blocks. Opening a session does not resize, truncate or trust the existing cache file. Successful fills may grow it on demand; all cache writes stay inside the configured extent. A different budget takes effect on a new, cold session. Supply distinct, caller-controlled local ordinary files. All session constructors compare the two open files before allocating slots or performing data I/O; cloned handles, independent opens and hard links to the same file are rejected. Unix compares device and inode from the open files. Windows uses the volume serial number and 128-bit file ID from the open handles. An OS query failure or a zero/unsupported file ID prevents starting the session. Paths, file size and contents are not used as proof of distinctness. The comparison applies to the supplied handles; it does not undo earlier truncation by a caller, establish exclusive access, or determine whether two files reside on the same physical disk.

The default mapping selects the physical slot by origin block number modulo slot count. For the optional comparison, call `FileCache::with_mapping(origin, cache, bytes, Mapping::TwoWayLru)`. The same data extent is partitioned into pairs of slots, with a final singleton for an odd count. The origin block selects its set by modulo; an empty way is preferred, then the least recently used way. Verified cache reads and published fills update this choice. A held fill retains the physical way selected at capture. Two-way mode uses up to one additional metadata byte per set (512 KiB at the experiment maximum), with no replacement metadata needed for a one-slot session.

The mapping tests compare all returned bytes and actual origin file positions for two colliding lines, three competing lines and a permuted working set. Pairing slots can also make existing lines compete, so two-way placement is opt-in. To reproduce the comparison, run `cargo test --locked --offline -p cache-model --test file_block_cache mapping_checks:: -- --nocapture`.

The CRC input is the little-endian 64-bit origin block index, the little-endian 32-bit logical byte count and exactly that many source bytes. A successful, publishable fill sets a volatile CRC and block tag under the same exclusive borrow. On a mismatch or a cache read failure, the tag is cleared before reading the origin. A delayed fill invalidated by a write cannot publish, even if the checksum of the old data is internally consistent.

The slicing-by-8 CRC-32 calculation uses an 8 KiB table and one 32-bit checksum per slot. It detects accidental changes in the exercised cases; the test suite does not establish collision resistance, freshness of a matching stale entry, crash durability or performance on physical devices.

Run the portable experiment from the repository root with its pinned toolchain:

```text
cargo test --locked --offline -p cache-model --test file_block_cache
```

The ignored restart helper is started by its parent test. This target needs no WinSpd package, VM, raw device or new dependency.

For an opt-in Windows test that inspects the read buffer in a separate user-mode process, see the [private-pipe client readback experiment](client-readback/README.md).
