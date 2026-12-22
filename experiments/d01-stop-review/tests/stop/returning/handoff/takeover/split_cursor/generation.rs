//! Synthetic return notifications across single-cut fixtures. The allocator
//! survives retirement. The old gate, log and cleared entries do not.
use super::*;

#[derive(Clone, Copy, Debug)]
struct Receipt {
    generation: u64,
    id: u8,
}

struct Cycle {
    generation: u64,
    g: Registrar,
}

impl Cycle {
    fn begin(last: &mut u64) -> Option<Self> {
        *last = last.checked_add(1)?;
        Some(Self {
            generation: *last,
            g: Registrar::new(),
        })
    }
    // Capture identity at issuance, never reconstruct it on arrival.
    fn receipt(&self, id: u8) -> Receipt {
        assert!(self.g.snapshot.contains(&id));
        Receipt {
            generation: self.generation,
            id,
        }
    }
    fn notify(&mut self, msg: Receipt) -> bool {
        if msg.generation != self.generation || !self.g.r.owners.contains(&msg.id) {
            return false;
        }
        deliver(&mut self.g, msg.id);
        true
    }
    fn phase(&mut self, n: usize) {
        let t = self.g.next;
        assert_eq!(t.cursor, n / 2);
        if n.is_multiple_of(2) {
            assert!(ensure(&mut self.g, t));
        } else {
            assert!(acknowledge(&mut self.g, t));
        }
    }
    fn finish(mut self) {
        assert_eq!(self.g.next.cursor, self.g.plan.len());
        assert!(self.g.r.owners.is_empty());
        self.g.r.accept(&[Claim, Forward]);
        assert_eq!(self.g.r.step(Step(Forward)), Wait);
        self.g.r.accept(&[Lower(Status::Applied)]);
        assert_eq!(self.g.r.step(Step(Reply)), Returned(Status::Applied));
        self.g.r.accept(&[Flush, Flushed, Reopen(true)]);
        for id in [9, 10, GUARD] {
            assert_eq!(self.g.r.gate.blocker_state(id), Some(false));
            assert_eq!(
                self.g.r.inner.iter().filter(|e| e.0 == Clear(id)).count(),
                1
            );
        }
        check(self.g.r.inner).unwrap();
    }
}

fn retire(last: &mut u64) -> [Receipt; 2] {
    let mut c = Cycle::begin(last).unwrap();
    let original = [c.receipt(9), c.receipt(10)];
    for n in 0..10 {
        c.phase(n);
    }
    for msg in original {
        assert!(c.notify(msg));
    }
    c.finish();
    original
}

#[test]
fn delayed_returns_after_history_disposal() {
    for cut in 0..=10 {
        for id in [9, 10] {
            let mut last = 0;
            let oldest = retire(&mut last);
            let previous = retire(&mut last);
            let mut c = Cycle::begin(&mut last).unwrap();
            let current = c.receipt(id);
            let peer = c.receipt(19 - id);
            assert_eq!(c.g.r.gate.blocker_state(id), None);
            for n in 0..cut {
                c.phase(n);
            }
            let before = (c.g.r.visible.len(), c.g.r.inner.len(), c.g.r.owners.clone());
            for msg in oldest.into_iter().chain(previous).chain(oldest) {
                assert!(!c.notify(msg), "cut {cut}, {msg:?}");
            }
            assert_eq!(
                before,
                (c.g.r.visible.len(), c.g.r.inner.len(), c.g.r.owners.clone())
            );
            for n in cut..10 {
                c.phase(n);
            }
            assert!(c.notify(peer));
            assert!(!c.notify(peer));
            assert_eq!(c.g.r.gate.blocker_state(id), Some(true));
            assert_eq!(c.g.r.step(Step(Claim)), Wait);
            assert_eq!(c.g.r.step(Step(Forward)), Wait);
            assert!(c.notify(current));
            assert!(!c.notify(current));
            c.finish();
        }
    }
}

#[test]
fn id_only_can_release_a_different_return() {
    let mut last = 0;
    let old = retire(&mut last);
    let mut c = Cycle::begin(&mut last).unwrap();
    for n in 0..10 {
        c.phase(n);
    }
    let peer = c.receipt(10);
    assert!(c.notify(peer));
    assert_eq!(c.g.r.step(Step(Claim)), Wait);
    assert_ne!(old[0].generation, c.generation);
    // Fault: route by ID only. The old oracle sees two plausible returns.
    deliver(&mut c.g, old[0].id);
    c.g.r.accept(&[Claim, Forward]);
    check(c.g.r.inner).unwrap();
}

#[test]
fn allocator_never_wraps_into_a_previous_generation() {
    let mut last = u64::MAX;
    assert!(Cycle::begin(&mut last).is_none());
    assert_eq!(last, u64::MAX);
}

mod session;
