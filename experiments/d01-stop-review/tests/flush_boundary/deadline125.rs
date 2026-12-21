//! All times are synthetic. X reaches the exclusive deadline, Y delivers
//! a notification. Only Y modifies the notification flag.
use super::*;
const DEADLINE: u8 = 10;

#[test]
fn check_time_at_both_transitions() {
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
    let mut original = BTreeSet::new();
    let mut unresolved = BTreeSet::new();
    let mut rows = 0;
    for line in include_str!("../../fixtures/delay124.csv").lines().skip(1) {
        let f: Vec<_> = line.split(',').collect();
        let sealed = f[0] == "true";
        let worker = f[1].parse().unwrap();
        let yielded = f[2] == "true";
        let id = f[..5].join(",");
        assert!(original.insert(id.clone()));
        let path = f[4];
        let expiry = path.find('X').unwrap();
        let early = path.starts_with('S') && f[6] == "true";
        if early {
            unresolved.insert(id.clone());
        }
        for (delivery, at) in [
            ("prompt", Some(expiry + 1)),
            ("late", Some(path.len())),
            ("missing", None),
        ] {
            let mut seq = path.to_string();
            if let Some(index) = at {
                seq.insert(index, 'Y');
            }
            let pos = |c| seq.find(c).unwrap_or(usize::MAX);
            for tick in [DEADLINE, DEADLINE + 1] {
                for (rule, guard_c, guard_a) in [
                    ("signal", false, false),
                    ("seal_only", true, false),
                    ("apply_only", false, true),
                    ("both", true, true),
                ] {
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
                    let (mut install, mut apply) = (false, false);
                    for e in seq.chars() {
                        match e {
                            'S' | 'N' => {}
                            'R' => assert!(state.reserve(1 - worker).is_none()),
                            'D' => assert!(state.revoke(owner)),
                            'X' => now = tick,
                            'Y' => state.request.expire(),
                            'C' => {
                                install = (!guard_c || now < DEADLINE)
                                    && state.finish(owner, &mut store, image.take())
                            }
                            'A' => {
                                apply = (!guard_a || now < DEADLINE) && state.apply(owner, receipts)
                            }
                            _ => unreachable!(),
                        }
                    }
                    let cutoff = pos('D').min(pos('Y'));
                    let c = pos('C');
                    let a = pos('A');
                    let x = pos('X');
                    assert_eq!(install, !sealed && c < cutoff && (!guard_c || c < x));
                    assert_eq!(
                        apply,
                        (sealed || install) && a < cutoff && (!guard_a || a < x)
                    );
                    assert_eq!(state.request.budget.used, MAX);
                    assert_eq!(store.state.intake.frozen.is_some(), sealed || install);
                    assert_eq!(state.request.gate.dispatched, apply);
                    if rule == "both" || delivery == "prompt" {
                        assert_eq!((install, apply), (f[5] == "true", f[6] == "true"));
                    }
                    if early {
                        assert!(apply && a < x && a < pos('D'));
                    }
                    if rule == "both" && apply {
                        let mut log = base.clone();
                        mutate(&mut log);
                        assert_eq!(
                            log.iter()
                                .filter(|l| **l == write(40, 0, "4445", false))
                                .count(),
                            1
                        );
                        assert!(!state.apply(owner, receipts));
                    }
                    rows += 1;
                    println!(
                        "CLK125,{id},{delivery},{tick},{rule},{},{},{install},{apply},{early}",
                        !sealed && c > x,
                        a > x
                    );
                }
            }
        }
    }
    assert_eq!((original.len(), unresolved.len(), rows), (164, 24, 3936));
    println!(
        "SUM125 records={rows} original={} unresolved={}",
        original.len(),
        unresolved.len()
    );
}

#[path = "boundary126.rs"]
mod boundary126;
