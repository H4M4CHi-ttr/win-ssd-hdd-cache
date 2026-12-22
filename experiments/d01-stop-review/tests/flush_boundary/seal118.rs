//! Two finalizers may read the same revision. Never install a stale
//! image, even when the list happens to contain identical ticket IDs.
use super::*;
type Preview = (u64, Shared);
fn compare_now(s: &Store) -> Preview {
    let mut image = snapshot116(&s.state);
    image.poll();
    (s.revision, image)
}
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Result118 {
    Changed,
    Waiting,
    Already,
    Installed,
    Exhausted,
}
fn commit(s: &mut Store, image: Preview) -> Result118 {
    use Result118::*;
    if image.1.intake.frozen.is_none() {
        return if image.0 != s.revision {
            Changed
        } else {
            Waiting
        };
    }
    if image.0 == s.revision && s.state.intake.frozen.is_some() {
        return Already;
    }
    let rev = image.0;
    if s.install(image) {
        Installed
    } else if rev != s.revision {
        Changed
    } else {
        Exhausted
    }
}
fn paths(path: &mut Vec<char>, out: &mut Vec<Vec<char>>) {
    if path.len() == 7 {
        out.push(path.clone());
        return;
    }
    for e in "PHNCcDd".chars() {
        let before = match e {
            'N' => 'H',
            'c' => 'C',
            'd' => 'D',
            _ => e,
        };
        if path.contains(&e) || (e != before && !path.contains(&before)) {
            continue;
        }
        path.push(e);
        paths(path, out);
        path.pop();
    }
}

