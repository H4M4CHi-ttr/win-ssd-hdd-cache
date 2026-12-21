//! One stop request, two simultaneous runnable callbacks. N/n/A and
//! T/t/B are reserve+read / commit / attempt change. X expires both.
use super::*;

fn orders122(seq: &mut Vec<char>, out: &mut Vec<Vec<char>>) {
    if seq.len() == 7 {
        out.push(seq.clone());
        return;
    }
    for e in "NnATtBX".chars() {
        let before = match e {
            'n' => 'N',
            'A' => 'n',
            't' => 'T',
            'B' => 't',
            _ => e,
        };
        if seq.contains(&e) || (e != before && !seq.contains(&before)) {
            continue;
        }
        seq.push(e);
        orders122(seq, out);
        seq.pop();
    }
}
struct Request {
    budget: Budget,
    gate: Barrier,
}
impl Request {
    fn take_slot(&mut self) -> bool {
        let b = &mut self.budget;
        if b.expired || b.finished || b.used >= MAX {
            return false;
        }
        b.used += 1;
        true
    }
    fn reserve(&mut self, s: &Store) -> Option<Preview> {
        if !self.take_slot() {
            return None;
        }
        Some(compare_now(s))
    }
    fn finish(&mut self, s: &mut Store, saved: Option<Preview>) -> bool {
        let b = &mut self.budget;
        let Some(image) = saved else {
            return false;
        };
        if b.expired || b.finished || image.0 <= b.baseline || image.1.intake.frozen.is_none() {
            return false;
        }
        b.finished = commit(s, image) == Installed;
        b.finished
    }
    fn expire(&mut self) {
        self.budget.expired = true;
        self.gate.expired = true;
    }
    fn release(&mut self, receipts: bool) -> bool {
        self.gate.release(
            LIVE,
            self.budget.finished && !self.budget.expired && receipts,
        )
    }
}
#[test]
fn notification_and_timeout_share_one_budget() {
    let mut orders = vec![];
    orders122(&mut vec![], &mut orders);
    assert_eq!(orders.len(), 140);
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
        log.push(control("retire_request", ids[j].request));
        let r = run_trace(&crate::trace("4141", &log));
        assert!(pair[j].retire(ids[j], &log, &r, log.len() - 1));
        assert_eq!(ready(&pair, &r), j == 1);
    }
    let receipts = ready(&pair, &run_trace(&crate::trace("4141", &log)));
    for (mode, tag) in ["ready", "unregistered", "unchanged"]
        .into_iter()
        .enumerate()
    {
        for prior in 0..=MAX {
            let mut totals = [0usize; 7];
            for seq in &orders {
                let pos = |e| seq.iter().position(|&v| v == e).unwrap();
                let (mut store, last) = prepare120(ids, false);
                let mut req = Request {
                    budget: Budget {
                        baseline: store.revision,
                        used: 0,
                        expired: false,
                        finished: false,
                    },
                    gate: ready_barrier(),
                };
                for _ in 0..prior {
                    assert!(!req.budget.tick(&mut store, |_| {}, false));
                }
                if mode != 2 {
                    let update = if mode == 0 {
                        Update::Publish(last)
                    } else {
                        Update::Handoff(last)
                    };
                    assert!(store.install(store.prepare(update)));
                }
                let revision = store.revision;
                let mut saved = [None, None];
                let mut installs = 0;
                let mut changes = 0;
                let mut replay = log.clone();
                // Independent ordering oracle: only the first remaining
                // reservations have permission to sample. A losing callback
                // may help release only after a shared seal actually exists.
                let mut starts = [('N', 'n'), ('T', 't')];
                starts.sort_by_key(|&(e, _)| pos(e));
                let earliest = starts
                    .iter()
                    .take(MAX - prior)
                    .map(|&(_, e)| pos(e))
                    .min()
                    .unwrap_or(99);
                let seal = if mode == 0 && earliest < pos('X') {
                    earliest
                } else {
                    99
                };
                let fire = ['A', 'B']
                    .into_iter()
                    .map(pos)
                    .filter(|&x| x > seal && x < pos('X'))
                    .min()
                    .unwrap_or(99);
                let mut reserved = 0;
                for (step, &e) in seq.iter().enumerate() {
                    match e {
                        'N' | 'T' => {
                            let j = usize::from(e == 'T');
                            saved[j] = req.reserve(&store);
                            let ok = step < pos('X') && step < seal && prior + reserved < MAX;
                            assert_eq!(saved[j].is_some(), ok);
                            reserved += usize::from(ok);
                        }
                        'n' | 't' => {
                            let j = usize::from(e == 't');
                            let result = req.finish(&mut store, saved[j].take());
                            assert_eq!(result, step == seal);
                            installs += usize::from(result);
                        }
                        'X' => req.expire(),
                        'A' | 'B' => {
                            assert!(!req.release(false));
                            let result = req.release(receipts);
                            assert_eq!(result, step == fire);
                            if result {
                                mutate(&mut replay);
                                changes += 1;
                            }
                        }
                        _ => unreachable!(),
                    }
                    assert_eq!(req.budget.used, prior + reserved);
                    assert!(req.budget.used <= MAX);
                    assert_eq!(store.state.intake.frozen.is_some(), step >= seal);
                    assert_eq!(store.revision, revision + installs as u64);
                }
                if let Some(list) = &store.state.intake.frozen {
                    assert!(list.len() == 2 && ids.iter().all(|id| list.contains(id)));
                }
                assert_eq!(installs, usize::from(seal != 99));
                assert_eq!(changes, usize::from(fire != 99));
                assert_eq!(
                    replay
                        .iter()
                        .filter(|e| **e == write(40, 0, "4445", false))
                        .count(),
                    changes
                );
                assert!(req.reserve(&store).is_none());
                assert!(!req.release(receipts));
                for (v, x) in totals.iter_mut().zip([
                    1,
                    installs,
                    changes,
                    installs - changes,
                    usize::from(pos('X') == 0),
                    usize::from(reserved == 2),
                    usize::from(reserved == 1),
                ]) {
                    *v += x;
                }
            }
            println!(
                "SHR122,{tag},{prior},{},{},{},{},{},{},{}",
                totals[0], totals[1], totals[2], totals[3], totals[4], totals[5], totals[6]
            );
        }
    }
}

#[path = "lost123.rs"]
mod lost123;
