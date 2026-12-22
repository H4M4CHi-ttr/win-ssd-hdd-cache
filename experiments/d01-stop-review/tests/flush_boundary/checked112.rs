//! Synthetic registrar precheck versus commit. Both models receive
//! exactly the same schedule; the faulty model never triggers a mutation.
use super::*;

fn setup(old: Assignment, other: Ticket) -> Registry {
    let mut intake = Intake {
        closed: false,
        requested: true,
        pending: vec![],
        members: vec![],
        frozen: None,
    };
    assert!(intake.admit(true, old.id));
    assert!(intake.admit(true, other));
    intake.closed = true;
    Registry {
        current: old,
        intake,
    }
}
fn check(reg: &Registry, id: Assignment) -> Option<Assignment> {
    (reg.current == id && reg.intake.pending.contains(&id.id)).then_some(id)
}
fn finalize(reg: &mut Registry, checked: Option<Assignment>, cached: bool) -> bool {
    let Some(grant) = checked else {
        return false;
    };
    if cached {
        reg.intake.register(grant.id)
    } else {
        reg.deliver(grant)
    }
}

#[test]
fn registrar_authority_must_survive_until_commit() {
    let ids = [21, 23].map(|request| Ticket { request, ..LIVE });
    let (trial, _, _, _) = play(At::Never, false, Policy::Current);
    let mut log = trial.log;
    for id in ids {
        log.push(read(id.request, 0, 2));
    }
    for id in ids {
        fallback(&mut log, id.request, id.request + 1);
    }
    let done = run_trace(&crate::trace("4141", &log));
    assert_eq!(done.evidence().terminal, Terminal::Drained);
    let mut permutations4 = vec![];
    permutations(&mut vec![], &mut permutations4);
    let mut counts = [[0usize; 6]; 2];
    for p in permutations4 {
        let base: Vec<_> = p.iter().map(|&i| ['Q', 'O', 'H', 'N'][i]).collect();
        let at = |c| base.iter().position(|&v| v == c).unwrap();
        if at('Q') > at('O') || at('H') > at('N') {
            continue;
        }
        for b in 0..=4 {
            let mut seq = base.clone();
            seq.insert(b, 'B');
            let pos = |c| seq.iter().position(|&v| v == c).unwrap();
            let pre = pos('O') < pos('H');
            let race = pos('Q') < pos('H') && !pre;
            for side in 0..2 {
                let old = Assignment {
                    id: ids[side],
                    epoch: 7,
                };
                let new = Assignment { epoch: 8, ..old };
                let other = ids[1 - side];
                for successor in [false, true] {
                    let mut reg = setup(old, other);
                    let mut blind = setup(old, other);
                    let (mut ticket, mut blind_ticket) = (None, None);
                    let (mut accepted, mut bad, mut early) = (0, false, false);
                    let mut gate = ready_barrier();
                    for (step, &event) in seq.iter().enumerate() {
                        match event {
                            'Q' => {
                                ticket = check(&reg, old);
                                blind_ticket = check(&blind, old);
                                assert_eq!(ticket.is_some(), step < pos('H'));
                            }
                            'O' => {
                                let ok = finalize(&mut reg, ticket, false);
                                assert_eq!(ok, pre);
                                accepted += usize::from(ok);
                                assert!(!finalize(&mut reg, ticket, false));
                                bad = finalize(&mut blind, blind_ticket, true) && !pre;
                            }
                            'H' => {
                                assert_eq!(reg.handoff(old), !pre);
                                assert_eq!(blind.handoff(old), !pre);
                                assert!(!reg.handoff(old));
                            }
                            'N' if successor => {
                                let grant = check(&reg, new);
                                let ok = finalize(&mut reg, grant, false);
                                assert_eq!(ok, !pre);
                                accepted += usize::from(ok);
                                assert!(!finalize(&mut reg, grant, false));
                                blind.deliver(new);
                            }
                            'N' => {}
                            'B' => {
                                assert!(reg.intake.register(other));
                                assert!(blind.intake.register(other));
                            }
                            _ => unreachable!(),
                        }
                        reg.intake.poll();
                        blind.intake.poll();
                        let registered = if pre {
                            step >= pos('O')
                        } else {
                            successor && step >= pos('N')
                        };
                        let expected = registered && step >= pos('B');
                        assert_eq!(reg.intake.pending.contains(&old.id), !registered);
                        assert_eq!(reg.intake.pending.contains(&other), step < pos('B'));
                        assert_eq!(reg.intake.frozen.is_some(), expected);
                        early |= blind.intake.frozen.is_some() && !expected;
                    }
                    assert_eq!(bad, race && (!successor || pos('O') < pos('N')));
                    assert_eq!(accepted, usize::from(pre || successor));
                    let mut replay = log.clone();
                    let mut changes = 0;
                    if let Some(owners) = &reg.intake.frozen {
                        assert!(owners.len() == 2 && ids.iter().all(|t| owners.contains(t)));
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
                        assert!(reg.intake.pending == [old.id]);
                        assert!(
                            !gate.release(LIVE, reg.intake.frozen.is_some() && drained(&replay))
                        );
                    }
                    assert_eq!(changes, accepted);
                    for (dst, v) in counts[successor as usize].iter_mut().zip([
                        1,
                        race as usize,
                        bad as usize,
                        early as usize,
                        pre as usize,
                        changes,
                    ]) {
                        *dst += v;
                    }
                    println!(
                        "CHK112,{},{},{successor},{race},{bad},{early},{accepted},{changes}",
                        old.id.request,
                        seq.iter().collect::<String>()
                    );
                }
            }
        }
    }
    for c in counts {
        assert_eq!((c[0], c[1], c[4]), (60, 20, 10));
    }
    println!("SUM112 {counts:?}");
}

#[path = "linear113.rs"]
mod linear113;
