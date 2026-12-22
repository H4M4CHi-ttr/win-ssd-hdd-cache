//! Synthetic single-origin WRITE after a revoked cold-entry attempt.
//! A submitted parent and an unknown issue result are not a lower terminal.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Key {
    request: u64,
    child: u64,
    generation: u64,
    binding: Stamp,
}
const ID: Key = Key {
    request: 10,
    child: 10,
    generation: 71,
    binding: INITIAL,
};
const FLUSH: Key = Key {
    request: 11,
    child: 11,
    ..ID
};
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Completion {
    status: &'static str,
    reported: u64,
}
const FAILED: Completion = Completion {
    status: "io_error",
    reported: 0,
};

struct Pending {
    window: Window,
    cut: Cut,
    actual: Option<u8>,
    receipt: Option<Completion>,
    conflict: bool,
    issued_flush: bool,
}

impl Pending {
    fn new(log: Vec<String>, actual: Option<u8>) -> Self {
        let mut window = Window::new(log, INITIAL);
        let cut = Cut::new();
        assert!(cut.claim_resume(SEALED) && revoke(&cut));
        assert!(recheck(&cut, &window, Some(INITIAL)) && begin(&cut));
        // The replay trace is ground truth. It is not the issue receipt.
        if let Some(bits) = actual {
            window.writer("4445");
            for i in 0..2 {
                if bits & (1 << i) != 0 {
                    window.log.push(transfer(10, i, 1));
                }
            }
        } else {
            window.log.push(write(10, 0, "4445", false));
        }
        window.log.push(control("flush_submit", 11));
        let mut probe = window.log.clone();
        probe.push(io(12, 11, "origin_flush"));
        let r = run_trace(&trace("4141", &probe));
        assert_eq!(r.decision(probe.len() - 1), Some(D::Pending));
        Self {
            window,
            cut,
            actual,
            receipt: None,
            conflict: false,
            issued_flush: false,
        }
    }
    fn confirm_issue(&mut self, key: Key) -> bool {
        if self.actual.is_none() || key != ID || !self.cut.swap_if(SUBMITTING, ACKNOWLEDGED) {
            return false;
        }
        self.try_retire();
        true
    }
    fn receive(&mut self, key: Key, end: Completion) -> bool {
        if key != ID || end.reported > 2 || !matches!(end.status, "ok" | "io_error" | "cancelled") {
            return false;
        }
        if let Some(first) = self.receipt {
            if first != end {
                self.conflict = true;
            }
            return false;
        }
        self.receipt = Some(end);
        self.try_retire();
        true
    }
    fn try_retire(&mut self) {
        let Some(end) = self.receipt else { return };
        if self.cut.phase() != ACKNOWLEDGED {
            return;
        }
        let prefix = (1u8 << end.reported) - 1;
        if self.actual.is_none_or(|a| a & prefix != prefix) {
            self.conflict = true;
            return;
        }
        if self.conflict || !self.cut.swap_if(ACKNOWLEDGED, TERMINAL) {
            return;
        }
        self.window.log.extend([
            complete(10, end.status, end.reported),
            mutation_commit(10, 10),
        ]);
    }
    fn dispatch_flush(&mut self) -> bool {
        if self.conflict || self.cut.phase() != TERMINAL || self.issued_flush {
            return false;
        }
        let pos = self.window.log.len();
        self.window.log.push(io(11, 11, "origin_flush"));
        let r = run_trace(&trace("4141", &self.window.log));
        assert_eq!(r.decision(pos), Some(D::Accepted));
        self.issued_flush = true;
        true
    }
}

