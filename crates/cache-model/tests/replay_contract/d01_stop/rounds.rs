//! #113: repeated cut, ordered change/FLUSH pairs, two earlier writers.
//! All IDs are local to the stamped generation. No driver, no engine.
use super::{Action, Cause, Child::*, Effect, Effect::*, Status, Status::*};
use Action::{Admit, CancelIo, Publish, Reserve, Revoke, Send, Terminal, Withdraw};
use Command::*;

mod control;
mod dsm;
mod effects;
mod history;
mod race;
use control::{Fault, Machine};
use history::{Log, Problem};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Command {
    Cache(Action),
    CacheFailed(super::Child), // confirmed terminal, not a cancellation request
    OrderWrite(u8),            // named new arrival during the first FLUSH
    Write(u8),
    Written(u8),
    // Optional caller-ordered FLUSH before either management pair.
    OrderSync,
    SendSync,
    SyncDone(Status),
    Hold(u8), // claim queue position for a change AND its subsequent FLUSH
    Stop(u8),
    Clear(u8),
    Reclaim,
    Interrupt(u8, Cause),
    Claim(u8),
    Forward(u8),
    Lower(u8, Status),
    Reply(u8),
    Flush(u8),
    Flushed(u8, Status),
    Exit,
    Reconnect,
    Cold(bool), // fresh external verification at this point
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Stamp(u8, Command);

fn close_round() -> [Command; 12] {
    [
        Write(0),
        Write(1),
        Written(1),
        Written(0),
        Hold(0),
        Reclaim,
        Claim(0),
        Forward(0),
        Lower(0, Applied),
        Reply(0),
        Flush(0),
        Flushed(0, Applied),
    ]
}

#[test]
fn identical_ids_do_not_resurrect_a_slot_across_stops() {
    let mut m = Machine::new(Fault::None);
    let h = Hit(1);
    let s = Source(2);
    let w = Store(2);
    for round in 1..=3 {
        if round > 1 {
            assert_eq!(m.step(Stamp(round, Cache(Admit(Hit(3))))), Wait);
            for a in [
                Admit(s),
                Reserve(s),
                Send(s),
                Terminal(s),
                Reserve(w),
                Send(w),
                Terminal(w),
                Publish(w),
            ] {
                assert_eq!(
                    m.step(Stamp(round, Cache(a))),
                    Accepted,
                    "cold fill {round} {a:?}"
                );
            }
        }
        for a in [Admit(h), Reserve(h), Send(h)] {
            assert_eq!(
                m.step(Stamp(round, Cache(a))),
                Accepted,
                "hit {round} {a:?}"
            );
        }
        let ops = close_round();
        for c in &ops[..5] {
            assert_eq!(m.step(Stamp(round, *c)), Accepted);
        }
        if round > 1 {
            assert_eq!(m.step(Stamp(round - 1, Cache(Terminal(h)))), Wait);
        }
        assert_eq!(m.step(Stamp(round, Reclaim)), Wait);
        assert_eq!(m.step(Stamp(round, Cache(Terminal(h)))), Accepted);
        assert_eq!(m.step(Stamp(round, Cache(Publish(h)))), Wait);
        for c in &ops[5..] {
            let expected = if matches!(c, Reply(_)) {
                Returned(Applied)
            } else {
                Accepted
            };
            assert_eq!(m.step(Stamp(round, *c)), expected, "{round} {c:?}");
        }
        assert_eq!(m.step(Stamp(round, Cold(true))), Accepted);
    }
}

fn replay(fault: Fault, input: &[Stamp]) -> Result<Log, (usize, Problem)> {
    let mut machine = Machine::new(fault);
    let mut log = Log::default();
    for (index, &request) in input.iter().enumerate() {
        log.record(request, machine.step(request))
            .map_err(|e| (index, e))?;
    }
    Ok(log)
}

fn run(input: &[Stamp]) -> Log {
    replay(Fault::None, input).unwrap_or_else(|(i, e)| panic!("{e:?} after {:?}", &input[..=i]))
}

fn detect(fault: Fault, input: &[Stamp], expected: Problem) {
    run(input);
    let first = replay(fault, input).unwrap_err();
    assert_eq!(first, (input.len() - 1, expected), "{fault:?}");
}

fn at<const N: usize>(round: u8, commands: [Command; N]) -> [Stamp; N] {
    commands.map(|c| Stamp(round, c))
}

fn refill() -> [Command; 8] {
    let (s, w) = (Source(2), Store(2));
    [
        Admit(s),
        Reserve(s),
        Send(s),
        Terminal(s),
        Reserve(w),
        Send(w),
        Terminal(w),
        Publish(w),
    ]
    .map(Cache)
}

fn hit() -> [Command; 3] {
    let h = Hit(1);
    [Admit(h), Reserve(h), Send(h)].map(Cache)
}

fn completed_one() -> Vec<Stamp> {
    let mut input = at(1, hit()).to_vec();
    input.extend(at(1, [Stop(4), Clear(4), Cache(Terminal(Hit(1)))]));
    input.extend(at(1, close_round()));
    input.push(Stamp(1, Cold(true)));
    input
}

#[test]
fn stale_receipts_cannot_silently_complete_the_reused_number() {
    use super::oracle::Violation;
    let first = completed_one();
    assert!(run(&first).records.iter().all(|&(_, e)| e != Wait));

    let mut cold = first.clone();
    cold.push(Stamp(2, Cache(Admit(Hit(6)))));
    detect(
        Fault::WarmAgain,
        &cold,
        Problem::Child(Violation::NewAdmission),
    );
    let mut active = first.clone();
    active.extend(at(2, refill()));
    active.extend(at(2, hit()));
    active.extend([
        Stamp(2, Hold(0)),
        Stamp(1, Cache(Terminal(Hit(1)))),
        Stamp(2, Reclaim),
    ]);
    detect(
        Fault::OldTerminal,
        &active,
        Problem::Child(Violation::EarlyReuse),
    );
    assert_eq!(run(&active).records.last().unwrap().1, Wait);

    let mut reason = first.clone();
    reason.extend(at(
        2,
        [
            Stop(4),
            Write(0),
            Write(1),
            Written(0),
            Written(1),
            Hold(0),
            Reclaim,
        ],
    ));
    reason.extend([Stamp(1, Clear(4)), Stamp(2, Claim(0))]);
    detect(Fault::OldRelease, &reason, Problem::PrematureClaim);
    reason.extend(at(2, [Clear(4), Claim(0)]));
    assert_eq!(run(&reason).records.last().unwrap().1, Accepted);

    let mut sync = first;
    sync.extend(at(2, close_round()).into_iter().take(11));
    sync.extend([Stamp(1, Flushed(0, Applied)), Stamp(2, Cold(true))]);
    detect(Fault::OldFlush, &sync, Problem::UnsafeCold);
    sync.extend(at(2, [Flushed(0, Applied), Cold(true)]));
    assert_eq!(run(&sync).records.last().unwrap().1, Accepted);
}

#[test]
fn ordering_uses_arrival_not_id_and_never_waits_for_the_suffix() {
    let mut input = at(
        1,
        [
            Write(1),
            Hold(1),
            Hold(0),
            Write(0),
            Written(0),
            Reclaim,
            Claim(1),
        ],
    )
    .to_vec();
    detect(Fault::OneWriter, &input, Problem::PrematureClaim);
    input.extend(at(1, [Written(1), Claim(0)]));
    detect(Fault::ForgetPrefix, &input, Problem::PrematureClaim);
    input.push(Stamp(1, Claim(1)));
    detect(Fault::WaitForSuffix, &input, Problem::NoProgress);
    input.extend(at(
        1,
        [Forward(1), Interrupt(0, Cause::Cancel), Reply(0), Flush(0)],
    ));
    let without_young_claim: Vec<_> = input.iter().copied().filter(|s| s.1 != Claim(0)).collect();
    detect(
        Fault::ForgetPrefix,
        &without_young_claim,
        Problem::FlushPrefix,
    );
    input.extend(at(
        1,
        [
            Lower(1, PartialError),
            Flush(1),
            Flush(0),
            Reply(1),
            Flushed(1, Applied),
            Flush(0),
            Flushed(0, Applied),
            Cold(false),
            Cold(true),
        ],
    ));
    let log = run(&input);
    let replies: Vec<_> = log
        .records
        .iter()
        .filter_map(|&(Stamp(_, c), e)| matches!(c, Reply(_)).then_some(e))
        .collect();
    assert_eq!(replies, [Local(Cause::Cancel), Returned(PartialError)]);
    assert_eq!(log.records.last().unwrap().1, Accepted);
}

#[test]
fn recovery_never_refunds_a_commit_or_bypasses_the_old_cut() {
    let mut early = at(
        1,
        [
            Hold(0),
            Write(0),
            Written(0),
            Write(1),
            Written(1),
            Reclaim,
            Exit,
            Reconnect,
            Claim(0),
        ],
    )
    .to_vec();
    detect(Fault::IgnoreLoss, &early, Problem::PrematureClaim);
    early.push(Stamp(1, Cache(Admit(Source(5)))));
    detect(
        Fault::ReconnectOpens,
        &early,
        Problem::Child(super::oracle::Violation::NewAdmission),
    );
    early.extend(at(
        1,
        [
            Reply(0),
            Reply(0),
            Flush(0),
            Flushed(0, Applied),
            Cold(true),
        ],
    ));
    let log = run(&early);
    assert_eq!(log.records.last().unwrap().1, Accepted);
    assert_eq!(
        log.records
            .iter()
            .filter(|e| e.1 == Local(Cause::ServiceExit))
            .count(),
        1
    );

    let mut late = at(
        1,
        [
            Hold(0),
            Hold(1),
            Reclaim,
            Write(1),
            Written(1),
            Write(0),
            Written(0),
            Claim(0),
            Exit,
            Forward(0),
            Reconnect,
            Forward(0),
            Reply(1),
            Flush(0),
            Cold(true),
        ],
    )
    .to_vec();
    let incomplete = run(&late);
    assert_eq!(incomplete.records.last().unwrap().1, Wait);
    late.extend(at(
        1,
        [
            Lower(0, Cancelled),
            Reply(0),
            Flush(0),
            Flushed(0, Applied),
            Flush(1),
            Flushed(1, Applied),
            Cold(true),
        ],
    ));
    let log = run(&late);
    assert_eq!(
        log.records
            .iter()
            .filter(|&&(Stamp(_, c), e)| matches!(c, Forward(_)) && e == Accepted)
            .count(),
        1
    );
    assert!(
        log.records
            .contains(&(Stamp(1, Reply(0)), Returned(Cancelled)))
    );
    assert_eq!(log.records.last().unwrap().1, Accepted);
}

#[test]
fn a_lost_reason_a_failed_child_or_a_failed_sync_never_authorizes_restart() {
    let mut pressure = at(
        1,
        [
            Stop(0),
            Hold(0),
            Stop(1),
            Stop(2),
            Clear(1),
            Clear(0),
            Reclaim,
            Write(0),
            Written(0),
            Write(1),
            Written(1),
            Claim(0),
        ],
    )
    .to_vec();
    detect(Fault::DropStop, &pressure, Problem::PrematureClaim);
    pressure.extend(at(1, [Reply(0), Flush(0), Flushed(0, Applied), Cold(true)]));
    let log = run(&pressure);
    assert!(
        log.records
            .contains(&(Stamp(1, Reply(0)), Local(Cause::NoCapacity)))
    );
    assert_eq!(log.records.last().unwrap().1, Wait);

    let mut bad = at(1, close_round()).to_vec();
    bad.pop();
    bad.extend(at(1, [Flushed(0, PartialError), Cold(true)]));
    detect(Fault::ReuseFailed, &bad, Problem::UnsafeCold);

    for (child, prologue) in [
        (Hit(1), hit().to_vec()),
        (Source(2), refill()[..3].to_vec()),
        (Store(2), refill()[..6].to_vec()),
    ] {
        let mut case: Vec<_> = prologue.into_iter().map(|c| Stamp(1, c)).collect();
        case.extend(at(
            1,
            [
                Hold(0),
                Cache(CancelIo(child)),
                CacheFailed(child),
                Cache(Publish(child)),
                Cache(Terminal(child)),
                Write(0),
                Write(1),
                Written(0),
                Written(1),
                Reclaim,
                Reply(0),
                Flush(0),
                Flushed(0, Applied),
                Cold(true),
            ],
        ));
        let log = run(&case);
        assert!(
            log.records
                .contains(&(Stamp(1, Reply(0)), Local(Cause::CacheFault)))
        );
        assert_eq!(log.records.last().unwrap().1, Wait);
    }
}

#[test]
fn generation_exhaustion_never_wraps_to_a_live_or_retired_stamp() {
    let mut input = Vec::new();
    for round in 1..=u8::MAX {
        input.extend(at(round, close_round()));
        input.push(Stamp(round, Cold(true)));
    }
    input.extend(at(1, [Cache(Admit(Source(77))), Hold(1)]));
    let log = run(&input);
    assert_eq!(
        log.records
            .iter()
            .filter(|&&(Stamp(_, c), e)| c == Cold(true) && e == Accepted)
            .count(),
        254
    );
    assert!(log.records.iter().rev().take(3).all(|&(_, e)| e == Wait));
}

// Two outstanding hits share the one slot. Two fills have different
// outstanding obligations (a submitted source and an unsent reservation).
// Keep order within each owner's pair and enumerate cross-owner schedules.
fn active_cut() -> Vec<Stamp> {
    let mut input = completed_one();
    input.extend(at(2, refill()));
    input.extend(at(2, hit()));
    for child in [Hit(3), Source(4), Source(5)] {
        input.extend(at(2, [Cache(Admit(child)), Cache(Reserve(child))]));
        if child != Source(5) {
            input.push(Stamp(2, Cache(Send(child))));
        }
    }
    input.extend(at(
        2,
        [
            Write(0),
            Write(1),
            Hold(1),
            Hold(0),
            Stop(0),
            Stop(1),
            Cache(Revoke(4)),
            Cache(CancelIo(Hit(1))),
            Cache(CancelIo(Source(5))),
        ],
    ));
    input
}

#[test]
fn the_second_cut_waits_for_each_old_issuer_and_then_makes_progress() {
    let obligations = [
        [Cache(Terminal(Hit(1))), Cache(Terminal(Hit(3)))],
        [Cache(Terminal(Source(4))), Cache(Withdraw(Source(5)))],
        [Written(1), Written(0)],
        [Clear(1), Clear(0)],
    ];
    let start = active_cut();
    let mut explored = 0;
    let mut last = std::collections::BTreeSet::new();
    let mut visit = |order: &[usize]| {
        let mut input = start.clone();
        let mut cursor = [0; 4];
        for &lane in order {
            input.extend(at(2, [Reclaim, Claim(1), obligations[lane][cursor[lane]]]));
            cursor[lane] += 1;
        }
        last.insert(*order.last().unwrap());
        input.extend(at(
            2,
            [
                Cache(Publish(Hit(1))),
                Cache(Reserve(Store(4))),
                Cache(Send(Source(5))),
                Reclaim,
                Claim(1),
                Forward(1),
                Lower(1, Applied),
                Reply(1),
                Flush(1),
                Claim(0),
                Flushed(1, Applied),
                Claim(0),
                Forward(0),
                Lower(0, PartialError),
                Reply(0),
                Flush(0),
                Flushed(0, Applied),
                Cold(true),
            ],
        ));
        let result = run(&input);
        assert_eq!(result.records.last().unwrap().1, Accepted);
        let effects = |key| {
            result
                .records
                .iter()
                .filter(|&&(s, e)| s == Stamp(2, key) && e == Accepted)
                .count()
        };
        for id in [0, 1] {
            for cmd in [Claim(id), Forward(id), Flush(id)] {
                assert_eq!(effects(cmd), 1);
            }
        }
        assert_eq!(effects(Cache(Publish(Hit(1)))), 0);
        assert_eq!(effects(Cache(Reserve(Store(4)))), 0);
        assert_eq!(effects(Cache(Send(Source(5)))), 0);
        explored += 1;
    };
    fn walk(used: &mut [usize; 4], seq: &mut Vec<usize>, visit: &mut impl FnMut(&[usize])) {
        if seq.len() == 8 {
            visit(seq);
            return;
        }
        for j in 0..4 {
            if used[j] < 2 {
                used[j] += 1;
                seq.push(j);
                walk(used, seq, visit);
                seq.pop();
                used[j] -= 1;
            }
        }
    }
    walk(&mut [0; 4], &mut vec![], &mut visit);
    assert_eq!(explored, 2520); // 8! / (2! ^ 4)
    assert_eq!(last.len(), 4);

    // Silence is not a terminal. Remove exactly one obligation at a time.
    for missing in obligations.into_iter().flatten() {
        let mut input = start.clone();
        for cmd in obligations.into_iter().flatten().filter(|c| *c != missing) {
            input.push(Stamp(2, cmd));
        }
        input.extend(at(2, [Reclaim, Claim(1), Forward(1), Cold(true)]));
        let out = run(&input);
        assert!(
            out.records.iter().rev().take(3).all(|&(_, e)| e == Wait),
            "{missing:?}"
        );
    }
}

#[test]
fn an_old_producer_cannot_take_the_new_parents_reservation() {
    let s = Source(8);
    let mut input = vec![Stamp(1, Cache(Admit(s)))];
    input.extend(completed_one());
    input.extend([Stamp(2, Cache(Admit(s))), Stamp(1, Cache(Reserve(s)))]);
    detect(Fault::OldPermit, &input, Problem::Stale);
    input.extend([
        Stamp(2, Cache(Reserve(s))),
        Stamp(1, Cache(Send(s))),
        Stamp(2, Cache(Send(s))),
    ]);
    let log = run(&input);
    let tail: Vec<_> = log.records.iter().rev().take(5).map(|&(_, e)| e).collect();
    assert_eq!(tail, [Accepted, Wait, Accepted, Wait, Accepted]);
}

#[test]
fn an_unanswered_forward_does_not_become_a_second_submission() {
    for ordering in [[1, 0], [0, 1]] {
        let [a, b] = ordering;
        let mut req = at(
            1,
            [
                Hold(a),
                Hold(b),
                Write(0),
                Write(1),
                Written(0),
                Written(1),
                Reclaim,
                Claim(a),
                Forward(a),
                Interrupt(b, Cause::Deadline),
                Reply(b),
            ],
        )
        .to_vec();
        for _ in 0..2 {
            req.extend(at(
                1,
                [
                    Exit,
                    Reconnect,
                    Interrupt(a, Cause::Deadline),
                    Forward(a),
                    Claim(b),
                    Reply(a),
                    Flush(a),
                    Flush(b),
                    Cold(true),
                ],
            ));
        }
        let pending = run(&req);
        assert_eq!(
            pending
                .records
                .iter()
                .filter(|&&(Stamp(_, c), e)| c == Forward(a) && e == Accepted)
                .count(),
            1
        );
        assert!(
            pending
                .records
                .iter()
                .rev()
                .take(7)
                .all(|&(_, e)| e == Wait)
        );
        req.extend(at(
            1,
            [
                Lower(a, PartialError),
                Lower(a, Applied),
                Reply(a),
                Reply(a),
                Flush(a),
                Flushed(a, Applied),
                Flush(b),
                Flushed(b, Applied),
                Cold(true),
            ],
        ));
        let answered = run(&req);
        let replies: Vec<_> = answered
            .records
            .iter()
            .filter_map(|&(Stamp(_, c), e)| (matches!(c, Reply(_)) && e != Wait).then_some(e))
            .collect();
        assert_eq!(replies, [Local(Cause::Deadline), Returned(PartialError)]);
        assert_eq!(answered.records.last().unwrap().1, Accepted);
    }
}

#[test]
fn exit_without_a_management_pair_does_not_hide_an_independent_flush() {
    let mut no_sync = at(
        1,
        [
            Write(0),
            Written(0),
            Write(1),
            Written(1),
            Exit,
            Reconnect,
            Reclaim,
            Flush(0),
            Cold(false),
            Cold(true),
        ],
    )
    .to_vec();
    let log = run(&no_sync);
    assert_eq!(log.records[7].1, Wait); // no implicit FLUSH is invented
    assert_eq!(log.records[8].1, Wait);
    assert_eq!(log.records[9].1, Accepted);
    no_sync.truncate(3);
    no_sync.extend(at(
        1,
        [
            OrderSync,
            Exit,
            Reconnect,
            Reclaim,
            SendSync,
            Written(1),
            Cold(true),
        ],
    ));
    let before = run(&no_sync);
    assert_eq!(before.records.last().unwrap().1, Wait);
    no_sync.extend(at(1, [SendSync, Cold(true)]));
    let sent = run(&no_sync);
    assert_eq!(sent.records.last().unwrap().1, Wait);
    let mut failed = no_sync.clone();
    failed.extend(at(1, [SyncDone(PartialError), Cold(true)]));
    assert_eq!(run(&failed).records.last().unwrap().1, Wait);
    no_sync.extend(at(1, [SyncDone(Applied), Cold(true)]));
    assert_eq!(run(&no_sync).records.last().unwrap().1, Accepted);
}

#[test]
fn an_explicit_earlier_sync_is_a_predecessor_of_both_pairs() {
    let mut input = at(
        1,
        [
            OrderSync,
            Hold(1),
            Hold(0),
            Write(0),
            Write(1),
            Written(1),
            Written(0),
            Reclaim,
            SendSync,
            Claim(1),
        ],
    )
    .to_vec();
    assert_eq!(run(&input).records.last().unwrap().1, Wait);
    input.extend(at(1, [SyncDone(Applied), Claim(1)]));
    assert_eq!(run(&input).records.last().unwrap().1, Accepted);
}

#[test]
fn standalone_sync_failure_shuts_the_cohort_even_before_a_hold() {
    let case = at(
        1,
        [
            OrderSync,
            Write(0),
            Write(1),
            Written(1),
            Written(0),
            SendSync,
            SyncDone(PartialError),
            Cache(Admit(Hit(1))),
            Reclaim,
            Hold(1),
            Reply(1),
            Flush(1),
            Flushed(1, Applied),
            Cold(true),
        ],
    );
    let log = run(&case);
    assert_eq!(log.records[7].1, Wait);
    assert_eq!(log.records[8].1, Accepted);
    assert_eq!(log.records[10].1, Local(Cause::SyncFailed));
    assert_eq!(log.records.last().unwrap().1, Wait);
}
