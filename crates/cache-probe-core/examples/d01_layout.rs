//! Offline D01 inventory for the 64 MiB layout and NTFS fixtures.
//! A complete ledger is still unqualified. No media, ETW or caller inference.
#![forbid(unsafe_code)]

use cache_probe_core::{MAX_ARCHIVE_BYTES, Record, audit_archive, decode_archive};
use cache_types::range::{ByteRange, LineSize, checked_range, line_span};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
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

fn inspect(bytes: &[u8], window: Option<Window>) -> Result<Value, &'static str> {
    let audit = audit_archive(bytes).map_err(|e| e.code())?;
    if !audit.terminal_received() || !audit.retained_records_reconciled() {
        return Err("D01_INCOMPLETE_HISTORY");
    }
    let archive = decode_archive(bytes).map_err(|e| e.code())?;
    let mut submissions = Vec::new();
    let mut completions = BTreeMap::new();
    for &record in archive.frames().iter().flat_map(|f| f.records()) {
        if record.submission().is_some() {
            submissions.push(record);
        } else {
            completions.insert(record.request_id(), record);
        }
    }
    let pairs: Vec<_> = submissions
        .into_iter()
        .map(|s| {
            completions
                .remove(&s.request_id())
                .map(|c| (s, c))
                .ok_or("D01_INCOMPLETE_HISTORY")
        })
        .collect::<Result<_, _>>()?;
    let offsets = window.as_ref().map_or([BEGIN, END], |w| w.markers);
    let begin = marker(&pairs, offsets[0]).ok_or("D01_AMBIGUOUS_BEGIN")?;
    let end = marker(&pairs, offsets[1]).ok_or("D01_AMBIGUOUS_END")?;
    if begin.1 >= end.0 {
        return Err("D01_MARKER_ORDER");
    }
    let mut rows = Vec::with_capacity(pairs.len());
    let mut overlapping = Vec::new();
    for (record, done) in pairs {
        let submit = record.submission().ok_or("D01_INCOMPLETE_HISTORY")?;
        let mut row = json!({
            "id":record.request_id().to_string(),
            "submit":record.seq(),"completion":done.seq(),
            "phase":phase(record.seq(),done.seq(),begin,end),
            "major":submit.major(),"minor":submit.minor(),"stack_flags":submit.flags(),
            "control":submit.control_code(),
            "offset":submit.range().map(|r|r.offset()),
            "length":submit.range().map(|r|r.length()),
            "status":done.status(),"information":done.information()
        });
        // marker() already checked all READ/WRITE ranges. Include failed
        // attempts and requests outside or straddling either time boundary.
        if let Some(w) = &window
            && submit.major() == 4
        {
            let range = submit.range().ok_or("D01_UNKNOWN_WRITE_RANGE")?;
            let start = range.offset();
            let stop = start + range.length();
            if let Some(former) = w.former
                && start < former.end
                && stop > former.start
            {
                overlapping.push(record.request_id().to_string());
            }
            if let Some(part) = w.partition {
                row["partition"] = partition_write(part, start, stop)?;
            }
        }
        rows.push(row);
    }
    let native: Value = serde_json::from_str(&audit.to_json()).map_err(|_| "D01_AUDIT_ENCODING")?;
    let mut report = json!({"native":native,"marker_offsets":offsets,"pairs":rows});
    if let Some(w) = window {
        if let Some(former) = w.former {
            report["file_window"] = json!({"offset":former.start,"length":former.end-former.start,"overlapping_write_ids":overlapping});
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

fn run() -> Result<(), &'static str> {
    let window = parse_window(&std::env::args_os().skip(1).take(9).collect::<Vec<_>>())?;
    let mut input = Vec::new();
    io::stdin()
        .lock()
        .take(MAX_ARCHIVE_BYTES as u64 + 1)
        .read_to_end(&mut input)
        .map_err(|_| "D01_INPUT_IO")?;
    let report = inspect(&input, window)?;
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
