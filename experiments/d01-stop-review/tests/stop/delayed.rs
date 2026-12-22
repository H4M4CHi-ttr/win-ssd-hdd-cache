//! Synthetic schedules. Publish is the logical commitment, not a byte copy.
use super::*;

const OLD: Child = Hit(9);
const SENDER: u8 = 41;

fn completed() -> Vec<Action> {
    vec![
        PriorSend,
        PriorDone,
        Admit(OLD),
        Reserve(OLD),
        Send(OLD),
        Terminal(OLD),
    ]
}

fn run_boundary(candidate: Fault) {
    // Move just the first publication attempt across each boundary. A refusal
    // on an earlier attempt must not consume the result and mask a later bug.
    let tail = [
        Hold,
        Block(SENDER),
        Reclaim,
        Clear(SENDER),
        Claim,
        Forward,
        Lower(Status::Applied),
        Reply,
        Flush,
        Flushed,
        Reopen(true),
        Admit(Source(10)),
        Reserve(Source(10)),
        Send(Source(10)),
        Terminal(Source(10)),
        Reserve(Store(10)),
        Send(Store(10)),
        Terminal(Store(10)),
        Publish(Store(10)),
        Admit(Hit(11)),
        Reserve(Hit(11)),
        Send(Hit(11)),
        Terminal(Hit(11)),
        Publish(Hit(11)),
    ];
    for pos in 0..=tail.len() {
        let mut actions = completed();
        actions.extend_from_slice(&tail[..pos]);
        let first = actions.len();
        actions.push(Publish(OLD));
        actions.extend_from_slice(&tail[pos..]);
        actions.push(Publish(OLD)); // replay even a pre-stop success
        let trace = drive(candidate, &actions);
        for (i, &(op, effect)) in trace.iter().enumerate() {
            let want = match op {
                Publish(OLD) if pos != 0 || i != first => Wait,
                Reply => Returned(Status::Applied),
                _ => Accepted,
            };
            assert_eq!(effect, want, "cut={pos} action={op:?} index={i}");
        }
        let h = check(trace).unwrap();
        assert_eq!(
            h.0.iter()
                .filter(|&&v| v == (Publish(OLD), Accepted))
                .count(),
            usize::from(pos == 0)
        );
    }
}

#[test]
fn delayed_hit_spans_stop_and_cold_reentry() {
    run_boundary(Fault::None);
}

#[test]
fn oracle_rejects_a_retained_hit_at_the_first_late_publication() {
    let mut steps = completed();
    steps.extend([Hold, Publish(OLD)]);
    let trace = drive(Fault::KeepResult, &steps);
    assert_eq!(trace.last(), Some(&(Publish(OLD), Accepted)));
    assert_eq!(
        check(trace).unwrap_err(),
        (steps.len() - 1, Violation::OldResult)
    );
}

#[test]
fn completed_source_cannot_start_a_delayed_fill() {
    let c = Source(9);
    let base = [
        PriorSend,
        PriorDone,
        Admit(c),
        Reserve(c),
        Send(c),
        Terminal(c),
    ];
    for fault in [Fault::None, Fault::KeepUnused] {
        let mut steps = base.to_vec();
        steps.extend([Hold, Reserve(Store(9))]);
        let trace = drive(fault, &steps);
        if fault == Fault::None {
            assert_eq!(trace.last(), Some(&(Reserve(Store(9)), Wait)));
            check(trace).unwrap();
        } else {
            assert_eq!(
                check(trace).unwrap_err(),
                (steps.len() - 1, Violation::LateReservation)
            );
        }
    }
    let mut control = base.to_vec();
    control.push(Reserve(Store(9)));
    let trace = drive(Fault::None, &control);
    assert!(trace.iter().all(|(_, e)| *e == Accepted));
    check(trace).unwrap();
}
