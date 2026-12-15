//! Bounded stdio protocol for the Windows ordinary-file example.
use super::buffered_read::{BufferedReadSession, Startup};
use super::{Counts, DEFAULT_CACHE_BYTES, Mapping};
use serde_json::json;
use std::ffi::OsString;
use std::io::{self, BufRead, Read, Write};
use std::path::Path;

const MAX_LINE: u64 = 64; // Includes LF (and CR when present).
const USAGE: &str = "buffered-image-reader --serve [CACHE_BYTES direct|two-way] [--background-fill] [--coalesce-misses|--coalesce-reads] [--allow-cold-restart|--start-cache-off] [--cache-dir ABSOLUTE_DIR]\nReads origin.img in the current trusted local directory. Commands: READ LBA COUNT, READ-ONCE LBA COUNT, CACHE-OFF, QUIT. Background mode also accepts WAIT-FILL and TRY-CACHE-OFF. --start-cache-off defers scratch creation. Both restart options allow CACHE-ON after a complete stop.";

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

fn report_error(frame: &mut serde_json::Value, before: Counts, after: Counts) {
    if after.cache_read_errors != before.cache_read_errors {
        frame["cache_off_reason"] = json!("read_error");
    } else if after.cache_write_errors != before.cache_write_errors {
        frame["cache_off_reason"] = json!("write_error");
    }
}

pub(crate) fn run(
    args: &[OsString],
    dir: &Path,
    input: impl BufRead,
    mut out: impl Write,
) -> io::Result<()> {
    if matches!(args, [help] if help == "--help") {
        return writeln!(out, "{USAGE}");
    }
    let (args, scratch_dir) = match args {
        [rest @ .., flag, path] if flag == "--cache-dir" => (rest, Some(Path::new(path))),
        _ => (args, None),
    };
    let (args, startup) = match args {
        [rest @ .., flag] if flag == "--allow-cold-restart" => (rest, Startup::Restartable),
        [rest @ .., flag] if flag == "--start-cache-off" => (rest, Startup::Off),
        _ => (args, Startup::Active),
    };
    let (args, grouping) = match args {
        [rest @ .., flag] if flag == "--coalesce-reads" => (rest, super::ReadGrouping::Reads),
        [rest @ .., flag] if flag == "--coalesce-misses" => (rest, super::ReadGrouping::Misses),
        _ => (args, super::ReadGrouping::Default),
    };
    let (args, background) = match args {
        [rest @ .., flag] if flag == "--background-fill" => (rest, true),
        _ => (args, false),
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
        BufferedReadSession::open_with_scratch(dir, scratch_dir, cache_bytes, mapping, startup)?;
    let mut ready = json!({"event":"ready","sectors":session.sectors(),"cache_bytes":cache_bytes,"mapping":name});
    if background {
        session.enable_background()?;
        ready["background_fill"] = json!(true);
    }
    match grouping {
        super::ReadGrouping::Default => {}
        super::ReadGrouping::Misses => session.enable_miss_coalescing(),
        super::ReadGrouping::Reads => {
            session.enable_read_coalescing();
            ready["coalesce_hits"] = json!(true);
        }
    }
    if grouping != super::ReadGrouping::Default {
        ready["coalesce_misses"] = json!(true);
    }
    if session.restart_allowed() {
        ready["allow_cold_restart"] = json!(true);
    }
    if startup == Startup::Off {
        ready["cache_active"] = json!(false);
    }
    emit(&mut out, ready)?;
    serve(session, input, out)
}

pub(super) fn serve(
    mut session: BufferedReadSession,
    mut input: impl BufRead,
    mut out: impl Write,
) -> io::Result<()> {
    let background = session.background_requested();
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
            (Some(cmd @ ("CACHE-OFF" | "TRY-CACHE-OFF")), None, None, None)
                if cmd == "CACHE-OFF" || background =>
            {
                let before = session.counts();
                let event = if cmd == "CACHE-OFF" {
                    session.stop_cache()?;
                    "cache_off"
                } else if session.try_stop_cache() {
                    "cache_off"
                } else {
                    "cache_draining"
                };
                let mut frame = json!({"event":event});
                report_error(&mut frame, before, session.counts());
                emit(&mut out, frame)?;
            }
            (Some("CACHE-ON"), None, None, None) if session.restart_allowed() => {
                let frame = match session.restart_cache() {
                    Ok(true) => json!({"event":"cache_on","cold":true}),
                    Ok(false) => json!({"event":"cache_on_rejected","reason":"not_stopped"}),
                    Err(_) => json!({"event":"cache_on_rejected","reason":"unavailable"}),
                };
                emit(&mut out, frame)?;
            }
            (Some("WAIT-FILL"), None, None, None) if background => {
                let before = session.counts();
                session.wait_fill();
                let mut frame = json!({"event":"fill_idle"});
                report_error(&mut frame, before, session.counts());
                emit(&mut out, frame)?;
            }
            (Some(cmd @ ("READ" | "READ-ONCE")), Some(first), Some(count), None) => {
                let first = decimal(first)?;
                let count = u32::try_from(decimal(count)?).map_err(|_| invalid())?;
                let before = session.counts();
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
                let mut frame = json!({"event":"data","lba":first,"count":count,"hex":hex,
                    "origin_reads":counts.origin_reads,"cache_read_attempts":counts.cache_reads});
                if background {
                    frame["fill_pending"] = json!(session.fill_pending());
                    if counts.fill_allocation_skips != before.fill_allocation_skips {
                        frame["fill_skipped"] = json!("allocation");
                    }
                }
                if session.coalesces_hits() {
                    frame["cache_hit_lines"] = json!(counts.cache_hit_lines);
                }
                report_error(&mut frame, before, counts);
                emit(&mut out, frame)?;
            }
            _ => return Err(invalid()),
        }
    }
    let mut closed = json!({"event":"closed"});
    if background {
        let before = session.counts();
        session.stop_cache()?;
        report_error(&mut closed, before, session.counts());
    }
    drop(session);
    emit(&mut out, closed)
}
