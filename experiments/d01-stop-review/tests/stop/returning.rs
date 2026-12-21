//! Synthetic, serialized steps. Published hits use private result storage.
//! IDs 9 and 10 are never reused and reserved for return blockers in this fixture.
use super::*;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug)]
enum Event {
    Step(Action),
    ReturnedToCaller(u8),
}
use Event::*;

struct Run {
    gate: Gate,
    owners: BTreeSet<u8>,
    held: bool,
    track: bool,
    inner: Vec<(Action, Effect)>,
    visible: Vec<(Event, Effect)>,
}

impl Run {
    fn new(track: bool, fault: Fault) -> Self {
        Self {
            gate: Gate::new(fault),
            owners: BTreeSet::new(),
            held: false,
            track,
            inner: vec![],
            visible: vec![],
        }
    }

    fn apply(&mut self, a: Action) -> Effect {
        let result = self.gate.step(a);
        self.inner.push((a, result));
        result
    }

    // One model step per public call. Taking the stop snapshot and installing
    // blockers cannot interleave with a claim or a return in this experiment.
    fn step(&mut self, event: Event) -> Effect {
        let result = match event {
            Step(a) => {
                let effect = self.apply(a);
                if effect == Accepted {
                    match a {
                        Publish(Hit(id)) => assert!(self.owners.insert(id)),
                        Hold => {
                            self.held = true;
                            if self.track {
                                for id in self.owners.clone() {
                                    assert_eq!(self.apply(Block(id)), Accepted);
                                }
                            }
                        }
                        _ => {}
                    }
                }
                effect
            }
            ReturnedToCaller(id) => {
                if !self.owners.remove(&id) {
                    Wait
                } else {
                    if self.held && self.track {
                        assert_eq!(self.apply(Clear(id)), Accepted);
                    }
                    Accepted
                }
            }
        };
        self.visible.push((event, result));
        result
    }

    fn accept(&mut self, actions: &[Action]) {
        for &a in actions {
            assert_eq!(self.step(Step(a)), Accepted, "{a:?}");
        }
    }
}

// Independent of the block list and candidate state. A completed child
// and a successful Publish do not witness delivery to the caller.
fn first_early(events: &[(Event, Effect)]) -> Option<Action> {
    for (i, &(e, r)) in events.iter().enumerate() {
        if let (Step(a @ (Claim | Forward)), Accepted) = (e, r) {
            for (j, &(op, result)) in events[..i].iter().enumerate() {
                if let (Step(Publish(Hit(id))), Accepted) = (op, result) {
                    if !events[j + 1..i]
                        .iter()
                        .any(|&(x, y)| matches!(x,ReturnedToCaller(k) if k==id) && y == Accepted)
                    {
                        return Some(a);
                    }
                }
            }
        }
    }
    None
}

fn start(track: bool, fault: Fault, n: u8) -> Run {
    let mut r = Run::new(track, fault);
    r.accept(&[PriorSend, PriorDone]);
    for id in 9..9 + n {
        let c = Hit(id);
        r.accept(&[Admit(c), Reserve(c), Send(c), Terminal(c), Publish(c)]);
    }
    r
}

#[test]
fn return_before_transfer() {
    for n in [1, 2] {
        for reverse in [false, true] {
            if n == 1 && reverse {
                continue;
            }
            let mut ids: Vec<_> = (9..9 + n).collect();
            if reverse {
                ids.reverse();
            }
            for before in 0..=ids.len() {
                let mut r = start(true, Fault::None, n);
                for &id in &ids[..before] {
                    assert_eq!(r.step(ReturnedToCaller(id)), Accepted);
                }
                r.accept(&[Hold, Reclaim]);
                assert_eq!(r.step(ReturnedToCaller(77)), Wait);
                for &id in &ids[before..] {
                    assert_eq!(r.step(Step(Claim)), Wait);
                    assert_eq!(r.step(Step(Forward)), Wait);
                    assert_eq!(r.step(Step(Flush)), Wait);
                    assert_eq!(r.step(ReturnedToCaller(id)), Accepted);
                    assert_eq!(r.step(ReturnedToCaller(id)), Wait);
                }
                r.accept(&[Claim, Forward]);
                assert_eq!(r.step(Step(Forward)), Wait);
                assert_eq!(r.step(Step(Flush)), Wait);
                r.accept(&[Lower(Status::Applied)]);
                assert_eq!(r.step(Step(Reply)), Returned(Status::Applied));
                r.accept(&[Flush, Flushed, Reopen(true)]);
                assert_eq!(first_early(&r.visible), None);
                check(r.inner).unwrap();
            }
        }
    }
}

#[test]
fn premature_transfer_is_detected_with_or_without_a_recorded_blocker() {
    for (track, fault) in [(false, Fault::None), (true, Fault::FirstClear)] {
        let mut r = start(track, fault, 2);
        r.accept(&[Hold, Reclaim]);
        assert_eq!(r.step(ReturnedToCaller(10)), Accepted);
        r.accept(&[Claim, Forward]);
        assert_eq!(first_early(&r.visible), Some(Claim));
        if track {
            assert_eq!(check(r.inner).unwrap_err().1, Violation::StopOutstanding);
        } else {
            check(r.inner).unwrap();
        } // the original oracle cannot see the missing registration
    }
}

mod handoff;
