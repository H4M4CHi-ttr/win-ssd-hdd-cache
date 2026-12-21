//! A stopped callback loses its one-shot grant when the shared request
//! observes revocation. Silence alone cannot identify a failed worker.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Grant {
    request: Ticket,
    worker: u8,
    slot: usize,
}
struct FinalSlot {
    request: Request,
    active: Option<Grant>,
    sampled: bool,
}
impl FinalSlot {
    fn reserve(&mut self, worker: u8) -> Option<Grant> {
        if self.active.is_some() || self.request.budget.used != MAX - 1 || !self.request.take_slot()
        {
            return None;
        }
        let token = Grant {
            request: LIVE,
            worker,
            slot: self.request.budget.used,
        };
        self.active = Some(token);
        Some(token)
    }
    fn revoke(&mut self, token: Grant) -> bool {
        if self.active != Some(token) {
            return false;
        }
        self.active = None;
        true // No refund and no fresh deadline.
    }
    fn sample(&mut self, token: Grant, s: &Store) -> Option<Preview> {
        if self.active != Some(token) || self.sampled || self.request.budget.expired {
            return None;
        }
        self.sampled = true;
        Some(compare_now(s))
    }
    fn finish(&mut self, token: Grant, s: &mut Store, image: Option<Preview>) -> bool {
        if self.active != Some(token) || !self.sampled || self.request.budget.finished {
            return false;
        }
        self.request.finish(s, image)
    }
    fn apply(&mut self, token: Grant, receipts: bool) -> bool {
        self.active == Some(token) && self.request.release(receipts)
    }
}

#[test]
fn last_slot_is_spent_even_after_owner_loss() {
    let ids = [21, 23].map(|request| Ticket { request, ..LIVE });
    let (trial, _, _, _) = play(At::Never, false, Policy::Current);
    let mut base = trial.log;
    for t in ids {
        base.push(read(t.request, 0, 2));
    }
    for t in ids {
        fallback(&mut base, t.request, t.request + 1);
    }
    let done = run_trace(&crate::trace("4141", &base));
    let mut pair = ids.map(|owner| Fence {
        expected: Receipt107 {
            owner,
            result: done.caller_result(owner.request).unwrap().clone(),
        },
        returned: false,
        retired: false,
        stop: None,
    });
    for j in 0..2 {
        let ack = pair[j].expected.clone();
        assert!(pair[j].receive(&ack));
        base.push(control("retire_request", ids[j].request));
        let r = run_trace(&crate::trace("4141", &base));
        assert!(pair[j].retire(ids[j], &base, &r, base.len() - 1));
    }
    let valid = ready(&pair, &run_trace(&crate::trace("4141", &base)));
    assert!(valid);
    for worker in [0, 1] {
        for yielded in [false, true] {
            for (cut, stage) in ["reserved", "sampled", "precommit", "sealed", "normal"]
                .into_iter()
                .enumerate()
            {
                for late in [false, true] {
                    if cut == 4 && late {
                        continue;
                    }
                    let (mut s, last) = prepare120(ids, yielded);
                    let mut request = Request {
                        budget: Budget {
                            baseline: s.revision,
                            used: 0,
                            finished: false,
                            expired: false,
                        },
                        gate: ready_barrier(),
                    };
                    for _ in 0..MAX - 1 {
                        assert!(!request.budget.tick(&mut s, |_| {}, false));
                    }
                    assert!(s.install(s.prepare(Update::Publish(last))));
                    let revision = s.revision;
                    let mut state = FinalSlot {
                        request,
                        active: None,
                        sampled: false,
                    };
                    let token = state.reserve(worker).unwrap();
                    let other = Grant {
                        worker: 1 - worker,
                        ..token
                    };
                    assert!(!state.revoke(other));
                    assert!(state.reserve(1 - worker).is_none());
                    let mut image = None;
                    if cut > 0 {
                        image = state.sample(token, &s);
                        assert!(image.is_some());
                        assert!(state.sample(token, &s).is_none());
                    }
                    let saved = image.as_ref().map(|(rev, data)| (*rev, snapshot116(data)));
                    let prior = cut >= 2 && state.active == Some(token);
                    if cut >= 3 {
                        assert!(state.finish(token, &mut s, image.take()));
                    }
                    if cut != 4 {
                        assert!(state.revoke(token));
                        assert!(!state.revoke(token));
                        assert!(!state.request.budget.expired);
                        if late {
                            state.request.expire();
                        }
                        for who in [worker, 1 - worker] {
                            assert!(state.reserve(who).is_none());
                            assert!(state.request.reserve(&s).is_none());
                        }
                        assert!(state.sample(token, &s).is_none());
                        assert!(!state.finish(token, &mut s, image.take()));
                        assert!(!state.apply(other, valid));
                    }
                    // Blind contrast with same state and unchanged revision:
                    // a stale precheck alone would still allow installation.
                    let mut blind = false;
                    if cut == 2 && prior {
                        let mut copy = Store {
                            revision: s.revision,
                            state: snapshot116(&s.state),
                        };
                        let mut stale = Request {
                            budget: Budget {
                                baseline: state.request.budget.baseline,
                                used: MAX,
                                finished: false,
                                expired: late,
                            },
                            gate: ready_barrier(),
                        };
                        let snapshot = saved.unwrap();
                        blind = stale.finish(&mut copy, Some(snapshot));
                        assert_eq!(blind, !late);
                    }
                    assert_eq!(state.request.budget.used, MAX);
                    assert_eq!(state.request.budget.finished, cut >= 3);
                    assert_eq!(s.revision, revision + u64::from(cut >= 3));
                    assert_eq!(s.state.intake.frozen.is_some(), cut >= 3);
                    let fire = state.apply(token, valid);
                    assert_eq!(fire, cut == 4);
                    let mut replay = base.clone();
                    if fire {
                        mutate(&mut replay);
                    }
                    assert!(!state.apply(token, valid));
                    assert_eq!(replay.contains(&write(40, 0, "4445", false)), fire);
                    println!(
                        "LST123,{worker},{yielded},{stage},{late},{},{},{blind},{fire}",
                        state.request.budget.used, state.request.budget.finished
                    );
                }
            }
        }
    }
}

#[path = "delay124.rs"]
mod delay124;
