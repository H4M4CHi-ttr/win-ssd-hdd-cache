//! One stop, unique IDs. The registration guard is acquired at Hold before
//! the claim path can run. Each simulated step is serialized; no OS calls.
use super::*;
const GUARD: u8 = 250;
#[derive(Debug, Clone, Copy, PartialEq)]
enum Op {
    Install(u8),
    Reconcile(u8),
    Done,
    Return(u8),
}
use Op::*;
#[derive(Debug, Clone, Copy, PartialEq)]
enum Mode {
    Checked,
    Blind,
    NoGuard,
}
#[derive(Debug, PartialEq)]
enum Failure {
    Early,
    Stuck,
}

fn release(r: &mut Run, installed: &mut BTreeSet<u8>, id: u8) {
    if installed.remove(&id) {
        r.accept(&[Clear(id)]);
    }
}

fn simulate(plan: &[Op], mode: Mode) -> Result<(), Failure> {
    let mut r = start(false, Fault::None, 2);
    r.accept(&[Hold]);
    if mode != Mode::NoGuard {
        r.accept(&[Block(GUARD)]);
    }
    let snapshot = r.owners.clone();
    r.accept(&[Reclaim]);
    let mut installed = BTreeSet::new();
    // The independent expectation reads only the schedule, not owner or blocker state.
    for i in 0..=plan.len() {
        let seen = &plan[..i];
        let ready = [Done, Return(9), Return(10)]
            .iter()
            .all(|op| seen.contains(op));
        let claim = r.step(Step(Claim));
        if claim == Accepted && !ready {
            assert_eq!(first_early(&r.visible), Some(Claim));
            return Err(Failure::Early);
        }
        if ready {
            assert_eq!(i, plan.len());
            if claim != Accepted {
                return Err(Failure::Stuck);
            }
            r.accept(&[Forward]);
            assert_eq!(r.step(Step(Forward)), Wait);
            assert_eq!(r.step(Step(Flush)), Wait);
            r.accept(&[Lower(Status::Applied)]);
            assert_eq!(r.step(Step(Reply)), Returned(Status::Applied));
            r.accept(&[Flush, Flushed, Reopen(true)]);
            assert_eq!(first_early(&r.visible), None);
            check(r.inner).unwrap();
            return Ok(());
        }
        assert_eq!(r.step(Step(Forward)), Wait);
        assert_eq!(r.step(Step(Flush)), Wait);
        advance(&mut r, &snapshot, &mut installed, plan[i], mode);
    }
    unreachable!()
}

#[test]
fn return_during_owner_registration() {
    // Preserve the registrar's order; place both returns at every pair of positions.
    for [a, b] in [[9, 10], [10, 9]] {
        for [x, y] in [[9, 10], [10, 9]] {
            for i in 0..6 {
                for j in i + 1..7 {
                    let mut plan = vec![Install(a), Reconcile(a), Install(b), Reconcile(b), Done];
                    plan.insert(i, Return(x));
                    plan.insert(j, Return(y));
                    assert_eq!(simulate(&plan, Mode::Checked), Ok(()), "{plan:?}");
                    let pos = |op| plan.iter().position(|&v| v == op).unwrap();
                    let missed = [9, 10].iter().any(|&id| pos(Return(id)) < pos(Install(id)));
                    let expected = if missed { Err(Failure::Stuck) } else { Ok(()) };
                    assert_eq!(simulate(&plan, Mode::Blind), expected, "{plan:?}");
                }
            }
        }
    }
}

#[test]
fn separate_lost_return_from_missing_guard() {
    let plan = [
        Return(9),
        Install(9),
        Reconcile(9),
        Install(10),
        Return(10),
        Reconcile(10),
        Done,
    ];
    assert_eq!(simulate(&plan, Mode::Blind), Err(Failure::Stuck));
    assert_eq!(simulate(&plan, Mode::NoGuard), Err(Failure::Early));
}

fn advance(r: &mut Run, snapshot: &BTreeSet<u8>, installed: &mut BTreeSet<u8>, op: Op, mode: Mode) {
    match op {
        Install(id) => {
            assert!(snapshot.contains(&id) && installed.insert(id));
            r.accept(&[Block(id)]);
        }
        Reconcile(id) => {
            if mode != Mode::Blind && !r.owners.contains(&id) {
                release(r, installed, id);
            }
        }
        Return(id) => {
            assert_eq!(r.step(ReturnedToCaller(id)), Accepted);
            release(r, installed, id);
            assert_eq!(r.step(ReturnedToCaller(id)), Wait);
        }
        Done => r.accept(&[Clear(GUARD)]),
    }
}
mod interrupted;

mod takeover;
