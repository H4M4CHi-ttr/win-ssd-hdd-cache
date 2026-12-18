//! Windows x64 experiment. Only sealed normalized evidence and an existing
//! P04 native archive enter this host adapter. No file names or pointers.
//! Driver dispatch order is weaker than #120's first-effect witness.
use super::{checked_history, paired_requests, recording_boundaries};
use cache_probe_core::{Archive, MAX_ARCHIVE_BYTES};
use serde_json::{Value, json};
use std::io::Read;

type Row = [u64; 16];
type Check<T> = Result<T, &'static str>;
const NUMBER: u32 = 0x002d_1080;
const MAX_ROWS: usize = 240_000;
const WIDTH: usize = 128;
const MARKS: usize = 34;
const REQUIRED_FLAGS: u64 = 0x0680_0305;
const BAD_PACKET: &str = "D01_OPEN_PACKET";
const BAD_MARK: &str = "D01_OPEN_ISSUER";
const BAD_SESSION: &str = "D01_OPEN_SESSION";
const BAD_TRACE: &str = "D01_OPEN_TRACE";
const BAD_LINK: &str = "D01_OPEN_INTERVAL";

#[path = "path.rs"]
mod path;

fn need(ok: bool, error: &'static str) -> Check<()> {
    ok.then_some(()).ok_or(error)
}
fn words(bytes: &[u8]) -> impl Iterator<Item = Row> + '_ {
    bytes.as_chunks::<WIDTH>().0.iter().map(|b| {
        b.as_chunks::<8>()
            .0
            .try_into()
            .map(|a: &[[u8; 8]; 16]| a.map(u64::from_le_bytes))
            .unwrap()
    })
}

fn prefix_len(rows: &[Row]) -> Check<usize> {
    let n = rows.iter().take_while(|r| r[0] != 0).count();
    need(n > 0 && rows[n..].iter().all(|r| *r == [0; 16]), BAD_MARK)?;
    Ok(n)
}

// Explicit step 16 closes a successful case. A failed call may terminate
// the prefix, never invent the missing steps or issue a replacement call.
fn caller(markers: &[&Row], use_etw: bool) -> Check<(Vec<Attempt>, Value)> {
    let mut expected = vec![(0, 1)];
    for role in 1..=3 {
        let seq = if role == 2 {
            &[2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 16][..]
        } else {
            &[2, 3, 4, 5, 6, 7, 11, 12, 16][..]
        };
        expected.extend(seq.iter().map(|&step| (role, step)));
    }
    expected.push((0, 15));
    need(
        !markers.is_empty() && markers.len() <= expected.len(),
        BAD_MARK,
    )?;
    let mut good = 0;
    let mut upto = 1;
    let mut last = 0;
    for (index, r) in markers.iter().enumerate() {
        let (role, step) = expected[index];
        let no_alias = role == 3
            && step == 2
            && index + 1 == markers.len()
            && r[10..15] == [0; 5]
            && r[9] == 17;
        let step = if no_alias { 17 } else { step };
        need(
            (r[8], r[9]) == (role, step)
                && r[0] == 1
                && r[1] >= last
                && r[1] > 0
                && r[2..7] == markers[0][2..7]
                && r[7] as usize == index + 1,
            BAD_MARK,
        )?;
        if matches!(step, 3 | 7 | 9 | 12 | 14) && r[10] == 0 {
            need(
                index + 1 == markers.len() && r[11] > 0 && r[11] <= u32::MAX.into(),
                BAD_MARK,
            )?;
        }
        if step == 16 {
            good += 1;
            upto = index + 1;
        }
        last = r[1];
    }
    let full = markers.len() == MARKS;
    let done = actor(&markers[..if full { MARKS } else { upto }], good, use_etw)?;
    let reason = if full {
        Value::Null
    } else {
        let r = markers[markers.len() - 1];
        let err = (matches!(r[9], 3 | 7 | 9 | 12 | 14) && r[10] == 0).then_some(r[11]);
        json!({"alias":(["session","numbered_disk","disk_interface","partition_interface"][r[8]as usize]),
            "last_step":r[9],"observed_error":err,"interface_unavailable":r[9]==17,"refusal_by_candidate":Value::Null})
    };
    Ok((done, reason))
}
pub(super) fn issuer(mut reader: impl Read) -> Check<Value> {
    let mut bytes = [0; MARKS * WIDTH];
    reader.read_exact(&mut bytes).map_err(|_| BAD_PACKET)?;
    need(
        reader.read(&mut [0u8]).map_err(|_| BAD_PACKET)? == 0,
        BAD_PACKET,
    )?;
    let rows = words(&bytes).collect::<Vec<_>>();
    let n = prefix_len(&rows)?;
    let active = rows[..n].iter().collect::<Vec<_>>();
    need(
        active.iter().all(|r| r[15] == 0) && active[0][4..6] != [0; 2] && active[0][6] != 0,
        BAD_MARK,
    )?;
    let (done, point) = caller(&active, false)?;
    Ok(
        json!({"schema":"d01-direct-open-issuer-1","completed_routes":done.len(),
        "interruption":point,"position":"unknown","product_qualified":false}),
    )
}

