//! A handoff changes only the registrar generation. It must neither
//! consume an outstanding ticket nor recreate one already registered.
use super::*;
#[derive(Clone, Copy, PartialEq, Eq)]
struct Assignment {
    id: Ticket,
    epoch: u64,
}
struct Registry {
    intake: Intake,
    current: Assignment,
}
impl Registry {
    fn handoff(&mut self, from: Assignment) -> bool {
        if self.current != from || !self.intake.pending.contains(&from.id) {
            return false;
        }
        let Some(next) = from.epoch.checked_add(1) else {
            return false;
        };
        self.current.epoch = next;
        true
    }
    fn deliver(&mut self, source: Assignment) -> bool {
        source == self.current && self.intake.register(source.id)
    }
}
fn orders(path: &mut Vec<char>, all: &mut Vec<Vec<char>>) {
    if path.len() == 5 {
        all.push(path.clone());
        return;
    }
    for e in ['O', 'H', 'D', 'N', 'B'] {
        if path.contains(&e) || (matches!(e, 'D' | 'N') && !path.contains(&'H')) {
            continue;
        }
        path.push(e);
        orders(path, all);
        path.pop();
    }
}

#[test]
fn registrar_change_preserves_accepted_reads() {
    let (base, _, _, _) = play(At::Never, false, Policy::Current);
    let ids = [21, 23].map(|request| Ticket { request, ..LIVE });
    let mut log = base.log;
    for t in ids {
        log.push(read(t.request, 0, 2));
    }
    for t in ids {
        fallback(&mut log, t.request, t.request + 1);
    }
    let done = run_trace(&crate::trace("4141", &log));
    assert_eq!(done.evidence().terminal, Terminal::Drained);
    let mut all = vec![];
    orders(&mut vec![], &mut all);
    assert_eq!(all.len(), 40);
    let mut totals = [[0usize; 5]; 3];
    for order in all {
        let pos = |event| order.iter().position(|&v| v == event).unwrap();
        let prior = pos('O') < pos('H');
        for side in 0..2 {
            let old = Assignment {
                id: ids[side],
                epoch: 7,
            };
            let new = Assignment { epoch: 8, ..old };
            let sibling = ids[1 - side];
            for (mode, name) in ["valid", "absent", "stale"].into_iter().enumerate() {
                let mut intake = Intake {
                    closed: false,
                    requested: true,
                    pending: vec![],
                    members: vec![],
                    frozen: None,
                };
                for id in ids {
                    assert!(intake.admit(true, id));
                }
                intake.closed = true;
                let mut reg = Registry {
                    intake,
                    current: old,
                };
                let mut accepted = 0;
                let mut gate = ready_barrier();
                let mut frozen = None;
                let mut stale_would_win = false;
                for (step, &event) in order.iter().enumerate() {
                    match event {
                        'O' | 'D' => {
                            let old_stale = step > pos('H');
                            if old_stale && reg.intake.pending.contains(&old.id) {
                                // Ticket-only intake accepts this same id in a
                                // separate faulty branch despite revoked authority.
                                let s = &reg.intake;
                                let mut blind = Intake {
                                    closed: s.closed,
                                    requested: s.requested,
                                    pending: s.pending.clone(),
                                    members: s.members.clone(),
                                    frozen: s.frozen.clone(),
                                };
                                assert!(blind.register(old.id));
                                stale_would_win = true;
                            }
                            let ok = reg.deliver(old);
                            assert_eq!(ok, event == 'O' && prior);
                            accepted += usize::from(ok);
                        }
                        'H' => {
                            assert!(!reg.handoff(Assignment { id: sibling, ..old }));
                            assert_eq!(reg.handoff(old), !prior);
                            assert!(!reg.handoff(old));
                        }
                        'N' => {
                            let ok = match mode {
                                0 => reg.deliver(new),
                                1 => false,
                                _ => reg.deliver(Assignment { epoch: 6, ..new }),
                            };
                            assert_eq!(ok, !prior && mode == 0);
                            accepted += usize::from(ok);
                            if mode == 0 {
                                assert!(!reg.deliver(new));
                            }
                        }
                        'B' => assert!(reg.intake.register(sibling)),
                        _ => unreachable!(),
                    }
                    reg.intake.poll();
                    let registered = if prior {
                        step >= pos('O')
                    } else {
                        mode == 0 && step >= pos('N')
                    };
                    let other = step >= pos('B');
                    for (id, ok) in [(old.id, registered), (sibling, other)] {
                        assert_eq!(reg.intake.pending.contains(&id), !ok);
                        assert_eq!(
                            reg.intake.members.iter().filter(|&&t| t == id).count(),
                            usize::from(ok)
                        );
                    }
                    assert_eq!(reg.intake.frozen.is_some(), registered && other);
                    if registered && other {
                        frozen.get_or_insert(step);
                    }
                }
                let complete = prior || mode == 0;
                assert_eq!(accepted, usize::from(complete));
                assert!(!reg.deliver(old));
                assert_eq!(
                    stale_would_win,
                    !prior && (mode != 0 || pos('D').min(pos('O')) < pos('N'))
                );
                let mut trace_log = log.clone();
                let mut changes = 0;
                if let Some(owners) = &reg.intake.frozen {
                    assert_eq!(owners.len(), 2);
                    assert!(ids.iter().all(|id| owners.contains(id)));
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
                        trace_log.push(control("retire_request", ids[i].request));
                        let r = run_trace(&crate::trace("4141", &trace_log));
                        assert!(pair[i].retire(ids[i], &trace_log, &r, trace_log.len() - 1));
                        let release = gate.release(LIVE, ready(&pair, &r));
                        assert_eq!(release, i == 1);
                        if release {
                            mutate(&mut trace_log);
                            changes += 1;
                        }
                    }
                    assert!(!gate.release(LIVE, true));
                } else {
                    assert!(reg.intake.pending == [old.id]);
                    assert!(
                        !gate.release(LIVE, reg.intake.frozen.is_some() && drained(&trace_log))
                    );
                }
                assert_eq!(changes, usize::from(complete));
                let a = &mut totals[mode];
                for (v, n) in a.iter_mut().zip([
                    1,
                    usize::from(prior),
                    accepted,
                    changes,
                    usize::from(stale_would_win),
                ]) {
                    *v += n;
                }
                println!(
                    "REG111,{name},{},{},{prior},{accepted},{},{changes},{stale_would_win}",
                    old.id.request,
                    order.iter().collect::<String>(),
                    frozen.map_or(String::new(), |t| t.to_string())
                );
            }
        }
    }
    println!("SUM111 {totals:?}");
}

#[path = "checked112.rs"]
mod checked112;
