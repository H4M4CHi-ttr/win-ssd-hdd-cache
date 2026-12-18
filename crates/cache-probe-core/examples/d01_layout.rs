//! Offline D01 inventory for the 64 MiB layout and NTFS fixtures.
//! A complete ledger is still unqualified. No media, ETW or caller inference.
#![forbid(unsafe_code)]

#[path = "d01_layout/clock.rs"]
mod clock;

#[path = "d01_open/mod.rs"]
mod direct_open;

#[path = "d01_open/topology.rs"]
mod topology;

#[path = "d01_open/parent.rs"]
mod parent;

use cache_capture_core::{Operation, Submission};
use cache_probe_core::{Command, MAX_ARCHIVE_BYTES, Record, audit_archive, decode_archive};
use cache_types::range::{ByteRange, LineSize, checked_range, line_span};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, Read, Write},
    process::ExitCode,
};

const LU_BYTES: u64 = 64 << 20;
const BEGIN: u64 = 56 << 20;
const END: u64 = 60 << 20;
const MARKER_BYTES: u64 = 4096;
const SECTOR_BYTES: u64 = 512;

type Pair = (Record, Record);

// The caller supplies disk-relative bytes verified separately in this run.
// Membership says nothing about who issued a WRITE or whether data changed.
struct Window {
    markers: [u64; 2],
    former: Option<ByteRange>,
    partition: Option<ByteRange>,
}

fn parse_window(args: &[std::ffi::OsString]) -> Result<Option<Window>, &'static str> {
    let bad = if args.first().is_some_and(|s| s == "--partition-window") {
        "D01_INVALID_PARTITION_WINDOW"
    } else {
        "D01_INVALID_FILE_WINDOW"
    };
    let number = |s: &std::ffi::OsString| {
        s.to_str()
            .filter(|v| v.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|n| *n <= LU_BYTES && n.is_multiple_of(MARKER_BYTES))
            .ok_or(bad)
    };
    let range = |start: &std::ffi::OsString, length: &std::ffi::OsString| {
        let r = checked_range(number(start)?, number(length)?, LU_BYTES).map_err(|_| bad)?;
        (r.start != r.end).then_some(r).ok_or(bad)
    };
    if args.is_empty() {
        return Ok(None);
    }
    let (markers, former, rest) = match args {
        [flag, first, last, data, len, tail @ ..] if flag == "--file-window" => (
            [number(first)?, number(last)?],
            Some(range(data, len)?),
            tail,
        ),
        _ => ([BEGIN, END], None, args),
    };
    let partition = match rest {
        [] => None,
        [flag, offset, len] if flag == "--partition-window" => Some(range(offset, len)?),
        _ => return Err(bad),
    };
    if let Some(p) = partition
        && (p.start == 0 || former.is_some_and(|f| f.start < p.start || f.end > p.end))
    {
        return Err("D01_INVALID_PARTITION_WINDOW");
    }
    // Partition-only probes reserve the two raw marker blocks outside the
    // partition. File markers may live in the filesystem, outside its test data.
    let protected = former.or(partition).ok_or(bad)?;
    if markers[0] == markers[1]
        || markers.iter().any(|&m| {
            m + MARKER_BYTES > LU_BYTES || (m < protected.end && protected.start < m + MARKER_BYTES)
        })
    {
        return Err(bad);
    }
    Ok(Some(Window {
        markers,
        former,
        partition,
    }))
}

fn marker(pairs: &[Pair], offset: u64) -> Option<(u64, u64)> {
    let mut result = None;
    for (submit, done) in pairs {
        let s = submit.submission()?;
        if !matches!(s.major(), 3 | 4) {
            continue;
        }
        let range = s.range()?;
        let end = range.offset().checked_add(range.length())?;
        if range.length() == 0 || end > LU_BYTES {
            return None;
        }
        if range.offset() >= offset + MARKER_BYTES || end <= offset {
            continue;
        }
        if result.is_some()
            || (s.major(), s.minor()) != (3, 0)
            || (range.offset(), range.length()) != (offset, MARKER_BYTES)
            || done.status() != Some(0)
            || done.information() != Some(MARKER_BYTES)
        {
            return None;
        }
        result = Some((submit.seq(), done.seq()));
    }
    result
}

// Use the lifetime of both markers, not just submission order. In particular,
// an I/O that starts during the final READ does not belong to the inner span.
fn phase(s: u64, c: u64, begin: (u64, u64), end: (u64, u64)) -> &'static str {
    if (s, c) == begin {
        "begin"
    } else if (s, c) == end {
        "end"
    } else if c < begin.0 {
        "before"
    } else if s > end.1 {
        "after"
    } else if s > begin.1 && c < end.0 {
        "inside"
    } else if s < begin.1 && c > end.0 {
        "overlaps_both"
    } else if s < begin.1 {
        "overlaps_begin"
    } else {
        "overlaps_end"
    }
}

fn partition_relative(part: ByteRange, left: u64, right: u64) -> Result<Value, &'static str> {
    let offset = left - part.start;
    let length = right - left;
    let mut spans = json!({});
    for (bytes, size) in [
        ("4096", LineSize::K4),
        ("8192", LineSize::K8),
        ("16384", LineSize::K16),
        ("32768", LineSize::K32),
        ("65536", LineSize::K64),
    ] {
        let span = line_span(offset, length, part.end - part.start, size)
            .map_err(|_| "D01_INVALID_PARTITION_WINDOW")?;
        spans[bytes] = json!({"first":span.first, "count":span.count});
    }
    Ok(json!({"offset":offset,"length":length,"line_spans":spans}))
}

// A projection onto the verified partition, not permission to discard the
// rest of a crossing WRITE. Use the submitted length even on partial failure.
fn partition_write(part: ByteRange, start: u64, stop: u64) -> Result<Value, &'static str> {
    let left = start.max(part.start);
    let right = stop.min(part.end);
    let relation = if left >= right {
        "outside"
    } else if left == start && right == stop {
        "inside"
    } else {
        "crossing"
    };
    let hits = |s| start < s + SECTOR_BYTES && stop > s;
    let mut result = json!({
        "relation":relation, "lba0":hits(0),
        "first_sector":hits(part.start), "last_sector":hits(part.end - SECTOR_BYTES),
        "intersection":null
    });
    if left < right {
        result["intersection"] = partition_relative(part, left, right)?;
    }
    Ok(result)
}

fn checked_history(bytes: &[u8]) -> Result<(cache_probe_core::Archive, Value), &'static str> {
    let audit = audit_archive(bytes).map_err(|e| e.code())?;
    if !audit.terminal_received() || !audit.retained_records_reconciled() {
        return Err("D01_INCOMPLETE_HISTORY");
    }
    let archive = decode_archive(bytes).map_err(|e| e.code())?;
    let native = serde_json::from_str(&audit.to_json()).map_err(|_| "D01_AUDIT_ENCODING")?;
    Ok((archive, native))
}

