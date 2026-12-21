//! No expiry delivery: compare saved time checks with checks serialized
//! at seal, authorization, and first synthetic effect. S is not visible.
use super::*;

#[test]
fn deadline_between_check_and_effect() {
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
    let mut unresolved = BTreeSet::new();
    let mut lines = 0;
    for line in include_str!("../../fixtures/delay124.csv").lines().skip(1) {
        let f: Vec<_> = line.split(',').collect();
        let sealed = f[0] == "true";
        let worker = f[1].parse().unwrap();
        let yielded = f[2] == "true";
        let raw = f[4];
        let standard = raw.replace('C', "cC").replace('A', "aAM");
        let mut paths = vec![("control", standard.clone())];
        for (tag, old, new) in [
            ("seal", "XcC", "cXC"),
            ("authorize", "XaA", "aXA"),
            ("effect", "AMX", "AXM"),
        ] {
            if standard.contains(old) {
                paths.push((tag, standard.replace(old, new)));
            }
        }
        for (tag, path) in paths {
            let at = |c| path.find(c).unwrap_or(usize::MAX);
            for tick in [DEADLINE, DEADLINE + 1] {
                for rule in ["cached", "authorize_only", "current"] {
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
                    let owner = state.reserve(worker).unwrap();
                    let mut image = state.sample(owner, &store);
                    if sealed {
                        assert!(state.finish(owner, &mut store, image.take()));
                    }
                    let mut now = DEADLINE - 1;
                    let (mut c_ok, mut a_ok) = (false, false);
                    let (mut installed, mut allowed, mut changed) = (false, false, false);
                    let mut log = base.clone();
                    for e in path.chars() {
                        match e {
                            'S' | 'N' => {}
                            'R' => assert!(state.reserve(1 - worker).is_none()),
                            'D' => assert!(state.revoke(owner)),
                            'X' => now = tick,
                            'c' => c_ok = now < DEADLINE,
                            'a' => a_ok = now < DEADLINE,
                            'C' => {
                                installed = c_ok
                                    && (rule == "cached" || now < DEADLINE)
                                    && state.finish(owner, &mut store, image.take())
                            }
                            'A' => {
                                allowed = a_ok
                                    && (rule == "cached" || now < DEADLINE)
                                    && state.apply(owner, receipts)
                            }
                            'M' => {
                                changed = allowed && (rule != "current" || now < DEADLINE);
                                if changed {
                                    mutate(&mut log);
                                }
                            }
                            _ => unreachable!(),
                        }
                    }
                    let x = at('X');
                    let check = |early, late| at(if rule == "cached" { early } else { late }) < x;
                    assert_eq!(installed, !sealed && at('C') < at('D') && check('c', 'C'));
                    assert_eq!(
                        allowed,
                        (sealed || installed) && at('A') < at('D') && check('a', 'A')
                    );
                    assert_eq!(changed, allowed && (rule != "current" || at('M') < x));
                    assert_eq!(state.request.budget.used, MAX);
                    assert_eq!(store.state.intake.frozen.is_some(), sealed || installed);
                    assert_eq!(
                        log.iter()
                            .filter(|e| **e == write(40, 0, "4445", false))
                            .count(),
                        usize::from(changed)
                    );
                    if allowed {
                        assert!(!state.apply(owner, receipts));
                    }
                    if tag == "control" {
                        assert_eq!((installed, changed), (f[5] == "true", f[6] == "true"));
                        if raw.starts_with('S') && changed {
                            unresolved.insert(f[..5].join(","));
                        }
                    }
                    let bad_c = installed && at('C') > x;
                    let bad_a = allowed && at('A') > x;
                    let bad_m = changed && at('M') > x;
                    if rule == "current" {
                        assert!(!bad_c && !bad_a && !bad_m);
                    }
                    println!(
                        "CUT126,{sealed},{worker},{yielded},{tag},{path},{tick},{rule},{installed},{allowed},{changed},{bad_c},{bad_a},{bad_m}"
                    );
                    lines += 1;
                }
            }
        }
    }
    assert_eq!(unresolved.len(), 24);
    println!("SUM126 lines={lines} unresolved={}", unresolved.len());
}

#[path = "generation127.rs"]
mod generation127;
