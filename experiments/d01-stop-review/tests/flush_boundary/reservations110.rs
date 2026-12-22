//! Two admissions before closure. A registers, a duplicates A, B may
//! register late, be absent, or carry an old generation. S requests freeze.
use super::*;

#[test]
fn one_duplicate_cannot_consume_another_reservation() {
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
    let mut order4 = vec![];
    permutations(&mut vec![], &mut order4);
    let mut orders = BTreeSet::new();
    for p in order4 {
        let seq: Vec<_> = p.iter().map(|&j| ['A', 'B', 'C', 'S'][j]).collect();
        for pos in 0..=4 {
            let mut s = seq.clone();
            s.insert(pos, 'a');
            if s.iter().position(|&x| x == 'A').unwrap() < pos {
                orders.insert(s);
            }
        }
    }
    assert_eq!(orders.len(), 60);
    let mut totals = [[0usize; 4]; 3];
    for seq in orders {
        let at = |e| seq.iter().position(|&x| x == e).unwrap();
        let last = at('A').max(at('B')).max(at('C')).max(at('S'));
        for j in 0..2 {
            let (a, b) = (ids[j], ids[1 - j]);
            for (mode, tag) in ["valid", "missing", "stale"].into_iter().enumerate() {
                let mut state = Intake {
                    closed: false,
                    requested: false,
                    pending: vec![],
                    members: vec![],
                    frozen: None,
                };
                for id in ids {
                    assert!(state.admit(true, id));
                    assert!(!state.admit(true, id));
                }
                assert_eq!(state.pending.len(), 2);
                let mut gate = ready_barrier();
                let mut blind = ready_barrier();
                let mut raw = 0;
                let mut bad = false;
                let mut frozen_at = None;
                for (step, e) in seq.iter().enumerate() {
                    match e {
                        'C' => state.closed = true,
                        'S' => state.requested = true,
                        'A' => {
                            assert!(state.register(a));
                            raw += 1;
                        }
                        'a' => {
                            assert!(!state.register(a));
                            raw += 1;
                        }
                        'B' => match mode {
                            0 => {
                                assert!(state.register(b));
                                raw += 1;
                            }
                            1 => {}
                            _ => assert!(!state.register(Ticket {
                                generation: b.generation - 1,
                                ..b
                            })),
                        },
                        _ => unreachable!(),
                    }
                    state.poll();
                    // Independent reference based on event positions, not the pending count.
                    for (id, registered) in
                        [(a, at('A') <= step), (b, mode == 0 && at('B') <= step)]
                    {
                        assert_eq!(state.pending.contains(&id), !registered);
                        assert_eq!(
                            state.members.iter().filter(|&&v| v == id).count(),
                            usize::from(registered)
                        );
                    }
                    let expected = mode == 0 && step >= last;
                    assert_eq!(state.frozen.is_some(), expected);
                    if expected {
                        frozen_at.get_or_insert(step);
                    }
                    if blind.release(LIVE, state.closed && state.requested && raw >= 2) {
                        bad = !expected;
                    }
                    assert!(!gate.release(LIVE, false)); // caller receipts still withheld
                }
                assert!(!state.admit(
                    true,
                    Ticket {
                        request: 25,
                        ..LIVE
                    }
                ));
                let mut replay_log = log.clone();
                let mut changes = 0;
                if let Some(owners) = &state.frozen {
                    assert_eq!(owners.len(), 2);
                    assert!(ids.iter().all(|id| owners.contains(id)));
                    let mut pair: [Fence; 2] = ids.map(|owner| Fence {
                        expected: Receipt107 {
                            owner,
                            result: done.caller_result(owner.request).unwrap().clone(),
                        },
                        returned: false,
                        retired: false,
                        stop: None,
                    });
                    for k in 0..2 {
                        let rec = pair[k].expected.clone();
                        assert!(pair[k].receive(&rec));
                        replay_log.push(control("retire_request", ids[k].request));
                        let r = run_trace(&crate::trace("4141", &replay_log));
                        assert!(pair[k].retire(ids[k], &replay_log, &r, replay_log.len() - 1));
                        let go = gate.release(LIVE, ready(&pair, &r));
                        assert_eq!(go, k == 1);
                        if go {
                            mutate(&mut replay_log);
                            changes += 1;
                        }
                    }
                    assert!(!gate.release(LIVE, true));
                } else {
                    for _ in 0..3 {
                        assert!(!state.register(a));
                        state.poll();
                        assert!(state.pending == [b] && state.frozen.is_none());
                        assert!(
                            !gate.release(LIVE, state.frozen.is_some() && drained(&replay_log))
                        );
                    }
                }
                assert_eq!(changes, usize::from(mode == 0));
                assert_eq!(
                    replay_log.contains(&write(40, 0, "4445", false)),
                    changes == 1
                );
                let before_b = at('a') < at('B');
                let early = at('C').max(at('S')).max(at('a')) < at('B');
                assert_eq!(bad, mode != 0 || early);
                let t = &mut totals[mode];
                for (dst, x) in
                    t.iter_mut()
                        .zip([1, usize::from(before_b), usize::from(bad), changes])
                {
                    *dst += x;
                }
                println!(
                    "REG110,{tag},{},{},{},{bad},{changes}",
                    a.request,
                    seq.iter().collect::<String>(),
                    frozen_at.map_or(String::new(), |p| p.to_string())
                );
            }
        }
    }
    println!("SUM110 {totals:?}");
}

#[path = "handoff111.rs"]
mod handoff111;