// Only for a reconciled, loss-free capture from the P04 wrapper. After a
// command, drained + queued counts the produced prefix, including records
// delivered by a later DRAIN. It is not the population of the device stack.
fn stop_boundary(bytes: &[u8]) -> Result<Value, &'static str> {
    let (archive, native) = checked_history(bytes)?;
    let mut report = recording_boundaries(&archive)?;
    report["native"] = native;
    Ok(report)
}

fn recording_boundaries(archive: &cache_probe_core::Archive) -> Result<Value, &'static str> {
    let bad = "D01_STOP_INCONSISTENT";
    let mut records = archive.frames().iter().flat_map(|f| f.records());
    let mut pending = BTreeSet::new();
    let (mut drained, mut produced) = (0usize, 0usize);
    let (mut peak_tracked, mut peak_queued) = (0usize, 0usize);
    let mut next_id = 1u64;
    let mut first_closed = None;
    let mut stop = None;
    for frame in archive.frames() {
        // The wrapper holds StateLock across the entire pop loop and the
        // header snapshot. No new record can arrive between two pops.
        let returned = frame.records().len();
        let before_pop = returned + frame.queued_records() as usize;
        if before_pop > 256 || returned != before_pop.min(frame.maximum() as usize) {
            return Err(bad);
        }
        peak_queued = peak_queued.max(before_pop);
        let cut = drained + before_pop;
        drained += returned;
        if cut < produced || cut > archive.record_count() {
            return Err(bad);
        }
        for _ in produced..cut {
            let record = records.next().ok_or(bad)?;
            let id = record.request_id();
            if record.submission().is_some() {
                if first_closed.is_some() || pending.len() >= 64 || id != next_id {
                    return Err(bad);
                }
                // Starts at one in win_cache_p04_init. The archive record
                // bound rules out exhaustion in a complete, loss-free run.
                next_id += 1;
                pending.insert(id);
                peak_tracked = peak_tracked.max(pending.len());
            } else if !pending.remove(&id) {
                return Err(bad);
            }
        }
        produced = cut;
        if pending.len() != frame.active_contexts() as usize
            || (frame.observer_state() == 2 && pending.is_empty())
        {
            return Err(bad);
        }
        if frame.observer_state() != 1 {
            let sample = || {
                json!({
                    "call": frame.call_id().to_string(),
                    "drained": drained,
                    "produced": produced,
                    "pending": pending.iter().map(u64::to_string).collect::<Vec<_>>(),
                })
            };
            first_closed.get_or_insert_with(sample);
            if frame.command() == Command::Stop {
                stop.get_or_insert_with(sample);
            }
        }
    }
    if records.next().is_some() || !pending.is_empty() {
        return Err(bad);
    }
    Ok(json!({
        "peak_queued": peak_queued,
        "peak_tracked": peak_tracked,
        "first_closed": first_closed.ok_or(bad)?,
        "stop": stop.ok_or(bad)?,
    }))
}

// Compare the entire ordered observation stream before pairing or applying
// marker windows. Frame boundaries and session envelopes are not records.
fn compare(left: &[u8], right: &[u8]) -> Result<Value, &'static str> {
    let (a, left_report) = checked_history(left)?;
    let (b, right_report) = checked_history(right)?;
    let prefix = a
        .frames()
        .iter()
        .flat_map(|f| f.records())
        .zip(b.frames().iter().flat_map(|f| f.records()))
        .take_while(|(x, y)| x == y)
        .count();
    Ok(json!({
        "left": left_report, "right": right_report,
        "same_archive_bytes": left == right,
        "common_prefix": prefix,
        "equal_records": prefix == a.record_count() && prefix == b.record_count()
    }))
}

// Native order only. This cannot identify the issuing thread, bind an app
// timestamp, tell which bytes were returned or prove a causal relationship.
fn full_transfer(pair: &Pair, range: ByteRange) -> bool {
    let (record, done) = pair;
    let length = range.end - range.start;
    record
        .submission()
        .and_then(|s| s.range())
        .is_some_and(|r| (r.offset(), r.length()) == (range.start, length))
        && done.status() == Some(0)
        && done.information() == Some(length)
}

fn paired_requests(archive: &cache_probe_core::Archive) -> Result<Vec<Pair>, &'static str> {
    let mut submissions = Vec::new();
    let mut completions = BTreeMap::new();
    for &record in archive.frames().iter().flat_map(|f| f.records()) {
        if record.submission().is_some() {
            submissions.push(record);
        } else {
            completions.insert(record.request_id(), record);
        }
    }
    submissions
        .into_iter()
        .map(|s| {
            completions
                .remove(&s.request_id())
                .map(|c| (s, c))
                .ok_or("D01_INCOMPLETE_HISTORY")
        })
        .collect()
}

fn pair_row(record: Record, done: Record, submit: Submission) -> Value {
    json!({
        "id":record.request_id().to_string(),
        "submit":record.seq(),"completion":done.seq(),
        "major":submit.major(),"minor":submit.minor(),"stack_flags":submit.flags(),
        "control":submit.control_code(),"status":done.status()
    })
}

// No marker or caller is implied. A public IOCTL's encoded access field
// is neither the handle's granted access nor a classification of its effects.
fn other_requests(bytes: &[u8]) -> Result<Value, &'static str> {
    let (archive, native) = checked_history(bytes)?;
    let mut report = recording_boundaries(&archive)?;
    let pairs = paired_requests(&archive)?;
    let mut other = Vec::new();
    for &(record, done) in &pairs {
        let submit = record.submission().ok_or("D01_INCOMPLETE_HISTORY")?;
        if submit.operation() == Operation::Other {
            let mut row = pair_row(record, done, submit);
            row["access_bits"] = json!(submit.control_code().map(|code| (code >> 14) & 3));
            other.push(row);
        }
    }
    report["native"] = native;
    report["pair_count"] = json!(pairs.len());
    report["other"] = Value::Array(other);
    Ok(report)
}

fn inspect(bytes: &[u8], window: Option<Window>) -> Result<Value, &'static str> {
    inspect_with_clock(bytes, window, None)
}

