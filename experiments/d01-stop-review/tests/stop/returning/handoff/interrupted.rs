//! Registration is owned by the gate even after the change requester disappears.
//! Serialized host actions; the registrar itself still runs to completion.
use super::*;
use Cause::{Cancel, Deadline, ServiceExit};
#[derive(Debug, Clone, Copy, PartialEq)]
enum Policy {
    Keep,
    ReleaseGuard,
    ForgetOwners,
}
#[derive(Debug, PartialEq)]
enum Error {
    EarlyRestart,
    LostReturn,
    Stalled,
}

fn run(plan: &[Op], cut: usize, why: Cause, policy: Policy) -> Result<(), Error> {
    assert!(!plan[..cut].contains(&Done));
    let mut r = start(false, Fault::None, 2);
    r.accept(&[Hold, Block(GUARD)]);
    let snapshot = r.owners.clone();
    let mut installed = BTreeSet::new();
    r.accept(&[Reclaim]);
    for i in 0..=plan.len() {
        if i == cut {
            assert_eq!(r.step(Step(Interrupt(why))), Local(why));
            assert_eq!(r.step(Step(Interrupt(why))), Wait);
            // Local completion resolves the unsent change. FLUSH may now
            // complete independently of private READ result delivery.
            r.accept(&[Flush, Flushed]);
            match policy {
                Policy::ReleaseGuard => r.accept(&[Clear(GUARD)]),
                Policy::ForgetOwners => r.owners.clear(),
                Policy::Keep => {}
            }
        }
        for a in [Claim, Forward, Reply, Flush] {
            assert_eq!(r.step(Step(a)), Wait);
        }
        if i >= cut {
            assert_eq!(r.step(Step(Reopen(false))), Wait);
            let actual = r.step(Step(Reopen(true)));
            let ready = why != ServiceExit
                && [Done, Return(9), Return(10)]
                    .iter()
                    .all(|op| plan[..i].contains(op));
            match (ready, actual) {
                (false, Accepted) => return Err(Error::EarlyRestart),
                (true, Wait) => return Err(Error::Stalled),
                (true, Accepted) | (false, Wait) => {}
                _ => panic!("invalid reopen"),
            }
        }
        if i == plan.len() {
            break;
        }
        if let Return(id) = plan[i] {
            // Check the actual return acknowledgement even when service loss
            // independently forbids every restart, masking a missing owner.
            if r.step(ReturnedToCaller(id)) != Accepted {
                return Err(Error::LostReturn);
            }
            release(&mut r, &mut installed, id);
            assert_eq!(r.step(ReturnedToCaller(id)), Wait);
        } else {
            advance(&mut r, &snapshot, &mut installed, plan[i], Mode::Checked);
        }
    }
    assert_eq!(
        r.visible
            .iter()
            .filter(|(_, e)| matches!(e, Local(_)))
            .count(),
        1
    );
    for id in [9, 10, GUARD] {
        assert_eq!(
            r.inner
                .iter()
                .filter(|&&pair| pair == (Clear(id), Accepted))
                .count(),
            1
        );
    }
    check(r.inner).unwrap();
    Ok(())
}

#[test]
fn interrupted_registration() {
    for [a, b] in [[9, 10], [10, 9]] {
        for [x, y] in [[9, 10], [10, 9]] {
            for i in 0..6 {
                for j in i + 1..7 {
                    let mut plan = vec![Install(a), Reconcile(a), Install(b), Reconcile(b), Done];
                    plan.insert(i, Return(x));
                    plan.insert(j, Return(y));
                    for cut in 0..=plan.iter().position(|&op| op == Done).unwrap() {
                        for why in [Cancel, Deadline, ServiceExit] {
                            assert_eq!(
                                run(&plan, cut, why, Policy::Keep),
                                Ok(()),
                                "{plan:?} {cut} {why:?}"
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn detect_dropped_registration_and_hidden_owner_loss() {
    let plan = [
        Install(9),
        Return(9),
        Reconcile(9),
        Install(10),
        Reconcile(10),
        Done,
        Return(10),
    ];
    for why in [Cancel, Deadline] {
        assert_eq!(
            run(&plan, 3, why, Policy::ReleaseGuard),
            Err(Error::EarlyRestart)
        );
    }
    for why in [Cancel, Deadline, ServiceExit] {
        let expected = if why == ServiceExit {
            Error::LostReturn
        } else {
            Error::EarlyRestart
        };
        assert_eq!(run(&plan, 4, why, Policy::ForgetOwners), Err(expected));
        assert_eq!(
            run(&plan, 5, why, Policy::ForgetOwners),
            Err(Error::LostReturn)
        );
    }
}
