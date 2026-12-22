//! Synthetic schedules only. Hold is already established, no actual claim is committed.
use super::*;
const SENDER: u8 = 41;
const LOSS: Action = Interrupt(Cause::ServiceExit);

fn cut(c: Child) -> Vec<Action> {
    vec![
        PriorSend,
        PriorDone,
        Admit(c),
        Reserve(c),
        Send(c),
        Hold,
        Block(SENDER),
    ]
}

fn probe(prefix: &[Action], action: Action) -> Effect {
    let mut replay = prefix.to_vec();
    replay.push(action);
    let events = drive(Fault::None, &replay);
    check(events.clone()).unwrap();
    events.last().unwrap().1
}

#[test]
fn stopped_read_in_either_order() {
    for c in [Source(9), Hit(9)] {
        let t = Terminal(c);
        let r = Clear(SENDER);
        for order in [
            [t, LOSS, r],
            [t, r, LOSS],
            [r, t, LOSS],
            [LOSS, t, r],
            [LOSS, r, t],
            [r, LOSS, t],
        ] {
            let mut steps = cut(c);
            // Source doesn't lease the SSD. For a hit, probe reclaim separately.
            if c == Source(9) {
                steps.push(Reclaim);
            }
            for n in 0..=3 {
                if n > 0 {
                    steps.push(order[n - 1]);
                }
                let done = order[..n].contains(&t);
                let returned = order[..n].contains(&r);
                let lost = order[..n].contains(&LOSS);
                let events = drive(Fault::None, &steps);
                let h = check(events.clone()).unwrap();
                for (op, e) in &events {
                    assert_eq!(
                        *e,
                        if *op == LOSS {
                            Local(Cause::ServiceExit)
                        } else {
                            Accepted
                        }
                    );
                }
                assert_eq!(
                    late_source::reusable(&h),
                    done && returned,
                    "{c:?} {order:?} {n}"
                );
                assert_eq!(probe(&steps, Publish(c)), Wait);
                assert_eq!(probe(&steps, Reserve(Store(9))), Wait);
                if c == Hit(9) {
                    assert_eq!(probe(&steps, Reclaim), if done { Accepted } else { Wait });
                }
                let mut ready = steps.clone();
                if c == Hit(9) && done {
                    ready.push(Reclaim);
                }
                assert_eq!(
                    probe(&ready, Claim),
                    if done && returned && !lost {
                        Accepted
                    } else {
                        Wait
                    }
                );
            }
        }
    }
}

#[test]
fn faults_in_the_gap_are_observable() {
    for (child, fault, op, violation) in [
        (
            Hit(9),
            Fault::KeepResult,
            Publish(Hit(9)),
            Violation::OldResult,
        ),
        (
            Source(9),
            Fault::ReviveSource,
            Reserve(Store(9)),
            Violation::LateReservation,
        ),
        (
            Hit(9),
            Fault::ReleaseLiveSlot,
            Reclaim,
            Violation::EarlyReuse,
        ),
    ] {
        let mut prefix = cut(child);
        if op != Reclaim {
            prefix.push(Terminal(child));
        }
        let i = prefix.len();
        prefix.push(op);
        assert_eq!(check(drive(fault, &prefix)).unwrap_err(), (i, violation));
    }
}

#[test]
fn warm_hit_can_publish_before_the_stop() {
    let c = Hit(9);
    let mut prefix = cut(c);
    prefix.truncate(5);
    prefix.push(Terminal(c));
    assert_eq!(probe(&prefix, Publish(c)), Accepted);
}
