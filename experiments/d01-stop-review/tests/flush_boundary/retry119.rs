//! Synthetic bounded poll of the same stop request. No background retry.
//! A conflict discards the preview. The next attempt samples current state.
use super::*;
use Result118::*;

const QUANTUM: usize = 4;
fn poll_batch(s: &mut Store, mut between: impl FnMut(&mut Store)) -> (Option<Result118>, usize) {
    for attempt in 1..=QUANTUM {
        let snapshot = compare_now(s);
        between(s);
        let live = s.revision;
        let r = commit(s, snapshot);
        if r != Changed {
            return (Some(r), attempt);
        }
        assert_eq!(s.revision, live);
    }
    (None, QUANTUM) // Yield, no permission. Caller must explicitly schedule again.
}

#[test]
fn repeated_interference_before_install() {
    let ids = [21, 23].map(|request| Ticket { request, ..LIVE });
    let (trial, _, _, _) = play(At::Never, false, Policy::Current);
    let mut base = trial.log;
    for id in ids {
        base.push(read(id.request, 0, 2));
    }
    for id in ids {
        fallback(&mut base, id.request, id.request + 1);
    }
    let done = run_trace(&crate::trace("4141", &base));
    assert!(drained(&base));
    let mut totals = [[0usize; 5]; 5];
    for side in 0..2 {
        let a = Assignment {
            id: ids[side],
            epoch: 7,
        };
        let b = Assignment {
            id: ids[1 - side],
            epoch: 7,
        };
        for count in [2usize, 3, 4, 5, 7, 8, 9, 31, 64] {
            for (idx, mode) in ["settle", "peer", "unregistered", "busy", "exhausted"]
                .into_iter()
                .enumerate()
            {
                let limit = if idx == 3 {
                    count.div_ceil(QUANTUM) * QUANTUM
                } else {
                    count
                };
                let mut s = Store {
                    revision: if idx == 4 { u64::MAX - count as u64 } else { 1 },
                    state: Shared {
                        intake: setup(a, b.id).intake,
                        work: vec![],
                    },
                };
                assert!(s.state.begin(a) && s.state.begin(b));
                let mut live = b;
                let mut edits = 0;
                let mut peer = 0;
                let mut yields = 0;
                let mut attempts = 0;
                let mut gate = ready_barrier();
                let old_preview = compare_now(&s);
                // The first update publishes A. Further updates hand off B
                // repeatedly. Only the settling cases finally register B.
                let mut result = None;
                for _ in 0..=count / QUANTUM + 1 {
                    let (r, n) = poll_batch(&mut s, |store| {
                        if edits < limit {
                            let last = edits + 1 == count;
                            let op = if edits == 0 {
                                Update::Publish(a)
                            } else if last && matches!(idx, 0 | 1 | 4) {
                                Update::Publish(live)
                            } else {
                                Update::Handoff(live)
                            };
                            assert!(store.install(store.prepare(op)));
                            edits += 1;
                            if matches!(op, Update::Handoff(_)) {
                                assert!(!store.state.finish(live));
                                live.epoch += 1;
                            }
                            assert!(store.state.intake.frozen.is_none());
                            assert_eq!(store.state.intake.members.contains(&a.id), true);
                            assert_eq!(
                                store.state.work.contains(&live),
                                !(last && matches!(idx, 0 | 1 | 4))
                            );
                        } else if idx == 1 && peer == 0 {
                            let fresh = compare_now(store);
                            assert_eq!(commit(store, fresh), Installed);
                            peer += 1;
                        } else {
                            assert_ne!(idx, 3, "the busy case must not assume convergence");
                        }
                    });
                    attempts += n;
                    if r.is_some() {
                        result = r;
                        break;
                    }
                    yields += 1;
                    assert_eq!(n, QUANTUM);
                    assert!(!gate.dispatched);
                    if idx == 3 && edits == limit {
                        break;
                    }
                }
                if idx == 3 {
                    assert_eq!(result, None);
                    assert_eq!(edits, limit);
                    assert_eq!(edits, attempts);
                    assert!(s.state.work.contains(&live));
                } else {
                    assert_eq!(edits, count);
                    assert_eq!(attempts, count + 1 + peer);
                    assert_eq!(
                        result,
                        Some([Installed, Already, Waiting, Waiting, Exhausted][idx])
                    );
                }
                let installs = peer + usize::from(result == Some(Installed));
                assert_eq!(installs, usize::from(idx < 2));
                let version = s.revision;
                assert_eq!(commit(&mut s, old_preview), Changed);
                assert_eq!(s.revision, version);
                let mut changes = 0;
                if let Some(list) = &s.state.intake.frozen {
                    assert_eq!(installs, 1);
                    assert!(list.len() == 2 && ids.iter().all(|t| list.contains(t)));
                    assert_eq!(poll_batch(&mut s, |_| {}), (Some(Already), 1));
                    assert_eq!(s.revision, version);
                    let mut log = base.clone();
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
                        log.push(control("retire_request", ids[j].request));
                        let r = run_trace(&crate::trace("4141", &log));
                        assert!(pair[j].retire(ids[j], &log, &r, log.len() - 1));
                        let fire = gate.release(LIVE, ready(&pair, &r));
                        assert_eq!(fire, j == 1);
                        if fire {
                            mutate(&mut log);
                            changes += 1;
                        }
                    }
                    assert!(!gate.release(LIVE, true));
                } else {
                    assert!(!gate.release(LIVE, s.state.intake.frozen.is_some() && drained(&base)));
                    if idx == 4 {
                        assert_eq!(s.revision, u64::MAX);
                    }
                }
                assert_eq!(changes, installs);
                for (dst, v) in totals[idx]
                    .iter_mut()
                    .zip([1, edits, yields, installs, changes])
                {
                    *dst += v;
                }
                println!(
                    "TRY119,{mode},{side},{count},{edits},{attempts},{yields},{peer},{installs},{changes}"
                );
            }
        }
    }
    println!("SUM119 {totals:?}");
}

#[path = "wake120.rs"]
mod wake120;