struct Input {
    native: Vec<u8>,
    issuer: Vec<Row>,
    events: Vec<Row>,
    stopped: Row,
    post: Option<Row>,
}
// Version 1 has no live configuration witness. A zero STOP flags word
// still fails for that version, even if the ETL contains driver events.
fn stop_properties(s: &Row) -> bool {
    let sequential_system =
        |mode: u64| mode <= u64::from(u32::MAX) && mode & 0x0200_000f == 0x0200_0001;
    match s[1] {
        1 => {
            s[7] & REQUIRED_FLAGS == REQUIRED_FLAGS
                && s[9] & 0x0200_0007 == 0x0200_0001
                && s[12..] == [0; 4]
        }
        2 => {
            s[12] & REQUIRED_FLAGS == REQUIRED_FLAGS
                && s[12] <= u64::from(u32::MAX)
                && s[13] == 48
                && sequential_system(s[14])
                && sequential_system(s[9])
                && s[15] == 1
                && (s[7] == 0 || s[7] == s[12])
        }
        _ => false,
    }
}
impl Input {
    fn parse(mut read: impl Read) -> Check<Self> {
        let mut header = [0; 32];
        read.read_exact(&mut header).map_err(|_| BAD_PACKET)?;
        need(
            &header[..8] == b"D01OP001" && header[28..] == [0; 4],
            BAD_PACKET,
        )?;
        let mut sections = Vec::new();
        for (i, chunk) in header[8..28].as_chunks::<4>().0.iter().enumerate() {
            let bytes = u32::from_le_bytes(*chunk) as usize;
            let allowed = match i {
                0 => (128..=MAX_ARCHIVE_BYTES).contains(&bytes),
                1 => bytes == MARKS * WIDTH,
                2 => {
                    (2 * WIDTH..=(MAX_ROWS + 1) * WIDTH).contains(&bytes)
                        && bytes.is_multiple_of(WIDTH)
                }
                3 => bytes == WIDTH,
                _ => bytes == WIDTH || bytes == 0,
            };
            need(allowed, BAD_PACKET)?;
            let mut data = vec![0; bytes];
            read.read_exact(&mut data).map_err(|_| BAD_PACKET)?;
            sections.push(data);
        }
        need(
            read.read(&mut [0u8]).map_err(|_| BAD_PACKET)? == 0,
            BAD_PACKET,
        )?;
        let native = std::mem::take(&mut sections[0]);
        Ok(Self {
            issuer: words(&sections[1]).collect(),
            events: words(&sections[2]).collect(),
            stopped: words(&sections[3]).next().ok_or(BAD_PACKET)?,
            post: words(&sections[4]).next(),
            native,
        })
    }
    fn seal(&self, session: u64) -> Check<&[Row]> {
        let (trailer, data) = self.events.split_last().ok_or(BAD_TRACE)?;
        let first = self.issuer.first().ok_or(BAD_MARK)?;
        let s = self.stopped;
        let count = prefix_len(&self.issuer)?;
        if let Some(p) = self.post {
            need(
                count == MARKS
                    && p[..4] == [0xd012, 1, session, MARKS as u64]
                    && p[4..6] == first[4..6]
                    && p[6..] == [0; 10],
                BAD_SESSION,
            )?;
        }
        need(
            s[0] == 0xd011
                && stop_properties(&s)
                && s[2] < 12000
                && s[3..6] == [0; 3]
                && s[6] != 0
                && s[8] == 48
                && s[10..12] == first[4..6],
            BAD_SESSION,
        )?;
        let qpf = first[13];
        need(
            (1..=10_000_000_000).contains(&qpf)
                && trailer[..7] == [99, 1, qpf, 8, 1, 0, 0]
                && trailer[7] == s[6]
                && trailer[8] == s[6]
                && trailer[9] == data.len() as u64
                && trailer[10..12] == [0, count as u64]
                && (1..65536).contains(&trailer[12])
                && trailer[13..15] == [1, 0]
                && (1..48 * 1024 * 1024).contains(&trailer[15]),
            BAD_TRACE,
        )?;
        need(
            first[4..6] != [0, 0]
                && first[6] == session
                && session != 0
                && first[2] != 0
                && first[3] != 0
                && first[2] < u64::from(u32::MAX)
                && first[3] < u64::from(u32::MAX),
            BAD_MARK,
        )?;
        let mut markers = data.iter().filter(|e| e[0] == 1);
        let mut prior = 0;
        for (i, row) in self.issuer[..count].iter().enumerate() {
            let stored = markers.next().ok_or(BAD_LINK)?;
            need(
                row[0] == 1
                    && row[1] != 0
                    && row[2..7] == first[2..7]
                    && row[7] == (i + 1) as u64
                    && row[15] == 0,
                BAD_MARK,
            )?;
            need(
                stored[..15] == row[..15] && prior <= row[1] && row[1] <= stored[15],
                BAD_LINK,
            )?;
            prior = stored[15];
        }
        need(
            markers.next().is_none() && prior - first[1] < qpf * 3,
            BAD_LINK,
        )?;
        for r in data.iter().filter(|e| e[0] != 1) {
            let valid = match r[0] {
                34 => r[10] <= 2 && r[7] <= 7 && r[8] <= u32::MAX.into() && r[9] <= u32::MAX.into(),
                35 | 53 => r[10] <= 2 && r[5] == 0 && r[7..10] == [0; 3],
                37 | 52 => r[10] <= 2 && r[5] == 0 && r[7] <= 7 && r[8..10] == [0; 2],
                64 => matches!(r[10], 2 | 3) && r[7] == 0,
                65 | 66 => matches!(r[10], 2 | 3) && r[7..10] == [0; 3],
                76 => matches!(r[10], 2 | 3) && r[5..8] == [0; 3] && r[9] == 0,
                _ => false,
            };
            need(
                valid
                    && r[1] != 0
                    && r[11..] == [0; 5]
                    && r[2..10].iter().all(|&f| u32::try_from(f).is_ok()),
                BAD_TRACE,
            )?;
        }
        Ok(data)
    }
}

