//! Two barriers with separate closed histories. F1 is accepted before
//! the second write, F2 after it. No order is inferred from notification time.
use super::Judgment::{Contradiction, Established, Held};
use super::*;

const LATER: Key = Key {
    request: 12,
    child: 12,
    generation: 72,
    ..ID
};
const F2_KEY: Key = Key {
    generation: 73,
    ..SECOND
};
const BARRIERS: [Key; 2] = [FLUSH, F2_KEY];
const WRITES: [Key; 2] = [ID, LATER];

// Exact origin-relative effects in this synthetic fixture, not FLUSH parameters.
// The first failed WRITE reported zero but actually applied byte 0.
fn outstanding(log: Vec<String>) -> Pending {
    let mut p = Pending::new(log, Some(1));
    assert!(p.confirm_issue(ID) && p.receive(ID, FAILED) && p.dispatch_flush());
    let log = &mut p.window.log;
    log.extend([
        write(12, 1, "46", false),
        io(12, 12, "origin_write"),
        transfer(12, 0, 1),
        control("flush_submit", 13),
        io(14, 13, "origin_flush"),
    ]);
    let waiting = log.len() - 1;
    log.extend([
        complete(12, "ok", 1),
        mutation_commit(12, 12),
        io(13, 13, "origin_flush"),
    ]);
    let r = run_trace(&trace("4141", log));
    assert_eq!(r.decision(waiting), Some(D::Pending));
    assert_eq!(r.decision(log.len() - 1), Some(D::Accepted));
    assert_eq!(r.evidence().pending_ios, 2);
    assert!(r.evidence().violation.is_none());
    p
}

// Common strict source ordinals: issue F1=1, accept W2=2, issue F2=3.
// Both terminals follow F2 issue. Each independent seal describes exactly
// the admitted writes and their saved origin bytes through that terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Snapshot {
    at: u8,
    members: [Option<Key>; 2],
    applied: u8,
    saved: u8,
    loss: bool,
}
fn snapshot(i: usize, at: u8, saved: u8) -> Snapshot {
    Snapshot {
        at,
        members: [Some(WRITES[0]), (i == 1).then_some(WRITES[1])],
        applied: if i == 0 { 1 } else { 3 },
        saved,
        loss: false,
    }
}
#[derive(Clone, Copy)]
enum Input {
    Terminal(Key, u8, bool),
    Evidence(Key, Snapshot),
}
use Input::{Evidence as ProofAt, Terminal as Receipt};
#[derive(Default)]
struct Pair {
    done: [Option<(u8, bool)>; 2],
    evidence: [Option<Snapshot>; 2],
    bad: [bool; 2],
}
impl Pair {
    fn push(&mut self, record: Input) {
        let key = match record {
            Receipt(k, ..) | ProofAt(k, _) => k,
        };
        let Some(i) = BARRIERS.iter().position(|&k| k == key) else {
            return;
        };
        match record {
            Receipt(_, at, ok) => insert(&mut self.done[i], (at, ok), &mut self.bad[i]),
            ProofAt(_, s) => insert(&mut self.evidence[i], s, &mut self.bad[i]),
        }
    }
    fn regressed(&self, i: usize, s: Snapshot) -> bool {
        let at = s.at;
        // No intervening overwrite or reset in this fixture. On shared
        // bytes a later closed snapshot cannot lose an earlier durable version.
        let j = 1 - i;
        if let (Some((t, _)), Some(prev)) = (self.done[j], self.evidence[j]) {
            let earlier = snapshot(j, t, 0);
            if t > 3
                && t < at
                && !self.bad[j]
                && !prev.loss
                && prev.at == t
                && prev.members == earlier.members
                && prev.applied == earlier.applied
                && prev.saved & !prev.applied == 0
                && prev.saved & s.applied & !s.saved != 0
            {
                return true;
            }
        }
        false
    }
    fn judge(&self, i: usize) -> Judgment {
        let (Some((at, true)), Some(s)) = (self.done[i], self.evidence[i]) else {
            return Held;
        };
        if self.bad[i]
            || s.loss
            || s.at != at
            || at <= 3
            || self.done[1 - i].is_some_and(|(other, _)| other == at)
        {
            return Held;
        }
        let expected = snapshot(i, at, 0);
        if s.members != expected.members
            || s.applied != expected.applied
            || s.saved & !s.applied != 0
        {
            return Held;
        }
        if self.regressed(i, s) {
            return Contradiction;
        }
        if s.applied & !s.saved != 0 {
            Contradiction
        } else {
            Established
        }
    }
}

