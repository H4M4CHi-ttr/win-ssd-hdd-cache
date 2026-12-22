//! Deterministic host interleaving, one completed hit. No physical data movement.
//! Reads of eligibility are speculative. Only the final commit is observable.
use super::*;

#[derive(Clone, Copy, Debug)]
enum Policy {
    Cached,
    SeparateRecheck,
    CommitUnderGate,
}

const HIT: Child = Hit(9);
const PUB: Action = Publish(HIT);

// Replay a private snapshot so even a positive check cannot consume publication.
fn eligible(prefix: &[Action]) -> bool {
    let mut snapshot = Gate::new(Fault::None);
    for &op in prefix {
        snapshot.step(op);
    }
    snapshot.step(PUB) == Accepted
}

fn schedule(policy: Policy, stop: Action, cut: usize) -> (bool, bool, Vec<(Action, Effect)>) {
    let mut prefix = vec![
        PriorSend,
        PriorDone,
        Admit(HIT),
        Reserve(HIT),
        Send(HIT),
        Terminal(HIT),
    ];
    if cut == 0 {
        prefix.push(stop);
    }
    let first = eligible(&prefix);
    if cut == 1 {
        prefix.push(stop);
    }
    let second = eligible(&prefix);
    if cut == 2 {
        prefix.push(stop);
    }
    let mut gate = Gate::new(Fault::None);
    let mut events: Vec<_> = prefix.iter().map(|&op| (op, gate.step(op))).collect();
    // Faults expose the old result using a previously sampled decision.
    // A real commit must consume the live permission in the same step.
    let effect = match policy {
        Policy::Cached if first => Accepted,
        Policy::SeparateRecheck if first && second => Accepted,
        Policy::CommitUnderGate if first => gate.step(PUB),
        _ => Wait,
    };
    events.push((PUB, effect));
    if cut == 3 {
        events.push((stop, gate.step(stop)));
    }
    if matches!(policy, Policy::CommitUnderGate) {
        events.push((PUB, gate.step(PUB)));
    }
    (first, second, events)
}

#[test]
fn commit_at_the_stop_boundary() {
    for stop in [Hold, Block(41), Interrupt(Cause::ServiceExit)] {
        for cut in 0..=3 {
            let (first, second, events) = schedule(Policy::CommitUnderGate, stop, cut);
            assert_eq!((first, second), (cut > 0, cut > 1));
            let history = check(events).unwrap();
            let publications: Vec<_> = history
                .0
                .iter()
                .filter(|(op, _)| *op == PUB)
                .map(|v| v.1)
                .collect();
            assert_eq!(publications, [if cut == 3 { Accepted } else { Wait }, Wait]);
        }
    }
}

#[test]
fn detect_first_stale_commit_even_after_a_separate_recheck() {
    for stop in [Hold, Block(41), Interrupt(Cause::ServiceExit)] {
        for policy in [Policy::Cached, Policy::SeparateRecheck] {
            for cut in 0..=3 {
                let (_, _, events) = schedule(policy, stop, cut);
                let index = events.iter().position(|v| v.0 == PUB).unwrap();
                let stale = cut == 2 || (cut == 1 && matches!(policy, Policy::Cached));
                if stale {
                    assert_eq!(check(events).unwrap_err(), (index, Violation::OldResult));
                } else {
                    assert_eq!(events[index].1, if cut == 3 { Accepted } else { Wait });
                    check(events).unwrap();
                }
            }
        }
    }
}
