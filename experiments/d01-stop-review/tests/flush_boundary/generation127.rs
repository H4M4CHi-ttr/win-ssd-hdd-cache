//! The shared registrar generation is a synthetic input, not detection
//! inferred from time, silence, or the hidden S event.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Authority {
    grant: Grant,
    generation: u64,
}
fn advance(current: &mut Authority) {
    current.generation = current.generation.checked_add(1).unwrap();
}

#[test]
fn generation_at_first_effect() {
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
    let receipts = ready(&pair, &run_trace(&crate::trace("4141", &base)));
    assert!(receipts);
    let mut unique = BTreeSet::new();
    let mut visible = BTreeMap::new();
    let mut totals = [[0usize; 3]; 5];
    for line in include_str!("../../fixtures/boundary126.csv")
        .lines()
        .skip(1)
    {
        let f: Vec<_> = line.split(',').collect();
        // One copy of each original positive path. X is strictly after M.
        if f[3] != "control" || f[5] != "10" || f[6] != "current" || f[9] != "true" {
            continue;
        }
        let sealed = f[0] == "true";
        let worker = f[1].parse().unwrap();
        let yielded = f[2] == "true";
        let raw = f[4];
        let stopped = raw.starts_with('S');
        assert!(unique.insert((sealed, worker, yielded, raw)));
        let mut paths = vec![(if stopped { 3 } else { 4 }, raw.to_string())];
        if stopped {
            paths.extend([
                (0, raw.replace("aA", "aGA")),
                (1, raw.replace("AM", "AGM")),
                (2, raw.replace('M', "MG")),
            ]);
        }
        for (idx, path) in paths {
            let at = |x| path.find(x).unwrap_or(usize::MAX);
            assert!(at('M') < at('X') && at('M') < at('D'));
            for (j, mode) in ["deadline", "at_A", "at_A_and_M"].into_iter().enumerate() {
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
                let mut state = FinalSlot {
                    request,
                    active: None,
                    sampled: false,
                };
                let token = state.reserve(worker).unwrap();
                let issued = Authority {
                    grant: token,
                    generation: 7,
                };
                let mut current = issued;
                let mut image = state.sample(token, &store);
                if sealed {
                    assert!(state.finish(token, &mut store, image.take()));
                }
                let mut now = DEADLINE - 1;
                let (mut allowed, mut changed) = (false, false);
                let mut log = base.clone();
                for e in path.chars() {
                    match e {
                        'N' | 'S' => {} // no local signal
                        'R' => assert!(state.reserve(1 - worker).is_none()),
                        'c' | 'a' => assert!(now < DEADLINE),
                        'X' => now = DEADLINE,
                        'D' => assert!(state.revoke(token)),
                        'C' => {
                            assert!(now < DEADLINE && state.finish(token, &mut store, image.take()))
                        }
                        'G' => advance(&mut current),
                        'A' => {
                            allowed = now < DEADLINE
                                && (j == 0 || issued == current)
                                && state.apply(token, receipts)
                        }
                        'M' => {
                            let observed = (
                                sealed,
                                worker,
                                yielded,
                                j,
                                now,
                                current.generation,
                                state.active == Some(token),
                                state.request.budget.used,
                                state.request.budget.finished,
                                store.revision,
                                allowed,
                            );
                            changed = allowed && now < DEADLINE && (j != 2 || issued == current);
                            if let Some(last) = visible.insert(observed, changed) {
                                assert_eq!(last, changed);
                            }
                            if changed {
                                mutate(&mut log);
                            }
                        }
                        _ => unreachable!(),
                    }
                }
                assert_eq!(allowed, j == 0 || at('A') < at('G'));
                assert_eq!(changed, allowed && (j != 2 || at('M') < at('G')));
                assert_eq!(state.request.budget.used, MAX);
                assert_eq!(
                    log.iter()
                        .filter(|e| **e == write(40, 0, "4445", false))
                        .count(),
                    usize::from(changed)
                );
                assert!(state.reserve(worker).is_none());
                if allowed {
                    assert!(!state.apply(token, receipts));
                }
                totals[idx][j] += usize::from(changed);
                println!(
                    "GEN127,{sealed},{worker},{yielded},{idx},{path},{mode},{allowed},{changed}"
                );
            }
        }
    }
    assert_eq!(unique.len(), 32);
    assert_eq!(
        totals,
        [
            [24, 0, 0],
            [24, 24, 0],
            [24, 24, 24],
            [24, 24, 24],
            [8, 8, 8]
        ]
    );
    println!("SUM127 {totals:?}");
}

#[path = "handover128.rs"]
mod handover128;
