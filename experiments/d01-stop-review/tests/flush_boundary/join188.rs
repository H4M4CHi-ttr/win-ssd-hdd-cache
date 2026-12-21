//! One serialized slot. Fencing covers both effects and queue advancement.
//! A definitive negative assumes no in-flight old call. Queue state survives.
//! Notifications are hints; polling must eventually be scheduled.
use super::*;
struct Queue {
    pool: Pool,
    owner: Option<(u64, u64)>,
    wait: VecDeque<u64>,
    order: Vec<u64>,
}
impl Queue {
    fn effect(&mut self, token: (u64, u64), result: Outcome167) -> bool {
        if self.owner != Some(token) {
            return false;
        }
        let msg = Completion {
            parent: token.0,
            generation: 8,
            result,
        };
        assert!(self.pool.terminal(msg));
        self.order.push(token.0);
        true
    }
    fn handoff(&mut self, token: (u64, u64)) -> bool {
        if self.owner != Some(token) {
            return false;
        }
        self.owner = self.wait.pop_front().map(|id| (id, token.1 + 1));
        true
    }
    fn service(&mut self, token: (u64, u64), proof: Evidence, result: Outcome167) -> bool {
        if self.owner != Some(token) {
            return false;
        }
        let msg = Completion {
            parent: token.0,
            generation: 8,
            result,
        };
        match proof {
            Evidence::Applied(done) if done == msg => {}
            Evidence::FencedAbsent(key) if key == msg => {
                assert!(self.effect(token, result));
            }
            _ => return false,
        }
        self.handoff(token)
    }
}
#[test]
fn stopped_terminal_owner_fifo() {
    for result in [Outcome167::Data(66), Outcome167::Failed] {
        let msg = |parent| Completion {
            parent,
            generation: 8,
            result,
        };
        for [a, b] in [[92, 93], [93, 92]] {
            for state in ["done", "absent", "unknown_done", "unknown_absent"] {
                for wake in ["notify", "lost_poll", "lost_only"] {
                    let old = (91, 1);
                    let mut q = Queue {
                        pool: Pool::default(),
                        owner: Some(old),
                        wait: VecDeque::from([a, b]),
                        order: vec![],
                    };
                    for id in [91, a, b] {
                        assert!(q.pool.admit(id, 1));
                    }
                    let applied = state.ends_with("done");
                    if applied {
                        assert!(q.effect(old, result));
                    }
                    // Stop before handoff. Revoke old worker before inspecting the sink.
                    let next = (91, 2);
                    q.owner = Some(next);
                    let known = !state.starts_with("unknown");
                    let mut proof = Some(q.pool.cells[&91].inspect(
                        if known {
                            "authoritative"
                        } else {
                            "unobservable"
                        },
                        msg(91),
                    ));
                    let mut stale = 0;
                    for tick in 0..5 {
                        assert!(!q.pool.admit(99, 1));
                        assert!(!q.effect(old, result));
                        assert!(!q.handoff(old));
                        stale += 1;
                        if tick == 0 {
                            assert_eq!(q.service(next, proof.take().unwrap(), result), known);
                        } else if known && (wake == "notify" || (wake == "lost_poll" && tick >= 2))
                        {
                            if let Some(token) = q.owner {
                                let evidence =
                                    q.pool.cells[&token.0].inspect("authoritative", msg(token.0));
                                assert!(q.service(token, evidence, result));
                            }
                        }
                        if tick > 0 {
                            assert!(!q.handoff(old));
                        }
                        if known {
                            assert!(!q.handoff(next));
                        }
                        assert!(q.pool.cells.len() + usize::from(q.owner.is_some()) <= LIMIT);
                        for cell in q.pool.cells.values() {
                            assert!(cell.0.len() <= 1);
                        }
                    }
                    let done = known && wake != "lost_only";
                    if done {
                        assert_eq!(q.order, [91, a, b]);
                        assert!(q.owner.is_none() && q.wait.is_empty());
                    } else if known {
                        assert_eq!(q.order, [91]);
                        assert_eq!(q.owner, Some((a, 3)));
                        assert_eq!(q.wait, VecDeque::from([b]));
                    } else {
                        assert_eq!(q.owner, Some(next));
                        assert_eq!(q.wait, VecDeque::from([a, b]));
                        assert_eq!(q.order.len(), usize::from(applied));
                    }
                    println!(
                        "JON188,{result:?},{a},{state},{wake},{done},{stale},{:?},{}",
                        q.owner.map(|t| t.0),
                        q.order
                            .iter()
                            .map(u64::to_string)
                            .collect::<Vec<_>>()
                            .join(">")
                    );
                }
            }
        }
    }
}

#[path = "join189.rs"]
mod join189;
