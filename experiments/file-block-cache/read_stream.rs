//! Bounded stdio protocol for the Windows ordinary-file example.
use super::buffered_read::BufferedReadSession;
use super::{DEFAULT_CACHE_BYTES, Mapping};
use serde_json::json;
use std::ffi::OsString;
use std::io::{self, BufRead, Read, Write};
use std::path::Path;

const MAX_LINE: u64 = 64; // Includes LF (and CR when present).
const USAGE: &str = "buffered-image-reader --serve [CACHE_BYTES direct|two-way] [--cache-dir ABSOLUTE_DIR]\nReads origin.img in the current trusted local directory. Commands: READ LBA COUNT, READ-ONCE LBA COUNT, QUIT.";

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "invalid arguments or read command",
    )
}

fn decimal(text: &str) -> io::Result<u64> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return Err(invalid());
    }
    text.parse().map_err(|_| invalid())
}

fn emit(out: &mut impl Write, value: serde_json::Value) -> io::Result<()> {
    // Serialize before touching the transport; consumers accept only a complete LF-terminated frame.
    writeln!(out, "{value}")?;
    out.flush()
}

pub(crate) fn run(
    args: &[OsString],
    dir: &Path,
    mut input: impl BufRead,
    mut out: impl Write,
) -> io::Result<()> {
    if matches!(args, [help] if help == "--help") {
        return writeln!(out, "{USAGE}");
    }
    let (args, scratch_dir) = match args {
        [rest @ .., flag, path] if flag == "--cache-dir" => (rest, Some(Path::new(path))),
        _ => (args, None),
    };
    let (cache_bytes, mapping, name) = match args {
        [serve] if serve == "--serve" => (DEFAULT_CACHE_BYTES, Mapping::Direct, "direct"),
        [serve, size, layout] if serve == "--serve" => {
            let size = decimal(size.to_str().ok_or_else(invalid)?)?;
            match layout.to_str() {
                Some("direct") => (size, Mapping::Direct, "direct"),
                Some("two-way") => (size, Mapping::TwoWayLru, "two-way"),
                _ => return Err(invalid()),
            }
        }
        _ => return Err(invalid()),
    };
    let mut session =
        BufferedReadSession::open_with_scratch(dir, scratch_dir, cache_bytes, mapping)?;
    emit(
        &mut out,
        json!({"event":"ready","sectors":session.sectors(),"cache_bytes":cache_bytes,"mapping":name}),
    )?;

    let mut line = Vec::with_capacity(MAX_LINE as usize + 1);
    loop {
        line.clear();
        let len = input
            .by_ref()
            .take(MAX_LINE + 1)
            .read_until(b'\n', &mut line)?;
        if len == 0 {
            break;
        }
        if len as u64 > MAX_LINE || line.last() != Some(&b'\n') || !line.is_ascii() {
            return Err(invalid());
        }
        let text = std::str::from_utf8(&line).map_err(|_| invalid())?;
        let mut fields = text.split_ascii_whitespace();
        match (fields.next(), fields.next(), fields.next(), fields.next()) {
            (Some("QUIT"), None, None, None) => break,
            (Some(cmd @ ("READ" | "READ-ONCE")), Some(first), Some(count), None) => {
                let first = decimal(first)?;
                let count = u32::try_from(decimal(count)?).map_err(|_| invalid())?;
                let bytes = if cmd == "READ-ONCE" {
                    session.read_once(first, count)?
                } else {
                    session.read_sectors(first, count)?
                };
                let mut hex = String::with_capacity(bytes.len() * 2);
                const HEX: &[u8; 16] = b"0123456789abcdef";
                for byte in bytes {
                    hex.push(HEX[(byte >> 4) as usize] as char);
                    hex.push(HEX[(byte & 15) as usize] as char);
                }
                let counts = session.counts();
                emit(
                    &mut out,
                    json!({"event":"data","lba":first,"count":count,"hex":hex,
                    "origin_reads":counts.origin_reads,"cache_read_attempts":counts.cache_reads}),
                )?;
            }
            _ => return Err(invalid()),
        }
    }
    drop(session);
    emit(&mut out, json!({"event":"closed"}))
}
