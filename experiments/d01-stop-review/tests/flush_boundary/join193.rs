//! Old request 92 is already dispatched. A single old effect may arrive;
//! reconciliation has no dispatch operation. Each path samples, applies
//! the receipt locally, settles the charge, then advances FIFO. Serialized
//! steps. A final explicit rescan covers a receipt missed by both readers.
use super::*;
#[derive(Clone, Copy)]
struct Report193 {
    key: Completion,
    issue: u64,
    terminal: bool,
}
struct Recovery193 {
    q: Queue,
    charge: Charge,
    expected: Completion,
    applied: Option<Completion>,
    applications: usize,
    advances: usize,
}
impl Recovery193 {
    fn step(&mut self, phase: usize, sample: Option<Report193>) {
        let Some(r) = sample else { return };
        if !r.terminal || r.issue != 101 || r.key != self.expected {
            return;
        }
        match phase {
            1 if self.applied.is_none() => {
                self.applied = Some(r.key);
                self.applications += 1;
            }
            2 => self.charge.settle(self.applied),
            3 if self.charge.outstanding.is_none() && self.applied == Some(r.key) => {
                self.advances += usize::from(self.q.service(
                    (92, 3),
                    Evidence::Applied(r.key),
                    r.key.result,
                ));
            }
            _ => {}
        }
    }
}
#[test]
fn late_terminal_two_reconcilers() {
    let saved = include_str!("../../fixtures/join192.csv");
    for result in [Outcome167::Failed, Outcome167::Data(66)] {
        let msg = Completion {
            parent: 92,
            generation: 8,
            result,
        };
        for prior in ["pending", "late_effect"] {
            let already = prior == "late_effect";
            let rows: Vec<_> = saved
                .lines()
                .filter(|l| l.starts_with(prior) && l.contains(&format!(",{result:?},")))
                .collect();
            assert_eq!(rows.len(), 140);
            assert!(
                rows.iter()
                    .all(|l| l.ends_with(&format!(",held,0,{},0,0", usize::from(already))))
            );
            for mode in [
                "matching",
                "old_generation",
                "conflicting_result",
                "wrong_issue",
                "incomplete",
            ] {
                let mut report = Report193 {
                    key: msg,
                    issue: 101,
                    terminal: true,
                };
                match mode {
                    "old_generation" => report.key.generation = 7,
                    "conflicting_result" => {
                        report.key.result = if result == Outcome167::Failed {
                            Outcome167::Data(66)
                        } else {
                            Outcome167::Failed
                        }
                    }
                    "wrong_issue" => report.issue = 102,
                    "incomplete" => report.terminal = false,
                    _ => {}
                }
                for mask in 0u16..256 {
                    if mask.count_ones() != 4 {
                        continue;
                    }
                    for arrival in 0..=8 {
                        let mut q = Queue {
                            pool: Pool::default(),
                            owner: Some((92, 3)),
                            wait: VecDeque::from([93]),
                            order: vec![],
                        };
                        assert!(q.pool.admit(92, 2) && q.pool.admit(93, 2));
                        if already {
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
                        let mut views = [None; 2];
                        let mut steps = [0; 2];
                        for tick in 0..=8 {
                            if tick == arrival {
                                // Lower oracle: only the original invocation, not a recovery action.
                                if !already {
                                    assert!(s.q.pool.terminal(msg));
                                }
                                visible = Some(report);
                            }
                            if tick == 8 {
                                break;
                            }
                            let i = ((mask >> tick) & 1) as usize;
                            if steps[i] == 0 {
                                views[i] = visible;
                            } else {
                                s.step(steps[i], views[i]);
                            }
                            steps[i] += 1;
                            assert!(
                                s.advances <= s.charge.returns
                                    && s.charge.returns <= s.applications
                                    && s.applications <= 1
                            );
                            if tick < arrival || mode != "matching" {
                                assert_eq!(s.applications, 0);
                            }
                        }
                        let first = s.advances;
                        let missed = views.iter().all(Option::is_none);
                        assert_eq!(first, usize::from(!missed && mode == "matching"));
                        for _ in 0..2 {
                            for phase in 1..=3 {
                                s.step(phase, visible);
                            }
                        }
                        let ok = usize::from(mode == "matching");
                        assert_eq!((s.applications, s.charge.returns, s.advances), (ok, ok, ok));
                        assert_eq!(s.charge.outstanding.is_some(), ok == 0);
                        assert_eq!(s.q.owner, Some(if ok == 1 { (93, 4) } else { (92, 3) }));
                        assert_eq!(s.q.pool.cells[&92].0, vec![msg]);
                        assert!(s.q.pool.cells[&93].0.is_empty() && s.q.order.is_empty());
                        println!(
                            "JON193,{result:?},{prior},{mode},{mask:08b},{arrival},{first},{},{},{}",
                            s.applications, s.charge.returns, s.advances
                        );
                    }
                }
            }
        }
    }
}

#[path = "join194.rs"]
mod join194;

#[path = "join195.rs"]
mod join195;
