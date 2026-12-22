//! Two concurrently consumed registrations share one intake. An epoch
//! belongs to a ticket, not the whole intake. No real worker is stopped.
use super::*;

struct Shared {
    intake: Intake,
    work: Vec<Assignment>,
}
impl Shared {
    fn begin(&mut self, owner: Assignment) -> bool {
        if self.intake.frozen.is_some() {
            return false;
        }
        let Some(pos) = self.intake.pending.iter().position(|&t| t == owner.id) else {
            return false;
        };
        self.work.push(owner);
        self.intake.pending.swap_remove(pos);
        true
    }
    fn replace(&mut self, old: Assignment) -> Option<Assignment> {
        let current = self.work.iter_mut().find(|a| **a == old)?;
        current.epoch = current.epoch.checked_add(1)?;
        Some(*current)
    }
    fn finish(&mut self, a: Assignment) -> bool {
        if self.intake.frozen.is_some() {
            return false;
        }
        let Some(pos) = self.work.iter().position(|&w| w == a) else {
            return false;
        };
        self.intake.members.push(a.id);
        self.work.swap_remove(pos);
        true
    }
    fn poll(&mut self) {
        if self.work.is_empty() {
            self.intake.poll();
        }
    }
    fn verify(&self, expected: [Assignment; 2], done: [bool; 2]) {
        assert!(self.intake.pending.is_empty());
        for (a, registered) in expected.into_iter().zip(done) {
            assert_eq!(
                self.work.iter().filter(|w| w.id == a.id).count(),
                usize::from(!registered)
            );
            assert_eq!(self.work.contains(&a), !registered);
            assert_eq!(
                self.intake.members.iter().filter(|&&t| t == a.id).count(),
                usize::from(registered)
            );
        }
        assert_eq!(self.intake.frozen.is_some(), done == [true, true]);
        if let Some(list) = &self.intake.frozen {
            assert!(list.len() == 2 && expected.iter().all(|a| list.contains(&a.id)));
        }
    }
}

#[test]
fn only_the_transferred_reservation_changes_owner() {
    let ids = [21, 23].map(|request| Ticket { request, ..LIVE });
    let (base, _, _, _) = play(At::Never, false, Policy::Current);
    let mut log = base.log;
    for t in ids {
        log.push(read(t.request, 0, 2));
    }
    for t in ids {
        fallback(&mut log, t.request, t.request + 1);
    }
    let done = run_trace(&crate::trace("4141", &log));
    assert_eq!(done.evidence().terminal, Terminal::Drained);
    let mut all = Vec::new();
    permutations(&mut Vec::new(), &mut all);
    let mut totals = [[0usize; 4]; 4];
    for order in all {
        let at = |x| order.iter().position(|&v| v == x).unwrap();
        if at(2) > at(3) {
            continue;
        }
        let sequence: String = order.iter().map(|&i| ['O', 'N', 'B', 'D'][i]).collect();
        for side in 0..2 {
            for reverse in [false, true] {
                let old = Assignment {
                    id: ids[side],
                    epoch: 7,
                };
                let b = Assignment {
                    id: ids[1 - side],
                    epoch: 7,
                };
                for (mode, name) in ["both", "missing_new", "missing_other", "stale_new"]
                    .into_iter()
                    .enumerate()
                {
                    let mut state = Shared {
                        intake: setup(old, b.id).intake,
                        work: vec![],
                    };
                    for a in if reverse { [b, old] } else { [old, b] } {
                        assert!(state.begin(a));
                    }
                    state.poll();
                    state.verify([old, b], [false, false]);
                    assert!(state.replace(Assignment { epoch: 6, ..old }).is_none());
                    let new = state.replace(old).unwrap();
                    assert!(new.id == old.id && new.epoch == 8);
                    assert!(state.replace(old).is_none());
                    assert!(!state.begin(new));
                    state.poll();
                    state.verify([new, b], [false, false]);
                    // Fault control: treating the epoch as global loses the
                    // unchanged holder's authority before it can publish.
                    let mut global = Shared {
                        intake: setup(old, b.id).intake,
                        work: vec![],
                    };
                    assert!(global.begin(old) && global.begin(b));
                    for a in &mut global.work {
                        a.epoch += 1;
                    }
                    assert!(!global.finish(b));
                    assert!(global.finish(new));
                    global.poll();
                    assert!(global.intake.frozen.is_none() && global.work.len() == 1);

                    let mut gate = ready_barrier();
                    let mut members = 0;
                    for (step, &e) in order.iter().enumerate() {
                        let accepted = match e {
                            0 => state.finish(old),
                            1 if mode == 1 => false,
                            1 if mode == 3 => state.finish(Assignment { epoch: 6, ..new }),
                            1 => state.finish(new),
                            2 if mode != 2 => state.finish(b),
                            2 => false,
                            3 if mode == 2 => state.finish(Assignment {
                                epoch: new.epoch,
                                ..b
                            }),
                            3 => state.finish(b),
                            _ => unreachable!(),
                        };
                        assert_eq!(
                            accepted,
                            (e == 1 && (mode == 0 || mode == 2)) || (e == 2 && mode != 2)
                        );
                        members += usize::from(accepted);
                        state.poll();
                        let expected = [
                            step >= at(1) && matches!(mode, 0 | 2),
                            step >= at(2) && mode != 2,
                        ];
                        state.verify([new, b], expected);
                        assert!(!gate.release(LIVE, false));
                    }
                    assert!(!state.finish(old));
                    let mut changes = 0;
                    let mut replay = log.clone();
                    if state.intake.frozen.is_some() {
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
                            replay.push(control("retire_request", ids[j].request));
                            let r = run_trace(&crate::trace("4141", &replay));
                            assert!(pair[j].retire(ids[j], &replay, &r, replay.len() - 1));
                            let go = gate.release(LIVE, ready(&pair, &r));
                            assert_eq!(go, j == 1);
                            if go {
                                mutate(&mut replay);
                                changes += 1;
                            }
                        }
                        assert!(!gate.release(LIVE, true));
                    } else {
                        assert!(
                            !gate.release(LIVE, state.intake.frozen.is_some() && drained(&replay))
                        );
                    }
                    assert_eq!(changes, usize::from(mode == 0));
                    assert_eq!(members, 1 + changes);
                    let left = state.work.first().map_or(0, |a| a.id.request);
                    assert_eq!(
                        left,
                        match mode {
                            0 => 0,
                            2 => b.id.request,
                            _ => old.id.request,
                        }
                    );
                    for (v, x) in
                        totals[mode]
                            .iter_mut()
                            .zip([1, members, changes, state.work.len()])
                    {
                        *v += x;
                    }
                    println!(
                        "PAR115,{name},{side},{reverse},{sequence},{members},{left},{changes}"
                    );
                }
            }
        }
    }
    assert_eq!(
        totals,
        [
            [48, 96, 48, 0],
            [48, 48, 0, 48],
            [48, 48, 0, 48],
            [48, 48, 0, 48]
        ]
    );
    println!("SUM115 {totals:?}");
}

#[path = "writeback116.rs"]
mod writeback116;
