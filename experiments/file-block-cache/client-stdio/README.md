# Read a fixture image from a separate process

This opt-in Windows Cargo example serves ordinary buffered reads from one protected session. It opens the existing `origin.img` in the process's **current working directory** for read access. Choose a trusted local directory you control and a nonempty ordinary image whose length is a multiple of 512 bytes. The final origin component cannot be a reparse point. This is not a validator for untrusted directory trees, remote drive mappings or changing ancestor links.

The reader creates `buffered-reader.tmp` exclusively in the current directory by default. With `--cache-dir`, it creates the file only in the selected directory. An existing entry, including a hard link to the origin, makes startup fail. The newly created handle is passed straight to the cache with Windows delete-on-close; the program does not remove a file later by its name. The previous experiment's `cache.img` is not used. Only the scratch directory needs to permit file creation. A missing, occupied or unusable destination makes startup fail before `ready`. The reader never creates a directory or retries in another location.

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

## Protocol

Standard input is a stream of LF- or CRLF-terminated ASCII records, at most 64 bytes per record including the line ending. Command names are case sensitive. Use unsigned decimal integers; the first sector is zero-based and the count is 1–128. Stdout is one flushed JSON object per line:

| Event | Meaning |
|---|---|
| `ready` | The guarded origin and fresh cache are open. `sectors`, `cache_bytes` and `mapping` describe the session. |
| `data` | `lba` and `count` echo the request. `hex` contains exactly 512 bytes per sector, encoded in lowercase hex. `origin_reads` and `cache_read_attempts` are cumulative backend counters; a failed cache read or CRC mismatch can count as an attempt. |
| `closed` | `QUIT` or EOF at a record boundary closed the session before this frame was sent. |

A malformed, overflowing, partial or out-of-range request terminates with exit code 2. Startup and transport errors may also terminate the program; inspect stderr and the exit status. A failing request produces no successful data frame. Earlier complete responses remain valid. Consume only complete frames if the transport breaks. The interface has no write, FUA, flush or disk-publication operation.

## Verify

```powershell
cargo test --locked --offline -p cache-model --test file_block_cache read_stream_checks::
python -B experiments/file-block-cache/client-stdio/check_example.py $reader
```

The second command launches the actual executable, uses only new synthetic fixtures, compares response bytes with the original image, and checks origin sharing, fresh-name refusal, cleanup and both cache mappings. It terminates one of its own child processes to check handle cleanup on exit. It also checks two scratch destinations on the same test volume, an occupied destination, readback from the original directory, and preservation of pre-existing entries. These are local ordinary-file results.
