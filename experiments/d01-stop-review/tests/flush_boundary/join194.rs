//! No notifications. Fixed shared polling times on the 193 logical axis.
//! A poll follows arrival at the same tick, deadline exclusive. Reconciliation
//! takes one serialized model step. No poll depends on a future arrival.
use super::*;
#[test]
fn bounded_rechecks_of_missed_receipts() {
    let saved = include_str!("../../fixtures/join193.csv");
    let mut seen = std::collections::BTreeSet::new();
    for row in saved.lines().skip(1) {
        let c: Vec<_> = row.split(',').collect();
        if c[2] != "matching" || c[5] != "0" {
            continue;
        }
        assert_eq!(&c[6..], &["1", "1", "1"]);
        let mask = u8::from_str_radix(c[3], 2).unwrap();
        let arrival = c[4].parse::<usize>().unwrap();
        assert!(seen.insert((c[0], c[1], mask, arrival)));
        assert_eq!(mask.count_ones(), 4);
        let last_sample = (1..8).find(|i| (mask >> i) & 1 != mask & 1).unwrap();
        assert!(arrival > last_sample && arrival <= 8);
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
        for (name, times, budget, deadline) in [
            ("early", &[4, 6, 8][..], 1, 9),
            ("two", &[4, 6, 8], 2, 9),
            ("three", &[4, 6, 8], 3, 9),
            ("reserved", &[4, 8], 2, 9),
            ("last", &[8], 1, 9),
            ("deadline", &[4, 6, 8], 3, 8),
            ("missing", &[4, 6, 8], 3, 9),
            ("untrusted", &[4, 6, 8], 3, 9),
        ] {
            let mut q = Queue {
                pool: Pool::default(),
                owner: Some((92, 3)),
                wait: VecDeque::from([93]),
                order: vec![],
            };
            assert!(q.pool.admit(92, 2) && q.pool.admit(93, 2));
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
            let mut visible = None;
            let mut used = 0;
            let mut status = "waiting";
            let mut completed = None;
            for tick in 0..=10 {
                if tick == arrival {
                    // Original effect only. A failed read of evidence does not undo delivery.
                    if c[1] == "pending" {
                        assert!(s.q.pool.terminal(msg));
                    }
                    if name != "missing" {
                        visible = Some(Report193 {
                            key: msg,
                            issue: 101,
                            terminal: name != "untrusted",
                        });
                    }
                }
                if status != "waiting" {
                    continue;
                }
                if tick >= deadline {
                    status = "deadline";
                    continue;
                }
                if !times.contains(&tick) {
                    continue;
                }
                assert!(used < budget);
                used += 1;
                for phase in 1..=3 {
                    s.step(phase, visible);
                }
                if s.advances == 1 {
                    status = "done";
                    completed = Some(tick);
                } else if used == budget {
                    status = "budget";
                }
            }
            let ok = match name {
                "early" => arrival <= 4,
                "two" | "deadline" => arrival <= 6,
                "missing" | "untrusted" => false,
                _ => true,
            };
            let n = usize::from(ok);
            assert_eq!((s.applications, s.charge.returns, s.advances), (n, n, n));
            assert_eq!(s.charge.outstanding.is_some(), !ok);
            assert_eq!(s.q.owner, Some(if ok { (93, 4) } else { (92, 3) }));
            assert_eq!(s.q.pool.cells[&92].0, vec![msg]);
            assert!(s.q.order.is_empty() && s.q.pool.cells[&93].0.is_empty());
            assert_eq!(
                status,
                if ok {
                    "done"
                } else if name == "deadline" {
                    "deadline"
                } else {
                    "budget"
                }
            );
            if let Some(t) = completed {
                assert!(arrival <= t && t < deadline);
            }
            assert!(used <= budget);
            println!(
                "JON194,{},{},{mask:08b},{arrival},{name},{budget},{deadline},{used},{status},{}",
                c[0],
                c[1],
                completed.unwrap_or(0)
            );
        }
    }
    assert_eq!(seen.len(), 1792);
}
