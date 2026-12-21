//! Two actual effects on byte zero, with the first FLUSH still outstanding.
//! F1 includes W10. F2 includes W10 and W12. Payload is never an identity.
use super::Judgment::{Contradiction, Established, Held};
use super::*;

fn overlap(log: Vec<String>, same: bool) -> Pending {
    let mut p = Pending::new(log, Some(1));
    assert!(p.confirm_issue(ID) && p.receive(ID, FAILED) && p.dispatch_flush());
    let l = &mut p.window.log;
    l.extend([
        write(12, 0, if same { "44" } else { "46" }, false),
        io(12, 12, "origin_write"),
        transfer(12, 0, 1),
        control("flush_submit", 13),
        io(14, 13, "origin_flush"),
    ]);
    let pending = l.len() - 1;
    l.extend([
        complete(12, "ok", 1),
        mutation_commit(12, 12),
        io(13, 13, "origin_flush"),
    ]);
    let r = run_trace(&trace("4141", l));
    assert_eq!(r.decision(pending), Some(D::Pending));
    assert_eq!(r.decision(l.len() - 1), Some(D::Accepted));
    assert_eq!(r.evidence().pending_ios, 2);
    assert!(r.evidence().violation.is_none());
    p
}

// Independent synthetic source ordinals: W10 applies at 1, F1 admitted
// at 2, W12 applies at 3, F2 admitted at 4, terminals at 7 and 10.
// Both bindings, applied ranges and parent frontier are fixed at admission.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Version {
    writer: Key,
    applied: u8,
    offset: u8,
}
const V1: Version = Version {
    writer: ID,
    applied: 1,
    offset: 0,
};
const V2: Version = Version {
    writer: LATER,
    applied: 3,
    offset: 0,
};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Evidence45 {
    key: Key,
    at: u8,
    members: [Option<Version>; 2],
    // A present, loss-free seal with two None entries proves no new persistence.
    persisted: [Option<u8>; 2],
    loss: bool,
}
fn witness(i: usize, at: u8, events: [Option<u8>; 2]) -> Evidence45 {
    Evidence45 {
        key: BARRIERS[i],
        at,
        members: [Some(V1), (i == 1).then_some(V2)],
        persisted: events.map(|time| time.filter(|&t| t < at)),
        loss: false,
    }
}

#[derive(Default)]
struct Audit {
    terminal: [Option<(u8, bool)>; 2],
    evidence: [Option<Evidence45>; 2],
    conflicting: [bool; 2],
}
impl Audit {
    fn notice(&mut self, key: Key, at: u8, ok: bool) {
        if let Some(i) = BARRIERS.iter().position(|&k| k == key) {
            insert(&mut self.terminal[i], (at, ok), &mut self.conflicting[i]);
        }
    }
    fn seal(&mut self, e: Evidence45) {
        if let Some(i) = BARRIERS.iter().position(|&k| k == e.key) {
            insert(&mut self.evidence[i], e, &mut self.conflicting[i]);
        }
    }
    fn judge(&self, i: usize) -> Judgment {
        let (Some((at, true)), Some(e)) = (self.terminal[i], self.evidence[i]) else {
            return Held;
        };
        if self.conflicting[i]
            || e.loss
            || e.at != at
            || at <= 4
            || self.terminal[1 - i].is_some_and(|(other, _)| other == at)
            || e.members != witness(i, at, [None, None]).members
        {
            return Held;
        }
        let mut newest = 0;
        for (version, time) in [V1, V2].into_iter().zip(e.persisted) {
            if let Some(when) = time {
                if when <= version.applied || when >= at {
                    return Held;
                }
                newest = newest.max(version.applied);
            }
        }
        if e.persisted[0].is_some() && e.persisted[0] == e.persisted[1] {
            return Held;
        }
        // A later receipt may not erase an earlier durable version.
        if let Some(prev) = self.evidence[1 - i] {
            if !prev.loss
                && !self.conflicting[1 - i]
                && prev.at < at
                && self.terminal[1 - i].is_some_and(|(t, _)| t == prev.at)
                && prev.members == witness(1 - i, prev.at, [None, None]).members
                && prev.persisted.iter().zip(e.persisted).any(|(&old, new)| {
                    old != new.filter(|&when| when < prev.at) || new == Some(prev.at)
                })
            {
                return Held;
            }
        }
        if e.members.iter().flatten().all(|v| v.applied <= newest) {
            Established
        } else {
            Contradiction
        }
    }
}

#[test]
fn equal_value_does_not_make_the_old_version_sufficient() {
    trial(|log| {
        let mut p = overlap(log, true);
        let l = &mut p.window.log;
        l.push(persist(10, 0, 1));
        l.extend(result(11, true));
        let first = run_trace(&trace("4141", l));
        assert_eq!(first.evidence().pending_ios, 1);
        assert!(first.evidence().violation.is_none());
        let at = l.len();
        l.extend(result(13, true));
        let replay = run_trace(&trace("4141", l));
        let violation = replay.evidence().violation.as_ref().unwrap();
        assert_eq!(violation.event_index, at as u64);
        assert_eq!(violation.code, ViolationCode::FlushNotDurable);
        off(p.window)
    });
}

