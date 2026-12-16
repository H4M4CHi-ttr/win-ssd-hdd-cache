//! Join an audited P04 recording with an independently checked offline timing
//! extract. A temporal overlap is not a causal edge or a new coverage verdict.
use super::{MARKER_BYTES, Pair, Window, marker};
use cache_capture_core::Operation;
use cache_probe_core::Archive;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Evidence {
    boot: Boot,
    app: App,
    trace_count: usize,
    traces: Vec<Trace>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Boot {
    setup: u64,
    target: u64,
    application: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct App {
    clock: u8,
    frequency: u64,
    markers: [u64; 2],
    data_offset: u64,
    read_bytes: u64,
    collector_start: u64,
    collector_end: u64,
    change_end: Sample,
    read_start: Sample,
    read_end: Sample,
    marker_start: Sample,
}

#[derive(Deserialize, Copy, Clone)]
#[serde(deny_unknown_fields)]
struct Sample {
    qpc: u64,
    utc: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Trace {
    sequence: usize,
    clock: u8,
    frequency: u64,
    first_qpc: u64,
    start: u64,
    end: u64,
    events_lost: u64,
    buffers_lost: u64,
    records: usize,
    events: Vec<Event>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Event {
    id: u16,
    version: u8,
    size: u32,
    session: u64,
    request: u64,
    stack_flags: u8,
    paging: u8,
    qpc: u64,
    filetime: u64,
}

impl Evidence {
    fn target_event(
        &self,
        session: u64,
        pairs: &[Pair],
        target: u64,
    ) -> Result<&Event, &'static str> {
        let b = &self.boot;
        if b.setup == 0 || b.setup != b.target || b.target != b.application {
            return Err("boot");
        }
        let a = &self.app;
        if a.clock != 1
            || a.frequency == 0
            || self.trace_count == 0
            || self.trace_count != self.traces.len()
        {
            return Err("clock_or_inventory");
        }
        let mut writes = BTreeMap::new();
        for (submitted, _) in pairs {
            let s = submitted.submission().ok_or("submission")?;
            if s.operation() == Operation::Write {
                writes.insert(submitted.request_id(), s.flags());
            }
        }
        let mut found = None;
        let mut last = 0;
        let mut previous_start = 0;
        for (i, trace) in self.traces.iter().enumerate() {
            if trace.sequence != i + 1
                || trace.records != trace.events.len()
                || trace.clock != 1
                || trace.frequency != a.frequency
                || trace.first_qpc == 0
                || trace.start == 0
                || trace.start > trace.end
                // Sequential members may repeat a session start. A gap in
                // their coverage, including an empty final file, is a hold.
                || trace.start < previous_start
                || (i > 0 && trace.start > last)
                || trace.end < last
                || trace.events_lost != 0
                || trace.buffers_lost != 0
            {
                return Err("trace");
            }
            previous_start = trace.start;
            last = trace.end;
            for e in &trace.events {
                // One raw/UTC event match for every WRITE, including those
                // away from the file. Never select an event by proximity.
                if (e.id, e.version, e.size) != (2, 1, 24)
                    || e.session != session
                    || e.paging > 1
                    || writes.remove(&e.request) != Some(e.stack_flags)
                {
                    return Err("event_identity");
                }
                // The verified fixture is exact in 100 ns units. Do not
                // estimate a clock offset or round a discrepancy into a match.
                if e.qpc < trace.first_qpc
                    || !(trace.start..=trace.end).contains(&e.filetime)
                    || !(a.collector_start..=a.collector_end).contains(&e.filetime)
                    || u128::from(e.qpc - trace.first_qpc) * 10_000_000
                        != u128::from(e.filetime - trace.start) * u128::from(a.frequency)
                {
                    return Err("event_time");
                }
                if e.request == target {
                    found = Some(e);
                }
            }
        }
        if !writes.is_empty() || self.traces[0].start > a.collector_start || last < a.collector_end
        {
            return Err("incomplete");
        }
        found.ok_or("missing_target")
    }
}

fn locate(
    input: &[u8],
    archive: &Archive,
    pairs: &[Pair],
    window: &Window,
    ordered: Option<(&Pair, &Pair)>,
) -> Result<Value, &'static str> {
    let (write, read) = ordered.ok_or("native_pair")?;
    let evidence: Evidence = serde_json::from_slice(input).map_err(|_| "metadata")?;
    let a = &evidence.app;
    let range = window.former.ok_or("window")?;
    if a.markers != window.markers
        || a.data_offset != range.start
        || a.read_bytes != MARKER_BYTES
        || range.end - range.start != a.read_bytes
    {
        return Err("window");
    }
    // Preserve the recorded 3-block readback order. The adjacent reads do
    // not establish who issued the target WRITE.
    let left = marker(
        pairs,
        range.start.checked_sub(MARKER_BYTES).ok_or("left_guard")?,
    )
    .ok_or("left_guard")?;
    let right = marker(pairs, range.end).ok_or("right_guard")?;
    let start = marker(pairs, a.markers[0]).ok_or("begin")?;
    let end = marker(pairs, a.markers[1]).ok_or("end")?;
    if !(start.1 < left.0 && left.1 < read.0.seq() && read.1.seq() < right.0 && right.1 < end.0) {
        return Err("guard_order");
    }
    let edges = [a.change_end, a.read_start, a.read_end, a.marker_start];
    if a.change_end.qpc == 0
        || a.collector_start == 0
        || a.collector_start > a.change_end.utc
        || a.marker_start.utc > a.collector_end
        || edges
            .windows(2)
            .any(|s| s[0].qpc >= s[1].qpc || s[0].utc > s[1].utc)
    {
        return Err("app_order");
    }
    let e = evidence.target_event(archive.session_id(), pairs, write.0.request_id())?;
    let utc = if a.change_end.utc < e.filetime && e.filetime < a.marker_start.utc {
        "inside"
    } else {
        "hold"
    };
    let mut out = json!({"write":e.request.to_string(),"read":read.0.request_id().to_string(),
        "frequency":a.frequency,"utc_lifecycle":utc,"relation":"indeterminate"});
    if edges.iter().any(|sample| sample.qpc.abs_diff(e.qpc) <= 1) {
        out["reason"] = json!("boundary");
    } else if e.qpc < a.change_end.qpc || e.qpc > a.marker_start.qpc {
        out["reason"] = json!("outside_lifecycle");
    } else if e.qpc < a.read_start.qpc {
        out["relation"] = json!("before_read");
    } else if e.qpc > a.read_end.qpc {
        out["relation"] = json!("after_read");
    } else {
        out["relation"] = json!("inside_read");
        out["after_start_ticks"] = json!(e.qpc - a.read_start.qpc);
        out["before_end_ticks"] = json!(a.read_end.qpc - e.qpc);
    }
    Ok(out)
}

pub(super) fn compare(
    input: &[u8],
    archive: &Archive,
    pairs: &[Pair],
    window: &Window,
    ordered: Option<(&Pair, &Pair)>,
) -> Value {
    let mut report = locate(input, archive, pairs, window, ordered)
        .unwrap_or_else(|why| json!({"relation":"indeterminate","reason":why}));
    report["causation"] = json!("not_established");
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{common, parse_window, tests::readback_fixture};

    fn metadata() -> Value {
        serde_json::from_str(include_str!("synthetic.json")).unwrap()
    }

    fn analyze(data: &[u8], context: &Value) -> Value {
        let args = ["--file-window", "7905280", "7921664", "6914048", "4096"].map(Into::into);
        let window = parse_window(&args).unwrap();
        crate::inspect_with_clock(data, window, Some(context.to_string().as_bytes())).unwrap()
    }

    #[test]
    fn native_order_qpc_overlap_and_utc_hold_coexist_without_causation() {
        let data = readback_fixture();
        let mut m = metadata();
        let r = analyze(&data, &m);
        assert_eq!(r["native"]["coverage_verified"], false);
        assert_eq!(
            r["file_window"]["ordered_write_read"],
            json!({"write":"3","read":"4"})
        );
        let t = &r["readback_clock"];
        assert_eq!(t["relation"], "inside_read");
        assert_eq!(t["after_start_ticks"], 212);
        assert_eq!(t["before_end_ticks"], 5465);
        assert_eq!(t["utc_lifecycle"], "hold");
        assert_eq!(t["causation"], "not_established");
        // Moving only the coarse wall-clock endpoint does not move a QPC sample.
        m["app"]["marker_start"]["utc"] = json!(1_070_000);
        let changed = analyze(&data, &m);
        assert_eq!(changed["readback_clock"]["utc_lifecycle"], "inside");
        assert_eq!(changed["readback_clock"]["relation"], "inside_read");
        assert_eq!(changed["file_window"], r["file_window"]);
    }

    #[test]
    fn clock_context_cannot_repair_a_missing_guard_or_an_ambiguous_native_pair() {
        let m = metadata();
        // Sequence 2 is the left guard submission, 6 the target READ
        // submission and 5 the target WRITE completion.
        for (i, field, n, pair_missing) in [
            (2, 48, 2_097_152, false),
            (6, 48, 6_918_144, true),
            (5, 72, 512, true),
        ] {
            let mut data = readback_fixture();
            common::set64(&mut data, common::SUBMIT + 96 * i + field, n);
            let r = analyze(&data, &m);
            // Moving a guard alone still leaves the narrower native pair intact.
            assert_eq!(
                r["file_window"]["ordered_write_read"].is_null(),
                pair_missing
            );
            assert_eq!(r["readback_clock"]["relation"], "indeterminate");
        }
    }

    #[test]
    fn trace_sequence_must_cover_collection_even_with_an_empty_tail() {
        let data = readback_fixture();
        let mut m = metadata();
        m["traces"][1]["start"] = json!(1_190_001);
        let r = analyze(&data, &m);
        assert_eq!(r["readback_clock"]["relation"], "indeterminate");
        assert_eq!(r["readback_clock"]["reason"], "trace");
        assert_eq!(r["file_window"]["ordered_write_read"]["write"], "3");
    }

    #[test]
    fn identity_frequency_and_full_event_inventory_are_required() {
        let data = readback_fixture();
        for (path, value) in [
            ("/boot/setup", 0),
            ("/boot/target", 43),
            ("/boot/application", 43),
            ("/app/frequency", 0),
            ("/app/clock", 2),
            ("/traces/1/frequency", 12),
            ("/traces/0/clock", 3),
            ("/traces/1/sequence", 1),
            ("/traces/1/buffers_lost", 1),
            ("/traces/0/events_lost", 1),
            ("/traces/0/events/0/request", 4),
            ("/traces/0/events/0/session", 8),
            ("/traces/0/events/0/stack_flags", 1),
            ("/traces/0/events/0/filetime", 1_049_211),
            ("/traces/0/events/0/paging", 2),
            ("/app/data_offset", 0),
            ("/app/read_bytes", 512),
            ("/app/read_end/qpc", 1000),
            ("/app/read_end/utc", 1),
            ("/traces/0/first_qpc", 1001),
        ] {
            let mut m = metadata();
            *m.pointer_mut(path).unwrap() = json!(value);
            let r = analyze(&data, &m);
            assert_eq!(r["readback_clock"]["relation"], "indeterminate", "{path}");
            assert!(r["readback_clock"].get("after_start_ticks").is_none());
            assert_eq!(r["file_window"]["ordered_write_read"]["read"], "4");
        }
        for variant in 0..4 {
            let mut m = metadata();
            match variant {
                0 => {
                    m["app"].as_object_mut().unwrap().remove("clock");
                }
                1 => {
                    m["traces"].as_array_mut().unwrap().pop();
                }
                2 => {
                    m["traces"][0]["events"] = json!([]);
                    m["traces"][0]["records"] = json!(0);
                }
                _ => {
                    m["traces"][1]["events"] = m["traces"][0]["events"].clone();
                    m["traces"][1]["records"] = json!(1);
                }
            }
            assert_eq!(
                analyze(&data, &m)["readback_clock"]["relation"],
                "indeterminate"
            );
        }
    }

    #[test]
    fn one_tick_is_ambiguous_at_both_read_edges_and_the_outer_boundaries() {
        let data = readback_fixture();
        for edge in ["change_end", "read_start", "read_end", "marker_start"] {
            let original = metadata()["app"][edge]["qpc"].as_u64().unwrap();
            for tick in original - 2..=original + 2 {
                let mut m = metadata();
                let e = &mut m["traces"][0]["events"][0];
                e["qpc"] = json!(tick);
                e["filetime"] = json!(999_000 + tick);
                let r = analyze(&data, &m);
                let t = &r["readback_clock"];
                let relation = if tick.abs_diff(original) <= 1 {
                    assert_eq!(t["reason"], "boundary");
                    "indeterminate"
                } else if !(3000..111135).contains(&tick) {
                    "indeterminate"
                } else if tick < 50_000 {
                    "before_read"
                } else if tick > 55_677 {
                    "after_read"
                } else {
                    "inside_read"
                };
                assert_eq!(t["relation"], relation, "{edge} {tick}");
            }
        }
    }
}
