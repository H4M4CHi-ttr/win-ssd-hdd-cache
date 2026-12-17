//! Feed the candidate's visible calls into the existing v1 replay engine.
//! These are synthetic byte effects, not a physical durability measurement.
use super::{Accepted, Applied, Command::*, PartialError, Returned, Stamp, at, run};
use crate::{
    Outcome, ViolationCode, complete, control, discard, invalidate, io, mutation_commit, persist,
    power_loss, run_trace, trace, transfer, write,
};

fn sequence() -> Vec<Stamp> {
    // Arrival order 1,0. The first caller reports zero after one applied
    // byte. The second operation does not enter the first FLUSH frontier.
    at(
        1,
        [
            Write(1),
            Hold(1),
            Hold(0),
            Write(0),
            Written(0),
            Reclaim,
            Claim(1),
            Written(1),
            Claim(1),
            Forward(1),
            Lower(1, PartialError),
            Flush(1),
            Claim(0),
            Reply(1),
            Flushed(1, Applied),
            Claim(0),
            Forward(0),
            Lower(0, Applied),
            Reply(0),
            Flush(0),
            Flushed(0, Applied),
        ],
    )
    .to_vec()
}

fn project(through_first: bool, omit: Option<u64>) -> cache_model::replay::ReplayResult {
    let mut events = vec![write(1, 0, "42", false), write(2, 1, "43", false)];
    let mut effects = Vec::new();
    let mut closed = false;
    for (Stamp(_, cmd), result) in run(&sequence()).records {
        match (cmd, result) {
            (Hold(_), Accepted) if !closed => {
                closed = true;
                events.push(invalidate());
            }
            (Write(i), Accepted) => {
                let n = u64::from(i) + 1;
                events.push(io(n, n, "origin_write"));
            }
            (Written(i), Accepted) => {
                let n = u64::from(i) + 1;
                events.extend([
                    transfer(n, 0, 1),
                    complete(n, "ok", 1),
                    mutation_commit(n, n),
                ]);
                effects.push((n, 1));
            }
            (Claim(i), Accepted) => {
                let n = u64::from(i);
                events.push(discard(3 + n, 2 + n * 2, 2));
            }
            (Forward(i), Accepted) => {
                let n = u64::from(i) + 3;
                events.push(io(n, n, "origin_discard"));
            }
            (Lower(i, status), Accepted) => {
                let n = u64::from(i) + 3;
                let (code, reported, applied) = match status {
                    Applied => ("ok", 2, 2),
                    PartialError => ("io_error", 0, 1),
                    _ => unreachable!(),
                };
                events.extend([transfer(n, 0, applied), complete(n, code, reported)]);
                effects.push((n, applied)); // durability follows actual effects, not reported bytes
            }
            (Reply(i), Returned(_)) => {
                let n = u64::from(i) + 3;
                events.push(mutation_commit(n, n));
            }
            (Flush(i), Accepted) => {
                let n = u64::from(i) + 5;
                events.extend([control("flush_submit", n), io(n, n, "origin_flush")]);
            }
            (Flushed(i, Applied), Accepted) => {
                let n = u64::from(i) + 5;
                for (child, bytes) in effects.drain(..) {
                    if Some(child) != omit {
                        events.push(persist(child, 0, bytes));
                    }
                }
                events.extend([complete(n, "ok", 0), mutation_commit(n, n)]);
                if through_first {
                    break;
                }
            }
            _ => (),
        }
    }
    events.push(power_loss());
    run_trace(&trace("414141414141", &events))
}

#[test]
fn each_sync_requires_its_own_prefix_even_after_a_partial_error() {
    use cache_types::trace::IoStatus;
    for first in [true, false] {
        let r = project(first, None);
        assert_eq!(r.evidence().outcome, Outcome::Passed, "{:?}", r.evidence());
        let outcome = r.caller_result(4).unwrap();
        assert_eq!(
            (outcome.status(), outcome.reported()),
            (IoStatus::IoError, 0)
        );
        assert_eq!(r.caller_result(6).unwrap().status(), IoStatus::Ok);
        assert_eq!(r.caller_result(5).is_none(), first);
        let retained: Vec<_> = r
            .origin()
            .iter()
            .map(|c| c.known().then_some(c.value()))
            .collect();
        let second = first.then_some(b'A');
        assert_eq!(
            retained,
            [Some(b'B'), Some(b'C'), second, second, None, Some(b'A')]
        );
    }
    for id in 1..=4 {
        let r = project(false, Some(id));
        assert_eq!(
            r.evidence().violation.as_ref().unwrap().code,
            ViolationCode::FlushNotDurable
        );
        // Omissions of either writer or the partial discard fail at the
        // first boundary. Omitting the later discard only fails at the second.
        assert_eq!(r.caller_result(6).is_some(), id == 3);
        assert!(r.caller_result(5).is_none());
    }
}
