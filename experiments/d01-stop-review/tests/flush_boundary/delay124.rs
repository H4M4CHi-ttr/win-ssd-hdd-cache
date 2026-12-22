//! S (loss) is an oracle event only. R resumes the callback, C attempts
//! the seal, A attempts the change, D detects loss, X expires the request.
//! N is the no-loss control. No time source or callback outside the model.
use super::*;

fn orders124(sealed: bool) -> BTreeSet<String> {
    let tail = if sealed { "RA" } else { "RCA" };
    let mut out = BTreeSet::new();
    for x in 0..=tail.len() {
        let mut path = tail.to_string();
        path.insert(x, 'X');
        out.insert(format!("S{path}"));
        for d in 0..=path.len() {
            let mut delayed = path.clone();
            delayed.insert(d, 'D');
            out.insert(format!("S{delayed}"));
        }
    }
    assert_eq!(out.len(), if sealed { 15 } else { 24 });
    out.insert(format!("N{tail}X"));
    out
}

#[test]
fn silent_loss_has_no_early_expiry_signal() {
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
    for k in 0..2 {
        let receipt = pair[k].expected.clone();
        assert!(pair[k].receive(&receipt));
        base.push(control("retire_request", ids[k].request));
        let r = run_trace(&crate::trace("4141", &base));
        assert!(pair[k].retire(ids[k], &base, &r, base.len() - 1));
    }
    let receipts = ready(&pair, &run_trace(&crate::trace("4141", &base)));
    assert!(receipts);
    for sealed in [false, true] {
        for worker in [0, 1] {
            for yielded in [false, true] {
                let mut observations = BTreeMap::new();
                for path in orders124(sealed) {
                    let (mut store, last) = prepare120(ids, yielded);
                    let mut request = Request {
                        budget: Budget {
                            baseline: store.revision,
                            used: 0,
                            finished: false,
                            expired: false,
                        },
                        gate: ready_barrier(),
                    };
                    for _ in 1..MAX {
                        assert!(!request.budget.tick(&mut store, |_| {}, false));
                    }
                    assert!(store.install(store.prepare(Update::Publish(last))));
                    let version = store.revision;
                    let mut state = FinalSlot {
                        request,
                        active: None,
                        sampled: false,
                    };
                    let owner = state.reserve(worker).unwrap();
                    let mut image = state.sample(owner, &store);
                    assert!(image.is_some());
                    if sealed {
                        assert!(state.finish(owner, &mut store, image.take()));
                    }
                    let mut log = base.clone();
                    let mut installed = false;
                    let mut applied = false;
                    let mut observable = String::new();
                    for e in path.chars() {
                        match e {
                            'S' | 'N' => continue, // identical local information
                            'R' => assert!(state.reserve(1 - worker).is_none()),
                            'D' => assert!(state.revoke(owner)),
                            'X' => state.request.expire(),
                            'C' => installed = state.finish(owner, &mut store, image.take()),
                            'A' => {
                                applied = state.apply(owner, receipts);
                                if applied {
                                    mutate(&mut log);
                                }
                            }
                            _ => unreachable!(),
                        }
                        observable.push(e);
                        let seen = (
                            state.active.is_some(),
                            state.request.budget.expired,
                            state.request.budget.finished,
                            state.request.gate.dispatched,
                            state.request.budget.used,
                            store.revision,
                        );
                        if let Some(old) = observations.insert(observable.clone(), seen) {
                            assert_eq!(old, seen);
                        }
                        assert_eq!(state.request.budget.used, MAX);
                    }
                    let pos = |e| path.find(e).unwrap_or(usize::MAX);
                    let limit = pos('X').min(pos('D'));
                    assert_eq!(installed, !sealed && pos('C') < limit);
                    assert_eq!(applied, pos('A') < limit);
                    assert_eq!(store.revision, version + u64::from(sealed || installed));
                    assert_eq!(store.state.intake.frozen.is_some(), sealed || installed);
                    assert_eq!(
                        log.iter()
                            .filter(|l| **l == write(40, 0, "4445", false))
                            .count(),
                        usize::from(applied)
                    );
                    assert!(!state.apply(owner, receipts));
                    assert!(state.request.reserve(&store).is_none());
                    let mode = if path.starts_with('N') {
                        "normal"
                    } else if path.contains('D') {
                        "delayed"
                    } else {
                        "missing"
                    };
                    println!(
                        "DLY124,{sealed},{worker},{yielded},{mode},{path},{installed},{applied},{},{}",
                        pos('A') > pos('X'),
                        pos('A') > pos('D')
                    );
                }
            }
        }
    }
}

#[path = "deadline125.rs"]
mod deadline125;
