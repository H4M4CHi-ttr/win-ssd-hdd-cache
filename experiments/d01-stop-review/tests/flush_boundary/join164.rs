//! Finite attempt and scheduling budgets are illustrative, not product limits.
//! A read permit is scoped to a serialized origin-only read [1,2).
use super::*;
use std::collections::BTreeSet;
struct Proof {
    binding: Option<Origin>,
    // Complete list of conflicting access candidates, including in-flight writes.
    writes: Option<Vec<std::ops::Range<usize>>>,
    stable_until_return: bool,
    ordered: bool,
}
impl Proof {
    fn allows(&self) -> bool {
        self.binding == Some(EXPECTED)
            && self.stable_until_return
            && self.ordered
            && self.writes.as_ref().is_some_and(|ranges| {
                ranges
                    .iter()
                    .all(|r| r.start < r.end && r.end <= 2 && r.end <= 1)
            })
    }
}
#[test]
fn finite_resync_progress_and_origin_read() {
    for budget in [1usize, 3] {
        for workload in [
            "continuous",
            "quiet_after_two",
            "last_slot",
            "never_terminal",
        ] {
            let mut sends = vec![8u64]; // one old WRITE inherited from 162
            let mut admitted = 8u64;
            let mut terminal = if workload == "never_terminal" { 7 } else { 8 };
            let mut active = false;
            let mut attempts = 0;
            let mut checks = 0;
            let mut stale = Vec::new();
            // Include a scheduling deadline so waiting for drain cannot spin forever.
            let deadline = budget + 2;
            for tick in 0..deadline + 2 {
                if active || attempts >= budget || tick >= deadline {
                    continue;
                }
                checks += 1;
                if terminal != admitted {
                    continue;
                }
                attempts += 1;
                let start = admitted;
                let busy = match workload {
                    "continuous" => true,
                    "quiet_after_two" => tick < 2,
                    "last_slot" => attempts < budget,
                    _ => unreachable!(),
                };
                if busy {
                    admitted += 1;
                    sends.push(admitted);
                    terminal = admitted;
                }
                let fresh = receipt(start);
                active = terminal == admitted && fresh.valid_at_commit(admitted);
                if !active {
                    stale.push(fresh);
                }
            }
            assert!(stale.iter().all(|r| !r.valid_at_commit(admitted)));
            assert_eq!(
                sends.iter().copied().collect::<BTreeSet<_>>().len(),
                sends.len()
            );
            assert_eq!(sends.iter().filter(|&&id| id == 8).count(), 1);
            assert_eq!(
                active,
                workload == "last_slot" || (workload == "quiet_after_two" && budget == 3)
            );
            assert_eq!(
                attempts,
                if workload == "never_terminal" {
                    0
                } else {
                    budget
                }
            );
            assert_eq!(
                checks,
                if workload == "never_terminal" {
                    deadline
                } else {
                    budget
                }
            );
            let mut reads = 0;
            let mut held = 0;
            if !active {
                // Separate hypothetical next read. Unknown drain also lacks a range proof.
                for case in [
                    "disjoint",
                    "overlap",
                    "unknown_scope",
                    "unknown_target",
                    "unstable",
                    "ordering_unknown",
                ] {
                    let mut p = Proof {
                        binding: Some(EXPECTED),
                        writes: Some(std::iter::once(0..1).collect::<Vec<_>>()),
                        stable_until_return: true,
                        ordered: true,
                    };
                    match case {
                        "overlap" => p.writes = Some(std::iter::once(0..2).collect::<Vec<_>>()),
                        "unknown_scope" => p.writes = None,
                        "unknown_target" => p.binding = None,
                        "unstable" => p.stable_until_return = false,
                        "ordering_unknown" => p.ordered = false,
                        _ => {}
                    }
                    if terminal != admitted {
                        p.writes = None;
                    }
                    let allow = p.allows();
                    assert_eq!(allow, case == "disjoint" && workload != "never_terminal");
                    if allow {
                        reads += 1;
                    } else {
                        held += 1;
                    }
                }
            }
            println!("JON164,{budget},{workload},{checks},{attempts},{active},{reads},{held}");
        }
    }
}

#[path = "join165.rs"]
mod join165;

#[path = "join166.rs"]
mod join166;
