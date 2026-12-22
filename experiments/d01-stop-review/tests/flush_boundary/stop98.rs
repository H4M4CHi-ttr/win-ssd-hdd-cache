//! Test-only bridge. Trust applies only to this synthetic subject. It
//! never comes from distinct names, agreement, drain or a later sync.
use super::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Historical {
    Held,
    Gap,
    Passed,
}

fn history(
    run: usize,
    m: usize,
    known: usize,
    pair: [Trace; 2],
    fixture: Option<Subject>,
) -> Historical {
    if inspect(run, m, known, pair) != Status::Unverified {
        return Historical::Held;
    }
    let reports = pair.map(|t| {
        let end = t.links[2].unwrap();
        Record {
            origin: t.origin,
            receipt: Receipt {
                subject: end.subject,
                prior: end.before,
            },
        }
    });
    let confirmed = reports.iter().all(|r| Some(r.receipt.subject) == fixture);
    match compare(run, m, known, &reports, confirmed) {
        Result96::Pass => Historical::Passed,
        Result96::Gap => Historical::Gap,
        _ => Historical::Held,
    }
}

// Deliberately let the separate synchronization succeed. This is the
// last possible admission decision before the existing cold commit.
fn attempt(old: Historical, other: bool, sync: Sync) -> Trial38 {
    let gate = if old == Historical::Passed {
        Verdict::Established
    } else {
        Verdict::Incomplete
    };
    through_check(
        true,
        true,
        false,
        Some(EXPECTED),
        sync,
        Some(EXPECTED),
        |log| {
            if allow_cold(&gate, drained(&log), sync == Sync::Verified, other) {
                commit_window::uninterrupted(log)
            } else {
                Trial38 {
                    log,
                    sync,
                    result: Err(Stop::Blocked),
                }
            }
        },
    )
}

#[test]
fn lineage_and_cold_admission_are_separate() {
    let mut cases = [[0usize; 4]; 5];
    let mut seen = BTreeSet::new();
    for (index, line) in include_str!("../../fixtures/adjacent94.csv")
        .lines()
        .skip(1)
        .enumerate()
    {
        let f: Vec<_> = line.split(',').collect();
        assert!(seen.insert(f[..12].join(",")));
        let m = f[7].parse().unwrap();
        let known = f[8].parse().unwrap();
        for side in 0..2 {
            let run = index * 2 + side;
            let order = |col: usize| -> Order {
                std::array::from_fn(|i| {
                    b"HTN12"
                        .iter()
                        .position(|&e| e == f[col].as_bytes()[i])
                        .unwrap()
                })
            };
            let records = |o| {
                [
                    trace(snapshot(o, run, m, FLUSH), 1, [1, 2, 3]),
                    trace(position(o, run, m, F1_END), 2, [4, 5, 6]),
                ]
            };
            let pair = records(order(12 + side));
            let swapped = records(order(13 - side));
            let binding = pair[0].links[0].unwrap().subject;
            let stale = Subject {
                run: run ^ 1,
                ..binding
            };
            let real = if side == 0 {
                Historical::Passed
            } else {
                Historical::Gap
            };
            for (id, (traces, trust, expected)) in [
                (pair, None, Historical::Held),
                (swapped, None, Historical::Held),
                (pair, Some(stale), Historical::Held),
                ([pair[0], swapped[1]], Some(binding), Historical::Held),
                (pair, Some(binding), real),
            ]
            .into_iter()
            .enumerate()
            {
                let old = history(run, m, known, traces, trust);
                assert_eq!(old, expected);
                let v = match old {
                    Historical::Held => 0,
                    Historical::Gap => 1,
                    Historical::Passed => 2,
                };
                cases[id][v] += 1;
                let verdict = if old == Historical::Passed {
                    Verdict::Established
                } else {
                    Verdict::Incomplete
                };
                let eligible = allow_cold(&verdict, true, true, false);
                assert_eq!(eligible, id == 4 && side == 0);
                cases[id][3] += usize::from(eligible);
                if index == 0 {
                    let trial = attempt(old, false, Sync::Verified);
                    assert_eq!(trial.sync, Sync::Verified);
                    assert_eq!(
                        trial.result,
                        if eligible { Ok(2) } else { Err(Stop::Blocked) }
                    );
                    assert_eq!(trial.log.contains(&resume()), eligible);
                    assert_eq!(history(run, m, known, traces, trust), old);
                }
            }
        }
    }
    assert_eq!(seen.len(), 1580);
    for (id, a) in cases.iter().enumerate() {
        assert_eq!(a[..3].iter().sum::<usize>(), 3160);
        println!("STP98,{id},{},{},{},{}", a[0], a[1], a[2], a[3]);
    }
    for old in [Historical::Held, Historical::Gap, Historical::Passed] {
        for other in [false, true] {
            let trial = attempt(old, other, Sync::Verified);
            assert_eq!(trial.sync, Sync::Verified);
            let reentered = old == Historical::Passed && !other;
            assert_eq!(
                trial.result,
                if reentered { Ok(2) } else { Err(Stop::Blocked) }
            );
            assert_eq!(
                trial.log.iter().filter(|e| **e == resume()).count(),
                usize::from(reentered)
            );
            if reentered {
                assert_eq!(trial.log.last(), Some(&cache_visible(false)));
            } else {
                assert!(drained(&trial.log));
            }
        }
    }
    let failed = attempt(Historical::Passed, false, Sync::Failed);
    assert_eq!(failed.result, Err(Stop::SyncHeld));
    assert!(!failed.log.contains(&resume()));
    // Omitting the bridge would allow recovery without old evidence.
    let blind = recover(
        true,
        true,
        false,
        Some(EXPECTED),
        Sync::Verified,
        Some(EXPECTED),
    );
    assert_eq!(blind.result, Ok(2));
    assert!(blind.log.contains(&resume()));
}

#[path = "expiry99.rs"]
mod expiry99;
