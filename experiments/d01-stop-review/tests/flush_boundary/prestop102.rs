//! Host-only synthetic pre-effect barrier. All change requests enter here.
//! The stop request precedes the first event. No actual device operations.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Ticket {
    target: u8,
    generation: u64,
    request: u64,
}
const LIVE: Ticket = Ticket {
    target: 4,
    generation: 23,
    request: 41,
};
#[derive(Default)]
struct Barrier {
    closed: [bool; 2],
    accepted: [bool; 2],
    expired: bool,
    dispatched: bool,
}
impl Barrier {
    fn confirm(&mut self, which: usize, id: Ticket) {
        if !self.expired && self.closed[which] && id == LIVE {
            self.accepted[which] = true;
        }
    }
    fn release(&mut self, live: Ticket, drain: bool) -> bool {
        if self.expired
            || self.dispatched
            || live != LIVE
            || !drain
            || self.closed != [true, true]
            || self.accepted != [true, true]
        {
            return false;
        }
        self.dispatched = true;
        true
    }
}
fn mutate(log: &mut Vec<String>) {
    assert!(drained(log));
    let start = log.len();
    append_change105(log);
    check_change105(log, start);
}
fn append_change105(log: &mut Vec<String>) {
    log.extend([
        invalidate(),
        cache_visible(false),
        write(40, 0, "4445", false),
        io(40, 40, "origin_write"),
        transfer(40, 0, 2),
        complete(40, "ok", 2),
        mutation_commit(40, 40),
        origin("4445", "11"),
        read(51, 0, 2),
        cache_io(51, 51, None),
        io(52, 51, "origin_read"),
        transfer(52, 0, 2),
        complete(52, "ok", 2),
        commit(51, 52),
        assert_read(51, "4445", "11"),
    ]);
}
fn check_change105(log: &[String], start: usize) {
    let r = run_trace(&crate::trace("4141", log));
    assert_eq!(r.decision(start + 3), Some(D::Accepted));
    assert_eq!(r.decision(start + 6), Some(D::Accepted));
    assert_eq!(r.decision(start + 9), Some(D::Rejected));
    assert_eq!(r.decision(start + 10), Some(D::Accepted));
    assert_eq!(r.decision(start + 13), Some(D::Accepted));
    assert_eq!(r.evidence().outcome, Outcome::Passed, "{:?}", r.evidence());
}
fn schedules(out: &mut Vec<Vec<u8>>, seq: &mut Vec<u8>) {
    if seq.len() == 7 {
        out.push(seq.clone());
        return;
    }
    for &e in b"AaPpCUR" {
        if seq.contains(&e) {
            continue;
        }
        let prereq = match e {
            b'a' => b'A',
            b'p' => b'P',
            b'U' => b'C',
            _ => 0,
        };
        if prereq != 0 && !seq.contains(&prereq) {
            continue;
        }
        seq.push(e);
        schedules(out, seq);
        seq.pop();
    }
}

