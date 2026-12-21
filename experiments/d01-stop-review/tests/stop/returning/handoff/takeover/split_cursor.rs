//! One surviving gate, unique blocker IDs. A worker can stop after any
//! effect but before cursor publication. No use of the oracle log for recovery.
use super::*;

fn satisfied(g: &Registrar, op: Op) -> bool {
    let state = |id| g.r.gate.blocker_state(id);
    match op {
        Install(id) => {
            state(id) == Some(true) || (state(id) == Some(false) && !g.r.owners.contains(&id))
        }
        Reconcile(id) => state(id) == Some(g.r.owners.contains(&id)),
        Done => state(GUARD) == Some(false),
        Return(_) => unreachable!(),
    }
}

fn ensure(g: &mut Registrar, t: Ticket) -> bool {
    if t != g.next || t.cursor >= g.plan.len() {
        return false;
    }
    let op = g.plan[t.cursor];
    if satisfied(g, op) {
        return true;
    }
    match op {
        Install(id) if g.r.gate.blocker_state(id).is_none() => g.r.accept(&[Block(id)]),
        Reconcile(id) if !g.r.owners.contains(&id) && g.r.gate.blocker_state(id) == Some(true) => {
            g.r.accept(&[Clear(id)])
        }
        Done if g.r.gate.blocker_state(GUARD) == Some(true) => g.r.accept(&[Clear(GUARD)]),
        _ => return false,
    }
    satisfied(g, op)
}

fn acknowledge(g: &mut Registrar, t: Ticket) -> bool {
    if t != g.next || t.cursor >= g.plan.len() || !satisfied(g, g.plan[t.cursor]) {
        return false;
    }
    g.next.cursor += 1;
    true
}

// In this variant the gate map is authoritative even on the delivery path.
fn deliver(g: &mut Registrar, id: u8) {
    assert_eq!(g.r.step(ReturnedToCaller(id)), Accepted);
    if g.r.gate.blocker_state(id) == Some(true) {
        g.r.accept(&[Clear(id)]);
    }
}

#[test]
fn recover_between_effect_and_cursor() {
    let mut total = 0;
    for interrupted in 0..5 {
        for [x, y] in [[9, 10], [10, 9]] {
            for i in 0..7 {
                for j in i + 1..8 {
                    let mut g = Registrar::new();
                    let mut old = None;
                    // Five steps plus one successor resuming the interrupted step.
                    let mut operation = 0;
                    let mut done = false;
                    let mut deliveries = 0;
                    for pos in 0..8 {
                        if !(done && deliveries == 2) {
                            assert_eq!(g.r.step(Step(Claim)), Wait);
                            assert_eq!(g.r.step(Step(Forward)), Wait);
                        }
                        if pos == i || pos == j {
                            deliver(&mut g, if pos == i { x } else { y });
                            deliveries += 1;
                            continue;
                        }
                        let t = g.next;
                        if operation == interrupted {
                            assert!(ensure(&mut g, t));
                            old = Some(t);
                            assert!(g.takeover(t.epoch));
                        } else {
                            if let Some(stale) = old {
                                assert!(!acknowledge(&mut g, stale));
                                assert!(!ensure(&mut g, stale));
                            }
                            assert!(ensure(&mut g, t));
                            assert!(acknowledge(&mut g, t));
                            assert!(!acknowledge(&mut g, t));
                        }
                        if t.cursor == 4 {
                            done = true;
                        }
                        operation += 1;
                    }
                    assert_eq!(g.next.cursor, 5);
                    assert_eq!(g.next.epoch, 2);
                    for id in [9, 10, GUARD] {
                        for op in [Block(id), Clear(id)] {
                            let effects: Vec<_> =
                                g.r.inner
                                    .iter()
                                    .filter(|v| v.0 == op)
                                    .map(|v| v.1)
                                    .collect();
                            assert_eq!(effects, [Accepted]);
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
                    total += 1;
                }
            }
        }
    }
    assert_eq!(total, 280);
}

#[test]
fn identical_cursor_does_not_prove_effect() {
    for applied in [false, true] {
        let mut g = Registrar::new();
        let old = g.next;
        if applied {
            assert!(ensure(&mut g, old));
        }
        assert!(g.takeover(1));
        let t = g.next;
        assert_eq!(t.cursor, 0);
        assert_eq!(acknowledge(&mut g, t), applied);
        if !applied {
            assert!(ensure(&mut g, t));
            assert!(acknowledge(&mut g, t));
        }
        assert_eq!(g.next.cursor, 1);
    }
}

#[test]
fn completed_and_released_is_not_never_installed() {
    let mut g = Registrar::new();
    let t = g.next;
    assert!(ensure(&mut g, t));
    deliver(&mut g, 9);
    assert!(g.takeover(1));
    let next = g.next;
    let prior = g.r.inner.len();
    assert!(ensure(&mut g, next));
    assert_eq!(g.r.inner.len(), prior);
    assert!(acknowledge(&mut g, next));
    // A blind retry on that same cursor would get Wait, with no future
    // delivery for this ID to wake it up.
    assert_eq!(g.r.step(Step(Block(9))), Wait);
}

#[test]
fn final_release_can_precede_cursor_and_transfer_is_not_reissued() {
    let mut g = Registrar::new();
    for _ in 0..4 {
        let t = g.next;
        assert!(ensure(&mut g, t));
        assert!(acknowledge(&mut g, t));
    }
    deliver(&mut g, 9);
    deliver(&mut g, 10);
    let old = g.next;
    assert!(!acknowledge(&mut g, old));
    assert!(ensure(&mut g, old));
    g.r.accept(&[Claim, Forward]);
    assert!(g.takeover(1));
    let successor = g.next;
    let prior = g.r.inner.len();
    assert!(!acknowledge(&mut g, old));
    assert!(ensure(&mut g, successor));
    assert!(acknowledge(&mut g, successor));
    assert_eq!(g.r.inner.len(), prior);
    assert_eq!(g.r.step(Step(Claim)), Wait);
    assert_eq!(g.r.step(Step(Forward)), Wait);
    g.r.accept(&[Lower(Status::Applied)]);
    assert_eq!(g.r.step(Step(Reply)), Returned(Status::Applied));
    g.r.accept(&[Flush, Flushed, Reopen(true)]);
    check(g.r.inner).unwrap();
}

mod generation;
