# Host dependencies

2026-11-02. These are ordinary Cargo dependencies, not vendored source. This inventory does not grant a license for this repository; GOV01 remains pending. Do not copy third-party source/license terms into the original-code policy without its separate decision.

Direct exact pins: serde 1.0.229 (derive; typed structural decoding), serde_json 1.0.154 (JSON syntax; arbitrary_precision preserves numeric-token syntax independently of f64 representability). Official package metadata was checked with cargo info; sources are [Serde](https://github.com/serde-rs/serde) and [serde_json](https://github.com/serde-rs/json). Object-only, unsigned-token and required-nullable adapters are original small safe-Rust wrappers around serde, not a custom JSON tokenizer. Raw Value roundtrips are not used to erase duplicate keys.

| Package | Locked version | Metadata license |
|---|---|---|
| serde / serde_core / serde_derive | 1.0.229 | MIT OR Apache-2.0 |
| serde_json | 1.0.154 (`arbitrary_precision`, `raw_value`) | MIT OR Apache-2.0 |
| itoa | 1.0.18 | MIT OR Apache-2.0 |
| memchr | 2.8.3 | Unlicense OR MIT |
| proc-macro2 | 1.0.107 | MIT OR Apache-2.0 |
| quote | 1.0.47 | MIT OR Apache-2.0 |
| syn | 3.0.9 | MIT OR Apache-2.0 |
| unicode-ident | 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 |
| zmij | 1.0.23 | MIT |
| pulldown-cmark | 0.13.6 (default features disabled) | MIT |
| bitflags | 2.13.2 | MIT OR Apache-2.0 |
| unicase | 2.10.0 | MIT OR Apache-2.0 |

All 11 downloaded registry archive SHA-256 hashes were independently compared with Cargo.lock: 11/11 match. The package license notices remain in the downloaded dependencies. Distribution/notice assembly and original repository licensing remain GOV01/C08 responsibilities. This is not a complete legal or vulnerability audit. Cargo.lock and --locked constrain transitive versions; --offline is used after acquisition for local host tests. Our host crates forbid unsafe; that is not a claim that every upstream dependency contains no unsafe implementation.

F02 adds exactly pinned [pulldown-cmark](https://github.com/raphlinus/pulldown-cmark) 0.13.6, without optional HTML/getopts features, for CommonMark Link/Image events. Its two added transitives and all existing packages were checked via locked Cargo metadata. All 14 downloaded archive SHA-256 values match the final lockfile (14/14). serde_json's raw_value feature supports borrowed raw JSON fragments for duplicate-key/token-preserving planning validation; it adds no package and does not change the public product codec contracts. No upstream source is vendored.

## Ordinary-file cache experiment on Windows (2026-12-05)

The only new direct dependency is Windows-targeted and development-only: `fs-id = "=1.0.0"` (Zlib, archive SHA-256 `7e84b2d456a46e2c22b04e53d8ccb548fed80b29b41bb971679042cea3b26788`). It provides a safe API for `GetFileInformationByHandleEx(FileIdInfo)` on an existing file handle, with no path lookup or 64-bit fallback. The experiment compares the entire ID and volume serial number locally and propagates query errors. The core cache model and its ordinary dependencies do not depend on this adapter. Unix uses only the Rust standard library. See the [pinned upstream implementation](https://github.com/Rosy-iso/fs-id/blob/838673a16c176ab423dd07c43a3c7ab354b77b12/src/windows.rs) and [FILE_ID_INFO](https://learn.microsoft.com/en-us/windows/win32/api/winbase/ns-winbase-file_id_info).

The additional locked transitive packages are libc 0.2.191, wasi 0.11.1+wasi-snapshot-preview1, windows-sys 0.60.2, windows-targets 0.53.5, windows-link 0.2.1 and the eight windows-targets architecture packages at 0.53.1. The published license metadata for libc and the windows-* packages is MIT OR Apache-2.0; wasi declares Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT. The lock covers target-specific packages beyond those built on Windows x64. Previously locked registry packages retained their versions and checksums. All 28 registry archives were compared with the new lockfile. Populate a build cache with `cargo fetch --locked` before offline verification.
