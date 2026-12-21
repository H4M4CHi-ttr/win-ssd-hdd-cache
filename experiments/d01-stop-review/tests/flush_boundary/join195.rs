//! Origin is the deadline=8 cut in 194, not a new attempt.
//! Terminal charge is private and releasable after verified child processing.
//! It is not the FIFO token, duplicate suppression cell or parent completion.
//! Clock cut is exclusive even before timer notification. Serialized events.
use super::*;

fn deliver(s: &mut Recovery193, now: u64, deadline: u64, report: Report193, processed: bool) {
    if now < deadline {
        for phase in 1..=3 {
            s.step(phase, Some(report));
        }
    } else if processed && report.terminal && report.issue == 101 && report.key == s.expected {
        s.charge.settle(Some(report.key));
    }
}

#[test]
fn expired_receipt_only_returns_private_charge() {
    let saved = include_str!("../../fixtures/join194.csv");
    let mut seen = std::collections::BTreeSet::new();
    for line in saved.lines().skip(1) {
        let c: Vec<_> = line.split(',').collect();
        if c[4] != "deadline" || c[8] != "deadline" || c[3] != "8" {
            continue;
        }
        assert_eq!(&c[5..], &["3", "8", "2", "deadline", "0"]);
        assert!(seen.insert((c[0], c[1], c[2])));
        let result = match c[0] {
            "Data(66)" => Outcome167::Data(66),
            "Failed" => Outcome167::Failed,
            _ => unreachable!(),
        };
        let msg = Completion {
            parent: 92,
            generation: 8,
            result,
        };
        for (timing, now, timer_first) in [
            ("tie_receipt_first", 8, false),
            ("tie_timer_first", 8, true),
            ("late", 9, true),
        ] {
            for mode in [
                "match",
                "old_generation",
                "wrong_id",
                "wrong_issue",
                "conflict",
                "incomplete",
                "unprocessed",
                "reused",
            ] {
                let mut q = Queue {
                    pool: Pool::default(),
                    owner: Some((92, 3)),
                    wait: VecDeque::from([93]),
                    order: vec![],
                };
                assert!(q.pool.admit(92, 2) && q.pool.admit(93, 2));
                // Hidden original effect only. Recovery never dispatches.
                if c[1] == "late_effect" {
                    assert!(q.pool.terminal(msg));
                }
                let mut s = Recovery193 {
                    q,
                    charge: Charge {
                        outstanding: Some(msg),
                        returns: 0,
                    },
                    expected: msg,
                    applied: None,
                    applications: 0,
                    advances: 0,
                };
                let mut r = Report193 {
                    key: msg,
                    issue: 101,
                    terminal: true,
                };
                match mode {
                    "old_generation" => r.key.generation -= 1,
                    "wrong_id" => r.key.parent = 93,
                    "wrong_issue" => r.issue += 1,
                    "conflict" => {
                        r.key.result = if result == Outcome167::Failed {
                            Outcome167::Data(66)
                        } else {
                            Outcome167::Failed
                        }
                    }
                    "incomplete" => r.terminal = false,
                    _ => {}
                }
                let mut expired = false;
                let mut sibling = Charge {
                    outstanding: Some(Completion { parent: 93, ..msg }),
                    returns: 0,
                };
                if timer_first {
                    expired = true;
                }
                if c[1] == "pending" {
                    assert!(s.q.pool.terminal(msg));
                }
                let original_effect = s.q.pool.cells[&92].0.clone();
                let deadline = 8;
                deliver(&mut s, now, deadline, r, mode != "unprocessed");
                if !timer_first {
                    assert!(!expired);
                    expired = true;
                }
                let correct = matches!(mode, "match" | "reused");
                assert_eq!(s.charge.returns, usize::from(correct));
                if mode == "reused" {
                    // Only after the old charge was returned. Same ID, fresh incarnation.
                    assert!(s.charge.outstanding.is_none());
                    s.charge.outstanding = Some(Completion {
                        generation: 9,
                        ..msg
                    });
                }
                for tick in [now, now + 1] {
                    deliver(&mut s, tick, deadline, r, mode != "unprocessed");
                    std::mem::swap(&mut s.charge, &mut sibling);
                    deliver(&mut s, tick, deadline, r, mode != "unprocessed");
                    std::mem::swap(&mut s.charge, &mut sibling);
                }
                assert_eq!(s.charge.returns, usize::from(correct));
                assert_eq!(
                    s.charge.outstanding,
                    match mode {
                        "match" => None,
                        "reused" => Some(Completion {
                            generation: 9,
                            ..msg
                        }),
                        _ => Some(msg),
                    }
                );
                assert_eq!(sibling.returns, 0);
                assert_eq!(sibling.outstanding, Some(Completion { parent: 93, ..msg }));
                assert!(expired && s.applied.is_none());
                assert_eq!((s.applications, s.advances), (0, 0));
                assert_eq!(s.q.owner, Some((92, 3)));
                assert_eq!(s.q.wait, VecDeque::from([93]));
                assert_eq!(s.q.pool.cells[&92].0, original_effect);
                assert!(s.q.order.is_empty() && s.q.pool.cells[&93].0.is_empty());
                println!(
                    "JON195,{},{},{},{timing},{mode},{},{},{}",
                    c[0], c[1], c[2], s.charge.returns, s.applications, s.advances
                );
            }
        }
    }
    assert_eq!(seen.len(), 280);
}

#[path = "probe218.rs"]
mod probe218;
#[path = "probe219.rs"]
mod probe219;
