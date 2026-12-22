//! One takeover in a live gate. Publication is closed. No process restart.
//! Epoch validation, a gate operation and its shared cursor advance form
//! one model step. Worker acknowledgement is deliberately outside it.
use super::*;

#[derive(Clone, Copy, PartialEq, Debug)]
struct Ticket {
    epoch: u8,
    cursor: usize,
}

struct Registrar {
    r: Run,
    snapshot: BTreeSet<u8>,
    installed: BTreeSet<u8>,
    plan: Vec<Op>,
    next: Ticket,
}

impl Registrar {
    fn new() -> Self {
        let mut r = start(false, Fault::None, 2);
        r.accept(&[Hold, Block(GUARD), Reclaim]);
        let snapshot = r.owners.clone();
        let plan = snapshot
            .iter()
            .flat_map(|&id| [Install(id), Reconcile(id)])
            .chain([Done])
            .collect();
        Self {
            r,
            snapshot,
            plan,
            installed: BTreeSet::new(),
            next: Ticket {
                epoch: 1,
                cursor: 0,
            },
        }
    }
    fn takeover(&mut self, expected: u8) -> bool {
        if self.next.epoch != expected || self.next.cursor == self.plan.len() {
            return false;
        }
        self.next.epoch = self.next.epoch.checked_add(1).unwrap();
        true
    }
    fn commit(&mut self, t: Ticket) -> bool {
        if self.next != t || t.cursor >= self.plan.len() {
            return false;
        }
        advance(
            &mut self.r,
            &self.snapshot,
            &mut self.installed,
            self.plan[t.cursor],
            Mode::Checked,
        );
        self.next.cursor += 1;
        true
    }
    fn deliver(&mut self, id: u8) {
        advance(
            &mut self.r,
            &self.snapshot,
            &mut self.installed,
            Return(id),
            Mode::Checked,
        );
    }
}

#[test]
fn take_over_at_each_boundary() {
    // Five registration effects, two independent deliveries. Interrupt at
    // every boundary before Done, including between a delivery and reconciliation.
    let mut schedules = 0;
    for [x, y] in [[9, 10], [10, 9]] {
        for i in 0..6 {
            for j in i + 1..7 {
                let mut plan = vec![Install(9), Reconcile(9), Install(10), Reconcile(10), Done];
                plan.insert(i, Return(x));
                plan.insert(j, Return(y));
                for cut in 0..=plan.iter().position(|op| *op == Done).unwrap() {
                    let mut g = Registrar::new();
                    schedules += 1;
                    let mut stale = None;
                    for (pos, &op) in plan.iter().enumerate() {
                        if pos == cut {
                            stale = Some(g.next);
                            assert!(g.takeover(1));
                            assert!(!g.takeover(1)); // competing successor
                        }
                        if let Some(old) = stale {
                            let n = g.r.inner.len();
                            assert!(!g.commit(old));
                            assert_eq!(g.r.inner.len(), n);
                        }
                        assert_eq!(g.r.step(Step(Claim)), Wait);
                        assert_eq!(g.r.step(Step(Forward)), Wait);
                        if let Return(id) = op {
                            g.deliver(id);
                        } else {
                            let ticket = g.next;
                            assert_eq!(g.plan[ticket.cursor], op);
                            assert!(g.commit(ticket));
                            assert!(!g.commit(ticket)); // acknowledgement lost
                        }
                    }
                    assert!(!g.takeover(2));
                    assert!(!g.commit(stale.unwrap()));
                    for id in [9, 10, GUARD] {
                        for action in [Block(id), Clear(id)] {
                            let attempts: Vec<_> =
                                g.r.inner
                                    .iter()
                                    .filter(|v| v.0 == action)
                                    .map(|v| v.1)
                                    .collect();
                            assert_eq!(attempts, [Accepted]);
                        }
                    }
                    g.r.accept(&[Claim, Forward]);
                    assert_eq!(g.r.step(Step(Forward)), Wait);
                    assert_eq!(g.r.step(Step(Flush)), Wait);
                    g.r.accept(&[Lower(Status::Applied)]);
                    assert_eq!(g.r.step(Step(Reply)), Returned(Status::Applied));
                    g.r.accept(&[Flush, Flushed, Reopen(true)]);
                    assert_eq!(first_early(&g.r.visible), None);
                    check(g.r.inner).unwrap();
                }
            }
        }
    }
    assert_eq!(schedules, 280);
}

#[test]
fn skipping_reconciliation_leaves_a_permanent_block() {
    let mut g = Registrar::new();
    g.deliver(9);
    assert!(g.commit(g.next)); // stale snapshot registered 9
    assert!(g.takeover(1));
    g.next.cursor += 1; // mutant loses Reconcile(9)
    g.deliver(10);
    while g.commit(g.next) {}
    assert!(g.r.owners.is_empty());
    assert_eq!(g.installed, BTreeSet::from([9]));
    assert_eq!(g.r.step(Step(Claim)), Wait);
    assert_eq!(g.r.step(Step(Forward)), Wait);
    // No remaining producer or registrar can wake this schedule.
    assert!(!g.takeover(2));
}

#[test]
fn replay_after_final_release_is_not_a_second_release() {
    let mut g = Registrar::new();
    for _ in 0..4 {
        assert!(g.commit(g.next));
    }
    let old = g.next;
    assert!(g.takeover(1));
    assert!(g.commit(g.next));
    assert!(!g.commit(old));
    // A deliberately unguarded retry reaches the gate and is rejected.
    assert_eq!(g.r.step(Step(Clear(GUARD))), Wait);
    assert_eq!(g.r.step(Step(Claim)), Wait);
    check(g.r.inner).unwrap();
}

mod split_cursor;