fn inspect_with_clock(
    bytes: &[u8],
    window: Option<Window>,
    clock_data: Option<&[u8]>,
) -> Result<Value, &'static str> {
    let (archive, native) = checked_history(bytes)?;
    let pairs = paired_requests(&archive)?;
    let offsets = window.as_ref().map_or([BEGIN, END], |w| w.markers);
    let begin = marker(&pairs, offsets[0]).ok_or("D01_AMBIGUOUS_BEGIN")?;
    let end = marker(&pairs, offsets[1]).ok_or("D01_AMBIGUOUS_END")?;
    if begin.1 >= end.0 {
        return Err("D01_MARKER_ORDER");
    }
    let mut rows = Vec::with_capacity(pairs.len());
    let mut writes = Vec::new();
    let mut reads = Vec::new();
    let file_window = window.as_ref().is_some_and(|w| w.former.is_some());
    let mut other = Vec::new();
    for pair in &pairs {
        let (record, done) = *pair;
        let submit = record.submission().ok_or("D01_INCOMPLETE_HISTORY")?;
        // A code alone cannot determine what changed. Include the entire
        // history, even for failed requests or ones outside the markers.
        if file_window && submit.operation() == Operation::Other {
            other.push(record.request_id().to_string());
        }
        let mut row = pair_row(record, done, submit);
        row["phase"] = json!(phase(record.seq(), done.seq(), begin, end));
        row["offset"] = json!(submit.range().map(|r| r.offset()));
        row["length"] = json!(submit.range().map(|r| r.length()));
        row["information"] = json!(done.information());
        // marker() already checked all READ/WRITE ranges. Include failed
        // attempts and requests outside or straddling either time boundary.
        if let Some(w) = &window
            && matches!(submit.operation(), Operation::Read | Operation::Write)
        {
            let range = submit.range().ok_or("D01_UNKNOWN_IO_RANGE")?;
            let start = range.offset();
            let stop = start + range.length();
            if let Some(former) = w.former
                && start < former.end
                && stop > former.start
            {
                if submit.operation() == Operation::Read {
                    reads.push(pair);
                } else {
                    writes.push(pair);
                }
            }
            if let Some(part) = w.partition
                && submit.operation() == Operation::Write
            {
                row["partition"] = partition_write(part, start, stop)?;
            }
        }
        rows.push(row);
    }
    let mut report = json!({"native":native,"marker_offsets":offsets,"pairs":rows});
    if let Some(w) = window {
        if let Some(former) = w.former {
            // Test uniqueness across the entire recording, including failed
            // and late I/O. Keep the full lists even when the pair is held.
            let ordered = match (writes.as_slice(), reads.as_slice()) {
                ([write], [read])
                    if other.is_empty()
                        && full_transfer(write, former)
                        && full_transfer(read, former)
                        && begin.1 < write.0.seq()
                        && write.1.seq() < read.0.seq()
                        && read.1.seq() < end.0
                        && recording_boundaries(&archive).is_ok() =>
                {
                    Some((*write, *read))
                }
                _ => None,
            };
            if let Some(data) = clock_data {
                report["readback_clock"] = clock::compare(data, &archive, &pairs, &w, ordered);
            }
            let ordered = ordered.map(|(write,read)| {
                json!({"write":write.0.request_id().to_string(),"read":read.0.request_id().to_string()})
            });
            let ids = |group: &[&Pair]| {
                group
                    .iter()
                    .map(|p| p.0.request_id().to_string())
                    .collect::<Vec<_>>()
            };
            report["file_window"] = json!({
                "offset":former.start, "length":former.end-former.start,
                "overlapping_write_ids":ids(&writes), "overlapping_read_ids":ids(&reads),
                "other_request_ids":other, "ordered_write_read":ordered
            });
            if let Some(part) = w.partition {
                report["file_window"]["partition_relative"] =
                    partition_relative(part, former.start, former.end)?;
            }
        }
        if let Some(part) = w.partition {
            report["partition_window"] = json!({
                "offset":part.start, "length":part.end-part.start,
                "logical_sector_bytes":SECTOR_BYTES
            });
        }
    }
    Ok(report)
}

fn split_input(
    mut reader: impl Read,
    size: &std::ffi::OsStr,
) -> Result<(Vec<u8>, Vec<u8>), &'static str> {
    let bad = "D01_INVALID_ARCHIVE_SPLIT";
    let n = size
        .to_str()
        .filter(|s| s.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|n| (1..=MAX_ARCHIVE_BYTES).contains(n))
        .ok_or(bad)?;
    let mut a = vec![0; n];
    reader.read_exact(&mut a).map_err(|_| bad)?;
    let mut b = Vec::new();
    reader
        .take(MAX_ARCHIVE_BYTES as u64 + 1)
        .read_to_end(&mut b)
        .map_err(|_| "D01_INPUT_IO")?;
    Ok((a, b))
}

fn compare_input(reader: impl Read, size: &std::ffi::OsStr) -> Result<Value, &'static str> {
    let (a, b) = split_input(reader, size)?;
    compare(&a, &b)
}

