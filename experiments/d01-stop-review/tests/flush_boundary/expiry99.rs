//! Serialized synthetic admission cut. The old observation is immutable;
//! its authority to admit a new session can be revoked independently.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Permit {
    subject: Subject,
    generation: u64,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum At {
    Never,
    BeforeDecision,
    AfterDecision,
    AfterSync,
    AfterEligibility,
    AfterSnapshot,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Policy {
    Current,
    Cached,
    SnapshotOnly,
    SubjectOnly,
}

fn play(at: At, renew: bool, policy: Policy) -> (Trial38, bool, bool, bool) {
    let row = include_str!("../../fixtures/adjacent94.csv")
        .lines()
        .nth(1)
        .unwrap();
    let f: Vec<_> = row.split(',').collect();
    let o = std::array::from_fn(|j| {
        b"HTN12"
            .iter()
            .position(|&x| x == f[12].as_bytes()[j])
            .unwrap()
    });
    let m = f[7].parse().unwrap();
    let known = f[8].parse().unwrap();
    let pair = [
        trace(snapshot(o, 0, m, FLUSH), 1, [1, 2, 3]),
        trace(position(o, 0, m, F1_END), 2, [4, 5, 6]),
    ];
    let subject = pair[0].links[0].unwrap().subject;
    let issued = Permit {
        subject,
        generation: 1,
    };
    let mut live = Some(issued);
    let mut fired = 0;
    let mut inject = |where_at, slot: &mut Option<Permit>| {
        if at == where_at {
            fired += 1;
            *slot = None;
            if renew {
                *slot = Some(Permit {
                    subject,
                    generation: 2,
                });
            }
        }
    };
    inject(At::BeforeDecision, &mut live);
    let historical = history(0, m, known, pair, live.map(|p| p.subject));
    let initial = historical == Historical::Passed && live == Some(issued);
    inject(At::AfterDecision, &mut live);
    let mut snapshot_ok = false;
    let mut current = false;
    let result = through_check(
        true,
        true,
        false,
        Some(EXPECTED),
        Sync::Verified,
        Some(EXPECTED),
        |log| {
            inject(At::AfterSync, &mut live);
            let verdict = if initial {
                Verdict::Established
            } else {
                Verdict::Incomplete
            };
            let gate = allow_cold(&verdict, drained(&log), true, false);
            commit_window::checked99(log, || {
                inject(At::AfterEligibility, &mut live);
                snapshot_ok = gate && live == Some(issued);
                inject(At::AfterSnapshot, &mut live);
                current = gate && live == Some(issued);
                match policy {
                    Policy::Current => current,
                    Policy::Cached => gate,
                    Policy::SnapshotOnly => snapshot_ok,
                    Policy::SubjectOnly => gate && live.map(|p| p.subject) == Some(subject),
                }
            })
        },
    );
    assert_eq!(fired, usize::from(at != At::Never));
    assert_eq!(result.sync, Sync::Verified);
    assert_eq!(
        result
            .log
            .iter()
            .filter(|e| **e == control("flush_submit", 9))
            .count(),
        1
    );
    let resumed = result.log.iter().filter(|e| **e == resume()).count();
    assert_eq!(resumed, usize::from(result.result.is_ok()));
    if resumed == 0 {
        assert_eq!(result.result, Err(Stop::Blocked));
        assert!(drained(&result.log));
    } else {
        assert_eq!(result.result, Ok(2));
        assert_eq!(result.log.last(), Some(&cache_visible(false)));
    }
    assert_eq!(history(0, m, known, pair, None), Historical::Held);
    (result, initial, snapshot_ok, current)
}

#[test]
fn expiry_between_decision_and_activation() {
    use At::*;
    for at in [
        Never,
        BeforeDecision,
        AfterDecision,
        AfterSync,
        AfterEligibility,
        AfterSnapshot,
    ] {
        for renew in [false, true] {
            if renew && matches!(at, Never | BeforeDecision) {
                continue;
            }
            let (safe, initial, precheck, current) = play(at, renew, Policy::Current);
            assert_eq!(initial, at != BeforeDecision);
            assert_eq!(precheck, matches!(at, Never | AfterSnapshot));
            assert_eq!(current, at == Never);
            assert_eq!(safe.result.is_ok(), at == Never);
            let fault = |p| play(at, renew, p).0.result.is_ok();
            let cached = fault(Policy::Cached);
            let snapshot = fault(Policy::SnapshotOnly);
            let subject = fault(Policy::SubjectOnly);
            assert_eq!(cached, initial);
            assert_eq!(snapshot, precheck);
            assert_eq!(subject, renew || at == Never);
            println!(
                "EXP99,{at:?},{renew},{initial},{precheck},{current},{},{cached},{snapshot},{subject}",
                safe.result.is_ok()
            );
        }
    }
}

#[path = "read100.rs"]
mod read100;
