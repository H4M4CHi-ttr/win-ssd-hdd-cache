use cache_types::trace::parse_trace;
fn trace(initial: &str, events: &[String]) -> cache_types::trace::TraceV1 {
    trace_options(initial, events, u64::MAX, 4096)
}
fn trace_options(
    initial: &str,
    events: &[String],
    limit: u64,
    line_size: usize,
) -> cache_types::trace::TraceV1 {
    parse_trace(&format!(
        r#"{{"schema_version":1,"seed":"42","capacity":"{}","line_size":{line_size},"slot_count":1,"counter_limit":"{limit}","initial_hex":"{initial}","events":[{}]}}"#,
        initial.len() / 2, events.join(",")
    )).unwrap()
}
fn io(io: u64, request: u64, target: &str) -> String {
    format!(
        r#"{{"event":"io_submit","io":"{io}","request":"{request}","target":"{target}","slot":null,"source":null}}"#
    )
}
fn transfer(io: u64, offset: u64, length: u64) -> String {
    format!(r#"{{"event":"io_transfer","io":"{io}","offset":"{offset}","length":"{length}"}}"#)
}
fn complete(io: u64, status: &str, reported: u64) -> String {
    format!(r#"{{"event":"io_complete","io":"{io}","status":"{status}","reported":"{reported}"}}"#)
}
fn write(request: u64, offset: u64, data: &str, fua: bool) -> String {
    format!(
        r#"{{"event":"write_submit","request":"{request}","offset":"{offset}","data":"{data}","fua":{fua}}}"#
    )
}
fn mutation_commit(request: u64, io: u64) -> String {
    format!(r#"{{"event":"mutation_commit","request":"{request}","io":"{io}"}}"#)
}
fn persist(io: u64, offset: u64, length: u64) -> String {
    format!(r#"{{"event":"origin_persist","io":"{io}","offset":"{offset}","length":"{length}"}}"#)
}
fn control(event: &str, request: u64) -> String {
    format!(r#"{{"event":"{event}","request":"{request}"}}"#)
}
fn origin(data: &str, known: &str) -> String {
    format!(r#"{{"event":"assert_origin","offset":"0","data":"{data}","known":"{known}"}}"#)
}
fn power_loss() -> String {
    r#"{"event":"power_loss"}"#.to_owned()
}

// Compare a small stopping-path queue to the actual F06 and oracle v1.
// Both harnesses import the same queue implementation.
#[path = "stop/gate/deadline/write/sequence.rs"]
mod sequence;
use cache_model::replay::run_trace;
use cache_types::evidence::{Outcome, ViolationCode};
use cache_types::trace::Decision;
use sequence::Sequence;

const ORDERS: [[u64; 3]; 6] = [
    [7, 2, 5],
    [7, 5, 2],
    [2, 7, 5],
    [2, 5, 7],
    [5, 7, 2],
    [5, 2, 7],
];

#[test]
fn concurrent_writes_partial_failure_and_two_flushes() {
    for order in ORDERS {
        let mut q = Sequence::default();
        let mut e = vec![];
        let mut expected = vec![];
        // Two simultaneous writers. Third is admitted before F1 and still queued.
        for (id, offset, data) in [(7, 0, "4242"), (2, 2, "4343"), (5, 4, "4444")] {
            assert!(q.admit(id));
            e.push(write(id, offset, data, false));
            if id != 5 {
                assert!(q.send(id));
                e.extend([
                    io(id, id, "origin_write"),
                    transfer(id, 0, if id == 2 { 1 } else { 2 }),
                ]);
            }
        }
        assert!(q.barrier(4));
        e.push(control("flush_submit", 4));
        // Newer write belongs to F2 only. Its lower IO stays incomplete past F1.
        assert!(q.admit(1) && q.send(1) && q.barrier(8));
        e.extend([
            write(1, 6, "4545", false),
            io(1, 1, "origin_write"),
            transfer(1, 0, 2),
            control("flush_submit", 8),
        ]);
        let mut attempt = 20;
        let mut probe = |events: &mut Vec<String>, seq: &mut Sequence, id: u64, should: bool| {
            let yes = seq.dispatch(id);
            assert_eq!(yes, should, "{order:?}, flush {id}");
            expected.push((
                events.len(),
                if yes {
                    Decision::Accepted
                } else {
                    Decision::Pending
                },
            ));
            let current = attempt;
            events.push(io(current, id, "origin_flush"));
            attempt += 1;
            current
        };
        probe(&mut e, &mut q, 4, false);
        let mut f1 = 0;
        for (index, id) in order.into_iter().enumerate() {
            if id == 5 {
                probe(&mut e, &mut q, 4, false);
                assert!(q.send(id));
                e.extend([io(id, id, "origin_write"), transfer(id, 0, 2)]);
            }
            if id == 2 {
                e.push(r#"{"event":"cancel_io","io":"2"}"#.into());
                probe(&mut e, &mut q, 4, false);
            }
            assert!(q.complete(id));
            assert!(!q.complete(id) && !q.send(id));
            e.push(if id == 2 {
                complete(id, "io_error", 0)
            } else {
                complete(id, "ok", 2)
            });
            e.push(mutation_commit(id, id));
            f1 = probe(&mut e, &mut q, 4, index == 2);
            probe(&mut e, &mut q, 8, false);
        }
        assert!(!q.dispatch(4));
        e.extend([persist(7, 0, 2), persist(5, 0, 2)]);
        // One byte reached the origin even though the write reported zero.
        let mut missing = e.clone();
        missing.push(complete(f1, "ok", 0));
        let bad = run_trace(&trace("4141414141414141", &missing));
        let failure = bad.evidence().violation.as_ref().unwrap();
        assert_eq!(failure.code, ViolationCode::FlushNotDurable);
        assert_eq!(failure.event_index, missing.len() as u64 - 1);
        e.extend([
            persist(2, 0, 1),
            complete(f1, "ok", 0),
            mutation_commit(4, f1),
        ]);
        assert!(q.settle_flush(4) && !q.drained());
        let mut crash = e.clone();
        crash.extend([power_loss(), origin("4242434144444141", "11111111")]);
        let r = run_trace(&trace("4141414141414141", &crash));
        assert_eq!(r.evidence().outcome, Outcome::Passed, "{:?}", r.evidence());
        probe(&mut e, &mut q, 8, false);
        assert!(q.complete(1));
        e.extend([complete(1, "ok", 2), mutation_commit(1, 1)]);
        let f2 = probe(&mut e, &mut q, 8, true);
        assert!(!q.drained());
        e.extend([
            persist(1, 0, 2),
            complete(f2, "ok", 0),
            mutation_commit(8, f2),
            power_loss(),
            origin("4242434144444545", "11111111"),
        ]);
        assert!(q.settle_flush(8) && q.drained());
        let run = run_trace(&trace("4141414141414141", &e));
        assert_eq!(
            run.evidence().outcome,
            Outcome::Passed,
            "{:?}",
            run.evidence()
        );
        for (i, d) in expected {
            assert_eq!(run.decision(i), Some(d), "{order:?} event {i}");
        }
    }
}
#[test]
fn two_partial_errors_later_overlap_and_failed_flush() {
    // A applies B,B at bytes 0..2. B applies C,C at 1..3. Both report
    // failure. A later write D covers byte 1 only and is outside F1.
    for reverse in [false, true] {
        let mut e = vec![
            write(7, 0, "424242", false),
            io(7, 7, "origin_write"),
            write(2, 1, "434343", false),
            io(2, 2, "origin_write"),
            transfer(7, 0, 2),
            transfer(2, 0, 2),
            control("flush_submit", 4),
            write(1, 1, "44", false),
            io(1, 1, "origin_write"),
            transfer(1, 0, 1),
        ];
        for id in if reverse { [2, 7] } else { [7, 2] } {
            let i = e.len();
            e.push(io(20 + id, 4, "origin_flush"));
            let pending = run_trace(&trace("41414141", &e));
            assert_eq!(pending.decision(i), Some(Decision::Pending));
            e.extend([
                complete(id, "io_error", if id == 7 { 1 } else { 0 }),
                mutation_commit(id, id),
            ]);
        }
        let pos = e.len();
        e.push(io(31, 4, "origin_flush"));
        let r = run_trace(&trace("41414141", &e));
        assert_eq!(r.decision(pos), Some(Decision::Accepted));
        // Durability must cover every applied version, including hidden
        // prefixes. Persisting A's older version cannot cover B at byte 1.
        for omit in 0..3 {
            let mut missing = e.clone();
            for (index, event) in [persist(7, 0, 1), persist(1, 0, 1), persist(2, 1, 1)]
                .into_iter()
                .enumerate()
            {
                if index != omit {
                    missing.push(event);
                }
            }
            if omit == 1 {
                missing.push(persist(7, 1, 1));
            }
            missing.push(complete(31, "ok", 0));
            let bad = run_trace(&trace("41414141", &missing));
            let fail = bad.evidence().violation.as_ref().unwrap();
            assert_eq!(fail.code, ViolationCode::FlushNotDurable);
            assert_eq!(fail.event_index, missing.len() as u64 - 1);
        }
        let mut valid = e.clone();
        valid.extend([
            persist(7, 0, 1),
            persist(1, 0, 1),
            persist(2, 1, 1),
            complete(31, "ok", 0),
            mutation_commit(4, 31),
            power_loss(),
            origin("42444341", "1111"),
        ]);
        let r = run_trace(&trace("41414141", &valid));
        assert_eq!(r.evidence().outcome, Outcome::Passed, "{:?}", r.evidence());

        // Failed F1 is not a successful barrier. F2 must still wait for the
        // later parent and cover all applied versions, even after retirement.
        e.extend([
            complete(31, "io_error", 0),
            mutation_commit(4, 31),
            control("retire_request", 7),
            control("retire_request", 2),
            control("flush_submit", 8),
        ]);
        let mut crash = e.clone();
        crash.extend([power_loss(), origin("41414141", "1111")]);
        let r = run_trace(&trace("41414141", &crash));
        assert_eq!(r.evidence().outcome, Outcome::Passed, "{:?}", r.evidence());
        let pending = e.len();
        e.extend([
            io(32, 8, "origin_flush"),
            complete(1, "ok", 1),
            mutation_commit(1, 1),
            io(33, 8, "origin_flush"),
            persist(1, 0, 1),
        ]);
        let mut missing = e.clone();
        missing.push(complete(33, "ok", 0));
        let bad = run_trace(&trace("41414141", &missing));
        assert_eq!(
            bad.evidence().violation.as_ref().unwrap().code,
            ViolationCode::FlushNotDurable
        );
        e.extend([
            persist(7, 0, 1),
            persist(2, 1, 1),
            complete(33, "ok", 0),
            mutation_commit(8, 33),
            power_loss(),
            origin("42444341", "1111"),
        ]);
        let r = run_trace(&trace("41414141", &e));
        assert_eq!(r.decision(pending), Some(Decision::Pending));
        assert_eq!(r.decision(pending + 3), Some(Decision::Accepted));
        assert_eq!(r.evidence().outcome, Outcome::Passed, "{:?}", r.evidence());
    }
}
#[test]
fn reverse_flush_completions_preserve_the_callers_result() {
    for first_failed in [true, false] {
        let mut e = vec![
            write(7, 0, "4242", false),
            io(7, 7, "origin_write"),
            transfer(7, 0, 1),
            control("flush_submit", 4),
            write(2, 1, "43", false),
            io(2, 2, "origin_write"),
            transfer(2, 0, 1),
            control("flush_submit", 8),
            complete(7, "io_error", 0),
            mutation_commit(7, 7),
            io(40, 4, "origin_flush"),
            io(80, 8, "origin_flush"),
            complete(2, "ok", 1),
            mutation_commit(2, 2),
            io(81, 8, "origin_flush"),
            persist(7, 0, 1),
        ];
        if first_failed {
            e.push(persist(2, 0, 1));
        }
        let mut q = Sequence::default();
        assert!(q.admit(7) && q.send(7) && q.barrier(4));
        assert!(q.admit(2) && q.send(2) && q.barrier(8));
        assert!(q.complete(7) && q.dispatch(4) && !q.dispatch(8));
        assert!(!q.settle_flush(8) && !q.dispatch(4));
        assert!(q.complete(2) && q.dispatch(8));
        let mut results = vec![];
        for (parent, child, failed) in [(8, 81, !first_failed), (4, 40, first_failed)] {
            let status = if failed { "io_error" } else { "ok" };
            e.extend([complete(child, status, 0), mutation_commit(parent, child)]);
            assert!(q.settle_flush(parent));
            assert!(!q.settle_flush(parent));
            assert_eq!(q.drained(), parent == 4);
            results.push(format!(r#"{{"event":"assert_result","request":"{parent}","status":"{status}","reported":"0"}}"#));
        }
        e.extend(results);
        e.extend([
            power_loss(),
            origin(if first_failed { "4243" } else { "4241" }, "11"),
        ]);
        let r = run_trace(&trace("4141", &e));
        assert_eq!(r.evidence().outcome, Outcome::Passed, "{:?}", r.evidence());
        assert_eq!(r.decision(10), Some(Decision::Accepted));
        assert_eq!(r.decision(11), Some(Decision::Pending));
        assert_eq!(r.decision(14), Some(Decision::Accepted));
    }
}

#[path = "stop/gate/deadline/write/split.rs"]
mod split;
use split::{End, Split};

// Trace v1 accepts one origin_write per parent. Project the children to
// distinct parents for the byte oracle. Do not infer native parent support.
#[test]
fn split_projection_matches_independent_bytes_and_flush_frontier() {
    let initial = "41".repeat(16);
    for order in [
        [31, 12, 8],
        [31, 8, 12],
        [8, 12, 31],
        [8, 31, 12],
        [12, 31, 8],
        [12, 8, 31],
    ] {
        let mut s = Split::new(7, 12, &[(8, 8..12), (31, 0..4), (12, 4..8)]).unwrap();
        let mut events = vec![
            write(31, 2, "42424242", false),
            write(12, 6, "43434343", false),
            write(8, 10, "44444444", false),
            control("flush_submit", 4),
        ];
        for id in [31, 12] {
            assert!(s.send(id));
            events.push(io(id, id, "origin_write"));
        }
        // Child 8 remains queued until its turn. Cancel and error reports
        // are not evidence that the origin was unchanged.
        for (id, off, n) in [(31, 0, 4), (12, 3, 1), (12, 0, 1)] {
            s.fragment(id, off, n).unwrap();
            events.push(transfer(id, off as u64, n as u64));
        }
        for (i, id) in order.into_iter().enumerate() {
            let pre = events.len();
            events.push(io(100 + i as u64, 4, "origin_flush"));
            let before = run_trace(&trace(&initial, &events));
            assert_eq!(before.decision(pre), Some(Decision::Pending));
            assert!(!s.settled());
            if id == 8 {
                assert!(s.send(8));
                s.fragment(8, 0, 1).unwrap();
                events.extend([
                    io(8, 8, "origin_write"),
                    transfer(8, 0, 1),
                    r#"{"event":"cancel_io","io":"8"}"#.into(),
                ]);
            }
            let (code, status, count) = match id {
                31 => ("ok", End::Ok, 4),
                12 => ("io_error", End::Error, 0),
                _ => ("cancelled", End::Cancelled, 1),
            };
            assert!(s.terminal(7, id, status, count));
            events.extend([complete(id, code, count as u64), mutation_commit(id, id)]);
        }
        let summary = s.summary().unwrap();
        assert!(!summary.full_success);
        assert_eq!(summary.affected, [0..5, 7..9]);
        let cut = events.len();
        events.push(io(110, 4, "origin_flush"));
        let expected = run_trace(&trace(&initial, &events));
        assert_eq!(expected.decision(cut), Some(Decision::Accepted));
        // Use only the aggregated ranges to select persistence events.
        // Withhold each individual byte once. A false success must be caught.
        let positions: Vec<_> = summary
            .affected
            .iter()
            .flat_map(|span| span.clone())
            .collect();
        for omit in positions.iter().copied().map(Some).chain([None]) {
            let mut replay = events.clone();
            for &p in &positions {
                if omit != Some(p) {
                    replay.push(persist([31, 12, 8][p / 4], (p % 4) as u64, 1));
                }
            }
            replay.push(complete(110, "ok", 0));
            if omit.is_some() {
                let failed = run_trace(&trace(&initial, &replay));
                let problem = failed.evidence().violation.as_ref().unwrap();
                assert_eq!(problem.code, ViolationCode::FlushNotDurable);
                assert_eq!(problem.event_index, replay.len() as u64 - 1);
            } else {
                replay.extend([
                    mutation_commit(4, 110),
                    power_loss(),
                    origin("41414242424243414143444141414141", "1111111111111111"),
                ]);
                let passed = run_trace(&trace(&initial, &replay));
                assert_eq!(
                    passed.evidence().outcome,
                    Outcome::Passed,
                    "{:?}",
                    passed.evidence()
                );
            }
        }
    }
}

// No accepted lower request is invented for a withdrawn child. This projection
// checks effects only; the split parent's admission rule is tested in Batch.
#[test]
fn cancelled_parent_keeps_effects_of_late_success_and_partial_failure() {
    for committed in [false, true] {
        for reverse in [false, true] {
            let mut split = Split::new(7, 6, &[(31, 0..2), (12, 2..4), (8, 4..6)]).unwrap();
            assert!(split.send(31) && split.reserve(12));
            if committed {
                assert!(split.claim(12));
            }
            assert!(split.cancel(7));
            assert!(!split.send(8));
            assert!(!split.claim(12));
            let mut events = vec![write(31, 0, "4242", false), io(31, 31, "origin_write")];
            if committed {
                assert!(split.dispatch(12));
                assert!(!split.confirm_unsent(7, 12));
                events.extend([write(12, 2, "4343", false), io(12, 12, "origin_write")]);
            }
            events.push(control("flush_submit", 4));
            for id in if reverse { [12, 31] } else { [31, 12] } {
                assert!(!split.settled());
                if id == 12 && !committed {
                    assert!(split.confirm_unsent(7, 12));
                    assert!(!split.dispatch(12));
                    continue;
                }
                let (n, code, status, reported) = if id == 31 {
                    (2, "ok", End::Ok, 2)
                } else {
                    (1, "io_error", End::Error, 0)
                };
                events.push(format!(r#"{{"event":"cancel_io","io":"{id}"}}"#));
                assert!(split.fragment(id, 0, n).is_some());
                assert!(split.terminal(7, id, status, reported));
                events.extend([
                    transfer(id, 0, n as u64),
                    complete(id, code, reported as u64),
                    mutation_commit(id, id),
                ]);
            }
            let summary = split.summary().unwrap();
            assert!(!summary.full_success);
            assert_eq!(
                summary.withdrawn,
                if committed { vec![8] } else { vec![8, 12] }
            );
            let visible = if committed { 3 } else { 2 };
            assert_eq!(summary.affected, vec![0..visible]);
            let index = events.len();
            events.extend([io(50, 4, "origin_flush"), persist(31, 0, 2)]);
            if committed {
                let mut incomplete = events.clone();
                incomplete.push(complete(50, "ok", 0));
                let bad = run_trace(&trace("414141414141", &incomplete));
                assert_eq!(
                    bad.evidence().violation.as_ref().unwrap().code,
                    ViolationCode::FlushNotDurable
                );
                events.push(persist(12, 0, 1));
            }
            events.extend([
                complete(50, "ok", 0),
                mutation_commit(4, 50),
                power_loss(),
                origin(
                    if committed {
                        "424243414141"
                    } else {
                        "424241414141"
                    },
                    "111111",
                ),
            ]);
            let result = run_trace(&trace("414141414141", &events));
            assert_eq!(result.decision(index), Some(Decision::Accepted));
            assert_eq!(
                result.evidence().outcome,
                Outcome::Passed,
                "{:?}",
                result.evidence()
            );
        }
    }
}

// A complete synthetic lower history is supplied separately from the retained
// collector prefix. Even a same-value transfer creates a durability obligation.
#[test]
fn truncated_observation_hides_a_failed_writes_tail() {
    for payload in ["42434343", "42434341"] {
        for tail_applied in [false, true] {
            let mut events = vec![
                write(7, 0, payload, false),
                io(7, 7, "origin_write"),
                transfer(7, 0, 1),
            ];
            if tail_applied {
                events.push(transfer(7, 3, 1));
            }
            events.extend([
                complete(7, "io_error", 0),
                mutation_commit(7, 7),
                control("flush_submit", 4),
                io(4, 4, "origin_flush"),
                persist(7, 0, 1),
            ]);
            // Only byte 0 is in the collector's retained prefix in both worlds.
            let mut prefix = events.clone();
            prefix.push(complete(4, "ok", 0));
            let replay = run_trace(&trace("41414141", &prefix));
            if tail_applied {
                let v = replay.evidence().violation.as_ref().unwrap();
                assert_eq!(v.code, ViolationCode::FlushNotDurable);
                assert_eq!(v.event_index, prefix.len() as u64 - 1);
                events.push(persist(7, 3, 1));
            } else {
                assert!(replay.evidence().violation.is_none());
            }
            let expected = if tail_applied && payload.ends_with("43") {
                "42414143"
            } else {
                "42414141"
            };
            events.extend([
                complete(4, "ok", 0),
                mutation_commit(4, 4),
                power_loss(),
                origin(expected, "1111"),
            ]);
            let full = run_trace(&trace("41414141", &events));
            assert_eq!(
                full.evidence().outcome,
                Outcome::Passed,
                "{:?}",
                full.evidence()
            );
        }
    }
}

// Same initial bytes and terminal reports for every ordering. Only the lower
// transfer order varies. Select durability events from the last effect per byte.
#[test]
fn overlapping_writes_need_application_order_not_terminal_order() {
    let mut trials = 0;
    for same_value in [false, true] {
        for left in [1, 2] {
            for right in [1, 2] {
                for last_completion in [1, 2] {
                    let b = if same_value { "4242" } else { "4343" };
                    let mut e = vec![
                        write(7, 0, "4242", false),
                        io(1, 7, "origin_write"),
                        write(3, 0, b, false),
                        io(2, 3, "origin_write"),
                        control("flush_submit", 9),
                    ];
                    for (offset, last) in [(0, left), (1, right)] {
                        e.extend([transfer(3 - last, offset, 1), transfer(last, offset, 1)]);
                    }
                    for id in [3 - last_completion, last_completion] {
                        let parent = if id == 1 { 7 } else { 3 };
                        e.extend([complete(id, "io_error", 0), mutation_commit(parent, id)]);
                        if id != last_completion {
                            let cut = e.len();
                            e.push(io(10, 9, "origin_flush"));
                            let partial = run_trace(&trace("4141", &e));
                            assert_eq!(partial.decision(cut), Some(Decision::Pending));
                        }
                    }
                    let index = e.len();
                    e.push(io(11, 9, "origin_flush"));
                    let mut wrong = e.clone();
                    wrong.extend([persist(last_completion, 0, 2), complete(11, "ok", 0)]);
                    let shortcut = run_trace(&trace("4141", &wrong));
                    if left != last_completion || right != last_completion {
                        let violation = shortcut.evidence().violation.as_ref().unwrap();
                        assert_eq!(violation.code, ViolationCode::FlushNotDurable);
                        assert_eq!(violation.event_index, wrong.len() as u64 - 1);
                    } else {
                        assert!(shortcut.evidence().violation.is_none());
                    }
                    let value = |id| if id == 1 || same_value { "42" } else { "43" };
                    let expected = format!("{}{}", value(left), value(right));
                    e.extend([
                        persist(left, 0, 1),
                        persist(right, 1, 1),
                        complete(11, "ok", 0),
                        mutation_commit(9, 11),
                        power_loss(),
                        origin(&expected, "11"),
                    ]);
                    let good = run_trace(&trace("4141", &e));
                    assert_eq!(good.decision(index), Some(Decision::Accepted));
                    assert_eq!(
                        good.evidence().outcome,
                        Outcome::Passed,
                        "{:?}",
                        good.evidence()
                    );
                    trials += 1;
                }
            }
        }
    }
    assert_eq!(trials, 16);
}

// Scaled boundary example: A [0,8), B [2,10), C [4,6).
// The evidence fixes B on [2,3), A on [7,8), C on [4,6).
// Only bytes 3 and 6 have competing last writers with no known ordering.
#[test]
fn variable_overlap_only_ambiguous_bytes_can_change() {
    let mut images = std::collections::BTreeSet::new();
    for choices in 0..4 {
        for order in ORDERS {
            let mut events = vec![
                write(7, 0, "4242424242424242", false),
                io(7, 7, "origin_write"),
                write(2, 2, "4343434343434343", false),
                io(2, 2, "origin_write"),
                write(5, 4, "4444", false),
                io(5, 5, "origin_write"),
                control("flush_submit", 4),
                transfer(7, 0, 3),
                transfer(2, 0, 1),
            ];
            let mut apply_pair = |offset: u64, b_last: bool| {
                let a = transfer(7, offset, 1);
                let b = transfer(2, offset - 2, 1);
                if b_last {
                    events.extend([a, b])
                } else {
                    events.extend([b, a])
                }
            };
            apply_pair(3, choices & 1 != 0);
            apply_pair(6, choices & 2 != 0);
            events.extend([
                transfer(2, 2, 2),
                transfer(7, 4, 2),
                transfer(5, 0, 2),
                transfer(2, 5, 3),
                transfer(7, 7, 1),
            ]);
            for id in order {
                events.extend([complete(id, "io_error", 0), mutation_commit(id, id)]);
            }
            let byte = |bit| if choices & bit != 0 { "43" } else { "42" };
            let data = format!("424243{}4444{}424343", byte(1), byte(2));
            events.extend([
                origin(&data, "1111111111"),
                io(20, 4, "origin_flush"),
                persist(7, 0, 8),
                persist(2, 0, 8),
                persist(5, 0, 2),
                complete(20, "ok", 0),
                mutation_commit(4, 20),
                power_loss(),
                origin(&data, "1111111111"),
            ]);
            let run = run_trace(&trace("41414141414141414141", &events));
            assert_eq!(
                run.evidence().outcome,
                Outcome::Passed,
                "{:?}",
                run.evidence()
            );
            images.insert(data);
        }
    }
    assert_eq!(images.len(), 4);
}

// The replay engine receives a concrete transfer schedule only. The proof
// gets the partial order only. Match both the verdict and the returned witness.
#[path = "stop/gate/deadline/write/batch/early/delayed/tail_loss/generation_cut/overlapping/variable/universal.rs"]
mod universal;
use universal::{Proof, prove};
const PERM25: [[usize; 3]; 6] = [
    [0, 1, 2],
    [0, 2, 1],
    [1, 0, 2],
    [1, 2, 0],
    [2, 0, 1],
    [2, 1, 0],
];

fn concrete25(order: [usize; 3], front: u8, durable: u8) -> bool {
    let mut events = Vec::new();
    for before in [true, false] {
        for i in 0..3 {
            if (front & (1 << i) != 0) == before {
                let id = 1 + i as u64;
                // Equal byte values must never substitute for a missing version.
                events.extend([write(id, 0, "42", false), io(id, id, "origin_write")]);
            }
        }
        if before {
            events.push(control("flush_submit", 4));
        }
    }
    for i in order {
        events.push(transfer(i as u64 + 1, 0, 1));
    }
    for id in [3, 1, 2] {
        events.extend([complete(id, "io_error", 0), mutation_commit(id, id)]);
    }
    let cut = events.len();
    events.push(io(4, 4, "origin_flush"));
    for i in 0..3 {
        if durable & (1 << i) != 0 {
            events.push(persist(i as u64 + 1, 0, 1));
        }
    }
    events.push(complete(4, "ok", 0));
    let completion = events.len() - 1;
    events.extend([
        mutation_commit(4, 4),
        power_loss(),
        origin(if durable != 0 { "42" } else { "41" }, "1"),
    ]);
    let run = run_trace(&trace("41", &events));
    assert_eq!(run.decision(cut), Some(Decision::Accepted));
    if let Some(v) = run.evidence().violation.as_ref() {
        assert_eq!(v.code, ViolationCode::FlushNotDurable);
        assert_eq!(v.event_index, completion as u64);
        false
    } else {
        assert_eq!(
            run.evidence().outcome,
            Outcome::Passed,
            "{:?}",
            run.evidence()
        );
        true
    }
}

#[test]
fn all_partial_orders_against_concrete_flush_replay() {
    let mut totals = [0usize; 3];
    for front in 0u8..8 {
        for durable in 0u8..8 {
            let results = PERM25.map(|p| concrete25(p, front, durable));
            for mask in 0u8..64 {
                let mut edges = [0u8; 3];
                for (k, (i, j)) in [(0, 1), (0, 2), (1, 0), (1, 2), (2, 0), (2, 1)]
                    .into_iter()
                    .enumerate()
                {
                    if mask & (1 << k) != 0 {
                        edges[i] |= 1 << j;
                    }
                }
                let consistent = |perm: [usize; 3]| {
                    let mut past = 0;
                    for i in perm {
                        if edges[i] & past != 0 {
                            return false;
                        }
                        past |= 1 << i;
                    }
                    true
                };
                let valid: Vec<_> = PERM25
                    .iter()
                    .enumerate()
                    .filter_map(|(i, &p)| consistent(p).then_some(i))
                    .collect();
                let answer = prove(7, front, durable, edges);
                if valid.is_empty() {
                    assert_eq!(answer, None);
                    totals[0] += 1;
                } else if valid.iter().all(|&i| results[i]) {
                    assert_eq!(answer, Some(Proof::Covered));
                    totals[1] += 1;
                } else {
                    let Some(Proof::Counterexample { missing, order }) = answer else {
                        panic!("lost counterexample")
                    };
                    let idx = PERM25.iter().position(|&p| p == order).unwrap();
                    assert!(valid.contains(&idx) && !results[idx]);
                    assert_ne!(front & (1 << missing), 0);
                    let pos = order.iter().position(|&x| x == missing).unwrap();
                    assert!(order[pos..].iter().all(|&x| durable & (1 << x) == 0));
                    totals[2] += 1;
                }
                if front == 4 && durable == 2 && mask == 1 {
                    assert_eq!(valid.len(), 3);
                    assert_eq!(valid.iter().filter(|&&i| !results[i]).count(), 1);
                }
            }
        }
    }
    assert_eq!(totals.iter().sum::<usize>(), 4096);
    println!(
        "invalid={} covered={} counterexample={}",
        totals[0], totals[1], totals[2]
    );
}

// Each of three origin transfers applies both bytes in one trace step.
// Only persistence may cover individual bytes. All three precede FLUSH.
fn replay26(order: [usize; 3], masks: [u8; 2]) -> bool {
    let mut e = Vec::new();
    for id in 1..=3 {
        e.extend([write(id, 0, "4242", false), io(id, id, "origin_write")]);
    }
    e.push(control("flush_submit", 4));
    for i in order {
        e.push(transfer(i as u64 + 1, 0, 2));
    }
    for id in [2, 3, 1] {
        e.extend([complete(id, "io_error", 0), mutation_commit(id, id)]);
    }
    let submit = e.len();
    e.push(io(4, 4, "origin_flush"));
    for (byte, mask) in masks.into_iter().enumerate() {
        for i in 0..3 {
            if mask & (1 << i) != 0 {
                e.push(persist(i + 1, byte as u64, 1));
            }
        }
    }
    let completion = e.len();
    e.extend([
        complete(4, "ok", 0),
        mutation_commit(4, 4),
        power_loss(),
        origin("4242", "11"),
    ]);
    let r = run_trace(&trace("4141", &e));
    assert_eq!(r.decision(submit), Some(Decision::Accepted));
    if let Some(v) = r.evidence().violation.as_ref() {
        assert_eq!(v.code, ViolationCode::FlushNotDurable);
        assert_eq!(v.event_index, completion as u64);
        false
    } else {
        assert_eq!(r.evidence().outcome, Outcome::Passed);
        true
    }
}
#[test]
fn whole_transfer_orders_match_replay() {
    use universal::{Segment, atomic};
    // Encode each observed pair on each byte independently. Enumerate
    // compatible permutations without calling the candidate graph code.
    let pairs = [(0, 1), (0, 2), (1, 0), (1, 2), (2, 0), (2, 1)];
    let mut graphs = [[0u8; 3]; 64];
    let mut possible = [0u8; 64];
    for mask in 0..64 {
        for (k, &(a, b)) in pairs.iter().enumerate() {
            if mask & (1 << k) != 0 {
                graphs[mask][a] |= 1 << b;
            }
        }
        for (n, p) in PERM25.iter().enumerate() {
            let position = |x| p.iter().position(|&i| i == x).unwrap();
            if pairs
                .iter()
                .enumerate()
                .all(|(k, &(a, b))| mask & (1 << k) == 0 || position(a) < position(b))
            {
                possible[mask] |= 1 << n;
            }
        }
    }
    let mut counts = [0usize; 5];
    let mut not_extendable = 0usize;
    for masks in (0..64).map(|bits| [bits & 7, bits >> 3]) {
        let outcomes = PERM25.map(|order| replay26(order, masks));
        for l in 0..64 {
            if possible[l] == 0 {
                continue;
            }
            for r in 0..64 {
                if possible[r] == 0 {
                    continue;
                }
                let segments = [
                    Segment {
                        active: 7,
                        durable: masks[0],
                        later: graphs[l],
                    },
                    Segment {
                        active: 7,
                        durable: masks[1],
                        later: graphs[r],
                    },
                ];
                let mut local_gap = None;
                for s in segments {
                    if let Proof::Counterexample { order, .. } =
                        prove(7, 7, s.durable, s.later).unwrap()
                    {
                        local_gap = Some(order);
                        break;
                    }
                }
                let valid = possible[l] & possible[r];
                let result = atomic(&segments, 7);
                if valid == 0 {
                    assert!(result.is_none());
                    counts[usize::from(local_gap.is_some())] += 1;
                    continue;
                }
                let first_impossible = local_gap.is_some_and(|order| {
                    let i = PERM25.iter().position(|&p| p == order).unwrap();
                    valid & (1 << i) == 0
                });
                let covered = (0..6).all(|i| valid & (1 << i) == 0 || outcomes[i]);
                if covered {
                    assert_eq!(result, Some((Proof::Covered, None)));
                    if local_gap.is_some() {
                        assert!(first_impossible);
                    }
                    counts[2 + usize::from(local_gap.is_some())] += 1;
                } else {
                    let Some((Proof::Counterexample { order, missing }, Some(byte))) = result
                    else {
                        panic!("false positive")
                    };
                    let n = PERM25.iter().position(|&p| p == order).unwrap();
                    assert!(valid & (1 << n) != 0 && !outcomes[n]);
                    let start = order.iter().position(|&x| x == missing).unwrap();
                    assert!(order[start..].iter().all(|&x| masks[byte] & (1 << x) == 0));
                    assert!(local_gap.is_some());
                    if first_impossible {
                        not_extendable += 1;
                    }
                    counts[4] += 1;
                }
            }
        }
    }
    assert_eq!(counts.iter().sum::<usize>(), 25 * 25 * 64);
    assert!(counts.iter().all(|&v| v > 0) && not_extendable > 0);
    println!(
        "global cycle with local cover/gap; both covered; local gap only; global gap: {counts:?}; first witness impossible but alternative exists: {not_extendable}"
    );
}

use split::Ticket;

// Project A's two child transfers as two trace-v1 parents admitted on the
// same side of FLUSH. X is ONE io_transfer; its persistence may be partial.
fn replay27(order: [usize; 3], ends: [usize; 3], parents: u8, durable: [u8; 2]) -> bool {
    let mut e = vec![];
    for before in [true, false] {
        if (parents & 1 != 0) == before {
            e.extend([
                write(1, 0, "42", false),
                io(1, 1, "origin_write"),
                write(2, 1, "43", false),
                io(2, 2, "origin_write"),
            ]);
        }
        if (parents & 2 != 0) == before {
            e.extend([write(3, 0, "4444", false), io(3, 3, "origin_write")]);
        }
        if before {
            e.push(control("flush_submit", 4));
        }
    }
    let mut bytes = [0u8; 2];
    for id in order {
        e.push(transfer(id as u64 + 1, 0, if id == 2 { 2 } else { 1 }));
        match id {
            0 => bytes[0] = 0x42,
            1 => bytes[1] = 0x43,
            _ => bytes.fill(0x44),
        }
    }
    let mut pending = vec![];
    let mut terminal = 0;
    for (n, id) in ends.into_iter().enumerate() {
        let needs_a = parents & 1 != 0 && terminal & 3 != 3;
        let needs_b = parents & 2 != 0 && terminal & 4 == 0;
        if needs_a || needs_b {
            pending.push(e.len());
            e.push(io(10 + n as u64, 4, "origin_flush"));
        }
        let child = id as u64 + 1;
        e.extend([
            complete(child, "io_error", 0),
            mutation_commit(child, child),
        ]);
        terminal |= 1 << id;
    }
    let visible = format!("{:02x}{:02x}", bytes[0], bytes[1]);
    e.push(origin(&visible, "11"));
    let submit = e.len();
    e.push(io(20, 4, "origin_flush"));
    for (offset, mask) in durable.into_iter().enumerate() {
        if mask & 1 != 0 {
            e.push(persist(offset as u64 + 1, 0, 1));
        }
        if mask & 2 != 0 {
            e.push(persist(3, offset as u64, 1));
        }
    }
    let completion = e.len();
    e.extend([complete(20, "ok", 0), mutation_commit(4, 20), power_loss()]);
    let r = run_trace(&trace("4141", &e));
    for i in pending {
        assert_eq!(r.decision(i), Some(Decision::Pending));
    }
    assert_eq!(r.decision(submit), Some(Decision::Accepted));
    if let Some(v) = r.evidence().violation.as_ref() {
        assert_eq!(v.code, ViolationCode::FlushNotDurable);
        assert_eq!(v.event_index, completion as u64);
        false
    } else {
        assert_eq!(r.evidence().outcome, Outcome::Passed);
        true
    }
}

#[test]
fn mixed_children_vs_whole_parent_shortcut() {
    use universal::mixed::Input;
    let mut counts = [0usize; 4];
    let mut runs = 0;
    for parents in 1..=3 {
        for masks in 0..16 {
            let durable = [masks & 3, masks >> 2];
            let results = PERM25.map(|order| {
                let outcomes = PERM25.map(|ends| {
                    runs += 1;
                    replay27(order, ends, parents, durable)
                });
                assert!(outcomes.iter().all(|&v| v == outcomes[0]));
                outcomes[0]
            });
            for left in [None, Some(true), Some(false)] {
                for right in [None, Some(true), Some(false)] {
                    let constraints = [left, right];
                    let matches = |p: [usize; 3]| {
                        let pos = |id| p.iter().position(|&i| i == id).unwrap();
                        (0..2).all(|i| {
                            constraints[i].is_none_or(|before| before == (pos(i) < pos(2)))
                        })
                    };
                    let valid: Vec<_> = (0..6).filter(|&i| matches(PERM25[i])).collect();
                    assert!(!valid.is_empty());
                    let all = valid.iter().all(|&i| results[i]);
                    let (proof, span) = Input::fixture(parents, durable, constraints)
                        .decide()
                        .unwrap();
                    assert_eq!(proof == Proof::Covered, all);
                    if let Proof::Counterexample { missing, order } = proof {
                        let n = PERM25.iter().position(|&p| p == order).unwrap();
                        assert!(valid.contains(&n) && !results[n]);
                        let byte = span.unwrap();
                        assert!(missing == byte || missing == 2);
                        assert_ne!(parents & if missing == 2 { 2 } else { 1 }, 0);
                        for id in &order[order.iter().position(|&x| x == missing).unwrap()..] {
                            if *id == 2 {
                                assert_eq!(durable[byte] & 2, 0);
                            }
                            if *id == byte {
                                assert_eq!(durable[byte] & 1, 0);
                            }
                        }
                    }
                    // Collapsing the two siblings to one position excludes X in the middle.
                    let collapsed: Vec<_> = valid
                        .iter()
                        .copied()
                        .filter(|&i| PERM25[i][1] != 2)
                        .collect();
                    match (collapsed.is_empty(), all) {
                        (true, _) => counts[0] += 1,
                        (false, true) => counts[1] += 1,
                        (false, false) if collapsed.iter().all(|&i| results[i]) => counts[2] += 1,
                        _ => counts[3] += 1,
                    }
                }
            }
        }
    }
    assert_eq!(runs, 1728);
    assert_eq!(counts.iter().sum::<usize>(), 432);
    assert!(counts.iter().all(|&n| n > 0));
    println!(
        "mixed replay={runs}, false contradiction / both covered / false cover / both gap = {counts:?}"
    );
}

// Independent concrete schedules. A transfer occurrence is either both bytes
// or a single fragment, with one actual terminal per original WRITE in both cases.
fn replay28<const N: usize>(
    ops: &[(usize, usize, usize)],
    front: u8,
    masks: [u8; N],
) -> ([bool; N], bool) {
    let mut e = Vec::new();
    for before in [true, false] {
        for id in 1..=2 {
            if (front & (1 << (id - 1)) != 0) == before {
                e.extend([
                    write(id, 0, &"42".repeat(N), false),
                    io(id, id, "origin_write"),
                ]);
            }
        }
        if before {
            e.push(control("flush_submit", 4));
        }
    }
    let mut last = [0; N];
    for &(id, start, len) in ops {
        e.push(transfer(id as u64, start as u64, len as u64));
        last[start..start + len].fill(id);
    }
    for id in [2, 1] {
        e.extend([complete(id, "io_error", 0), mutation_commit(id, id)]);
    }
    let submit = e.len();
    e.push(io(4, 4, "origin_flush"));
    for (offset, mask) in masks.into_iter().enumerate() {
        for id in 1..=2 {
            if mask & (1 << (id - 1)) != 0 {
                e.push(persist(id, offset as u64, 1));
            }
        }
    }
    let complete_at = e.len();
    e.extend([complete(4, "ok", 0), mutation_commit(4, 4), power_loss()]);
    let r = run_trace(&trace(&"41".repeat(N), &e));
    assert_eq!(r.decision(submit), Some(Decision::Accepted));
    let ok = if let Some(v) = r.evidence().violation.as_ref() {
        assert_eq!(v.code, ViolationCode::FlushNotDurable);
        assert_eq!(v.event_index, complete_at as u64);
        false
    } else {
        assert_eq!(r.evidence().outcome, Outcome::Passed);
        true
    };
    (last.map(|id| id == 2), ok)
}

#[test]
fn uncertain_atomicity_requires_both_hypotheses() {
    use universal::uncertain::{Finding::*, compare};
    fn permute(
        ops: &mut [(usize, usize, usize)],
        n: usize,
        f: &mut impl FnMut(&[(usize, usize, usize)]),
    ) {
        if n == ops.len() {
            f(ops);
            return;
        }
        for i in n..ops.len() {
            ops.swap(n, i);
            permute(ops, n + 1, f);
            ops.swap(n, i);
        }
    }
    let mut runs = 0;
    for split_a in [false, true] {
        let mut counts = [0; 5];
        for front in 1..=3 {
            for bits in 0..16 {
                let masks = [bits & 3, bits >> 2];
                let trials = [false, true].map(|split_x| {
                    let mut ops = vec![];
                    for (id, split) in [(1, split_a), (2, split_x)] {
                        if split {
                            ops.extend([(id, 0, 1), (id, 1, 1)]);
                        } else {
                            ops.push((id, 0, 2));
                        }
                    }
                    let mut rows = vec![];
                    permute(&mut ops, 0, &mut |p| {
                        rows.push(replay28(p, front, masks));
                        runs += 1;
                    });
                    rows
                });
                for left in [None, Some(true), Some(false)] {
                    for right in [None, Some(true), Some(false)] {
                        let constraints = [left, right];
                        let results = compare(split_a, front, 3, masks, constraints);
                        let mut both = true;
                        for (log, decision) in trials.iter().zip([results.whole, results.split]) {
                            let valid: Vec<_> = log
                                .iter()
                                .filter(|(order, _)| {
                                    (0..2).all(|i| constraints[i].is_none_or(|v| v == order[i]))
                                })
                                .collect();
                            if valid.is_empty() {
                                assert_eq!(decision, Unresolved);
                                both = false;
                                continue;
                            }
                            if valid.iter().all(|x| x.1) {
                                assert_eq!(decision, Covered);
                                continue;
                            }
                            both = false;
                            let Gap(byte) = decision else {
                                panic!("missing counterexample")
                            };
                            // The claimed failing byte must actually lack coverage
                            // in at least one matching failed concrete replay.
                            assert!(valid.iter().any(|(order, ok)| {
                                let last = if order[byte] { 2 } else { 1 };
                                !ok && (masks[byte] == 0
                                    || (front & last != 0 && masks[byte] & last == 0))
                            }));
                        }
                        assert_eq!(results.confirmed(), both);
                        counts[match (results.whole, results.split) {
                            (Covered, Covered) => 0,
                            (Covered, Gap(_)) => 1,
                            (Gap(_), Gap(_)) => 2,
                            (Unresolved, Covered) => 3,
                            (Unresolved, Gap(_)) => 4,
                            _ => panic!("unexpected asymmetry"),
                        }] += 1;
                    }
                }
            }
        }
        assert_eq!(counts.iter().sum::<usize>(), 432);
        if split_a {
            assert_eq!(counts[1] + counts[3] + counts[4], 0);
        } else {
            assert!(counts[1] > 0 && counts[3] > 0);
        }
        println!(
            "split_a={split_a}: both pass / split gap only / both gap / unresolved+pass / unresolved+gap = {counts:?}"
        );
    }
    assert_eq!(runs, 1824);
}

// Enumerate transfer schedules directly, without the candidate's grouping
// rule. Replay one representative for each distinct per-byte last-writer
// vector per layout; the two original parents always have the same value.
type Op29 = (usize, usize, usize);
fn histories29(a: u8, x: u8) -> std::collections::BTreeMap<[bool; 3], Vec<Op29>> {
    restricted_histories(a, x, 0)
}
fn restricted_histories(
    a: u8,
    x: u8,
    rule: usize,
) -> std::collections::BTreeMap<[bool; 3], Vec<Op29>> {
    let mut events = Vec::new();
    for (id, mask) in [(1, a), (2, x)] {
        let blocks: &[(usize, usize)] = match mask {
            0 => &[(0, 3)],
            1 => &[(0, 1), (1, 2)],
            2 => &[(0, 2), (2, 1)],
            3 => &[(0, 1), (1, 1), (2, 1)],
            _ => unreachable!(),
        };
        for &(start, len) in blocks {
            events.push((id, start, len));
        }
    }
    fn generate(ops: &mut [Op29], i: usize, visit: &mut impl FnMut(&[Op29])) {
        if i == ops.len() {
            visit(ops);
            return;
        }
        for k in i..ops.len() {
            ops.swap(i, k);
            generate(ops, i + 1, visit);
            ops.swap(i, k);
        }
    }
    let mut unique = std::collections::BTreeMap::new();
    generate(&mut events, 0, &mut |ops| {
        let offsets: Vec<_> = ops.iter().filter(|o| o.0 == 2).map(|o| o.1).collect();
        if rule == 1 && !offsets.is_sorted() {
            return;
        }
        if rule == 2 && !offsets.iter().rev().is_sorted() {
            return;
        }
        let mut order = [false; 3];
        for &(id, start, len) in ops {
            order[start..start + len].fill(id == 2);
        }
        unique.entry(order).or_insert_with(|| ops.to_vec());
    });
    unique
}

#[test]
fn endpoints_and_both_intermediates_agree_on_confirmation() {
    use universal::{intermediate::Evidence3, uncertain::Finding::*};
    let mut replayed = 0;
    let mut totals = [0usize; 5];
    let mut intermediate_differences = 0;
    for a in 0..4 {
        let layouts = [0, 1, 2, 3].map(|x| histories29(a, x));
        for mid in [1, 2] {
            assert!(layouts[0].keys().all(|key| layouts[mid].contains_key(key)));
            assert!(layouts[mid].keys().all(|key| layouts[3].contains_key(key)));
        }
        for parents in 1..=3 {
            for bits in 0u8..64 {
                let persisted = [bits & 3, (bits >> 2) & 3, (bits >> 4) & 3];
                let results = layouts.each_ref().map(|world| {
                    world
                        .iter()
                        .map(|(&key, ops)| {
                            let (seen, ok) = replay28(ops, parents, persisted);
                            assert_eq!(seen, key);
                            replayed += 1;
                            (key, ok)
                        })
                        .collect::<Vec<_>>()
                });
                for mut code in 0..27 {
                    let before_x = std::array::from_fn(|_| {
                        let digit = code % 3;
                        code /= 3;
                        [None, Some(true), Some(false)][digit]
                    });
                    let evidence = Evidence3 {
                        parents,
                        terminal: 3,
                        persisted,
                        before_x,
                    };
                    let mut verdicts = [Unresolved; 4];
                    let mut all = true;
                    for x in 0..4 {
                        let compatible: Vec<_> = results[x]
                            .iter()
                            .filter(|(order, _)| {
                                (0..3).all(|i| before_x[i].is_none_or(|v| v == order[i]))
                            })
                            .collect();
                        let v = evidence.assess(a, x as u8);
                        verdicts[x] = v;
                        if compatible.is_empty() {
                            assert_eq!(v, Unresolved);
                            all = false;
                        } else if compatible.iter().all(|row| row.1) {
                            assert_eq!(v, Covered);
                        } else {
                            all = false;
                            let Gap(i) = v else {
                                panic!("missed failing order")
                            };
                            assert!(compatible.iter().any(|(order, ok)| {
                                let latest = if order[i] { 2 } else { 1 };
                                !ok && (persisted[i] == 0
                                    || (parents & latest != 0 && persisted[i] & latest == 0))
                            }));
                        }
                    }
                    assert_eq!(evidence.endpoints(a), all);
                    if (verdicts[1] == Covered) != (verdicts[2] == Covered) {
                        intermediate_differences += 1;
                    }
                    totals[match (verdicts[0], verdicts[3]) {
                        (Covered, Covered) => 0,
                        (Covered, Gap(_)) => 1,
                        (Gap(_), Gap(_)) => 2,
                        (Unresolved, Covered) => 3,
                        (Unresolved, Gap(_)) => 4,
                        _ => panic!("not nested"),
                    }] += 1;
                }
            }
        }
    }
    assert_eq!(totals.iter().sum::<usize>(), 20736);
    println!(
        "3-span endpoints: {totals:?}; mixed confirmation differs {intermediate_differences}; replayed {replayed}"
    );
}

#[test]
fn imposing_offset_order_on_only_the_split_hypothesis_is_unsound() {
    // Require X to cover all three bytes, with only A before X[0] observed.
    // A mistaken ascending-only split excludes a middle counterexample.
    let persists = [2, 2, 2];
    let mut kept = 0;
    for position in 0..4 {
        let mut asc = vec![(2, 0, 1), (2, 1, 1), (2, 2, 1)];
        asc.insert(position, (1, 0, 3));
        let (order, ok) = replay28(&asc, 3, persists);
        if order[0] {
            assert!(ok);
            kept += 1;
        }
    }
    assert_eq!(kept, 1);
    assert!(replay28(&[(1, 0, 3), (2, 0, 3)], 3, persists).1);
    let mid = replay28(&[(2, 1, 2), (1, 0, 3), (2, 0, 1)], 3, persists);
    assert_eq!(mid, ([true, false, false], false));
    let full = replay28(&[(2, 1, 1), (2, 2, 1), (1, 0, 3), (2, 0, 1)], 3, persists);
    assert_eq!(mid, full);
}

// Enumerate actual operations BEFORE grouping equivalent byte outcomes.
// The independent reference never uses the candidate's reachability logic.
#[test]
fn checked_shortcut_matches_direct_evaluation() {
    let mut unsafe_reasons = [0usize; 3];
    use universal::intermediate::Evidence3;
    use universal::switch::{Rule::*, decide, possibilities};
    let mut counts = [0usize; 5];
    let mut replayed = 0;
    for a in 0..4 {
        let mut tables = Vec::new();
        for x in 0..4 {
            let mut row = Vec::new();
            for (r, rule) in [Free, Ascending, Descending].into_iter().enumerate() {
                let histories = restricted_histories(a, x, r);
                let bits = possibilities(a, x, rule);
                let direct = histories.keys().fold(0u8, |set, v| {
                    let n = usize::from(v[0]) + 2 * usize::from(v[1]) + 4 * usize::from(v[2]);
                    set | (1 << n)
                });
                assert_eq!(bits, direct, "a={a} x={x} rule={rule:?}");
                row.push((bits, histories));
            }
            tables.push(row);
        }
        for parents in 1..=3 {
            for persistence in 0u8..64 {
                let persisted = [
                    persistence & 3,
                    (persistence >> 2) & 3,
                    (persistence >> 4) & 3,
                ];
                let mut actual = vec![];
                for row in &tables {
                    let mut rr = vec![];
                    for (_, histories) in row {
                        let mut outcomes = Vec::new();
                        for (&v, ops) in histories {
                            let (seen, ok) = replay28(ops, parents, persisted);
                            assert_eq!(seen, v);
                            outcomes.push((v, ok));
                            replayed += 1;
                        }
                        rr.push(outcomes);
                    }
                    actual.push(rr);
                }
                for mut code in 0..27 {
                    let before_x = std::array::from_fn(|_| {
                        let k = code % 3;
                        code /= 3;
                        [None, Some(true), Some(false)][k]
                    });
                    let same = Evidence3 {
                        parents,
                        terminal: 3,
                        before_x,
                        persisted,
                    };
                    let mut refs = vec![];
                    for row in &actual {
                        let mut per_rule = vec![];
                        for outcomes in row {
                            let valid: Vec<_> = outcomes
                                .iter()
                                .filter(|(v, _)| {
                                    (0..3).all(|k| before_x[k].is_none_or(|b| b == v[k]))
                                })
                                .collect();
                            let fails = valid.iter().any(|x| !x.1);
                            let keys: Vec<_> = valid.iter().map(|x| x.0).collect();
                            per_rule.push((keys, fails));
                        }
                        refs.push(per_rule);
                    }
                    for policy in 0..27 {
                        let rules = [0, policy % 3, (policy / 3) % 3, policy / 9];
                        let raw = std::array::from_fn(|i| Some(tables[i][rules[i]].0));
                        let got = decide(raw, same);
                        let full = rules
                            .iter()
                            .enumerate()
                            .map(|(i, &r)| &refs[i][r])
                            .collect::<Vec<_>>();
                        let mut gaps = 0u8;
                        let mut missing = 0u8;
                        for (i, (keys, fails)) in full.iter().enumerate() {
                            if keys.is_empty() {
                                missing |= 1 << i;
                            }
                            if *fails {
                                gaps |= 1 << i;
                            }
                        }
                        let nested = missing == 0
                            && [1usize, 2].iter().all(|&i| {
                                full[0].0.iter().all(|v| full[i].0.contains(v))
                                    && full[i].0.iter().all(|v| full[3].0.contains(v))
                            });
                        assert_eq!(got.checked, if nested { 9 } else { 15 });
                        assert_eq!(got.gaps, gaps & got.checked);
                        assert_eq!(got.unknown, missing);
                        assert_eq!(got.confirmed(), (gaps | missing) == 0);
                        let endpoints_alone = (gaps | missing) & 9 == 0;
                        if endpoints_alone && !got.confirmed() {
                            unsafe_reasons[match (gaps != 0, missing != 0) {
                                (true, false) => 0,
                                (false, true) => 1,
                                (true, true) => 2,
                                _ => unreachable!(),
                            }] += 1;
                        }
                        counts[match (nested, got.confirmed(), endpoints_alone) {
                            (true, true, _) => 0,
                            (true, false, _) => 1,
                            (false, true, _) => 2,
                            (false, false, true) => 3,
                            (false, false, false) => 4,
                        }] += 1;
                    }
                }
            }
        }
    }
    assert_eq!(counts.iter().sum::<usize>(), 559872);
    assert!(counts.iter().all(|&n| n > 0));
    assert_eq!(unsafe_reasons.iter().sum::<usize>(), counts[3]);
    println!(
        "switch totals: {counts:?} concrete={replayed} gap_only/empty_only/both={unsafe_reasons:?}"
    );
}

// Three one-byte writes, equal payload, same C/A/B completions (error,
// reported zero). Only A was admitted before FLUSH. B alone persisted.
// This is a regression against extending the two-writer key to three.
#[test]
fn same_last_writer_is_not_a_durability_key() {
    const A: u8 = 1;
    const B: u8 = 2;
    const C: u8 = 4;
    let abc = [0, 1, 2];
    let bac = [1, 0, 2];
    assert_eq!(abc.last(), bac.last());
    assert!(concrete25(abc, A, B));
    assert!(!concrete25(bac, A, B));

    // Keeping just the last writer loses the B-before-A counterexample.
    // A->C and B->C alone do not determine the order between A and B.
    let gap = Proof::Counterexample {
        missing: 0,
        order: bac,
    };
    assert_eq!(prove(A | B | C, A, B, [C, C, 0]), Some(gap));
    assert_eq!(prove(A | B | C, A, B, [B, C, 0]), Some(Proof::Covered));
    assert_eq!(prove(A | B | C, A, B, [C, A, 0]), Some(gap));

    // Controls: persisting the actual last writer covers either order.
    // Requiring that last version while persisting only B covers neither.
    for order in [abc, bac] {
        assert!(concrete25(order, A, C));
        assert!(!concrete25(order, A | B | C, B));
    }
}

#[path = "flush_boundary/coverage.rs"]
mod coverage;
