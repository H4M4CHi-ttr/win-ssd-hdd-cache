//! Delayed evidence delivery, not delayed media effects. One known two-byte
//! effect on WRITE 10; F1 and F2 are distinct accepted barriers in that order.
use super::Judgment::{Contradiction, Established, Held};
use super::*;
const SECOND: Key = Key {
    request: 13,
    child: 13,
    ..FLUSH
};

fn pending(log: Vec<String>) -> Pending {
    let mut p = Pending::new(log, Some(3));
    assert!(p.confirm_issue(ID));
    assert!(p.receive(ID, FAILED));
    assert!(p.dispatch_flush());
    assert!(!p.dispatch_flush());
    p
}

// Source ordinals are synthetic, strict and common to actual terminals and
// persistence. The independent seal gives the number of records THROUGH
// that terminal. A receipt's delivery index is never used as a source ordinal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Event {
    Saved(Key, usize, u8, u8), // writer, sequential record index, ordinal, byte mask
    Done(Key, u8, bool),
    Seal(Key, u8, usize, bool), // barrier, ordinal, count, known loss
}
use Event::*;

#[derive(Default)]
struct Book {
    second_issue: Option<(Key, u8)>,
    saved: [Option<(u8, u8)>; 2],
    done: [Option<(u8, bool)>; 2],
    seal: [Option<(u8, usize, bool)>; 2],
    bad: [bool; 2],
    corrupt: bool,
}
fn index(key: Key) -> Option<usize> {
    [FLUSH, SECOND].iter().position(|&x| x == key)
}
fn insert<T: Copy + Eq>(slot: &mut Option<T>, value: T, bad: &mut bool) {
    if let Some(previous) = slot {
        *bad |= *previous != value;
    } else {
        *slot = Some(value);
    }
}
impl Book {
    // A separate fixture assumption: F2 was issued strictly after F1
    // terminated, independent of the order of notification delivery.
    fn ordered_pair() -> Self {
        Self {
            second_issue: Some((SECOND, 4)),
            ..Self::default()
        }
    }
    fn push(&mut self, event: Event) {
        match event {
            Saved(k, i, at, bits) if k == ID => {
                if i >= 2 || bits == 0 || bits & !3 != 0 || at == 0 {
                    self.corrupt = true;
                    return;
                }
                insert(&mut self.saved[i], (at, bits), &mut self.corrupt);
            }
            Saved(..) => {}
            Done(k, at, ok) => {
                if let Some(i) = index(k) {
                    insert(&mut self.done[i], (at, ok), &mut self.bad[i])
                }
            }
            Seal(k, at, n, loss) => {
                if let Some(i) = index(k) {
                    insert(&mut self.seal[i], (at, n, loss), &mut self.bad[i])
                }
            }
        }
    }
    fn judge(&self, p: &Pending, k: Key) -> Judgment {
        let Some(i) = index(k) else {
            return Held;
        };
        let (Some((at, true)), Some((cut, n, false))) = (self.done[i], self.seal[i]) else {
            return Held;
        };
        if self.corrupt
            || self.bad[i]
            || at == 0
            || at != cut
            || n > 2
            || !p.issued_flush
            || p.conflict
            || p.cut.phase() != TERMINAL
            || p.actual != Some(3)
        {
            return Held;
        }
        if let Some((id, issued)) = self.second_issue {
            if id != SECOND || (i == 0 && at >= issued) || (i == 1 && at <= issued) {
                return Held;
            }
        } else {
            return Held;
        }
        if let [Some((a, _)), Some((b, _))] = self.done {
            if a >= b {
                return Held;
            }
        }
        let mut seen = 0;
        let mut prev = 0;
        for (j, entry) in self.saved.iter().enumerate() {
            let Some((when, bits)) = *entry else {
                if j < n {
                    return Held;
                }
                continue;
            };
            if when <= prev || when == cut || (j < n) != (when < cut) || seen & bits != 0 {
                return Held;
            }
            prev = when;
            seen |= bits;
        }
        let saved = self.saved[..n]
            .iter()
            .flatten()
            .fold(0, |s, (_, bits)| s | bits);
        if k == FLUSH {
            p.verdict(sealed(3, saved))
        } else if saved == 3 {
            Established
        } else {
            Contradiction
        }
    }
}

const FIRST: Event = Saved(ID, 0, 1, 1);
const F1: Event = Done(FLUSH, 3, true);
const F2: Event = Done(SECOND, 6, true);
const END2: Event = Seal(SECOND, 6, 2, false);
fn receipts(early: bool) -> [Event; 6] {
    [
        FIRST,
        Saved(ID, 1, if early { 2 } else { 5 }, 2),
        Seal(FLUSH, 3, if early { 2 } else { 1 }, false),
        END2,
        F2,
        F1,
    ]
}

// True lower order. The recorder may deliver the earlier notification last.
// The replay engine stops at the first violation; never treat an unprocessed
// second barrier as a verified recovery in that failing branch.
fn physical(p: &Pending, early: bool, first_ok: bool) {
    let mut log = p.window.log.clone();
    log.push(persist(10, 0, 1));
    if early {
        log.push(persist(10, 1, 1));
    }
    let first = log.len();
    log.extend([
        complete(11, if first_ok { "ok" } else { "io_error" }, 0),
        mutation_commit(11, 11),
        control("flush_submit", 13),
        io(13, 13, "origin_flush"),
    ]);
    if !early {
        log.push(persist(10, 1, 1));
    }
    log.extend([
        complete(13, "ok", 0),
        mutation_commit(13, 13),
        power_loss(),
        origin("4445", "11"),
    ]);
    let r = run_trace(&trace("4141", &log));
    if first_ok && !early {
        let v = r.evidence().violation.as_ref().unwrap();
        assert_eq!(v.event_index, first as u64);
        assert_eq!(v.code, ViolationCode::FlushNotDurable);
    } else {
        assert_eq!(r.decision(first + 3), Some(D::Accepted));
        assert_eq!(r.evidence().outcome, Outcome::Passed, "{:?}", r.evidence());
    }
}

