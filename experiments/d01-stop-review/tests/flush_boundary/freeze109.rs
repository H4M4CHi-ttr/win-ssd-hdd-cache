//! Synthetic model: admission and recording a reservation share the
//! closure boundary. Final registration can be delayed independently.
use super::*;

struct Intake {
    closed: bool,
    requested: bool,
    pending: Vec<Ticket>,
    members: Vec<Ticket>,
    frozen: Option<Vec<Ticket>>,
}
impl Intake {
    fn admit(&mut self, precheck: bool, id: Ticket) -> bool {
        if !precheck || self.closed || self.pending.contains(&id) || self.members.contains(&id) {
            return false;
        }
        self.pending.push(id);
        true
    }
    fn register(&mut self, id: Ticket) -> bool {
        if self.frozen.is_some() {
            return false;
        }
        let Some(index) = self.pending.iter().position(|&v| v == id) else {
            return false;
        };
        self.pending.swap_remove(index);
        self.members.push(id);

        true
    }
    fn poll(&mut self) {
        if self.requested && self.closed && self.pending.is_empty() && self.frozen.is_none() {
            self.frozen = Some(self.members.clone());
        }
    }
}

#[test]
fn freeze_waits_for_last_admission() {
    let (base, _, _, _) = play(At::Never, false, Policy::Current);
    let old = Ticket {
        request: 21,
        ..LIVE
    };
    let last = Ticket {
        request: 23,
        ..LIVE
    };
    let mut stats = [0usize; 6];
    for c in 0..5 {
        for s in 0..5 {
            if s == c {
                continue;
            }
            let mut events = [' '; 5];
            events[c] = 'C';
            events[s] = 'S';
            for (dest, e) in events
                .iter_mut()
                .filter(|x| **x == ' ')
                .zip(['Q', 'A', 'R'])
            {
                *dest = e;
            }
            let pos = |e| events.iter().position(|&v| v == e).unwrap();
            let expected = pos('A') < c;
            let mut state = Intake {
                closed: false,
                requested: false,
                pending: vec![],
                members: vec![old],
                frozen: None,
            };
            let mut log = base.log.clone();
            log.push(read(old.request, 0, 2));
            let mut checked = false;
            let mut admitted = false;
            let mut early = None;
            let mut frozen_at = None;
            let mut gate = ready_barrier();
            for (index, e) in events.iter().enumerate() {
                match e {
                    'Q' => checked = !state.closed,
                    'A' => {
                        admitted = state.admit(checked, last);
                        if admitted {
                            log.push(read(last.request, 0, 2));
                        }
                    }
                    'R' => {
                        assert!(!state.register(Ticket {
                            generation: 22,
                            ..last
                        }));
                        assert!(!state.register(old));
                        // Even after C the existing reservation must be allowed to settle.
                        assert_eq!(state.register(last), admitted);
                        assert!(!state.register(last));
                    }
                    'C' => state.closed = true,
                    'S' => {
                        state.requested = true;
                        early = Some(state.members.clone());
                    }
                    _ => unreachable!(),
                }
                state.poll();
                if state.frozen.is_some() {
                    frozen_at.get_or_insert(index);
                }
                if !state.pending.is_empty() && state.closed && state.requested {
                    // With the real registration absent, repeated polls and
                    // a stale confirmation cannot turn absence into success.
                    assert!(!state.register(Ticket {
                        generation: 22,
                        ..last
                    }));
                    state.poll();
                    assert!(state.frozen.is_none());
                    assert!(!gate.release(LIVE, state.frozen.is_some()));
                }
            }
            assert_eq!(admitted, expected);
            assert_eq!(
                frozen_at,
                Some(c.max(s).max(if expected { pos('R') } else { 0 }))
            );
            let expected_ids = if expected { vec![old, last] } else { vec![old] };
            let owners = state.frozen.as_ref().unwrap();
            assert!(owners == &expected_ids);
            // Finalize the exact set of reads visible in the replay log,
            // independently of which parents the snapshot included.
            for id in [21, 23] {
                if log.contains(&read(id, 0, 2)) {
                    fallback(&mut log, id, id + 1);
                }
            }
            let done = run_trace(&crate::trace("4141", &log));
            assert_eq!(done.evidence().terminal, Terminal::Drained);
            assert_eq!(done.caller_result(23).is_some(), expected);
            let mut fences: Vec<_> = owners
                .iter()
                .map(|&owner| Fence {
                    expected: Receipt107 {
                        owner,
                        result: done.caller_result(owner.request).unwrap().clone(),
                    },
                    returned: false,
                    retired: false,
                    stop: None,
                })
                .collect();
            let early = early.unwrap();
            let omitted = expected && !early.contains(&last);
            let mut blind = ready_barrier();
            for (j, &owner) in owners.iter().enumerate() {
                let receipt = fences[j].expected.clone();
                assert!(fences[j].receive(&receipt));
                log.push(control("retire_request", owner.request));
                let r = run_trace(&crate::trace("4141", &log));
                assert!(fences[j].retire(owner, &log, &r, log.len() - 1));
                let confirmed = |ticket: &Ticket| {
                    fences
                        .iter()
                        .any(|f| f.expected.owner == *ticket && f.returned && f.retired)
                };
                let normal =
                    r.evidence().terminal == Terminal::Drained && owners.iter().all(confirmed);
                if j == 0 {
                    let bad = blind.release(
                        LIVE,
                        r.evidence().terminal == Terminal::Drained && early.iter().all(confirmed),
                    );
                    assert_eq!(bad && expected, omitted);
                }
                let fire = gate.release(LIVE, normal);
                assert_eq!(fire, j + 1 == expected_ids.len());
                if fire {
                    mutate(&mut log);
                }
            }
            assert!(!gate.release(LIVE, true));
            let stale = pos('Q') < c && c < pos('A');
            let delayed = expected && c.max(s) < pos('R');
            for (a, x) in
                stats
                    .iter_mut()
                    .zip([true, expected, omitted, delayed, stale, omitted && c < s])
            {
                *a += usize::from(x);
            }
            println!(
                "FRZ109,{},{admitted},{},{omitted},{delayed},{stale},1",
                events.iter().collect::<String>(),
                frozen_at.unwrap()
            );
        }
    }
    assert_eq!(stats[0], 20);
    assert!(stats[5] > 0 && stats[4] > 0);
    println!("SUM109 {stats:?}");
}

#[path = "reservations110.rs"]
mod reservations110;
