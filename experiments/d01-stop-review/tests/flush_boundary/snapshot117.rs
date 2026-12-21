//! F reads the stop list, f attempts to seal it. P/p publish one
//! registration, H/h hand off the other, N is its successor's slot.
use super::*;

fn schedules117(path: &mut Vec<char>, out: &mut Vec<Vec<char>>) {
    if path.len() == 7 {
        out.push(path.clone());
        return;
    }
    for e in "PpHhNFf".chars() {
        let prerequisite = match e {
            'p' => 'P',
            'h' => 'H',
            'N' => 'h',
            'f' => 'F',
            _ => e,
        };
        if path.contains(&e) || (prerequisite != e && !path.contains(&prerequisite)) {
            continue;
        }
        path.push(e);
        schedules117(path, out);
        path.pop();
    }
}
fn try_seal(store: &mut Store, saved: Option<(u64, Shared)>) -> bool {
    if store.state.intake.frozen.is_some() {
        return false;
    }
    let mut snapshot = saved.unwrap_or_else(|| (store.revision, snapshot116(&store.state)));
    let stale = snapshot.0 != store.revision;
    if stale {
        snapshot = (store.revision, snapshot116(&store.state));
    }
    snapshot.1.poll();
    if snapshot.1.intake.frozen.is_some() {
        assert!(store.install(snapshot));
    }
    stale
}

#[test]
fn freeze_competes_with_publication_and_handoff() {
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
    let mut orders = vec![];
    schedules117(&mut vec![], &mut orders);
    assert_eq!(orders.len(), 210);
    let mut totals = [[0usize; 7]; 3];
    for order in orders {
        let pos = |c| order.iter().position(|&e| e == c).unwrap();
        let sequence: String = order.iter().collect();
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
            let extra = Ticket {
                request: 25,
                ..LIVE
            };
            for (idx, mode) in ["valid", "no_successor", "extra_pending"]
                .into_iter()
                .enumerate()
            {
                let mut intake = setup(a, b.id).intake;
                if idx == 2 {
                    // A third ticket accepted before closure, still awaiting registration.
                    intake.closed = false;
                    assert!(intake.admit(true, extra));
                    intake.closed = true;
                }
                let mut store = Store {
                    revision: 1,
                    state: Shared {
                        intake,
                        work: vec![],
                    },
                };
                assert!(store.state.begin(a) && store.state.begin(b));
                let (mut p, mut h, mut f) = (None, None, None);
                let (mut stale, mut miss, mut wait, mut rewind, mut ignored) =
                    (false, false, false, false, false);
                let mut sealed = None;
                let mut gate = ready_barrier();
                for (step, &event) in order.iter().enumerate() {
                    match event {
                        'P' => p = Some(store.prepare(Update::Publish(a))),
                        'H' => h = Some(store.prepare(Update::Handoff(b))),
                        'F' => f = Some((store.revision, snapshot116(&store.state))),
                        'p' | 'h' => {
                            let (image, op) = if event == 'p' {
                                (p.take().unwrap(), Update::Publish(a))
                            } else {
                                (h.take().unwrap(), Update::Handoff(b))
                            };
                            if !store.install(image) {
                                let updated = store.prepare(op);
                                assert!(store.install(updated));
                            }
                        }
                        'N' => {
                            assert!(!store.state.finish(b));
                            if idx != 1 {
                                let image = store.prepare(Update::Publish(next));
                                assert!(store.install(image));
                            }
                        }
                        'f' => {
                            let saved = f.take().unwrap();
                            let current = &store.state;
                            let complete =
                                current.work.is_empty() && current.intake.pending.is_empty();
                            // Faults are observed only on snapshots, never sent to the gate.
                            let mut blind = snapshot116(&saved.1);
                            blind.poll();
                            wait = complete && blind.intake.frozen.is_none();
                            miss = complete
                                && ids.iter().any(|id| !saved.1.intake.members.contains(id));
                            rewind = blind.work.contains(&b) && !current.work.contains(&b);
                            if rewind {
                                assert!(blind.finish(b));
                            }
                            stale = try_seal(&mut store, Some(saved));
                        }
                        _ => unreachable!(),
                    }
                    // A later update must wake a pending freeze even if f
                    // was blocked. No new admission is possible after closure.
                    if step > pos('f') {
                        try_seal(&mut store, None);
                    }
                    let s = &store.state;
                    let registered_a = step >= pos('p');
                    let registered_b = idx != 1 && step >= pos('N');
                    let active_b = if step >= pos('h') { next } else { b };
                    // Unlike 115, finalization is a scheduled event and a third
                    // unregistered ticket may coexist with the two processed ones.
                    for (owner, done) in [(a, registered_a), (active_b, registered_b)] {
                        assert_eq!(
                            s.work.iter().filter(|v| v.id == owner.id).count(),
                            usize::from(!done)
                        );
                        assert_eq!(s.work.contains(&owner), !done);
                        assert_eq!(
                            s.intake.members.iter().filter(|&&t| t == owner.id).count(),
                            usize::from(done)
                        );
                    }
                    assert_eq!(s.intake.pending.len(), usize::from(idx == 2));
                    assert_eq!(s.work.len() + s.intake.members.len(), 2);
                    if let Some(list) = &s.intake.frozen {
                        assert!(s.work.is_empty() && s.intake.pending.is_empty());
                        assert!(list.len() == 2 && ids.iter().all(|t| list.contains(t)));
                    }
                    assert_eq!(s.intake.pending.contains(&extra), idx == 2);
                    let expected = idx == 0 && step >= pos('f').max(pos('p')).max(pos('N'));
                    assert_eq!(s.intake.frozen.is_some(), expected);
                    if expected {
                        sealed.get_or_insert(step);
                    }
                    if step >= pos('f') && s.work.is_empty() && idx == 2 {
                        ignored = true;
                    }
                    assert!(!gate.release(LIVE, false));
                }
                assert_eq!(
                    stale,
                    ['p', 'h', 'N']
                        .into_iter()
                        .any(|e| (e != 'N' || idx != 1) && pos('F') < pos(e) && pos(e) < pos('f'))
                );
                assert_eq!(rewind, pos('F') < pos('h') && pos('h') < pos('f'));
                let mut changes = 0;
                if sealed.is_some() {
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
                    assert!(
                        !gate.release(LIVE, store.state.intake.frozen.is_some() && drained(&base))
                    );
                }
                assert_eq!(changes, usize::from(idx == 0));
                for (v, b) in totals[idx].iter_mut().zip([
                    true,
                    stale,
                    miss,
                    wait,
                    rewind,
                    ignored,
                    changes == 1,
                ]) {
                    *v += usize::from(b);
                }
                println!(
                    "FRZ117,{mode},{side},{sequence},{stale},{miss},{wait},{rewind},{ignored},{},{changes}",
                    sealed.map_or(String::new(), |v| v.to_string())
                );
            }
        }
    }
    println!("SUM117 {totals:?}");
}

#[path = "seal118.rs"]
mod seal118;