#[test]
fn final_compare_does_not_authorize_a_later_unchecked_install() {
    use Result118::*;
    let mut orders = vec![];
    paths(&mut vec![], &mut orders);
    assert_eq!(orders.len(), 630);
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
    let mut totals = [[0usize; 8]; 3];
    for path in orders {
        let pos = |e| path.iter().position(|&v| v == e).unwrap();
        for side in 0..2 {
            let a = Assignment {
                id: ids[side],
                epoch: 7,
            };
            let b = Assignment {
                id: ids[1 - side],
                epoch: 7,
            };
            let next = Assignment { epoch: 8, ..b };
            for (idx, mode) in ["valid", "missing", "pending"].into_iter().enumerate() {
                let mut intake = setup(a, b.id).intake;
                let extra = Ticket {
                    request: 25,
                    ..LIVE
                };
                if idx == 2 {
                    intake.closed = false;
                    assert!(intake.admit(true, extra));
                    intake.closed = true;
                }
                let mut s = Store {
                    revision: 1,
                    state: Shared {
                        intake,
                        work: vec![],
                    },
                };
                assert!(s.state.begin(a) && s.state.begin(b));
                let mut images = [None, None];
                let mut installed = 0;
                let mut conflicts = [0usize; 4];
                let mut duplicate = false;
                for (step, &e) in path.iter().enumerate() {
                    match e {
                        'P' | 'H' | 'N' => {
                            if !(e == 'N' && idx == 1) {
                                let op = match e {
                                    'P' => Update::Publish(a),
                                    'H' => Update::Handoff(b),
                                    _ => Update::Publish(next),
                                };
                                assert!(s.install(s.prepare(op)));
                            }
                        }
                        'C' | 'D' => images[usize::from(e == 'D')] = Some(compare_now(&s)),
                        'c' | 'd' => {
                            let j = usize::from(e == 'd');
                            let saved = images[j].take().unwrap();
                            let prior = s.revision;
                            let was_ready = saved.1.intake.frozen.is_some();
                            let old = if j == 0 { pos('C') } else { pos('D') };
                            let was_sealed = idx == 0
                                && [pos('c'), pos('d')]
                                    .iter()
                                    .any(|&q| q < old && q > pos('P').max(pos('N')));
                            let mut r = commit(&mut s, saved);
                            if r == Changed {
                                assert_eq!(s.revision, prior);
                                if was_ready {
                                    assert!(!was_sealed && s.state.intake.frozen.is_some());
                                    duplicate = true;
                                }
                                let fresh = compare_now(&s);
                                r = commit(&mut s, fresh);
                                let slot = match r {
                                    Waiting => 0,
                                    Installed => 1,
                                    Already => 2,
                                    _ => panic!("unexpected {r:?}"),
                                };
                                conflicts[slot] += 1;
                                conflicts[3] += usize::from(was_ready);
                            }
                            assert!(matches!(r, Waiting | Installed | Already));
                            installed += usize::from(r == Installed);
                        }
                        _ => unreachable!(),
                    }
                    let expected = idx == 0
                        && [pos('c'), pos('d')]
                            .iter()
                            .any(|&q| q <= step && q > pos('P').max(pos('N')));
                    assert_eq!(s.state.intake.frozen.is_some(), expected);
                    assert_eq!(installed, usize::from(expected));
                    assert_eq!(s.state.intake.pending.contains(&extra), idx == 2);
                    let live = if step >= pos('H') { next } else { b };
                    for (owner, finished) in
                        [(a, step >= pos('P')), (live, idx != 1 && step >= pos('N'))]
                    {
                        assert_eq!(s.state.work.contains(&owner), !finished);
                        assert_eq!(
                            s.state
                                .intake
                                .members
                                .iter()
                                .filter(|&&x| x == owner.id)
                                .count(),
                            usize::from(finished)
                        );
                    }
                    assert_eq!(s.state.work.len() + s.state.intake.members.len(), 2);
                }
                // If both workers tried too early, later registration wakes
                // the pending seal. There is no new stop request.
                let retry = compare_now(&s);
                let wake = commit(&mut s, retry);
                installed += usize::from(wake == Installed);
                assert_eq!(installed, usize::from(idx == 0));
                assert_eq!(s.revision, 1 + 2 + u64::from(idx != 1) + installed as u64);
                let mut gate = ready_barrier();
                let mut changed = 0;
                if let Some(list) = &s.state.intake.frozen {
                    assert!(list.len() == 2 && ids.iter().all(|id| list.contains(id)));
                    assert!(s.state.intake.pending.is_empty() && s.state.work.is_empty());
                    let mut pair = ids.map(|owner| Fence {
                        expected: Receipt107 {
                            owner,
                            result: done.caller_result(owner.request).unwrap().clone(),
                        },
                        returned: false,
                        retired: false,
                        stop: None,
                    });
                    let mut log = base.clone();
                    for k in 0..2 {
                        let ack = pair[k].expected.clone();
                        assert!(pair[k].receive(&ack));
                        log.push(control("retire_request", ids[k].request));
                        let r = run_trace(&crate::trace("4141", &log));
                        assert!(pair[k].retire(ids[k], &log, &r, log.len() - 1));
                        let fire = gate.release(LIVE, ready(&pair, &r));
                        assert_eq!(fire, k == 1);
                        if fire {
                            mutate(&mut log);
                            changed += 1;
                        }
                    }
                    assert!(!gate.release(LIVE, true));
                } else {
                    assert_eq!(wake, Waiting);
                }
                assert_eq!(changed, usize::from(idx == 0));
                let [wait, new, already, stale_ready] = conflicts;
                for (dst, v) in totals[idx].iter_mut().zip([
                    1,
                    wait,
                    new,
                    already,
                    stale_ready,
                    usize::from(wake == Installed),
                    installed,
                    changed,
                ]) {
                    *dst += v;
                }
                assert_eq!(duplicate, stale_ready == 1);
                println!(
                    "CAS118,{mode},{side},{},{wait},{new},{already},{stale_ready},{wake:?},{installed},{changed}",
                    path.iter().collect::<String>()
                );
            }
        }
    }
    assert!(totals[0][4] > 0 && totals[0][1] > 0 && totals[0][2] > 0);
    println!("SUM118 {totals:?}");
}

#[path = "retry119.rs"]
mod retry119;
