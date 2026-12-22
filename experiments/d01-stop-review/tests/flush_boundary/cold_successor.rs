//! Host-only recovery candidate. It assumes admission is sealed, original
//! target checks are external and serialized, and the service stays alive.
//! A later synchronization request has no authority over an earlier verdict.
use super::*;

fn old_read(returned: bool, terminal: bool) -> Vec<String> {
    let mut log = warm(0, 2);
    log.extend([
        cache_visible(true),
        read(2, 0, 2),
        cache_io(3, 2, None),
        transfer(3, 0, 2),
        invalidate(),
        cache_visible(false),
        control("retire_request", 1),
    ]);
    if terminal {
        log.extend([complete(3, "ok", 2), commit(2, 3)]);
        if returned {
            log.extend([
                io(4, 2, "origin_read"),
                transfer(4, 0, 2),
                complete(4, "ok", 2),
                commit(2, 4),
                assert_read(2, "4141", "11"),
                control("retire_request", 2),
            ]);
        }
    }
    log
}

fn drained(log: &[String]) -> bool {
    let r = run_trace(&trace("4141", log));
    r.evidence().violation.is_none()
        && r.evidence().terminal == Terminal::Drained
        && r.evidence().pending_ios == 0
}

// Synthetic independent identity snapshots. A matching byte sample cannot
// replace the target, incarnation or the exclusion of intervening writers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Origin {
    device: u8,
    generation: u64,
}
const EXPECTED: Origin = Origin {
    device: 4,
    generation: 23,
};
const STALE: Origin = Origin {
    device: 4,
    generation: 22,
};
const OTHER: Origin = Origin {
    device: 5,
    generation: 23,
};
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Sync {
    NotStarted,
    Pending,
    Failed,
    FalseSuccess,
    Verified,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Stop {
    Outstanding,
    ReturnMissing,
    Blocked,
    Identity,
    SyncHeld,
    Changed,
}
struct Trial38 {
    log: Vec<String>,
    sync: Sync,
    result: Result<u64, Stop>,
}

fn recover(
    terminal: bool,
    returned: bool,
    blocked: bool,
    before: Option<Origin>,
    sync: Sync,
    after: Option<Origin>,
) -> Trial38 {
    through_check(
        terminal,
        returned,
        blocked,
        before,
        sync,
        after,
        commit_window::uninterrupted,
    )
}

fn through_check(
    terminal: bool,
    returned: bool,
    blocked: bool,
    before: Option<Origin>,
    sync: Sync,
    after: Option<Origin>,
    at_cut: impl FnOnce(Vec<String>) -> Trial38,
) -> Trial38 {
    let mut log = old_read(returned, terminal);
    let stop = |log, sync, why| Trial38 {
        log,
        sync,
        result: Err(why),
    };
    let old = run_trace(&trace("4141", &log));
    assert!(old.evidence().violation.is_none());
    if old.evidence().pending_ios != 0 {
        return stop(log, Sync::NotStarted, Stop::Outstanding);
    }
    // The late hit has been rejected; require the actual fallback and caller retirement.
    if !returned || old.decision(log.len() - 1) != Some(D::Accepted) || !drained(&log) {
        return stop(log, Sync::NotStarted, Stop::ReturnMissing);
    }
    if blocked {
        return stop(log, Sync::NotStarted, Stop::Blocked);
    }
    // A distinct, synthetic ordinary write made while disabled. It supplies
    // a nonempty synchronization frontier and distinguishes old from new data.
    log.extend([
        write(7, 0, "4243", false),
        io(7, 7, "origin_write"),
        transfer(7, 0, 2),
        complete(7, "ok", 2),
        mutation_commit(7, 7),
        origin("4243", "11"),
    ]);
    after_write157(log, before, sync, after, at_cut)
}
fn after_write157(
    mut log: Vec<String>,
    before: Option<Origin>,
    sync: Sync,
    after: Option<Origin>,
    at_cut: impl FnOnce(Vec<String>) -> Trial38,
) -> Trial38 {
    let stop = |log, sync, why| Trial38 {
        log,
        sync,
        result: Err(why),
    };
    assert!(drained(&log));
    if before != Some(EXPECTED) {
        return stop(log, Sync::NotStarted, Stop::Identity);
    }
    if sync == Sync::NotStarted {
        return stop(log, sync, Stop::SyncHeld);
    }
    log.extend([control("flush_submit", 9), io(9, 9, "origin_flush")]);
    let issue = log.len() - 1;
    let issued = run_trace(&trace("4141", &log));
    assert_eq!(issued.decision(issue), Some(D::Accepted));
    assert_eq!(issued.evidence().pending_ios, 1);
    if sync == Sync::Pending {
        return stop(log, sync, Stop::SyncHeld);
    }
    let status = if sync == Sync::Failed {
        "io_error"
    } else {
        "ok"
    };
    if sync != Sync::Failed {
        log.push(persist(7, 0, if sync == Sync::Verified { 2 } else { 1 }));
    }
    log.extend([
        complete(9, status, 0),
        mutation_commit(9, 9),
        format!(r#"{{"event":"assert_result","request":"9","status":"{status}","reported":"0"}}"#),
    ]);
    let observed = run_trace(&trace("4141", &log));
    if let Some(v) = observed.evidence().violation.as_ref() {
        assert_eq!(v.code, ViolationCode::FlushNotDurable);
        return stop(log, Sync::FalseSuccess, Stop::SyncHeld);
    }
    if status != "ok" || !drained(&log) {
        return stop(log, sync, Stop::SyncHeld);
    }
    if before != after {
        return stop(log, sync, Stop::Changed);
    }
    let mut power = log.clone();
    power.extend([power_loss(), origin("4243", "11")]);
    assert_eq!(
        run_trace(&trace("4141", &power)).evidence().outcome,
        Outcome::Passed
    );
    at_cut(log)
}

fn commit_cold(mut log: Vec<String>, sync: Sync) -> Trial38 {
    // A successor uses the new disabled epoch, no visibility from the old slot.
    let index = log.len();
    log.extend([resume(), cache_visible(false)]);
    let resumed = run_trace(&trace("4141", &log));
    assert_eq!(resumed.decision(index), Some(D::Accepted));
    assert!(resumed.evidence().violation.is_none());
    Trial38 {
        log,
        sync,
        result: Ok(2),
    }
}

#[test]
fn a_failed_sync_is_not_a_cold_start_permit() {
    let r = recover(
        true,
        true,
        false,
        Some(EXPECTED),
        Sync::Failed,
        Some(EXPECTED),
    );
    assert!(drained(&r.log));
    assert_eq!(r.result, Err(Stop::SyncHeld));
    assert!(!r.log.contains(&resume()));
    let mut blind = r.log;
    let at = blind.len();
    blind.push(resume());
    assert_eq!(
        run_trace(&trace("4141", &blind)).decision(at),
        Some(D::Accepted)
    );
}

#[test]
fn independent_recovery_conditions() {
    use self::Sync::*;
    let good = Some(EXPECTED);
    for (terminal, returned, blocked, pre, sync, post, reason) in [
        (false, false, false, good, Verified, good, Stop::Outstanding),
        (
            true,
            false,
            false,
            good,
            Verified,
            good,
            Stop::ReturnMissing,
        ),
        (true, true, true, good, Verified, good, Stop::Blocked),
        (true, true, false, None, Verified, good, Stop::Identity),
        (
            true,
            true,
            false,
            Some(OTHER),
            Verified,
            good,
            Stop::Identity,
        ),
        (
            true,
            true,
            false,
            Some(STALE),
            Verified,
            good,
            Stop::Identity,
        ),
        (true, true, false, good, NotStarted, good, Stop::SyncHeld),
        (true, true, false, good, Pending, good, Stop::SyncHeld),
        (true, true, false, good, Failed, good, Stop::SyncHeld),
        (true, true, false, good, FalseSuccess, good, Stop::SyncHeld),
        (true, true, false, good, Verified, None, Stop::Changed),
        (
            true,
            true,
            false,
            good,
            Verified,
            Some(STALE),
            Stop::Changed,
        ),
        (
            true,
            true,
            false,
            good,
            Verified,
            Some(OTHER),
            Stop::Changed,
        ),
    ] {
        let r = recover(terminal, returned, blocked, pre, sync, post);
        assert_eq!(r.result, Err(reason));
        assert!(!r.log.contains(&resume()));
        let started = matches!(reason, Stop::Changed | Stop::SyncHeld) && sync != NotStarted;
        assert_eq!(r.sync, if started { sync } else { NotStarted });
        assert_eq!(
            r.log
                .iter()
                .filter(|e| **e == control("flush_submit", 9))
                .count(),
            usize::from(started)
        );
    }
}

#[test]
fn only_a_new_fill_can_serve_a_new_hit() {
    let r = recover(
        true,
        true,
        false,
        Some(EXPECTED),
        Sync::Verified,
        Some(EXPECTED),
    );
    assert_eq!(r.result, Ok(2));
    assert_cold_refill150(r.log);
}

fn assert_cold_refill150(log: Vec<String>) {
    assert_refill158(log, "4243");
}
fn assert_refill158(mut log: Vec<String>, hex: &str) {
    let at = log.len();
    log.extend([
        read(11, 0, 2),
        cache_io(11, 11, None),
        io(12, 11, "origin_read"),
        transfer(12, 0, 2),
        complete(12, "ok", 2),
        commit(11, 12),
        assert_read(11, hex, "11"),
        fill(13, 0),
        io(13, 13, "origin_read"),
        transfer(13, 0, 2),
        complete(13, "ok", 2),
        cache_io(14, 13, Some(13)),
        transfer(14, 0, 2),
        complete(14, "ok", 2),
        publish(14),
        cache_visible(true),
        read(15, 0, 2),
        cache_io(15, 15, None),
        transfer(15, 0, 2),
        complete(15, "ok", 2),
        commit(15, 15),
        assert_read(15, hex, "11"),
    ]);
    let result = run_trace(&trace("4141", &log));
    assert_eq!(result.decision(at + 1), Some(D::Rejected));
    for i in [2, 7, 14, 17, 20] {
        assert_eq!(result.decision(at + i), Some(D::Accepted));
    }
    assert_eq!(
        result.evidence().outcome,
        Outcome::Passed,
        "{:?}",
        result.evidence()
    );
    assert!(drained(&log));
}

// A later persist of T is not available at the first FLUSH completion.
// Keep the old evidence immutable, including on a successful successor.
#[test]
fn later_sync_is_not_retroactive() {
    let old = interleaved();
    let edges = [6, 0, 0];
    let historical = assess(&old, edges);
    assert!(matches!(historical, Counterexample { .. }));
    let good = [0, 2, 1];
    let bad = [0, 1, 2];
    assert!(replay_fragments(&old, &good, true));
    assert!(!replay_fragments(&old, &bad, true));
    let r = recover(
        true,
        true,
        false,
        Some(EXPECTED),
        Sync::Verified,
        Some(EXPECTED),
    );
    assert_eq!(r.result, Ok(2));
    // Deliberately wrong time boundary: import durability from after the cut.
    let mut backdated = interleaved();
    backdated.durable.push((7, 1, 2));
    assert_eq!(assess(&backdated, edges), Established);
    assert_eq!(assess(&old, edges), historical);
    assert!(!allow_cold(&historical, true, true, false));
    assert!(!replay_fragments(&old, &bad, true));

    // Re-evaluate all original rows, never joining new events into old evidence.
    let rows = include_str!("../../fixtures/mixed-124.csv");
    let mut held = 0;
    for row in rows.lines().skip(1) {
        let f: Vec<usize> = row.split(',').take(3).map(|v| v.parse().unwrap()).collect();
        let mut e = interleaved();
        e.front = f[0] as u8;
        e.durable = [(7, 0, 1), (7, 1, 2), (2, 0, 1), (2, 1, 2)]
            .into_iter()
            .enumerate()
            .filter_map(|(i, span)| (f[1] & (1 << i) != 0).then_some(span))
            .collect();
        let mut order = [0u8; 3];
        for (bit, (a, b)) in [(0, 1), (0, 2), (1, 0), (1, 2), (2, 0), (2, 1)]
            .into_iter()
            .enumerate()
        {
            if f[2] & (1 << bit) != 0 {
                order[a] |= 1 << b;
            }
        }
        let v = assess(&e, order);
        assert!(matches!(v, Counterexample { .. }));
        assert!(!allow_cold(&v, true, true, false));
        held += 1;
    }
    assert_eq!(held, 124);
}

#[path = "commit_window.rs"]
mod commit_window;

#[path = "range150.rs"]
mod range150;

#[path = "join160.rs"]
mod join160;
