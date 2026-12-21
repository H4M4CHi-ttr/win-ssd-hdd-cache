//! A single synthetic waiter. Signal/park ordering is serialized.
//! No unconditional final poll: a wake has to arise from the protocol.
use super::*;

#[derive(Default)]
struct Waiter {
    armed: bool,
    latched: bool,
    parked: bool,
    runnable: bool,
}
impl Waiter {
    fn notify(&mut self) {
        if self.parked {
            self.parked = false;
            self.runnable = true;
        } else if self.armed {
            self.latched = true;
        }
    }
    fn park(&mut self) {
        assert!(self.armed);
        if self.latched {
            self.runnable = true;
        } else {
            self.parked = true;
        }
        self.latched = false;
    }
}
fn prepare120(ids: [Ticket; 2], yielded: bool) -> (Store, Assignment) {
    let a = Assignment {
        id: ids[0],
        epoch: 7,
    };
    let mut b = Assignment {
        id: ids[1],
        epoch: 7,
    };
    let mut s = Store {
        revision: 1,
        state: Shared {
            intake: setup(a, b.id).intake,
            work: vec![],
        },
    };
    assert!(s.state.begin(a) && s.state.begin(b));
    assert!(s.install(s.prepare(Update::Publish(a))));
    let outcome = poll_batch(&mut s, |store| {
        if yielded {
            assert!(store.install(store.prepare(Update::Handoff(b))));
            b.epoch += 1;
        }
    });
    assert_eq!(
        outcome,
        if yielded {
            (None, QUANTUM)
        } else {
            (Some(Waiting), 1)
        }
    );
    assert!(s.state.intake.frozen.is_none() && s.state.work.contains(&b));
    (s, b)
}
#[test]
fn no_wake_is_not_a_seal() {
    let (trial, _, _, _) = play(At::Never, false, Policy::Current);
    let mut log = trial.log;
    let ids = [21, 23].map(|request| Ticket { request, ..LIVE });
    for t in ids {
        log.push(read(t.request, 0, 2));
    }
    for t in ids {
        fallback(&mut log, t.request, t.request + 1);
    }
    let done = run_trace(&crate::trace("4141", &log));
    let mut cases = vec![];
    for u in 0..5 {
        for n in u + 1..5 {
            let mut seq = [' '; 5];
            seq[u] = 'U';
            seq[n] = 'N';
            for (slot, e) in seq.iter_mut().filter(|v| **v == ' ').zip(['A', 'V', 'P']) {
                *slot = e;
            }
            cases.push(("ordered", seq.iter().collect::<String>()));
        }
    }
    for (tag, seq) in [
        ("quiet", "AVP"),
        ("stale_latched", "ANVP"),
        ("stale_wake", "AVPN"),
        ("undelivered", "AVUP"),
        ("undelivered", "AVPU"),
        ("undelivered", "UAVP"),
        ("previously_notified", "UNAVP"),
    ] {
        cases.push((tag, seq.into()));
    }
    let mut totals = [0usize; 6];
    for yielded in [false, true] {
        for (tag, seq) in &cases {
            let (mut store, last) = prepare120(ids, yielded);
            let mut w = Waiter::default();
            let (mut check, mut latched, mut wake_after) = (false, false, false);
            let mut gate = ready_barrier();
            for e in seq.chars() {
                match e {
                    'U' => assert!(store.install(store.prepare(Update::Publish(last)))),
                    'N' => {
                        wake_after = w.parked;
                        w.notify();
                    }
                    'A' => w.armed = true,
                    'V' => {
                        // Recheck live readiness after subscription, not just
                        // whether the revision changed since subscription.
                        assert!(w.armed);
                        check = compare_now(&store).1.intake.frozen.is_some();
                        w.latched |= check;
                    }
                    'P' => {
                        latched = w.latched;
                        w.park();
                    }
                    _ => unreachable!(),
                }
                assert!(store.state.intake.frozen.is_none());
            }
            assert_ne!(w.parked, w.runnable);
            let pos = |e: char| seq.find(e).unwrap_or(999);
            let updated = pos('U') < 999;
            let notified = pos('N') < 999;
            let should_run = pos('U') < pos('V') || (notified && pos('A') < pos('N'));
            assert_eq!(w.runnable, should_run);
            let naive = notified && pos('P') < pos('N');
            let mut installs = 0;
            if w.runnable {
                let (result, n) = poll_batch(&mut store, |_| {});
                assert_eq!(n, 1);
                assert_eq!(result, Some(if updated { Installed } else { Waiting }));
                installs += usize::from(result == Some(Installed));
            }
            let expected = updated && (notified || pos('U') < pos('V'));
            assert_eq!(installs, usize::from(expected));
            let mut changes = 0;
            if expected {
                let list = store.state.intake.frozen.as_ref().unwrap();
                assert!(list.len() == 2 && ids.iter().all(|id| list.contains(id)));
                let mut replay = log.clone();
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
                assert_eq!(poll_batch(&mut store, |_| {}), (Some(Already), 1));
            } else {
                assert!(store.state.intake.frozen.is_none());
                assert!(!gate.release(LIVE, false));
            }
            assert_eq!(installs, changes);
            if *tag == "ordered" {
                for (n, v) in totals
                    .iter_mut()
                    .zip([true, !naive, check, latched, wake_after, expected])
                {
                    *n += usize::from(v);
                }
            }
            println!(
                "WAK120,{yielded},{tag},{seq},{check},{latched},{wake_after},{naive},{},{installs},{changes}",
                w.runnable
            );
        }
    }
    println!("SUM120 {totals:?}");
}

#[path = "bounded121.rs"]
mod bounded121;