fn result(id: u64, ok: bool) -> [String; 3] {
    let status = if ok { "ok" } else { "io_error" };
    [
        complete(id, status, 0),
        mutation_commit(id, id),
        format!(
            r#"{{"event":"assert_result","request":"{id}","status":"{status}","reported":"0"}}"#
        ),
    ]
}

#[test]
fn later_success_is_not_the_earlier_result() {
    trial(|log| {
        let mut p = outstanding(log);
        let l = &mut p.window.log;
        l.extend([persist(10, 0, 1), persist(12, 0, 1)]);
        l.extend(result(13, true));
        let r = run_trace(&trace("4141", l));
        assert!(r.evidence().violation.is_none());
        assert_eq!(r.evidence().pending_ios, 1);
        for ok in [false, true] {
            let mut pair = Pair::default();
            pair.push(Receipt(F2_KEY, 6, true));
            pair.push(ProofAt(F2_KEY, snapshot(1, 6, 3)));
            assert_eq!(pair.judge(1), Established);
            assert_eq!(pair.judge(0), Held);
            pair.push(Receipt(FLUSH, 8, ok));
            assert_eq!(pair.judge(0), Held); // F2's proof cannot replace F1's seal
            pair.push(ProofAt(FLUSH, snapshot(0, 8, 1)));
            assert_eq!(pair.judge(0), if ok { Established } else { Held });
            let mut finished = l.clone();
            finished.extend(result(11, ok));
            finished.extend([power_loss(), origin("4446", "11")]);
            let end = run_trace(&trace("4141", &finished));
            assert_eq!(
                end.evidence().outcome,
                Outcome::Passed,
                "{:?}",
                end.evidence()
            );
            assert_eq!(end.evidence().pending_ios, 0);
        }
        off(p.window)
    });
}

#[test]
fn reverse_success_cannot_use_persistence_after_its_own_terminal() {
    trial(|log| {
        let p = outstanding(log);
        let mut prefix = p.window.log.clone();
        prefix.push(persist(10, 0, 1));
        let at = prefix.len();
        let mut invalid = prefix.clone();
        invalid.extend(result(13, true));
        invalid.push(persist(12, 0, 1));
        invalid.extend(result(11, true));
        let r = run_trace(&trace("4141", &invalid));
        let violation = r.evidence().violation.as_ref().unwrap();
        assert_eq!(violation.event_index, at as u64);
        assert_eq!(violation.code, ViolationCode::FlushNotDurable);
        // Failed F2 and successful F1 are compatible. Only byte 0 is required by F1.
        prefix.extend(result(13, false));
        prefix.extend(result(11, true));
        prefix.extend([power_loss(), origin("4443", "11")]);
        let r = run_trace(&trace("4141", &prefix));
        assert_eq!(r.evidence().outcome, Outcome::Passed, "{:?}", r.evidence());
        let mut pair = Pair::default();
        for e in [
            Receipt(FLUSH, 8, true),
            ProofAt(FLUSH, snapshot(0, 8, 1)),
            ProofAt(F2_KEY, snapshot(1, 6, 1)),
            Receipt(F2_KEY, 6, true),
        ] {
            pair.push(e);
        }
        assert_eq!(pair.judge(1), Contradiction);
        // This local F1 coverage check cannot turn the broken trace into a pass.
        assert_eq!(pair.judge(0), Established);
        off(p.window)
    });
}

