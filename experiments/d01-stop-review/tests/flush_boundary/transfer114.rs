//! Host-only. A shared in-progress record survives loss of local work.
//! Move operations and owner changes are serialized, not crash persistence.
use super::*;

struct Transfer {
    reg: Registry,
    progress: Option<Assignment>,
}
impl Transfer {
    fn consume(&mut self, a: Assignment) -> bool {
        if self.progress.is_some() || check(&self.reg, a).is_none() {
            return false;
        }
        let list = &mut self.reg.intake.pending;
        let i = list.iter().position(|&id| id == a.id).unwrap();
        self.progress = Some(a);
        list.swap_remove(i);
        true
    }
    fn publish(&mut self, a: Assignment) -> bool {
        if self.reg.current != a || self.progress != Some(a) || self.reg.intake.frozen.is_some() {
            return false;
        }
        self.reg.intake.members.push(a.id);
        self.progress = None;
        true
    }
    // A successor can discover the reservation without the old local ticket.
    fn acquire(&mut self, expected: Assignment) -> Option<Assignment> {
        if self.reg.current != expected {
            return None;
        }
        if let Some(active) = self.progress {
            if active != expected {
                return None;
            }
            let next = Assignment {
                epoch: active.epoch.checked_add(1)?,
                ..active
            };
            self.reg.current = next;
            self.progress = Some(next);
        } else if !self.reg.handoff(expected) {
            return None;
        }
        Some(self.reg.current)
    }
    fn poll(&mut self) {
        if self.progress.is_none() {
            self.reg.intake.poll();
        }
    }
    fn invariant(&self, ids: [Ticket; 2]) {
        let s = &self.reg.intake;
        for id in ids {
            let owners = s.pending.iter().filter(|&&v| v == id).count()
                + usize::from(self.progress.is_some_and(|a| a.id == id))
                + s.members.iter().filter(|&&v| v == id).count();
            assert_eq!(owners, 1);
        }
        if let Some(list) = &s.frozen {
            assert!(self.progress.is_none() && s.pending.is_empty());
            assert!(list.len() == 2 && ids.iter().all(|id| list.contains(id)));
        }
    }
}
#[test]
fn worker_loss_during_registration() {
    let ids = [21, 23].map(|request| Ticket { request, ..LIVE });
    let (base, _, _, _) = play(At::Never, false, Policy::Current);
    let mut log = base.log;
    for id in ids {
        log.push(read(id.request, 0, 2));
    }
    for id in ids {
        fallback(&mut log, id.request, id.request + 1);
    }
    let done = run_trace(&crate::trace("4141", &log));
    assert_eq!(done.evidence().terminal, Terminal::Drained);
    let mut counts = [[0usize; 5]; 3];
    for (cut, stage) in ["before", "between", "after"].into_iter().enumerate() {
        for j in 0..2 {
            let old = Assignment {
                id: ids[j],
                epoch: 7,
            };
            let other = ids[1 - j];
            for sibling_at in 0..=4 {
                for (mode, name) in ["valid", "absent", "stale"].into_iter().enumerate() {
                    let mut state = Transfer {
                        reg: setup(old, other),
                        progress: None,
                    };
                    let mut blind = setup(old, other);
                    let mut next = None;
                    let mut commits = 0;
                    let mut bad = false;
                    let mut restored = false;
                    let mut gate = ready_barrier();
                    // Each cut drops all worker-local knowledge. Only shared
                    // state is passed to the successor. The old grant is
                    // retained by the test solely for duplicate fault injection.
                    for step in 0..=4 {
                        if sibling_at == step {
                            assert!(state.reg.intake.register(other));
                            assert!(blind.intake.register(other));
                        }
                        match step {
                            0 => {
                                if cut >= 1 {
                                    assert!(state.consume(old));
                                    assert!(!state.consume(old));
                                    if cut == 1 {
                                        // Fault: consume into a lost private slot.
                                        blind.intake.pending.retain(|&id| id != old.id);
                                    }
                                }
                                if cut == 2 {
                                    assert!(state.publish(old));
                                    commits += 1;
                                    assert!(blind.deliver(old));
                                }
                            }
                            1 => {
                                assert!(!blind.handoff(old) || cut == 0);
                                let observed = state.reg.current;
                                if mode != 1 {
                                    let from = if mode == 2 {
                                        Assignment {
                                            epoch: 6,
                                            ..observed
                                        }
                                    } else {
                                        observed
                                    };
                                    next = state.acquire(from);
                                }
                                assert_eq!(next.is_some(), cut != 2 && mode == 0);
                                if let Some(new) = next {
                                    assert!(state.acquire(old).is_none());
                                    assert!(!state.publish(old));
                                    assert!(!state.consume(old));
                                    if cut == 0 {
                                        assert!(state.consume(new));
                                    } else {
                                        assert!(!state.consume(new));
                                    }
                                }
                            }
                            2 => {
                                if let Some(new) = next {
                                    assert!(state.publish(new));
                                    commits += 1;
                                    restored = true;
                                    assert!(!state.publish(new));
                                    assert!(!state.publish(old));
                                }
                            }
                            _ => {}
                        }
                        state.poll();
                        state.invariant(ids);
                        blind.intake.poll();
                        if let Some(list) = &blind.intake.frozen {
                            bad |= !list.contains(&old.id);
                        }
                        let expected = step >= sibling_at && (cut == 2 || (mode == 0 && step >= 2));
                        assert_eq!(state.reg.intake.frozen.is_some(), expected);
                        assert!(!gate.release(LIVE, false));
                    }
                    assert_eq!(bad, cut == 1);
                    let complete = cut == 2 || mode == 0;
                    assert_eq!(commits, usize::from(complete));
                    let mut changes = 0;
                    let mut replay = log.clone();
                    if state.reg.intake.frozen.is_some() {
                        let mut pair = ids.map(|owner| Fence {
                            expected: Receipt107 {
                                owner,
                                result: done.caller_result(owner.request).unwrap().clone(),
                            },
                            returned: false,
                            retired: false,
                            stop: None,
                        });
                        for i in 0..2 {
                            let ack = pair[i].expected.clone();
                            assert!(pair[i].receive(&ack));
                            replay.push(control("retire_request", ids[i].request));
                            let r = run_trace(&crate::trace("4141", &replay));
                            assert!(pair[i].retire(ids[i], &replay, &r, replay.len() - 1));
                            let go = gate.release(LIVE, ready(&pair, &r));
                            assert_eq!(go, i == 1);
                            if go {
                                mutate(&mut replay);
                                changes += 1;
                            }
                        }
                        assert!(!gate.release(LIVE, true));
                    } else {
                        assert!(
                            !gate.release(
                                LIVE,
                                state.reg.intake.frozen.is_some() && drained(&replay)
                            )
                        );
                    }
                    assert_eq!(changes, usize::from(complete));
                    for (dst, v) in counts[cut].iter_mut().zip([
                        1,
                        bad as usize,
                        restored as usize,
                        changes,
                        usize::from(!complete),
                    ]) {
                        *dst += v;
                    }
                    println!(
                        "MOV114,{stage},{},{sibling_at},{name},{bad},{restored},{commits},{changes}",
                        old.id.request
                    );
                }
            }
        }
    }
    assert_eq!(
        counts,
        [[30, 0, 10, 10, 20], [30, 30, 10, 10, 20], [30, 0, 0, 30, 0]]
    );
    println!("SUM114 {counts:?}");
}

#[path = "concurrent115.rs"]
mod concurrent115;