#[test]
fn match_each_actual_terminal_to_its_own_versions() {
    let mut runs = 0;
    for same in [false, true] {
        trial(|log| {
            let p = overlap(log, same);
            // Independent timing for both persistence events: absent, before
            // both, or between completions. Test older persist after newer too.
            for old in [None, Some(6), Some(9)] {
                for new in [None, Some(5), Some(8)] {
                    for order in [[0, 1], [1, 0]] {
                        for ok in [[true, true], [true, false], [false, true], [false, false]] {
                            let times = if order[0] == 0 { [7, 10] } else { [10, 7] };
                            let mut audit = Audit::default();
                            let mut log = p.window.log.clone();
                            // Deliver the later terminal record first. No cross-credit.
                            for i in [order[1], order[0]] {
                                audit.seal(witness(i, times[i], [old, new]));
                                assert_eq!(audit.judge(i), Held);
                                audit.notice(BARRIERS[i], times[i], ok[i]);
                                audit.notice(BARRIERS[i], times[i], ok[i]);
                                if i == order[1] {
                                    assert_eq!(audit.judge(order[0]), Held);
                                }
                            }
                            let mut durable = 0;
                            let mut first_bad = None;
                            for tick in 5..=10 {
                                if old == Some(tick) {
                                    log.push(persist(10, 0, 1));
                                    durable = durable.max(1);
                                }
                                if new == Some(tick) {
                                    log.push(persist(12, 0, 1));
                                    durable = 2;
                                }
                                if let Some(i) = times.iter().position(|&t| t == tick) {
                                    let expected = if !ok[i] {
                                        Held
                                    } else if durable >= i + 1 {
                                        Established
                                    } else {
                                        Contradiction
                                    };
                                    assert_eq!(audit.judge(i), expected);
                                    if expected == Contradiction {
                                        first_bad.get_or_insert(log.len());
                                    }
                                    log.extend(result(BARRIERS[i].child, ok[i]));
                                }
                            }
                            let data = match durable {
                                0 => "4243",
                                1 => "4443",
                                _ if same => "4443",
                                _ => "4643",
                            };
                            log.extend([power_loss(), origin(data, "11")]);
                            let r = run_trace(&trace("4141", &log));
                            if let Some(at) = first_bad {
                                let v = r.evidence().violation.as_ref().unwrap();
                                assert_eq!(v.code, ViolationCode::FlushNotDurable);
                                assert_eq!(v.event_index, at as u64);
                            } else {
                                assert_eq!(
                                    r.evidence().outcome,
                                    Outcome::Passed,
                                    "{:?}",
                                    r.evidence()
                                );
                            }
                            runs += 1;
                        }
                    }
                }
            }
            off(p.window)
        });
    }
    assert_eq!(runs, 144);
}

#[test]
fn wrong_version_or_window_does_not_certify_f2() {
    let good = witness(1, 7, [None, Some(5)]);
    for bad in [
        Evidence45 { key: FLUSH, ..good },
        Evidence45 {
            key: Key {
                generation: 71,
                ..F2_KEY
            },
            ..good
        },
        Evidence45 {
            members: [Some(V1), Some(V1)],
            ..good
        },
        Evidence45 {
            members: [Some(V1), Some(Version { offset: 1, ..V2 })],
            ..good
        },
        Evidence45 {
            members: [Some(V1), Some(Version { writer: ID, ..V2 })],
            ..good
        },
        Evidence45 {
            members: [Some(V1), Some(Version { applied: 1, ..V2 })],
            ..good
        },
        Evidence45 {
            persisted: [None, Some(8)],
            ..good
        },
        Evidence45 {
            persisted: [None, Some(3)],
            ..good
        },
        Evidence45 { at: 10, ..good },
        Evidence45 { loss: true, ..good },
    ] {
        let mut audit = Audit::default();
        audit.notice(F2_KEY, 7, true);
        audit.seal(bad);
        assert_eq!(audit.judge(1), Held);
    }
    let mut audit = Audit::default();
    audit.notice(F2_KEY, 7, true);
    audit.seal(good);
    assert_eq!(audit.judge(1), Established);
    assert_eq!(audit.judge(0), Held);
    audit.notice(FLUSH, 10, true);
    assert_eq!(audit.judge(0), Held);
    audit.seal(witness(0, 10, [Some(9), None]));
    assert_eq!(audit.judge(0), Held); // lost evidence of newer persisted version
    audit.seal(witness(1, 7, [Some(6), None]));
    assert_eq!(audit.judge(1), Held);
}

#[test]
fn a_later_record_cannot_backdate_a_new_version() {
    for reverse_delivery in [true, false] {
        let mut audit = Audit::default();
        let early = witness(0, 7, [Some(6), None]);
        let inconsistent = witness(1, 10, [Some(6), Some(5)]);
        for i in if reverse_delivery { [1, 0] } else { [0, 1] } {
            let record = [early, inconsistent][i];
            audit.notice(record.key, record.at, true);
            audit.seal(record);
        }
        assert_eq!(audit.judge(1), Held);
        assert_eq!(audit.judge(0), Established);
    }
}

#[path = "partial_overwrite.rs"]
mod partial_overwrite;