#[test]
fn held_change_cannot_cross_either_open_gate() {
    let (trial, _, _, _) = play(At::Never, false, Policy::Current);
    let mut warm = trial.log;
    warm.extend([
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
    ]);
    assert!(!drained(&warm));
    let mut orders = Vec::new();
    schedules(&mut orders, &mut vec![]);
    assert_eq!(orders.len(), 630);
    let mut totals = [[0usize; 6]; 10];
    let cases = [
        "valid",
        "missing_A",
        "missing_P",
        "late_A",
        "late_P",
        "old_A",
        "old_P",
        "wrong_request",
        "wrong_target",
        "generation_changed",
    ];
    for order in orders {
        let pos = |ev| order.iter().position(|&v| v == ev).unwrap();
        let earliest = pos(b'a').max(pos(b'p')).max(pos(b'U'));
        for (mode, tag) in cases.iter().enumerate() {
            let mut b = Barrier::default();
            let mut effect = None;
            let mut admitted = false;
            let mut published = false;
            let mut ended = false;
            let mut log = warm.clone();
            let live = if mode == 9 {
                Ticket {
                    generation: 24,
                    ..LIVE
                }
            } else {
                LIVE
            };
            let mut waiting = 0;
            for (step, &e) in order.iter().enumerate() {
                match e {
                    b'A' => b.closed[0] = true,
                    b'P' => b.closed[1] = true,
                    b'a' | b'p' => {
                        let side = usize::from(e == b'p');
                        if mode == 3 + side {
                            b.expired = true;
                        }
                        let id = if mode == 5 + side {
                            Ticket {
                                generation: 22,
                                ..LIVE
                            }
                        } else if mode == 7 {
                            Ticket {
                                request: 40,
                                ..LIVE
                            }
                        } else if mode == 8 {
                            Ticket { target: 5, ..LIVE }
                        } else {
                            LIVE
                        };
                        if mode != 1 + side {
                            b.confirm(side, id);
                        }
                    }
                    b'C' => log.push(complete(15, "ok", 2)),
                    b'U' => {
                        published = !b.closed[1];
                        if published {
                            log.extend([commit(15, 15), assert_read(15, "4243", "11")]);
                        } else {
                            fallback(&mut log, 15, 16);
                        }
                        ended = true;
                    }
                    b'R' => {
                        // Independent new admission probe, without an extra
                        // concurrent child on the original schedule.
                        admitted = !b.closed[0];
                        if mode == 0 {
                            let mut copy = log.clone();
                            let at = copy.len();
                            copy.push(read(21, 0, 2));
                            if admitted {
                                copy.push(cache_io(21, 21, None));
                            } else {
                                copy.push(io(22, 21, "origin_read"));
                            }
                            let r = run_trace(&crate::trace("4141", &copy));
                            assert_eq!(r.decision(at + 1), Some(D::Accepted));
                            assert!(r.evidence().violation.is_none());
                        }
                    }
                    _ => unreachable!(),
                }
                if effect.is_none() && (!b.accepted[0] || !b.accepted[1]) {
                    waiting += 1;
                }
                let fire = b.release(live, ended);
                assert_eq!(fire, mode == 0 && step == earliest);
                if fire {
                    assert!(effect.replace(step).is_none());
                    mutate(&mut log);
                }
            }
            assert_eq!(admitted, pos(b'R') < pos(b'A'));
            assert_eq!(published, pos(b'U') < pos(b'P'));
            assert!(!b.release(live, true));
            assert_eq!(log.contains(&write(40, 0, "4445", false)), mode == 0);
            assert!(waiting > 0);
            if mode == 0 || order == b"AaPpCUR" {
                let r = run_trace(&crate::trace("4141", &log));
                assert_eq!(
                    r.evidence().outcome,
                    Outcome::Passed,
                    "{tag} {:?} {:?}",
                    order,
                    r.evidence()
                );
                assert_eq!(r.decision(warm.len() + 1), Some(D::Accepted));
                assert!(drained(&log));
            }
            let a = &mut totals[mode];
            a[0] += 1;
            if let Some(t) = effect {
                a[1] += 1;
                a[2] += usize::from(pos(b'R') > t);
                a[3] += usize::from(pos(b'R') > t && admitted);
                a[4] += usize::from(pos(b'U') > t && published);
                a[5] += usize::from(t > pos(b'a').max(pos(b'p')));
            }
        }
    }
    for (tag, a) in cases.iter().zip(totals) {
        assert_eq!((a[3], a[4]), (0, 0));
        println!(
            "PRE102,{tag},{},{},{},{},{},{}",
            a[0], a[1], a[2], a[3], a[4], a[5]
        );
    }
}

#[test]
fn early_and_duplicate_confirmations_are_not_two_closures() {
    let mut b = Barrier::default();
    b.confirm(0, LIVE);
    b.closed = [true, true];
    b.confirm(1, LIVE);
    b.confirm(1, LIVE);
    assert!(!b.release(LIVE, true));
    b.confirm(0, LIVE);
    assert!(!b.release(LIVE, false));
    assert!(b.release(LIVE, true));
    assert!(!b.release(LIVE, true));
}

#[path = "two_reads103.rs"]
mod two_reads103;