fn run() -> Result<(), &'static str> {
    let args = std::env::args_os().skip(1).take(11).collect::<Vec<_>>();
    let report = if matches!(args.as_slice(), [flag] if flag=="--parent-create") {
        parent::inspect(io::stdin().lock())?
    } else if matches!(args.as_slice(), [flag] if flag=="--open-topology") {
        topology::inspect(io::stdin().lock())?
    } else if matches!(args.as_slice(), [flag] if flag=="--open-issuer") {
        direct_open::issuer(io::stdin().lock())?
    } else if matches!(args.as_slice(), [flag] if flag=="--direct-open") {
        direct_open::analyze(io::stdin().lock())?
    } else if let [flag, split] = args.as_slice()
        && flag == "--compare-records"
    {
        compare_input(io::stdin().lock(), split)?
    } else if let [flag, split, rest @ ..] = args.as_slice()
        && flag == "--readback-clock"
    {
        let window = parse_window(rest)?.ok_or("D01_INVALID_FILE_WINDOW")?;
        if !window
            .former
            .is_some_and(|f| f.end - f.start == MARKER_BYTES)
        {
            return Err("D01_INVALID_FILE_WINDOW");
        }
        let (input, metadata) = split_input(io::stdin().lock(), split)?;
        if metadata.len() > MAX_ARCHIVE_BYTES {
            return Err("D01_CLOCK_INPUT_TOO_LARGE");
        }
        inspect_with_clock(&input, Some(window), Some(&metadata))?
    } else {
        let boundary = matches!(args.as_slice(), [flag] if flag == "--stop-boundary");
        let other = matches!(args.as_slice(), [flag] if flag == "--other-requests");
        let window = if boundary || other {
            None
        } else {
            parse_window(&args)?
        };
        let mut input = Vec::new();
        io::stdin()
            .lock()
            .take(MAX_ARCHIVE_BYTES as u64 + 1)
            .read_to_end(&mut input)
            .map_err(|_| "D01_INPUT_IO")?;
        if boundary {
            stop_boundary(&input)?
        } else if other {
            other_requests(&input)?
        } else {
            inspect(&input, window)?
        }
    };
    writeln!(io::stdout().lock(), "{report}").map_err(|_| "D01_OUTPUT_IO")
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::from(4),
        Err(code) => {
            eprintln!("{code}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
#[path = "../tests/common/mod.rs"]
mod common;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::{archive, frames, set32, set64};

    // Four pairs, in order of submission. The last control straddles the end
    // READ's completion. Its status is not the end marker's status.
    fn fixture() -> Vec<u8> {
        let mut f = frames();
        let mut drain = f[1][..144].to_vec();
        let mut read = f[1][144..240].to_vec();
        let mut done = f[1][240..].to_vec();
        set64(&mut read, 48, BEGIN);
        set64(&mut read, 56, 4096);
        set64(&mut done, 72, 4096);
        let mut write = read.clone();
        set32(&mut write, 24, 4);
        set64(&mut write, 48, 0);
        set64(&mut write, 56, 512);
        let mut wrote = done.clone();
        set64(&mut wrote, 72, 512);
        let mut end = read.clone();
        set64(&mut end, 48, END);
        let mut ctl = vec![0; 96];
        set32(&mut ctl, 16, 1);
        set32(&mut ctl, 24, 14);
        set32(&mut ctl, 36, 1);
        set32(&mut ctl, 44, 0x002d1190);
        let mut failed = vec![0; 96];
        set32(&mut failed, 16, 2);
        set32(&mut failed, 64, 0xc0000010);
        for (seq, (id, mut r)) in [
            (1, read),
            (1, done.clone()),
            (2, write),
            (2, wrote),
            (3, end),
            (4, ctl),
            (3, done),
            (4, failed),
        ]
        .into_iter()
        .enumerate()
        {
            set64(&mut r, 0, seq as u64);
            set64(&mut r, 8, id);
            drain.extend(r);
        }
        set32(&mut drain, 16, 144 + 96 * 8);
        set32(&mut drain, 24, 8);
        f[1] = drain;
        for frame in &mut f[1..] {
            set64(frame, 80, 8);
            set64(frame, 96, 8);
        }
        archive(&f, true)
    }

    // Hand-built samples. The same READ pair can be delivered after STOP
    // even when the producer completed it before STOP.
    fn queued_at_stop(produced: u32, active: u32) -> Vec<Vec<u8>> {
        let mut f = frames();
        f.swap(1, 2);
        set64(&mut f[1], 48, 2);
        set32(&mut f[1], 56, if active == 0 { 3 } else { 2 });
        set32(&mut f[1], 64, active);
        set32(&mut f[1], 68, produced);
        set64(&mut f[1], 80, u64::from(produced));
        set64(&mut f[1], 96, 0);
        set64(&mut f[2], 48, 3);
        set32(&mut f[2], 56, 3);
        f
    }

    #[test]
    fn stop_boundary_uses_the_produced_prefix_not_drain_arrival() {
        let complete = stop_boundary(&archive(&queued_at_stop(2, 0), true)).unwrap();
        let pending = stop_boundary(&archive(&queued_at_stop(1, 1), true)).unwrap();
        for report in [&complete, &pending] {
            assert_eq!(report["stop"]["call"], "2");
            assert_eq!(report["stop"]["drained"], 0);
            assert_eq!(report["native"]["coverage_verified"], false);
            assert_eq!(report["native"]["verdict"], "unqualified");
        }
        assert_eq!(complete["stop"]["produced"], 2);
        assert_eq!(complete["stop"]["pending"], json!([]));
        assert_eq!(pending["stop"]["produced"], 1);
        assert_eq!(pending["stop"]["pending"], json!(["1"]));
    }

    #[test]
    fn stop_boundary_separates_lifecycle_close_from_acknowledged_stop() {
        let mut f = queued_at_stop(2, 0);
        let mut status = queued_at_stop(1, 1)[1].clone();
        set32(&mut status, 28, 2);
        f.insert(1, status);
        set64(&mut f[2], 48, 3);
        set64(&mut f[3], 48, 4);
        let report = stop_boundary(&archive(&f, true)).unwrap();
        assert_eq!(report["first_closed"]["call"], "2");
        assert_eq!(report["first_closed"]["pending"], json!(["1"]));
        assert_eq!(report["stop"]["call"], "3");
        assert_eq!(report["stop"]["pending"], json!([]));
        assert!(stop_boundary(&archive(&f, false)).is_err());
    }

    #[test]
    fn stop_boundary_rejects_impossible_coherent_counts() {
        for (produced, active) in [(2, 1), (1, 0), (0, 0)] {
            let bytes = archive(&queued_at_stop(produced, active), true);
            // D01 checks the actual wrapper in addition to the v1 audit.
            assert!(audit_archive(&bytes).unwrap().retained_records_reconciled());
            assert_eq!(stop_boundary(&bytes), Err("D01_STOP_INCONSISTENT"));
        }
        let mut f = frames();
        set32(&mut f[1], 64, 1); // impossible running snapshot, good terminal
        assert_eq!(
            stop_boundary(&archive(&f, true)),
            Err("D01_STOP_INCONSISTENT")
        );
    }

    #[test]
    fn stop_boundary_checks_peak_between_snapshots() {
        // The 65th submit is inside a DRAIN batch immediately followed by
        // completions. No sampled active count exceeds the 64-slot limit.
        for depth in [64usize, 65] {
            let literal = frames();
            let mut f = vec![literal[0].clone()];
            let mut all = Vec::new();
            for seq in 0..2 * depth {
                let start = if seq < depth { 144 } else { 240 };
                let mut r = literal[1][start..start + 96].to_vec();
                set64(&mut r, 0, seq as u64);
                set64(&mut r, 8, (seq % depth + 1) as u64);
                all.push(r);
            }
            let mut popped = 0;
            for batch in all.chunks(16) {
                let mut drain = literal[1][..144].to_vec();
                set32(&mut drain, 16, 144 + 96 * batch.len() as u32);
                set32(&mut drain, 24, batch.len() as u32);
                set64(&mut drain, 48, f.len() as u64 + 1);
                popped += batch.len();
                set32(&mut drain, 64, popped.min(2 * depth - popped) as u32);
                set64(&mut drain, 80, popped as u64);
                set64(&mut drain, 96, popped as u64);
                set32(&mut drain, 112, 16);
                drain.extend(batch.concat());
                f.push(drain);
            }
            let mut stop = literal[2].clone();
            set64(&mut stop, 48, f.len() as u64 + 1);
            set64(&mut stop, 80, popped as u64);
            set64(&mut stop, 96, popped as u64);
            f.push(stop);
            let bytes = archive(&f, true);
            assert!(audit_archive(&bytes).unwrap().retained_records_reconciled());
            assert_eq!(stop_boundary(&bytes).is_ok(), depth == 64);
        }
    }

    #[test]
    fn two_inputs_have_independent_bounds_and_audits() {
        let a = fixture();
        let mut joined = a.repeat(2);
        let n = a.len().to_string();
        let check = |bytes: &[u8], split: &str| compare_input(bytes, split.as_ref());
        assert_eq!(check(&joined, &n).unwrap()["equal_records"], true);
        for split in ["0", "", "-1", " 3", "1", "1048577", "18446744073709551616"] {
            assert!(check(&joined, split).is_err());
        }
        assert!(check(&a, &n).is_err());
        joined.push(0);
        assert!(check(&joined, &n).is_err());
        joined.resize(a.len() + MAX_ARCHIVE_BYTES + 1, 0);
        assert!(check(&joined, &n).is_err());
    }

    #[test]
    fn stop_boundary_checks_fifo_before_the_locked_drain() {
        // Two hundred and fifty-eight records from serial I/O. In the valid
        // schedule 256 are ready at the first pop. The last two arrive later.
        // In the impossible schedule the 257th is already in the same queue.
        for first in [257usize, 256] {
            let literal = frames();
            let mut f = vec![literal[0].clone()];
            let mut popped = 0usize;
            while popped < 258 {
                let available = if popped == 0 { first } else { 258 };
                let batch = (available - popped).min(16);
                let mut drain = literal[1][..144].to_vec();
                set32(&mut drain, 16, 144 + 96 * batch as u32);
                set32(&mut drain, 24, batch as u32);
                set64(&mut drain, 48, f.len() as u64 + 1);
                set32(&mut drain, 64, (available % 2) as u32);
                set32(&mut drain, 68, (available - popped - batch) as u32);
                set64(&mut drain, 80, available as u64);
                set64(&mut drain, 96, (popped + batch) as u64);
                set32(&mut drain, 112, 16);
                for seq in popped..popped + batch {
                    let start = 144 + (seq % 2) * 96;
                    let mut r = literal[1][start..start + 96].to_vec();
                    set64(&mut r, 0, seq as u64);
                    set64(&mut r, 8, (seq / 2 + 1) as u64);
                    drain.extend(r);
                }
                popped += batch;
                f.push(drain);
            }
            let mut stop = literal[2].clone();
            set64(&mut stop, 48, f.len() as u64 + 1);
            set64(&mut stop, 80, popped as u64);
            set64(&mut stop, 96, popped as u64);
            f.push(stop);
            let bytes = archive(&f, true);
            assert!(audit_archive(&bytes).unwrap().retained_records_reconciled());
            let result = stop_boundary(&bytes);
            if first == 257 {
                assert_eq!(result.err(), Some("D01_STOP_INCONSISTENT"));
            } else {
                let report = result.unwrap();
                assert_eq!(report["peak_queued"], 256);
                assert_eq!(report["peak_tracked"], 1);
            }
        }
    }

    #[test]
    fn stop_boundary_checks_the_requested_drain_limit() {
        let mut f = frames();
        let mut completion = f[1].clone();
        completion.drain(144..240);
        set32(&mut completion, 16, 240);
        set32(&mut completion, 24, 1);
        set64(&mut completion, 48, 3);
        f[1].truncate(240);
        set32(&mut f[1], 16, 240);
        set32(&mut f[1], 24, 1);
        set32(&mut f[1], 68, 1);
        set64(&mut f[1], 96, 1);
        set64(&mut f[2], 48, 4);
        f.insert(2, completion);
        // One slot requested, two records ready. The remainder is legitimate.
        set32(&mut f[1], 112, 1);
        assert!(stop_boundary(&archive(&f, true)).is_ok());
        // With two slots the wrapper has to return both records.
        set32(&mut f[1], 112, 2);
        let bytes = archive(&f, true);
        assert!(audit_archive(&bytes).unwrap().retained_records_reconciled());
        assert_eq!(stop_boundary(&bytes), Err("D01_STOP_INCONSISTENT"));
    }

    #[test]
    fn stop_boundary_checks_the_producer_request_id_sequence() {
        let mut f = frames();
        set64(&mut f[1], 144 + 8, 2);
        set64(&mut f[1], 240 + 8, 2);
        let bytes = archive(&f, true);
        assert!(audit_archive(&bytes).unwrap().retained_records_reconciled());
        assert_eq!(stop_boundary(&bytes), Err("D01_STOP_INCONSISTENT"));
        assert_eq!(other_requests(&bytes), Err("D01_STOP_INCONSISTENT"));
    }

    #[test]
    fn other_requests_keep_noncontrols_and_failed_controls_without_markers() {
        let mut data = fixture();
        // Remove the first marker by changing its pair to CREATE. The
        // interleaved control still fails after the second READ completed.
        set32(&mut data, common::SUBMIT + 24, 0);
        set32(&mut data, common::SUBMIT + 32, 16);
        set32(&mut data, common::SUBMIT + 40, 0);
        set64(&mut data, common::SUBMIT + 48, 0);
        set64(&mut data, common::SUBMIT + 56, 0);
        set32(&mut data, common::COMPLETE + 68, 0);
        set64(&mut data, common::COMPLETE + 72, 0);
        assert_eq!(inspect(&data, None), Err("D01_AMBIGUOUS_BEGIN"));
        let report = other_requests(&data).unwrap();
        assert_eq!(report["native"]["coverage_verified"], false);
        assert_eq!(report["pair_count"], 4);
        assert_eq!(
            report["other"],
            json!([
                {"id":"1","submit":0,"completion":1,"major":0,"minor":0,
                 "stack_flags":16,"control":null,"access_bits":null,"status":0},
                {"id":"4","submit":5,"completion":7,"major":14,"minor":0,
                 "stack_flags":0,"control":0x002d1190,"access_bits":0,"status":0xc0000010u32}
            ])
        );
        assert!(other_requests(&data[..data.len() - 64]).is_err());
        assert_eq!(
            other_requests(&common::read_pair()).unwrap()["other"],
            json!([])
        );
    }

    #[test]
    fn other_requests_distinguish_unknown_codes_from_all_four_access_values() {
        for (major, minor, code, access) in [
            (14, 0, Some(0), Some(0)),
            (14, 0, Some(0x0007405c), Some(1)),
            (14, 0, Some(0x002d9404), Some(2)),
            (14, 0, Some(0x0007c0d0), Some(3)),
            (14, 0, None, None),
            (14, 1, None, None),
            (15, 0, None, None),
        ] {
            let mut data = fixture();
            let at = common::SUBMIT + 5 * 96;
            set32(&mut data, at + 24, major);
            set32(&mut data, at + 28, minor);
            set32(&mut data, at + 36, u32::from(code.is_some()));
            set32(&mut data, at + 44, code.unwrap_or(0));
            let result = other_requests(&data).unwrap();
            let row = &result["other"][0];
            assert_eq!(row["major"], major);
            assert_eq!(row["minor"], minor);
            assert_eq!(row["control"], json!(code));
            assert_eq!(row.get("access_bits"), Some(&json!(access)));
        }
    }

    #[test]
    fn comparison_keeps_ids_flags_status_and_interleaved_order() {
        let a = fixture();
        // Same first request and completion, with a shorter valid terminal.
        let mut short = frames();
        set64(&mut short[1], 144 + 48, BEGIN);
        set64(&mut short[1], 144 + 56, MARKER_BYTES);
        set64(&mut short[1], 240 + 72, MARKER_BYTES);
        let short = archive(&short, true);
        for (x, y) in [(&short, &a), (&a, &short)] {
            let r = compare(x, y).unwrap();
            assert_eq!(r["common_prefix"], 2);
            assert_eq!(r["equal_records"], false);
        }
        let same = compare(&a, &a).unwrap();
        assert_eq!(same["equal_records"], true);
        assert_eq!(same["same_archive_bytes"], true);
        assert_eq!(same["common_prefix"], 8);
        assert_eq!(same["left"]["verdict"], "unqualified");
        for (idx, field, value) in [(2, 32, 18), (5, 44, 0x2d1400), (7, 64, 0xc0000001)] {
            let mut b = a.clone();
            set32(&mut b, common::SUBMIT + 96 * idx + field, value);
            let report = compare(&a, &b).unwrap();
            assert_eq!(report["common_prefix"], idx);
            assert_eq!(report["equal_records"], false);
        }
        let mut b = a.clone();
        for idx in [5, 7] {
            set64(&mut b, common::SUBMIT + 96 * idx + 8, 44);
        }
        assert_eq!(compare(&a, &b).unwrap()["common_prefix"], 5);
        assert!(compare(&a[..a.len() - 64], &b).is_err());
        set64(&mut b, common::SUBMIT + 96 * 7 + 8, 99);
        assert!(compare(&a, &b).is_err());
    }

    #[test]
    fn native_pairs_keep_interleaving_and_unknown_control_status() {
        let data = fixture();
        assert!(audit_archive(&data).unwrap().retained_records_reconciled());
        let report = inspect(&data, None).unwrap();
        let pairs = &report["pairs"];
        assert_eq!(pairs.as_array().unwrap().len(), 4);
        assert_eq!(pairs[1]["phase"], "inside");
        assert_eq!(pairs[1]["offset"], 0);
        assert_eq!(pairs[1]["information"], 512);
        assert_eq!(pairs[2]["completion"], 6);
        assert_eq!(pairs[2]["status"], 0);
        assert_eq!(pairs[3]["phase"], "overlaps_end");
        assert_eq!(pairs[3]["control"], 0x002d1190);
        assert_eq!(pairs[3]["status"], 0xc0000010u32);
        assert!(pairs[3]["information"].is_null());
        assert_eq!(report["native"]["verdict"], "unqualified");
    }

    #[test]
    fn requests_crossing_marker_boundaries_remain_visible() {
        for (s, c, expected) in [
            (0, 1, "before"),
            (2, 4, "begin"),
            (1, 5, "overlaps_begin"),
            (5, 6, "inside"),
            (5, 9, "overlaps_end"),
            (8, 10, "end"),
            (1, 11, "overlaps_both"),
            (11, 12, "after"),
        ] {
            assert_eq!(phase(s, c, (2, 4), (8, 10)), expected);
        }
    }

    pub(super) fn readback_fixture() -> Vec<u8> {
        const AT: u64 = 6_914_048;
        const START: u64 = 7_905_280;
        const FINISH: u64 = 7_921_664;
        // The four I/Os at the target and its guards in paging-tail1,
        // between two markers. Synthetic IDs omit unrelated I/O.
        let mut f = frames();
        let mut drain = f[1][..144].to_vec();
        for (i, (major, offset)) in [
            (3, START),
            (3, AT - 4096),
            (4, AT),
            (3, AT),
            (3, AT + 4096),
            (3, FINISH),
        ]
        .into_iter()
        .enumerate()
        {
            let mut pair = f[1][144..].to_vec();
            set64(&mut pair, 0, 2 * i as u64);
            set64(&mut pair, 8, i as u64 + 1);
            set32(&mut pair, 24, major);
            set64(&mut pair, 48, offset);
            set64(&mut pair, 56, 4096);
            set64(&mut pair, 96, 2 * i as u64 + 1);
            set64(&mut pair, 104, i as u64 + 1);
            set64(&mut pair, 96 + 72, 4096);
            drain.extend(pair);
        }
        set32(&mut drain, 16, 144 + 96 * 12);
        set32(&mut drain, 24, 12);
        set32(&mut drain, 112, 16);
        f[1] = drain;
        for frame in &mut f[1..] {
            set64(frame, 80, 12);
            set64(frame, 96, 12);
        }
        archive(&f, true)
    }

    #[test]
    fn readback_pair_requires_full_ordered_and_unambiguous_operations() {
        const AT: u64 = 6_914_048;
        const FINISH: u64 = 7_921_664;
        let args = ["--file-window", "7905280", "7921664", "6914048", "4096"].map(Into::into);
        let analyze = |b: &[u8]| inspect(b, parse_window(&args).unwrap()).unwrap();
        let good = readback_fixture();
        let report = analyze(&good);
        let w = &report["file_window"];
        assert_eq!(w["overlapping_write_ids"], json!(["3"]));
        assert_eq!(w["overlapping_read_ids"], json!(["4"]));
        assert_eq!(w["ordered_write_read"], json!({"write":"3","read":"4"}));
        assert_eq!(report["native"]["coverage_verified"], false);

        let at = |seq: usize| common::SUBMIT + seq * 96;
        for (seq, field, value) in [
            (4, 56, 2048), // split WRITE
            (6, 56, 8192), // merged READ
            (5, 72, 4095), // short completion
            (7, 72, 4095),
            (2, 48, AT),        // duplicate READ
            (8, 48, AT + 2048), // partial overlap
            (6, 48, AT + 4096), // absent READ
        ] {
            let mut bad = good.clone();
            set64(&mut bad, at(seq) + field, value);
            assert!(analyze(&bad)["file_window"]["ordered_write_read"].is_null());
        }
        // The READ enters before the WRITE completes. Keep the requests
        // and the statuses, but do not claim that the WRITE preceded it.
        let mut racing = good.clone();
        racing[at(5)..at(7)].rotate_left(96);
        set64(&mut racing, at(5), 5);
        set64(&mut racing, at(6), 6);
        assert!(analyze(&racing)["file_window"]["ordered_write_read"].is_null());

        let mut late = good.clone();
        set64(&mut late, at(6) + 48, FINISH);
        set64(&mut late, at(10) + 48, AT);
        let late_report = analyze(&late);
        assert_eq!(
            late_report["file_window"]["overlapping_read_ids"],
            json!(["6"])
        );
        assert!(late_report["file_window"]["ordered_write_read"].is_null());

        let mut failed = good.clone();
        set32(&mut failed, at(5) + 64, 0xc0000010);
        failed[at(5) + 68..at(6)].fill(0);
        assert!(analyze(&failed)["file_window"]["ordered_write_read"].is_null());

        let mut unknown = good.clone();
        unknown[at(8) + 24..at(9)].fill(0);
        set32(&mut unknown, at(8) + 24, 15);
        unknown[at(9) + 68..at(10)].fill(0);
        let held = analyze(&unknown);
        assert_eq!(held["file_window"]["other_request_ids"], json!(["5"]));
        assert!(held["file_window"]["ordered_write_read"].is_null());

        let mut contradictory = good;
        set32(&mut contradictory, common::DRAIN + 64, 1);
        let held = analyze(&contradictory);
        assert_eq!(held["native"]["retained_records_reconciled"], true);
        assert!(held["file_window"]["ordered_write_read"].is_null());
    }

    #[test]
    fn file_window_separates_other_requests_from_range_overlaps() {
        // An opaque internal request can have the same pair fields for
        // different underlying operations. The last control overlaps the
        // closing marker and fails. Neither ID may be lost from the report.
        let args = ["--file-window", "58720256", "62914560", "1048576", "4096"].map(Into::into);
        for (major, minor, expected) in [
            (15, 0, json!(["2", "4"])),
            (9, 1, json!(["2", "4"])),
            (9, 0, json!(["4"])),
        ] {
            let mut data = fixture();
            let submit = common::SUBMIT + 2 * 96;
            data[submit + 24..submit + 96].fill(0);
            set32(&mut data, submit + 24, major);
            set32(&mut data, submit + 28, minor);
            data[submit + 96 + 68..submit + 2 * 96].fill(0);
            let report = inspect(&data, parse_window(&args).unwrap()).unwrap();
            let window = &report["file_window"];
            assert_eq!(window["overlapping_write_ids"], json!([]));
            assert_eq!(window["other_request_ids"], expected);
            assert!(report["pairs"][1]["control"].is_null());
            assert!(report["pairs"][1]["information"].is_null());
            assert_eq!(report["pairs"][3]["status"], 0xc0000010u32);
            assert_eq!(report["native"]["coverage_verified"], false);
        }
    }

    #[test]
    fn file_window_keeps_failed_writes_and_partial_overlaps() {
        let mut data = fixture();
        // Two new marker positions, in reverse physical order.
        set64(&mut data, common::SUBMIT + 48, 24576);
        set64(&mut data, common::SUBMIT + 4 * 96 + 48, 16384);
        set64(&mut data, common::SUBMIT + 2 * 96 + 48, 3584);
        set64(&mut data, common::SUBMIT + 2 * 96 + 56, 1024);
        set64(&mut data, common::SUBMIT + 3 * 96 + 72, 1024);
        let last = common::SUBMIT + 5 * 96;
        set32(&mut data, last + 24, 4);
        set32(&mut data, last + 36, 0);
        set32(&mut data, last + 40, 1);
        set32(&mut data, last + 44, 0);
        set64(&mut data, last + 48, 7680);
        set64(&mut data, last + 56, 1024);
        let args = ["--file-window", "24576", "16384", "4096", "4096"].map(Into::into);
        let report = inspect(&data, parse_window(&args).unwrap()).unwrap();
        assert_eq!(
            report["file_window"]["overlapping_write_ids"],
            json!(["2", "4"])
        );
        assert_eq!(report["pairs"][3]["phase"], "overlaps_end");
        assert_eq!(report["pairs"][3]["status"], 0xc0000010u32);
        assert!(report["pairs"][3]["information"].is_null());
        // Exact adjacency does not overlap.
        set64(&mut data, common::SUBMIT + 2 * 96 + 48, 3072);
        set64(&mut data, last + 48, 8192);
        let report = inspect(&data, parse_window(&args).unwrap()).unwrap();
        assert_eq!(report["file_window"]["overlapping_write_ids"], json!([]));
    }

    #[test]
    fn file_window_rejects_invalid_or_overlapping_bounds() {
        for v in [
            ["8192", "8192", "0", "4096"],
            ["1", "8192", "0", "4096"],
            ["0", "8192", "4096", "8192"],
            ["0", "8192", "4096", "0"],
            ["0", "8192", "4096", "18446744073709547520"],
            ["0", "8192", "67104768", "8192"],
            ["0", "8192", "-1", "4096"],
        ] {
            let mut args = vec!["--file-window".into()];
            args.extend(v.map(std::ffi::OsString::from));
            assert!(parse_window(&args).is_err());
        }
    }

    #[test]
    fn reformat_keeps_lba_zero_and_failed_boundary_writes() {
        let args = ["--partition-window", "1048576", "50331648"].map(Into::into);
        let mut data = fixture();
        let last = common::SUBMIT + 5 * 96;
        set32(&mut data, last + 24, 4);
        set32(&mut data, last + 36, 0);
        set32(&mut data, last + 40, 1);
        set32(&mut data, last + 44, 0);
        set64(&mut data, last + 48, 51379712);
        set64(&mut data, last + 56, 1024);
        let report = inspect(&data, parse_window(&args).unwrap()).unwrap();
        assert_eq!(report["partition_window"]["offset"], 1048576);
        assert_eq!(report["partition_window"]["length"], 50331648);
        let pairs = &report["pairs"];
        assert_eq!(pairs[1]["partition"]["relation"], "outside");
        assert_eq!(pairs[1]["partition"]["lba0"], true);
        assert_eq!(pairs[3]["partition"]["relation"], "crossing");
        assert_eq!(pairs[3]["partition"]["last_sector"], true);
        assert_eq!(
            pairs[1]["partition"].get("intersection"),
            Some(&Value::Null)
        );
        // The failure has no Information. Keep the entire overlap as submitted.
        let crossing = &pairs[3]["partition"]["intersection"];
        assert_eq!(crossing["offset"], 50331136);
        assert_eq!(crossing["length"], 512);
        assert_eq!(
            crossing["line_spans"]["4096"],
            json!({"first":12287,"count":1})
        );
        assert_eq!(pairs[3]["phase"], "overlaps_end");
        assert_eq!(pairs[3]["status"], 0xc0000010u32);
        assert!(pairs[0].get("partition").is_none());
        assert!(report.get("file_window").is_none());
        assert_eq!(report["native"]["verdict"], "unqualified");
    }

    #[test]
    fn submitted_bytes_cover_the_unaligned_tail_of_request_217() {
        // The observed 31,232-byte WRITE starts 2,048 bytes into line 375.
        // Simply rounding up the length gives eight lines and loses 512 bytes.
        let args = ["--partition-window", "1048576", "50331648"].map(Into::into);
        let mut data = fixture();
        set64(&mut data, common::SUBMIT + 2 * 96 + 48, 2586624);
        set64(&mut data, common::SUBMIT + 2 * 96 + 56, 31232);
        set64(&mut data, common::SUBMIT + 3 * 96 + 72, 31232);
        let report = inspect(&data, parse_window(&args).unwrap()).unwrap();
        let area = &report["pairs"][1]["partition"]["intersection"];
        assert_eq!(area["offset"], 1538048);
        assert_eq!(area["length"], 31232);
        assert_eq!(
            area["line_spans"],
            json!({
                "4096":{"first":375,"count":9},
                "8192":{"first":187,"count":5},
                "16384":{"first":93,"count":3},
                "32768":{"first":46,"count":2},
                "65536":{"first":23,"count":1}
            })
        );
    }

    #[test]
    fn partition_edges_use_half_open_byte_ranges() {
        let args = ["--partition-window", "1048576", "50331648"].map(Into::into);
        // offset, length, relation, overlap with first and last 512-byte sectors
        for (start, len, relation, first, last) in [
            (1048064, 512, "outside", false, false),
            (1048064, 1024, "crossing", true, false),
            (1048576, 16384, "inside", true, false),
            (1049088, 512, "inside", false, false),
            (51379200, 512, "inside", false, false),
            (51379712, 512, "inside", false, true),
            (51380224, 512, "outside", false, false),
            (0, 51380736, "crossing", true, true),
        ] {
            let mut data = fixture();
            set64(&mut data, common::SUBMIT + 2 * 96 + 48, start);
            set64(&mut data, common::SUBMIT + 2 * 96 + 56, len);
            set64(&mut data, common::SUBMIT + 3 * 96 + 72, len);
            let report = inspect(&data, parse_window(&args).unwrap()).unwrap();
            let hit = &report["pairs"][1]["partition"];
            assert_eq!(hit["relation"], relation);
            assert_eq!(hit["first_sector"], first);
            assert_eq!(hit["last_sector"], last);
            assert_eq!(hit["lba0"], start == 0);
        }
    }

    #[test]
    fn partition_requires_a_bounded_region_separate_from_both_markers() {
        for (start, len) in [
            ("0", "4096"),
            ("1", "4096"),
            ("4096", "0"),
            ("1048576", "18446744073709547520"),
            ("1048576", "58720256"),
            ("62914560", "4096"),
            ("67104768", "8192"),
        ] {
            let args = ["--partition-window", start, len].map(Into::into);
            assert!(parse_window(&args).is_err());
        }
        let bad = ["--partition-window", "4096", "8192", "12288", "4096"].map(Into::into);
        assert_eq!(
            parse_window(&bad).err(),
            Some("D01_INVALID_PARTITION_WINDOW")
        );
    }

    // An ordinary file marker can be inside the partition. The file data
    // range excludes the adjacent WRITE, yet both occupy the same 8 KiB line.
    #[test]
    fn combine_file_markers_with_the_actual_partition() {
        let args = [
            "--file-window",
            "4096",
            "61440",
            "12288",
            "4096",
            "--partition-window",
            "4096",
            "65536",
        ]
        .map(Into::into);
        let mut data = fixture();
        set64(&mut data, common::SUBMIT + 48, 4096);
        set64(&mut data, common::SUBMIT + 4 * 96 + 48, 61440);
        set64(&mut data, common::SUBMIT + 2 * 96 + 48, 16384);
        let report = inspect(&data, parse_window(&args).unwrap()).unwrap();
        assert_eq!(report["file_window"]["overlapping_write_ids"], json!([]));
        assert_eq!(report["marker_offsets"], json!([4096, 61440]));
        let target = &report["file_window"]["partition_relative"];
        let other = &report["pairs"][1]["partition"]["intersection"];
        assert_eq!(target["offset"], 8192);
        assert_eq!(other["offset"], 12288);
        assert_eq!(target["line_spans"]["4096"]["first"], 2);
        assert_eq!(other["line_spans"]["4096"]["first"], 3);
        for x in [target, other] {
            assert_eq!(x["line_spans"]["8192"], json!({"first":1,"count":1}));
        }
        assert_eq!(report["pairs"][3]["phase"], "overlaps_end");
        assert_eq!(report["pairs"][3]["control"], 0x002d1190);
        assert_eq!(report["native"]["verdict"], "unqualified");
    }

    #[test]
    fn combined_window_retains_a_late_failed_write_after_both_markers() {
        let mut data = fixture();
        let last = common::SUBMIT + 5 * 96;
        let end_done = last + 96;
        let mut swapped = [0; 192];
        swapped[..96].copy_from_slice(&data[end_done..end_done + 96]);
        swapped[96..].copy_from_slice(&data[last..last + 96]);
        data[last..last + 192].copy_from_slice(&swapped);
        set64(&mut data, last, 5);
        set64(&mut data, end_done, 6);
        set32(&mut data, end_done + 24, 4);
        set32(&mut data, end_done + 36, 0);
        set32(&mut data, end_done + 40, 1);
        set32(&mut data, end_done + 44, 0);
        set64(&mut data, end_done + 48, 1052672);
        set64(&mut data, end_done + 56, 8192);
        let args = [
            "--file-window",
            "58720256",
            "62914560",
            "1056768",
            "4096",
            "--partition-window",
            "1048576",
            "50331648",
        ]
        .map(Into::into);
        let report = inspect(&data, parse_window(&args).unwrap()).unwrap();
        assert_eq!(report["file_window"]["overlapping_write_ids"], json!(["4"]));
        assert_eq!(report["pairs"][1]["partition"]["relation"], "outside");
        let late = &report["pairs"][3];
        assert_eq!(late["phase"], "after");
        assert_eq!(late["status"], 0xc0000010u32);
        assert!(late["information"].is_null());
        assert_eq!(
            late["partition"]["intersection"]["line_spans"]["8192"],
            json!({"first":0,"count":2})
        );
    }

    #[test]
    fn combined_window_requires_the_entire_old_extent_in_a_checked_partition() {
        for (offset, size, valid) in [
            ("4096", "4096", false),
            ("4096", "8192", false),
            ("4096", "12288", true),
            ("8192", "8192", true),
            ("12288", "4096", false),
            ("0", "16384", false),
            ("1", "32768", false),
            ("8192", "0", false),
            ("8192", "67108864", false),
        ] {
            let args = [
                "--file-window",
                "0",
                "20480",
                "8192",
                "8192",
                "--partition-window",
                offset,
                size,
            ]
            .map(Into::into);
            assert_eq!(parse_window(&args).is_ok(), valid, "{offset}/{size}");
        }
        let mut args = [
            "--file-window",
            "0",
            "20480",
            "8192",
            "8192",
            "--partition-window",
            "8192",
            "8192",
        ]
        .map(std::ffi::OsString::from)
        .to_vec();
        args.push("extra".into());
        assert!(parse_window(&args).is_err());
        args.truncate(7);
        assert!(parse_window(&args).is_err());
    }

    #[test]
    fn truncated_bad_and_overlapping_markers_do_not_define_a_window() {
        let mut data = fixture();
        assert!(inspect(&data[..data.len() - 64], None).is_err());
        assert!(inspect(&common::read_pair(), None).is_err());
        set64(&mut data, common::COMPLETE + 72, 512);
        assert!(inspect(&data, None).is_err());
        let mut data = fixture();
        set64(&mut data, common::SUBMIT + 2 * 96 + 48, END + 512);
        assert!(inspect(&data, None).is_err());
    }
}