#[test]
fn stale_completion_cannot_enable_flush() {
    trial(|log| {
        let mut p = Pending::new(log, Some(1));
        assert!(p.confirm_issue(ID));
        assert!(!p.receive(
            Key {
                generation: 70,
                ..ID
            },
            FAILED
        ));
        assert!(!p.dispatch_flush());
        off(p.window)
    });
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Judgment {
    Held,
    Contradiction,
    Established,
}
use self::Judgment::{Contradiction, Established, Held};

// Sealed, independent synthetic records through the specified FLUSH cut.
// No other writer is admitted in this two-byte fixture. The earlier WRITE 7
// was already covered by FLUSH 9, so it cannot cover newer WRITE 10.
#[derive(Clone, Copy)]
struct Evidence42 {
    applied: Option<(Key, u8)>,
    durable: Option<(Key, Key, u8)>,
    finished: Option<(Key, bool)>,
}

impl Pending {
    fn verdict(&self, e: Evidence42) -> Judgment {
        if self.conflict || !self.issued_flush || self.cut.phase() != TERMINAL {
            return Held;
        }
        let (Some((writer, effects)), Some((source, barrier, saved)), Some((done, true))) =
            (e.applied, e.durable, e.finished)
        else {
            return Held;
        };
        if writer != ID || source != ID || barrier != FLUSH || done != FLUSH {
            return Held;
        }
        // Independently generated lower trace versus the observation under audit.
        if self.actual != Some(effects) {
            return Contradiction;
        }
        if (effects | saved) & !3 != 0 || saved & !effects != 0 {
            return Contradiction;
        }
        let n = self.receipt.unwrap().reported;
        let prefix = (1u8 << n) - 1;
        if effects & prefix != prefix || effects & !saved != 0 {
            return Contradiction;
        }
        Established
    }
    // Branch from the same pending FLUSH; never issue another WRITE.
    fn replay(&self, saved: u8, success: bool) -> Judgment {
        let mut log = self.window.log.clone();
        for i in 0..2 {
            if saved & (1 << i) != 0 {
                log.push(persist(10, i, 1));
            }
        }
        let at = log.len();
        log.extend([
            complete(11, if success { "ok" } else { "io_error" }, 0),
            mutation_commit(11, 11),
        ]);
        let r = run_trace(&trace("4141", &log));
        if let Some(v) = r.evidence().violation.as_ref() {
            assert_eq!(v.event_index, at as u64);
            assert_eq!(v.code, ViolationCode::FlushNotDurable);
            return Contradiction;
        }
        assert_eq!(r.evidence().outcome, Outcome::Passed);
        if success { Established } else { Held }
    }
}

fn sealed(effects: u8, saved: u8) -> Evidence42 {
    Evidence42 {
        applied: Some((ID, effects)),
        durable: Some((ID, FLUSH, saved)),
        finished: Some((FLUSH, true)),
    }
}

#[test]
fn late_terminal_once_and_persistence_checked_separately() {
    for early in [false, true] {
        for (effect, end) in [
            (
                3,
                Completion {
                    status: "ok",
                    reported: 2,
                },
            ),
            (1, FAILED),
            (2, FAILED),
            (0, FAILED),
            (
                3,
                Completion {
                    status: "cancelled",
                    reported: 1,
                },
            ),
        ] {
            trial(|log| {
                let mut p = Pending::new(log, Some(effect));
                for bad in [
                    Key { request: 8, ..ID },
                    Key { child: 42, ..ID },
                    Key {
                        generation: 70,
                        ..ID
                    },
                    Key {
                        binding: Stamp {
                            link: 72,
                            ..INITIAL
                        },
                        ..ID
                    },
                    Key {
                        binding: Stamp {
                            origin: OTHER,
                            ..INITIAL
                        },
                        ..ID
                    },
                ] {
                    assert!(!p.confirm_issue(bad));
                    assert!(!p.receive(bad, end));
                }
                assert!(!p.receive(ID, Completion { reported: 3, ..end }));
                assert!(!p.dispatch_flush());
                if early {
                    assert!(p.receive(ID, end));
                    assert!(!p.receive(ID, end));
                } else {
                    assert!(p.confirm_issue(ID));
                }
                assert!(!p.dispatch_flush());
                assert_eq!(p.verdict(sealed(effect, effect)), Held);
                no_reissue(&p.cut, &mut p.window);
                if early {
                    assert!(p.confirm_issue(ID));
                } else {
                    assert!(p.receive(ID, end));
                }
                assert_eq!(p.cut.phase(), TERMINAL);
                assert!(!p.confirm_issue(ID));
                assert!(!p.receive(ID, end));
                assert_eq!(
                    p.window
                        .log
                        .iter()
                        .filter(|x| **x == complete(10, end.status, end.reported))
                        .count(),
                    1
                );
                assert_eq!(
                    p.window
                        .log
                        .iter()
                        .filter(|x| **x == mutation_commit(10, 10))
                        .count(),
                    1
                );
                assert!(p.dispatch_flush());
                assert!(!p.dispatch_flush());
                no_reissue(&p.cut, &mut p.window);
                assert_eq!(
                    p.window
                        .log
                        .iter()
                        .filter(|x| **x == io(11, 11, "origin_flush"))
                        .count(),
                    1
                );
                let valid = sealed(effect, effect);
                assert_eq!(p.verdict(valid), Established);
                if effect != 0 {
                    assert_eq!(p.verdict(sealed(0, 0)), Contradiction);
                }
                for incomplete in [
                    Evidence42 {
                        applied: None,
                        ..valid
                    },
                    Evidence42 {
                        durable: None,
                        ..valid
                    },
                    Evidence42 {
                        finished: None,
                        ..valid
                    },
                    Evidence42 {
                        applied: Some((
                            Key {
                                generation: 70,
                                ..ID
                            },
                            effect,
                        )),
                        ..valid
                    },
                    Evidence42 {
                        durable: Some((Key { request: 7, ..ID }, FLUSH, effect)),
                        ..valid
                    },
                    Evidence42 {
                        durable: Some((
                            ID,
                            Key {
                                request: 9,
                                ..FLUSH
                            },
                            effect,
                        )),
                        ..valid
                    },
                    Evidence42 {
                        finished: Some((
                            Key {
                                generation: 70,
                                ..FLUSH
                            },
                            true,
                        )),
                        ..valid
                    },
                    Evidence42 {
                        finished: Some((FLUSH, false)),
                        ..valid
                    },
                ] {
                    assert_eq!(p.verdict(incomplete), Held);
                }
                assert_eq!(p.replay(effect, false), Held);
                for saved in 0..4 {
                    if saved & !effect != 0 {
                        assert_eq!(p.verdict(sealed(effect, saved)), Contradiction);
                        continue;
                    }
                    let actual = p.replay(saved, true);
                    assert_eq!(actual, p.verdict(sealed(effect, saved)));
                    assert_eq!(
                        actual,
                        if effect == saved {
                            Established
                        } else {
                            Contradiction
                        }
                    );
                }
                // A contradictory second receipt cannot create a second terminal.
                assert!(!p.receive(
                    ID,
                    Completion {
                        status: "io_error",
                        reported: 2
                    }
                ));
                assert_eq!(p.verdict(valid), Held);
                assert_eq!(send_count(&p.window), 1);
                off(p.window)
            });
        }
    }
}

#[test]
fn no_ack_or_conflicting_result_cannot_release_the_flush() {
    for actual in [None, Some(1)] {
        trial(|log| {
            let mut p = Pending::new(log, actual);
            assert!(p.receive(ID, FAILED));
            assert_eq!(p.cut.phase(), SUBMITTING);
            assert!(!p.dispatch_flush());
            assert!(!begin(&p.cut));
            assert_eq!(p.verdict(sealed(1, 1)), Held);
            assert_eq!(send_count(&p.window), usize::from(actual.is_some()));
            assert!(!p.receive(
                ID,
                Completion {
                    status: "ok",
                    reported: 1
                }
            ));
            assert_eq!(p.confirm_issue(ID), actual.is_some());
            assert!(!p.dispatch_flush());
            assert!(!p.window.log.contains(&mutation_commit(10, 10)));
            assert!(!p.window.log.contains(&resume()));
            off(p.window)
        });
    }
}

#[test]
fn reported_prefix_without_matching_transfer_never_retires() {
    trial(|log| {
        // Only byte 1 applied. A reported byte count of one requires byte 0.
        let mut p = Pending::new(log, Some(2));
        assert!(p.confirm_issue(ID));
        assert!(p.receive(
            ID,
            Completion {
                status: "io_error",
                reported: 1
            }
        ));
        assert!(p.conflict);
        assert!(!p.dispatch_flush());
        assert_eq!(p.verdict(sealed(2, 2)), Held);
        assert!(!p.window.log.contains(&mutation_commit(10, 10)));
        no_reissue(&p.cut, &mut p.window);
        off(p.window)
    });
}

#[path = "late_flush.rs"]
mod late_flush;
