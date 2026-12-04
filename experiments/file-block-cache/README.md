# Ordinary-file clean read cache experiment

The integration tests exercise a two-slot, write-invalidate cache with a 4 KiB line over temporary ordinary files. The origin remains authoritative. Opening a new session starts with no visible lines. A cache hit verifies the complete logical line before returning any requested bytes.

The CRC input is the little-endian 64-bit origin block index, the little-endian 32-bit logical byte count and exactly that many source bytes. A successful, publishable fill sets a volatile CRC and block tag under the same exclusive borrow. On a mismatch or a cache read failure, the tag is cleared before reading the origin. A delayed fill invalidated by a write cannot publish, even if the checksum of the old data is internally consistent.

The slicing-by-8 CRC-32 calculation uses an 8 KiB table and one 32-bit checksum per slot. It detects accidental changes in the exercised cases; the test suite does not establish collision resistance, freshness of a matching stale entry, crash durability or performance on physical devices.

Run the portable experiment from the repository root with its pinned toolchain:

```text
cargo test --locked --offline -p cache-model --test file_block_cache
```

The ignored restart helper is started by its parent test. This target needs no WinSpd package, VM, raw device or new dependency.

For an opt-in Windows test that inspects the read buffer in a separate user-mode process, see the [private-pipe client readback experiment](client-readback/README.md).