#[derive(Clone, Copy)]
struct Attempt {
    open: [u64; 2],
    query: [u64; 2],
    last_close: u64,
    released: u64,
    grant: Option<u64>,
    duplicate: bool,
    copied_grant: Option<u64>,
}
fn actor(markers: &[&Row], completed: u64, use_etw: bool) -> Check<Vec<Attempt>> {
    let time = if use_etw { 15 } else { 1 };
    let mut it = markers.iter().copied();
    let mut get = |role: u64, step: u64, args: Option<[u64; 5]>| -> Check<&Row> {
        let r = it.next().ok_or(BAD_MARK)?;
        need(
            r[8] == role && r[9] == step && args.is_none_or(|v| r[10..15] == v),
            BAD_MARK,
        )?;
        Ok(r)
    };
    fn mask(r: &Row) -> Check<Option<u64>> {
        need(r[12..15] == [0; 3], BAD_MARK)?;
        match (r[10], r[11]) {
            (0, 0) => Ok(None),
            (1, n) if n <= u32::MAX.into() && n & 3 == 3 => Ok(Some(n)),
            _ => Err(BAD_MARK),
        }
    }
    let start = get(0, 1, None)?;
    need(start[10..13] == [1, 0, 1] && start[14] == 1, BAD_MARK)?;
    let mut result = Vec::new();
    let success = Some([1, 0, 0, 0, 0]);
    let bare = Some([0; 5]);
    for role in 1..=completed {
        let issued = get(role, 2, Some([0xc000_0000, 3, 3, 0x2000_0000, 0]))?[time];
        let handle = get(role, 3, success)?[1];
        let grant = mask(get(role, 4, None)?)?;
        get(role, 5, success)?;
        let query = get(role, 6, Some([NUMBER.into(), 12, 0, 0, 0]))?[time];
        let packed = 1 + (u64::from(role == 3) << 32);
        let done = get(role, 7, Some([1, 0, 12, 7, packed]))?[1];
        let copy = role == 2;
        let mut copied_grant = None;
        if copy {
            get(role, 8, Some([2, 0, 0, 0, 0]))?;
            get(role, 9, Some([1, 0, 1, 0, 0]))?;
            copied_grant = mask(get(role, 10, None)?)?;
            if let (Some(a), Some(b)) = (grant, copied_grant) {
                need(a == b, BAD_MARK)?;
            }
            get(role, 11, bare)?;
            get(role, 12, success)?;
        }
        let last_close = get(role, if copy { 13 } else { 11 }, bare)?[time];
        let released = get(role, if copy { 14 } else { 12 }, success)?[1];
        get(role, 16, bare)?;
        need(
            issued < handle && query < done && last_close < released,
            BAD_LINK,
        )?;
        result.push(Attempt {
            open: [issued, handle],
            query: [query, done],
            last_close,
            released,
            grant,
            duplicate: copy,
            copied_grant,
        });
    }
    if markers.len() == MARKS {
        get(0, 15, bare)?;
    }
    need(it.next().is_none(), BAD_MARK)?;
    Ok(result)
}

