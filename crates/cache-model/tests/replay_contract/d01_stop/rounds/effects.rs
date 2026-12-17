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
    project_calls(&sequence(), through_first, omit, true)
}
fn writer_id(i: u8) -> u64 {
    match i {
        0 => 1,
        1 => 2,
        2 => 7,
        3 => 8,
        _ => unreachable!(),
    }
}
fn project_calls(
    input: &[Stamp],
    through_first: bool,
    omit: Option<u64>,
    cut_at_send: bool,
) -> cache_model::replay::ReplayResult {
    let mut events = vec![write(1, 0, "42", false), write(2, 1, "43", false)];
    let mut effects = Vec::new();
    let mut closed = false;
    let mut prefix_count = 0;
    let mut size = 6;
    for (Stamp(_, cmd), result) in run(input).records {
        match (cmd, result) {
            (Hold(_), Accepted) if !closed => {
                closed = true;
                events.push(invalidate());
            }
            (OrderWrite(i), Accepted) => {
                size = 8;
                events.push(write(
                    writer_id(i),
                    u64::from(i) + 4,
                    if i == 2 { "44" } else { "45" },
                    false,
                ));
            }
            (Write(i), Accepted) => {
                let n = writer_id(i);
                events.push(io(n, n, "origin_write"));
            }
            (Written(i), Accepted) => {
                let n = writer_id(i);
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
                prefix_count = effects.len();
                events.extend([control("flush_submit", n), io(n, n, "origin_flush")]);
            }
            (Flushed(i, Applied), Accepted) => {
                let n = u64::from(i) + 5;
                let take = if cut_at_send {
                    prefix_count
                } else {
                    effects.len()
                };
                for (child, bytes) in effects.drain(..take) {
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
    run_trace(&trace(&"41".repeat(size), &events))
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

// New writes become obligations at caller admission, not at lower send.
// The ordering here is supplied by the test, not inferred from timestamps.
fn between_pair_prefix(done: u8, late: u8) -> Vec<Stamp> {
    at(
        1,
        [
            Write(0),
            Write(1),
            Written(1),
            Hold(1),
            Written(0),
            Reclaim,
            Claim(1),
            Forward(1),
            Lower(1, PartialError),
            Reply(1),
            Flush(1),
            OrderWrite(done),
            OrderWrite(late),
            Write(done),
            Written(done),
            Hold(0),
        ],
    )
    .to_vec()
}

fn between_pairs(done: u8, late: u8) -> Vec<Stamp> {
    let mut s = between_pair_prefix(done, late);
    s.extend(at(
        1,
        [
            Interrupt(0, super::Cause::Cancel),
            Reply(0),
            Flushed(1, Applied),
            Flush(0),
            Write(late),
            Flush(0),
            Written(late),
            Flush(0),
            Flushed(0, Applied),
            Cold(true),
        ],
    ));
    s
}

#[test]
fn withdrawing_the_second_change_cannot_erase_writes_between_the_pairs() {
    use super::{Cause, Local, Wait};
    for (done, late) in [(2, 3), (3, 2)] {
        let inputs = between_pairs(done, late);
        let log = run(&inputs);
        assert!(
            log.records
                .contains(&(Stamp(1, Reply(0)), Local(Cause::Cancel)))
        );
        assert!(!log.records.contains(&(Stamp(1, Forward(0)), Accepted)));
        let decisions: Vec<_> = log
            .records
            .iter()
            .filter_map(|&(s, e)| (s.1 == Flush(0)).then_some(e))
            .collect();
        assert_eq!(decisions, [Wait, Wait, Accepted]);
        let early = inputs.iter().position(|s| s.1 == Flush(0)).unwrap();
        super::detect(
            super::Fault::IgnoreArrival(late),
            &inputs[..=early],
            super::Problem::FlushPrefix,
        );
        assert_eq!(log.records.last().unwrap().1, Accepted);
    }
}
#[test]
fn the_first_sync_need_not_persist_later_applied_bytes() {
    for (done, late) in [(2, 3), (3, 2)] {
        let input = between_pairs(done, late);
        let prefix = project_calls(&input, true, None, true);
        assert_eq!(
            prefix.evidence().outcome,
            Outcome::Passed,
            "{:?}",
            prefix.evidence()
        );
        assert_eq!(
            prefix.origin()[usize::from(done) + 4].value(),
            b'A',
            "the fixture must not persist later bytes yet"
        );
        let all = project_calls(&input, true, None, false);
        assert_eq!(all.evidence().outcome, Outcome::Passed);
        assert_ne!(all.origin()[usize::from(done) + 4].value(), b'A');
        let full = project_calls(&input, false, None, true);
        assert_eq!(
            full.evidence().outcome,
            Outcome::Passed,
            "{:?}",
            full.evidence()
        );
        assert_eq!(full.evidence().abandoned_requests, 0);
        assert!(full.caller_result(3).is_none()); // no lower M2
        assert!(full.caller_result(5).is_some());
        let bytes: Vec<_> = full
            .origin()
            .iter()
            .map(|cell| cell.known().then_some(cell.value()))
            .collect();
        assert_eq!(
            bytes,
            [
                Some(b'B'),
                Some(b'C'),
                Some(b'A'),
                Some(b'A'),
                None,
                Some(b'A'),
                Some(b'D'),
                Some(b'E')
            ]
        );
        for omitted in [7, 8] {
            let r = project_calls(&input, false, Some(omitted), true);
            assert_eq!(
                r.evidence().violation.as_ref().unwrap().code,
                ViolationCode::FlushNotDurable
            );
            assert!(r.caller_result(6).is_some()); // not part of the first frontier
            assert!(r.caller_result(5).is_none());
        }
    }
}

#[test]
fn the_later_writer_also_blocks_an_uncancelled_second_claim() {
    for (done, late) in [(2, 3), (3, 2)] {
        let mut ops = between_pair_prefix(done, late);
        ops.extend(at(1, [Flushed(1, Applied), Claim(0)]));
        super::detect(
            super::Fault::IgnoreArrival(late),
            &ops,
            super::Problem::PrematureClaim,
        );
        ops.extend(at(
            1,
            [
                Write(late),
                Claim(0),
                Written(late),
                Claim(0),
                Forward(0),
                Lower(0, Applied),
                Reply(0),
                Flush(0),
                Flushed(0, Applied),
                Cold(true),
            ],
        ));
        let outcomes = run(&ops);
        let decisions: Vec<_> = outcomes
            .records
            .iter()
            .filter_map(|&(s, e)| (s.1 == Claim(0)).then_some(e))
            .collect();
        assert_eq!(decisions, [super::Wait, super::Wait, Accepted]);
        assert_eq!(outcomes.records.last().unwrap().1, Accepted);
    }
}

#[test]
fn the_origin_replay_also_requires_an_admitted_but_unsent_writer() {
    // Separate v1 experiment at the second frontier. Test the oracle's
    // pending decisions without inventing three real device submissions.
    use crate::Decision;
    let mut e = vec![
        write(7, 0, "44", false),
        write(8, 1, "45", false),
        io(7, 7, "origin_write"),
        transfer(7, 0, 1),
        complete(7, "ok", 1),
        mutation_commit(7, 7),
        control("flush_submit", 5),
    ];
    let first = e.len();
    e.extend([io(10, 5, "origin_flush"), io(8, 8, "origin_write")]);
    let sent = e.len();
    e.extend([
        io(11, 5, "origin_flush"),
        transfer(8, 0, 1),
        complete(8, "ok", 1),
        mutation_commit(8, 8),
    ]);
    let terminal = e.len();
    e.extend([
        io(12, 5, "origin_flush"),
        persist(7, 0, 1),
        persist(8, 0, 1),
        complete(12, "ok", 0),
        mutation_commit(5, 12),
        power_loss(),
    ]);
    let r = run_trace(&trace("4141", &e));
    assert_eq!(r.evidence().outcome, Outcome::Passed, "{:?}", r.evidence());
    assert_eq!(r.decision(first), Some(Decision::Pending));
    assert_eq!(r.decision(sent), Some(Decision::Pending));
    assert_eq!(r.decision(terminal), Some(Decision::Accepted));
}
