//! No notification is delivered. A synthetic timer grants up to three
//! polls of one request; no timer reads or real sleeping are involved.
use super::*;
const MAX: usize = 3;
struct Budget {
    baseline: u64,
    used: usize,
    finished: bool,
    expired: bool,
}
impl Budget {
    fn tick(&mut self, s: &mut Store, between: impl FnOnce(&mut Store), deadline: bool) -> bool {
        if self.finished || self.expired || self.used >= MAX {
            return false;
        }
        self.used += 1;
        let image = compare_now(s);
        between(s);
        // A deadline at the commit boundary takes priority over success.
        if deadline {
            self.expired = true;
            return false;
        }
        if image.0 > self.baseline && image.1.intake.frozen.is_some() {
            self.finished = commit(s, image) == Installed;
        }
        if !self.finished && self.used == MAX {
            self.expired = true;
        }
        self.finished
    }
}

#[test]
fn finite_rechecks_without_notifications() {
    let (trial, _, _, _) = play(At::Never, false, Policy::Current);
    let ids = [21, 23].map(|request| Ticket { request, ..LIVE });
    let mut base = trial.log;
    for t in ids {
        base.push(read(t.request, 0, 2));
    }
    for t in ids {
        fallback(&mut base, t.request, t.request + 1);
    }
    let done = run_trace(&crate::trace("4141", &base));
    assert!(drained(&base));
    for yielded in [false, true] {
        for (tag, expected) in [
            ("AVUP", 1),
            ("AVPU", 1),
            ("before_second", 2),
            ("before_last", 3),
            ("during_second", 3),
            ("during_last", 0),
            ("quiet", 0),
            ("handoffs_only", 0),
            ("after_deadline", 0),
            ("expire_at_commit", 0),
        ] {
            let (mut store, mut last) = prepare120(ids, yielded);
            let mut waiter = Waiter {
                armed: true,
                ..Waiter::default()
            };
            assert!(compare_now(&store).1.intake.frozen.is_none());
            let mut budget = Budget {
                baseline: store.revision,
                used: 0,
                finished: false,
                expired: false,
            };
            let mut gate = ready_barrier();
            let publish = |s: &mut Store, a| {
                assert!(s.install(s.prepare(Update::Publish(a))));
            };
            if tag == "AVUP" {
                publish(&mut store, last);
            }
            waiter.park();
            if tag == "AVPU" {
                publish(&mut store, last);
            }
            assert!(waiter.parked && !waiter.runnable);
            let mut installs = 0;
            for step in 1..=MAX {
                if (step == 2 && tag == "before_second")
                    || (step == 3 && matches!(tag, "before_last" | "expire_at_commit"))
                {
                    publish(&mut store, last);
                }
                if tag == "handoffs_only" {
                    assert!(store.install(store.prepare(Update::Handoff(last))));
                    last.epoch += 1;
                }
                let installed = budget.tick(
                    &mut store,
                    |s| {
                        if (step == 2 && tag == "during_second")
                            || (step == 3 && tag == "during_last")
                        {
                            publish(s, last);
                        }
                    },
                    step == 3 && tag == "expire_at_commit",
                );
                assert_eq!(installed, step == expected, "{tag} {step}");
                assert!(!gate.release(LIVE, false));
                if installed {
                    installs += 1;
                    break;
                }
                assert!(store.state.intake.frozen.is_none());
            }
            assert_eq!(budget.used, if expected == 0 { MAX } else { expected });
            assert_eq!(budget.expired, expected == 0);
            if tag == "after_deadline" {
                publish(&mut store, last);
            }
            let updated = store.revision > budget.baseline;
            let all_registered =
                store.state.work.is_empty() && store.state.intake.pending.is_empty();
            assert_eq!(updated, tag != "quiet");
            assert_eq!(all_registered, !matches!(tag, "quiet" | "handoffs_only"));
            // Late or duplicate timer delivery cannot restart the request.
            let rev = store.revision;
            for _ in 0..2 {
                assert!(!budget.tick(&mut store, |_| panic!("extra poll"), false));
            }
            assert_eq!(store.revision, rev);
            let mut changes = 0;
            if let Some(list) = &store.state.intake.frozen {
                assert!(updated && all_registered && !budget.expired);
                assert!(list.len() == 2 && ids.iter().all(|t| list.contains(t)));
                let mut replay = base.clone();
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
                    replay.push(control("retire_request", ids[j].request));
                    let r = run_trace(&crate::trace("4141", &replay));
                    assert!(pair[j].retire(ids[j], &replay, &r, replay.len() - 1));
                    let go = gate.release(LIVE, ready(&pair, &r));
                    assert_eq!(go, j == 1);
                    if go {
                        mutate(&mut replay);
                        changes += 1;
                    }
                }
                assert!(!gate.release(LIVE, true));
            } else {
                assert!(budget.expired);
                gate.expired = true;
                assert!(!gate.release(LIVE, true));
            }
            assert_eq!(installs, usize::from(expected > 0));
            assert_eq!(changes, installs);
            println!(
                "BND121,{yielded},{tag},{},{updated},{all_registered},{},{installs},{changes}",
                budget.used, budget.expired
            );
        }
    }
}

#[path = "shared122.rs"]
mod shared122;