// Preserve other controls, failures and background records in the audit.
// This projection alone has no caller or file-object identity.
struct Counted {
    pairs: usize,
    selected: Vec<[u64; 3]>,
    receipts: Vec<Value>,
    other_candidates: usize,
    failures: usize,
}
fn native_order(a: &Archive) -> Check<Counted> {
    let pairs = paired_requests(a)?;
    let mut n = Counted {
        pairs: pairs.len(),
        selected: Vec::new(),
        receipts: Vec::new(),
        other_candidates: 0,
        failures: 0,
    };
    for (submit, done) in pairs {
        let arg = submit.submission().ok_or(BAD_PACKET)?;
        if !matches!(arg.major(), 0 | 14) {
            continue;
        }
        n.receipts.push(super::pair_row(submit, done, arg));
        if arg.minor() != 0 || (arg.major() == 14 && arg.control_code() != Some(NUMBER)) {
            n.other_candidates += 1;
            continue;
        }
        n.selected
            .push([submit.seq(), done.seq(), u64::from(arg.major())]);
        if done.status() != Some(0) {
            n.failures += 1;
        }
    }
    Ok(n)
}

pub(super) fn analyze(reader: impl Read) -> Check<Value> {
    let i = Input::parse(reader)?;
    let (archive, audit) = checked_history(&i.native)?;
    let bounds = recording_boundaries(&archive)?;
    let ev = i.seal(archive.session_id())?;
    let markers: Vec<_> = ev.iter().filter(|e| e[0] == 1).collect();
    let (attempts, breakpoint) = caller(&markers, true)?;
    let full = i.post.is_some() && markers.len() == MARKS;
    let stats = native_order(&archive)?;
    let selected = &stats.selected;
    let native_shape = stats.other_candidates == 0
        && stats.failures == 0
        && selected.len() == 6
        && selected.iter().enumerate().all(|(i, r)| {
            r[0] < r[1] && r[2] == (i % 2) as u64 * 14 && (i == 0 || selected[i - 1][1] < r[0])
        });
    let (routes, matched) = path::project(&attempts, ev, markers[0][2], markers[0][3]);
    let joined = full && matched && native_shape;
    Ok(json!({
        "schema":"d01-direct-open-1","native":audit,"boundaries":bounds,"native_pairs":stats.pairs,
        "stop_receipt":{"version":i.stopped[1],"stop_flags":i.stopped[7],
            "query_flags":(i.stopped[1]==2).then_some(i.stopped[12])},
        "native_controls":stats.receipts,
        "other_candidate_controls":stats.other_candidates,"candidate_failures":stats.failures,"cross_source_request_id_proven":false,
        "native_assignment":if joined{"sequence_compatible_only"}else{"not_established"},
        "projection":if joined{"ordered_dispatch"}else{"partial"},
        "routes":routes,"interruption":breakpoint,"post_verified":i.post.is_some(),"effects_settled":false,"product_qualified":false,
        "position_limit":"no_independent_effect_or_per_receiver_status_from_dispatch_events",
    }))
}

#[cfg(test)]
mod tests;