#[test]
fn later_sync_does_not_certify_earlier_flush() {
    trial(|log| {
        let p = pending(log);
        physical(&p, false, true);
        physical(&p, false, false);
        physical(&p, true, true);
        assert_eq!(p.replay(1, true), Contradiction);
        assert_eq!(p.verdict(sealed(3, 3)), Established); // intentional backdating fault
        for early in [false, true] {
            let mut book = Book::ordered_pair();
            for event in receipts(early).into_iter().take(5) {
                book.push(event);
            }
            assert_eq!(book.judge(&p, FLUSH), Held);
            assert_eq!(book.judge(&p, SECOND), Established);
            book.push(F1);
            assert_eq!(
                book.judge(&p, FLUSH),
                if early { Established } else { Contradiction }
            );
        }
        let mut failed = Book::ordered_pair();
        for e in receipts(false).into_iter().take(5) {
            failed.push(e);
        }
        failed.push(Done(FLUSH, 3, false));
        assert_eq!(failed.judge(&p, FLUSH), Held);
        assert_eq!(failed.judge(&p, SECOND), Established);
        off(p.window)
    });
}

#[test]
fn all_receipt_permutations_respect_each_cut() {
    fn visit(events: &mut [Event], i: usize, f: &mut impl FnMut(&[Event])) {
        if i == events.len() {
            f(events);
            return;
        }
        for k in i..events.len() {
            events.swap(i, k);
            visit(events, i + 1, f);
            events.swap(i, k);
        }
    }
    trial(|log| {
        let mut p = pending(log);
        let mut count = 0;
        for early in [false, true] {
            visit(&mut receipts(early), 0, &mut |order| {
                let mut b = Book::ordered_pair();
                for (i, &e) in order.iter().enumerate() {
                    b.push(e);
                    b.push(e);
                    let arrived = &order[..=i];
                    let has = |event| arrived.contains(&event);
                    let tail = has(receipts(early)[1]);
                    let ready1 =
                        has(F1) && has(receipts(early)[2]) && has(FIRST) && (!early || tail);
                    let ready2 = has(F2) && has(END2) && has(FIRST) && tail;
                    assert_eq!(
                        b.judge(&p, FLUSH),
                        if !ready1 {
                            Held
                        } else if early {
                            Established
                        } else {
                            Contradiction
                        }
                    );
                    assert_eq!(b.judge(&p, SECOND), if ready2 { Established } else { Held });
                }
                count += 1;
            });
        }
        assert_eq!(count, 1440);
        assert!(!p.dispatch_flush());
        no_reissue(&p.cut, &mut p.window);
        off(p.window)
    });
}

#[test]
fn mismatched_or_incomplete_evidence_cannot_promote_f1() {
    trial(|log| {
        let p = pending(log);
        for invalid in [
            Seal(FLUSH, 3, 2, true),
            Seal(FLUSH, 6, 2, false),
            Seal(FLUSH, 3, 1, false),
            Seal(SECOND, 6, 2, false),
            Seal(
                Key {
                    generation: 72,
                    ..FLUSH
                },
                3,
                2,
                false,
            ),
        ] {
            let mut b = Book::ordered_pair();
            for e in [FIRST, Saved(ID, 1, 2, 2), F1, invalid] {
                b.push(e);
            }
            assert_eq!(b.judge(&p, FLUSH), Held);
        }
        for tail in [
            Saved(ID, 1, 3, 2),
            Saved(ID, 1, 5, 2),
            Saved(
                Key {
                    generation: 72,
                    ..ID
                },
                1,
                2,
                2,
            ),
            Saved(ID, 1, 2, 1),
        ] {
            let mut b = Book::ordered_pair();
            for e in [F1, Seal(FLUSH, 3, 2, false), FIRST, tail] {
                b.push(e);
            }
            assert_eq!(b.judge(&p, FLUSH), Held);
        }
        for e in [
            Done(FLUSH, 3, false),
            Done(FLUSH, 4, true),
            Saved(ID, 1, 5, 2),
            Seal(FLUSH, 3, 1, false),
        ] {
            let mut b = Book::ordered_pair();
            for item in receipts(true) {
                b.push(item);
            }
            b.push(e);
            assert_eq!(b.judge(&p, FLUSH), Held);
        }
        off(p.window)
    });
}
#[test]
fn paired_wrong_cut_needs_independent_issue_boundary() {
    trial(|log| {
        let p = pending(log);
        let mut guarded = Book::ordered_pair();
        let mut blind = Book::default();
        for e in [
            FIRST,
            Saved(ID, 1, 5, 2),
            Done(FLUSH, 6, true),
            Seal(FLUSH, 6, 2, false),
        ] {
            guarded.push(e);
            blind.push(e);
        }
        assert_eq!(p.verdict(sealed(3, 3)), Established); // ignoring the issue boundary
        assert_eq!(blind.judge(&p, FLUSH), Held);
        assert_eq!(guarded.judge(&p, FLUSH), Held);
        let mut missing = Book::default();
        for event in receipts(false) {
            missing.push(event);
        }
        assert_eq!(missing.judge(&p, SECOND), Held);
        off(p.window)
    });
}

#[path = "overlap_flush.rs"]
mod overlap_flush;
