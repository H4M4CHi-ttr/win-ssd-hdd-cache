//! Delayed completion counter. Begin is serialized with classification,
//! before either list can change. No shared-sequence increment per row.
use super::*;

#[derive(Clone, Copy)]
struct Gate<'a> {
    live: Current<'a>,
    seq: u64,
    updating: Option<u64>,
}
impl<'a> Gate<'a> {
    fn begin(&mut self, next: u64) -> bool {
        if self.updating.is_some() || next <= self.live.latest {
            return false;
        }
        let Some(seq) = self.seq.checked_add(1) else {
            return false;
        };
        self.seq = seq;
        self.updating = Some(next);
        true
    }
    fn finish(&mut self, version: u64, confirmed: bool) -> bool {
        let (rev, rows, inv) = self.live.lists;
        if !confirmed
            || self.updating != Some(version)
            || rev != version
            || self.live.latest != version
            || self.live.birth.issuer_serial != version
            || !complete(version, rows, Some(inv))
        {
            return false;
        }
        let Some(seq) = self.seq.checked_add(1) else {
            return false;
        };
        self.seq = seq;
        self.updating = None;
        true
    }
    fn capture(&self) -> Option<(u64, Current<'a>)> {
        self.updating.is_none().then_some((self.seq, self.live))
    }
    fn authorize(&mut self, saved: (u64, Current<'a>), s: Submission) -> bool {
        self.updating.is_none() && confirm(&mut self.seq, &mut self.live, saved.0, saved.1, s)
    }
}

#[test]
fn start_invalidates_cached_and_blocks_inflight_reads() {
    let held = LIVE;
    let key = Ticket {
        request: 42,
        ..held
    };
    let new = Submission {
        original: Some(key),
        actor: Authority {
            grant: Grant {
                request: key,
                worker: 1,
                slot: MAX,
            },
            generation: 8,
        },
    };
    let item = |number, revision, key| Item {
        number,
        revision,
        key,
        image: initial(key),
    };
    let two = [item(0, 2, held)];
    let old_inv = Inventory {
        revision: 2,
        expected: vec![held],
    };
    let old = Current {
        lists: (2, &two, &old_inv),
        latest: 2,
        birth: Birth {
            original: key,
            issuer_serial: 2,
        },
        committed: None,
    };
    let initial_gate = Gate {
        live: old,
        seq: 10,
        updating: None,
    };
    let captured = initial_gate.capture().unwrap();
    let mut control = initial_gate;
    assert!(control.authorize(captured, new));
    assert!(!control.authorize(captured, new));
    let mut totals = [0usize; 5];
    for held_now in [true, false] {
        let incoming = if held_now {
            key
        } else {
            Ticket {
                request: 44,
                ..held
            }
        };
        let three = [item(0, 3, held), item(1, 3, incoming)];
        let inv = Inventory {
            revision: 3,
            expected: vec![held, incoming],
        };
        for path in ["LIG", "ILG"] {
            let mut gate = initial_gate;
            assert!(gate.begin(3));
            assert!(!gate.begin(4));
            for step in 0..=3 {
                if step > 0 {
                    match path.as_bytes()[step - 1] {
                        b'L' => {
                            gate.live.lists.0 = 3;
                            gate.live.lists.1 = &three;
                        }
                        b'I' => gate.live.lists.2 = &inv,
                        b'G' => {
                            gate.live.latest = 3;
                            gate.live.birth.issuer_serial = 3;
                        }
                        _ => unreachable!(),
                    }
                }
                let mut blind = gate.live;
                let mut lagging = 10;
                let stale = confirm(&mut lagging, &mut blind, captured.0, captured.1, new);
                assert!(stale);
                // Even re-reading cannot see the update at step zero.
                let reread = classify_now(gate.live, new);
                assert_eq!(
                    reread,
                    match step {
                        0 => Finding::NewIdentity,
                        3 if held_now => Finding::KnownHold,
                        3 => Finding::NewIdentity,
                        _ => Finding::Unknown,
                    }
                );
                assert!(!gate.authorize(captured, new));
                assert!(gate.capture().is_none());
                assert!(!gate.finish(2, true));
                assert!(!gate.finish(3, false));
                if step < 3 {
                    assert!(!gate.finish(3, true));
                }
                // A stalled writer never silently returns to the readable state.
                let mut stalled = gate;
                for _ in 0..3 {
                    assert!(stalled.capture().is_none());
                    assert!(!stalled.authorize(captured, new));
                    assert!(stalled.live.committed.is_none());
                }
                totals[0] += 1;
                totals[1] += usize::from(stale);
                totals[2] += usize::from(step == 0 && reread == Finding::NewIdentity);
                println!("BEG137,{held_now},{path},{step},{reread:?},{stale},false");
            }
            let before_finish = (gate.seq, gate.live);
            assert!(gate.finish(3, true));
            assert!(!gate.authorize(captured, new));
            assert!(!gate.authorize(before_finish, new));
            let fresh = gate.capture().unwrap();
            assert_eq!(gate.authorize(fresh, new), !held_now);
            assert!(!gate.authorize(fresh, new));
            totals[3 + usize::from(held_now)] += 1;
        }
    }
    assert_eq!(totals, [16, 16, 4, 2, 2]);
    println!("SUM137 {totals:?}");
}

#[path = "untracked138.rs"]
mod untracked138;
