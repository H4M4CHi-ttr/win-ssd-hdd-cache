//! Synthetic callback ownership in one surviving host. A token is a retained
//! object, never an address on the wire. No service process or device involved.
use super::*;
use std::rc::Rc;

#[derive(Default)]
struct Service {
    last: u64,
}

struct Session {
    owner: Rc<()>,
    cycle: Cycle,
}

#[derive(Clone)]
struct Completion {
    owner: Rc<()>,
    receipt: Receipt,
}

impl Session {
    fn begin(service: &mut Service) -> Self {
        Self {
            owner: Rc::new(()),
            cycle: Cycle::begin(&mut service.last).unwrap(),
        }
    }
    fn issue(&self, id: u8) -> Completion {
        Completion {
            owner: self.owner.clone(),
            receipt: self.cycle.receipt(id),
        }
    }
    fn notify(&mut self, msg: &Completion) -> bool {
        Rc::ptr_eq(&self.owner, &msg.owner) && self.cycle.notify(msg.receipt)
    }
}

// The old model remains closed. Finish only its outstanding deliveries.
// A later fixture tests identity isolation, not production admission.
fn reset(service: &mut Service, cut: usize) -> [Completion; 2] {
    let mut old = Session::begin(service);
    let saved = [old.issue(9), old.issue(10)];
    for n in 0..cut {
        old.cycle.phase(n);
    }
    let exit = Cause::ServiceExit;
    assert_eq!(old.cycle.g.r.step(Step(Interrupt(exit))), Local(exit));
    *service = Service::default();
    old.cycle.g.r.accept(&[Flush, Flushed]);
    for n in cut..10 {
        old.cycle.phase(n);
    }
    for msg in &saved {
        assert!(old.notify(msg));
        assert!(!old.notify(msg));
    }
    let r = &mut old.cycle.g.r;
    assert!(r.owners.is_empty());
    for a in [Claim, Forward, Reopen(true)] {
        assert_eq!(r.step(Step(a)), Wait);
    }
    check(std::mem::take(&mut r.inner)).unwrap();
    saved
}

#[test]
fn counter_reset_alone_aliases_old_and_new_returns() {
    let mut svc = Service::default();
    let old = reset(&mut svc, 5);
    let mut new = Session::begin(&mut svc);
    for n in 0..10 {
        new.cycle.phase(n);
    }
    // Fault: stripping the callback owner makes both numeric pairs match.
    for msg in &old {
        assert!(new.cycle.notify(msg.receipt));
    }
    new.cycle.g.r.accept(&[Claim, Forward]);
    check(new.cycle.g.r.inner).unwrap();
}

#[test]
fn retired_callbacks_cannot_complete_new_returns() {
    for exit in 0..=10 {
        let mut svc = Service::default();
        let old = reset(&mut svc, exit);
        let older_copy = old[0].clone();
        let previous = reset(&mut svc, 10 - exit);
        for cut in 0..=10 {
            for id in [9, 10] {
                let mut new = Session::begin(&mut svc);
                let current = new.issue(id);
                let peer = new.issue(if id == 9 { 10 } else { 9 });
                for n in 0..cut {
                    new.cycle.phase(n);
                }
                let before = (new.cycle.g.r.inner.len(), new.cycle.g.r.visible.len());
                for msg in old.iter().chain(&previous).chain([&older_copy]) {
                    assert_eq!(msg.receipt.generation, current.receipt.generation);
                    assert!(!new.notify(msg), "exit={exit}, cut={cut}, id={id}");
                }
                assert_eq!(
                    before,
                    (new.cycle.g.r.inner.len(), new.cycle.g.r.visible.len())
                );
                for n in cut..10 {
                    new.cycle.phase(n);
                }
                assert!(new.notify(&peer));
                for msg in &old {
                    assert!(!new.notify(msg));
                }
                assert_eq!(new.cycle.g.r.gate.blocker_state(id), Some(true));
                assert_eq!(new.cycle.g.r.step(Step(Claim)), Wait);
                assert_eq!(new.cycle.g.r.step(Step(Forward)), Wait);
                assert!(new.notify(&current));
                assert!(!new.notify(&current));
                new.cycle.finish();
                svc = Service::default();
            }
        }
    }
}

mod restart;