#[test]
fn overlap_notification_order_does_not_select_a_cut() {
    fn permutations(a: &mut [Input], i: usize, f: &mut impl FnMut(&[Input])) {
        if a.len() == i {
            f(a);
            return;
        }
        for k in i..a.len() {
            a.swap(k, i);
            permutations(a, i + 1, f);
            a.swap(k, i);
        }
    }
    let mut n = 0;
    for reverse in [false, true] {
        let times = if reverse { [8, 6] } else { [6, 8] };
        for ok1 in [true, false] {
            for ok2 in [true, false] {
                let status = [ok1, ok2];
                let mut records = [
                    Receipt(FLUSH, times[0], ok1),
                    Receipt(F2_KEY, times[1], ok2),
                    ProofAt(FLUSH, snapshot(0, times[0], 1)),
                    ProofAt(F2_KEY, snapshot(1, times[1], 3)),
                ];
                permutations(&mut records, 0, &mut |history| {
                    let mut p = Pair::default();
                    for (j, &event) in history.iter().enumerate() {
                        p.push(event);
                        p.push(event);
                        for i in 0..2 {
                            let delivered = &history[..=j];
                            let done = delivered
                                .iter()
                                .any(|&e| matches!(e,Receipt(k,..) if k==BARRIERS[i]));
                            let seal = delivered
                                .iter()
                                .any(|&e| matches!(e,ProofAt(k,_) if k==BARRIERS[i]));
                            assert_eq!(
                                p.judge(i),
                                if status[i] && done && seal {
                                    Established
                                } else {
                                    Held
                                }
                            );
                        }
                    }
                    n += 1;
                });
            }
        }
    }
    assert_eq!(n, 192);
}

#[test]
fn overlap_identity_scope_and_cut_mismatch_hold() {
    let valid = snapshot(0, 8, 1);
    for bad in [
        ProofAt(F2_KEY, snapshot(1, 6, 3)),
        ProofAt(
            Key {
                generation: 73,
                ..FLUSH
            },
            valid,
        ),
        ProofAt(Key { child: 13, ..FLUSH }, valid),
        ProofAt(
            Key {
                binding: Stamp {
                    link: 72,
                    ..INITIAL
                },
                ..FLUSH
            },
            valid,
        ),
        ProofAt(FLUSH, Snapshot { at: 6, ..valid }),
        ProofAt(
            FLUSH,
            Snapshot {
                loss: true,
                ..valid
            },
        ),
        ProofAt(
            FLUSH,
            Snapshot {
                members: [Some(LATER), None],
                ..valid
            },
        ),
        ProofAt(FLUSH, snapshot(1, 8, 3)),
        ProofAt(
            FLUSH,
            Snapshot {
                applied: 0,
                ..valid
            },
        ),
    ] {
        let mut p = Pair::default();
        for e in [
            Receipt(F2_KEY, 6, true),
            ProofAt(F2_KEY, snapshot(1, 6, 3)),
            Receipt(FLUSH, 8, true),
            bad,
        ] {
            p.push(e);
        }
        assert_eq!(p.judge(0), Held);
        assert_eq!(p.judge(1), Established);
    }
    for at in [3, 6, 8] {
        let mut p = Pair::default();
        for e in [
            Receipt(F2_KEY, 6, true),
            ProofAt(F2_KEY, snapshot(1, 6, 3)),
            Receipt(FLUSH, at, true),
            ProofAt(FLUSH, snapshot(0, at, 1)),
        ] {
            p.push(e);
        }
        if at == 8 {
            assert_eq!(p.judge(0), Established);
            p.push(Receipt(FLUSH, 8, false));
        }
        assert_eq!(p.judge(0), Held);
    }
}
#[test]
fn reverse_order_requires_a_separate_earlier_receipt_and_non_regressing_witness() {
    let mut pair = Pair::default();
    for e in [
        Receipt(F2_KEY, 6, true),
        ProofAt(F2_KEY, snapshot(1, 6, 3)),
        Receipt(FLUSH, 8, true),
    ] {
        pair.push(e);
    }
    assert_eq!(pair.judge(1), Established);
    assert_eq!(pair.judge(0), Held);
    assert!(pair.regressed(0, snapshot(0, 8, 0)));
    assert!(!pair.regressed(0, snapshot(0, 8, 1)));
    pair.push(ProofAt(FLUSH, snapshot(0, 8, 0)));
    assert_eq!(pair.judge(0), Contradiction);
    assert_eq!(pair.judge(1), Established);
}

#[path = "same_offset.rs"]
mod same_offset;
