//! Offline policy experiment around the unmodified replay engine.
//! A successful local drain is not evidence for an earlier FLUSH.
use super::*;
use cache_types::evidence::Terminal;
use cache_types::trace::Decision as D;
fn read(request: u64, offset: u64, length: u64) -> String {
    format!(
        r#"{{"event":"read_submit","request":"{request}","offset":"{offset}","length":"{length}"}}"#
    )
}
fn commit(request: u64, io: u64) -> String {
    format!(r#"{{"event":"read_commit","request":"{request}","io":"{io}"}}"#)
}
fn assert_read(request: u64, data: &str, known: &str) -> String {
    format!(r#"{{"event":"assert_read","request":"{request}","data":"{data}","known":"{known}"}}"#)
}
fn bind(line: u64) -> String {
    format!(r#"{{"event":"slot_bind","slot":"0","line":"{line}"}}"#)
}
fn fill(request: u64, line: u64) -> String {
    format!(r#"{{"event":"fill_begin","request":"{request}","line":"{line}"}}"#)
}
fn cache_io(io: u64, request: u64, source: Option<u64>) -> String {
    let (target, source) = source.map_or(("cache_read", "null".to_owned()), |id| {
        ("cache_write", format!("\"{id}\""))
    });
    format!(
        r#"{{"event":"io_submit","io":"{io}","request":"{request}","target":"{target}","slot":"0","source":{source}}}"#
    )
}
fn publish(io: u64) -> String {
    format!(r#"{{"event":"cache_publish","io":"{io}"}}"#)
}
fn cache_visible(valid: bool) -> String {
    format!(r#"{{"event":"assert_cache","slot":"0","valid":{valid}}}"#)
}
fn invalidate() -> String {
    r#"{"event":"epoch_invalidate","reason":"disable"}"#.to_owned()
}
fn resume() -> String {
    r#"{"event":"resume_cache"}"#.to_owned()
}
fn warm(line: u64, len: u64) -> Vec<String> {
    vec![
        bind(line),
        fill(1, line),
        io(1, 1, "origin_read"),
        transfer(1, 0, len),
        complete(1, "ok", len),
        cache_io(2, 1, Some(1)),
        transfer(2, 0, len),
        complete(2, "ok", len),
        publish(2),
    ]
}

fn mixed_example() -> Verdict {
    assess(&interleaved(), [6, 0, 0])
}

fn allow_cold(verdict: &Verdict, drained: bool, revalidated: bool, other_block: bool) -> bool {
    drained && revalidated && !other_block && matches!(verdict, Established)
}

#[test]
fn drain_cannot_certify_an_ambiguous_flush() {
    let verdict = mixed_example();
    assert!(matches!(verdict, Counterexample { .. }));
    let mut log = warm(0, 2);
    log.extend([
        cache_visible(true),
        invalidate(),
        cache_visible(false),
        control("retire_request", 1),
    ]);
    let r = run_trace(&trace("4141", &log));
    let drained = r.evidence().terminal == Terminal::Drained;
    assert!(drained);
    let mut blind = log.clone();
    blind.extend([resume(), fill(2, 0)]);
    let result = run_trace(&trace("4141", &blind));
    assert_eq!(result.decision(log.len()), Some(D::Accepted));
    assert_eq!(result.decision(log.len() + 1), Some(D::Accepted));
    assert!(!allow_cold(&verdict, drained, true, false));
}
// No additional edge is used, including when a favourable schedule exists.
fn policy_events(verdict: &Verdict, drained: bool, verified: bool, other: bool) -> Vec<String> {
    let mut events = vec![invalidate()];
    if allow_cold(verdict, drained, verified, other) {
        events.push(resume());
    }
    events
}

#[test]
fn missing_order_keeps_all_124_on_hold() {
    let mut ids = std::collections::BTreeSet::new();
    let mut lower = std::collections::BTreeMap::new();
    for row in include_str!("../../fixtures/mixed-124.csv").lines().skip(1) {
        let values: Vec<_> = row
            .split(',')
            .take(5)
            .map(|s| s.parse::<usize>().unwrap())
            .collect();
        let [front, mask, bits, good, bad] = values[..] else {
            panic!("bad ledger")
        };
        assert!(good > 0 && bad > 0 && ids.insert((front, mask, bits)));
        let mut e = interleaved();
        e.front = front as u8;
        e.durable = [(7, 0, 1), (7, 1, 2), (2, 0, 1), (2, 1, 2)]
            .into_iter()
            .enumerate()
            .filter_map(|(i, s)| (mask & (1 << i) != 0).then_some(s))
            .collect();
        let mut edges = [0; 3];
        for (k, (a, b)) in [(0, 1), (0, 2), (1, 0), (1, 2), (2, 0), (2, 1)]
            .into_iter()
            .enumerate()
        {
            if bits & (1 << k) != 0 {
                edges[a] |= 1 << b;
            }
        }
        let v = assess(&e, edges);
        let Counterexample { order, missing } = &v else {
            panic!("mixed evidence upgraded")
        };
        assert!(!missing.is_empty());
        assert!(
            !*lower
                .entry((front, mask, *order))
                .or_insert_with(|| replay_fragments(&e, order, true))
        );
        let mut accepted = 0;
        let mut failed = 0;
        for o in PERM25 {
            if (0..3).all(|k| o[..k].iter().all(|&prev| edges[o[k]] & (1 << prev) == 0)) {
                if *lower
                    .entry((front, mask, o))
                    .or_insert_with(|| replay_fragments(&e, &o, true))
                {
                    accepted += 1;
                } else {
                    failed += 1;
                }
            }
        }
        assert_eq!((accepted, failed), (good, bad));
        // Even an independently successful revalidation cannot promote this evidence.
        assert_eq!(policy_events(&v, true, true, false), [invalidate()]);
    }
    assert_eq!(ids.len(), 124);
    assert_eq!(lower.len(), 108);
}

#[test]
fn disabled_epoch_rejects_late_hit_or_fill_without_refunding_the_lease() {
    let v = mixed_example();
    for hit in [true, false] {
        let mut log = warm(0, 2);
        if hit {
            log.extend([
                cache_visible(true),
                read(2, 0, 2),
                cache_io(3, 2, None),
                transfer(3, 0, 2),
            ]);
        } else {
            log.truncate(7); // SSD fill already sent, not terminal
        }
        log.extend(policy_events(&v, false, true, false));
        log.push(cache_visible(false));
        let lease = log.len();
        log.push(bind(0));
        let pending = run_trace(&trace("4141", &log));
        assert_eq!(pending.decision(lease), Some(D::Pending));
        assert_eq!(pending.evidence().pending_ios, 1);
        // A hypothetical direct resume is still blocked by the actual old child.
        let mut probe = log.clone();
        probe.push(resume());
        assert_eq!(
            run_trace(&trace("4141", &probe)).decision(log.len()),
            Some(D::Pending)
        );
        if hit {
            log.extend([complete(3, "ok", 2), commit(2, 3)]);
        } else {
            log.extend([complete(2, "ok", 2), publish(2)]);
        }
        let old = log.len() - 1;
        log.push(cache_visible(false));
        if hit {
            log.extend([
                io(4, 2, "origin_read"),
                transfer(4, 0, 2),
                complete(4, "ok", 2),
                commit(2, 4),
                assert_read(2, "4141", "11"),
            ]);
        }
        let end = run_trace(&trace("4141", &log));
        assert_eq!(end.evidence().terminal, Terminal::Drained);
        assert_eq!(end.decision(old), Some(D::Rejected));
        assert_eq!(
            end.evidence().outcome,
            Outcome::Passed,
            "{:?}",
            end.evidence()
        );
        assert!(!allow_cold(&v, true, true, false));
        let index = log.len();
        log.extend([
            fill(5, 0),
            read(6, 0, 2),
            cache_io(6, 6, None),
            io(7, 6, "origin_read"),
            transfer(7, 0, 2),
            complete(7, "ok", 2),
            commit(6, 7),
            assert_read(6, "4141", "11"),
        ]);
        let r = run_trace(&trace("4141", &log));
        assert_eq!(r.decision(index), Some(D::Rejected));
        assert_eq!(r.decision(index + 2), Some(D::Rejected));
        assert_eq!(r.decision(index + 3), Some(D::Accepted));
        assert_eq!(r.evidence().outcome, Outcome::Passed, "{:?}", r.evidence());
    }
}

#[test]
fn evidence_and_reentry_have_separate_conditions() {
    let mut e = interleaved();
    let conflicting = assess(&e, [2, 4, 1]);
    assert_eq!(conflicting, Contradiction);
    e.complete = false;
    let absent = assess(&e, [0; 3]);
    assert_eq!(absent, Incomplete);
    for v in [conflicting, absent, mixed_example()] {
        assert_eq!(policy_events(&v, true, true, false), [invalidate()]);
    }
    // Independent positive control: both fragments already durable.
    // No fabricated ordering evidence and no retroactive change to the mixed cases.
    e.complete = true;
    e.durable = vec![(7, 0, 2)];
    let v = assess(&e, [0; 3]);
    assert_eq!(v, Established);
    for (drained, verified, other) in [
        (false, true, false),
        (true, false, false),
        (true, true, true),
    ] {
        assert!(!allow_cold(&v, drained, verified, other));
    }
    let mut log = warm(0, 2);
    log.extend(policy_events(&v, true, true, false));
    log.push(cache_visible(false));
    let next = log.len();
    log.push(fill(5, 0));
    let ok = run_trace(&trace("4141", &log));
    assert_eq!(ok.decision(next), Some(D::Accepted));
    assert!(ok.evidence().violation.is_none());
}
// Range invalidation cannot establish a session-wide stop. A disjoint
// warm line would still be served. Disabling cannot repair a failed FLUSH.
#[test]
fn range_only_is_not_a_session_stop_and_disable_is_not_persistence() {
    let initial = "41".repeat(8192);
    for disable in [false, true] {
        let mut log = warm(1, 4096);
        log.extend([
            cache_visible(true),
            write(7, 0, "4242", false),
            io(7, 7, "origin_write"),
            control("flush_submit", 9),
            write(8, 0, "4242", false),
            io(8, 8, "origin_write"),
            transfer(7, 0, 1),
            transfer(8, 0, 2),
            transfer(7, 1, 1),
            complete(7, "io_error", 0),
            mutation_commit(7, 7),
            complete(8, "io_error", 0),
            mutation_commit(8, 8),
        ]);
        if disable {
            log.extend(policy_events(&mixed_example(), true, true, false));
        }
        log.extend([
            cache_visible(!disable),
            read(10, 4096, 2),
            cache_io(10, 10, None),
        ]);
        let hit = log.len() - 1;
        let old = run_trace(&trace(&initial, &log));
        assert!(old.evidence().violation.is_none());
        assert_eq!(
            old.decision(hit),
            Some(if disable { D::Rejected } else { D::Accepted })
        );
        if !disable {
            log.extend([transfer(10, 0, 2), complete(10, "ok", 2), commit(10, 10)]);
        } else {
            log.extend([
                io(11, 10, "origin_read"),
                transfer(11, 0, 2),
                complete(11, "ok", 2),
                commit(10, 11),
            ]);
        }
        log.extend([
            assert_read(10, "4141", "11"),
            io(9, 9, "origin_flush"),
            persist(8, 0, 2),
            complete(9, "ok", 0),
        ]);
        let r = run_trace(&trace(&initial, &log));
        let v = r.evidence().violation.as_ref().unwrap();
        assert_eq!(v.code, ViolationCode::FlushNotDurable);
        assert_eq!(v.event_index, log.len() as u64 - 1);
    }
}

#[path = "cold_successor.rs"]
mod cold_successor;
