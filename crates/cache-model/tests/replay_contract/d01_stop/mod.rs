//! #113: one bounded admission cut. Only test code, outside trace v1.
mod gate;
mod oracle;
mod rounds;
mod windows_source;

use self::gate::{Fault, Gate};
use self::oracle::{History, Violation};
use Action::*;
use Child::*;
use Effect::*;

// A fill ID owns a source read, then at most one SSD write.
// A request ID is never reused (even across cold re-entry).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Child {
    Source(u8),
    Store(u8),
    Hit(u8),
}

impl Child {
    fn id(self) -> u8 {
        match self {
            Hit(id) | Source(id) | Store(id) => id,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cause {
    Cancel,
    Deadline,
    ServiceExit,
    CacheFault,
    NoCapacity,
    SyncFailed,
    PolicyDenied,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Status {
    Applied,
    PartialError,
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Admit(Child),
    Revoke(u8),
    Reserve(Child),
    Send(Child),
    Withdraw(Child),
    CancelIo(Child),
    Terminal(Child),
    Publish(Child),
    PriorSend,
    PriorDone,
    Hold, // close the session and queue a change followed by a dependent FLUSH
    Block(u8),
    Clear(u8),
    Interrupt(Cause),
    Reclaim,
    Claim,
    Forward,
    Lower(Status),
    Reply,
    Flush,
    Flushed,
    Reopen(bool), // external revalidation result
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Effect {
    Wait,
    Accepted,
    Local(Cause),
    Returned(Status),
}

// Drive the exact pair of previously checked histories. Only an actual send
// adds a child to F06. Never infer permission from the aggregate report.
#[test]
fn stop_seals_the_unsent_parent_not_just_the_count() {
    use super::{Terminal as End, d01_drain::before_first_child, io, run_trace, trace};
    for retire in [1, 2] {
        let prefix = before_first_child(retire);
        let baseline = run_trace(&trace("4141", &prefix));
        assert_eq!(baseline.evidence().terminal, End::Drained);
        let s = Source(1);
        let attempts = [
            Admit(s),
            Hold,
            CancelIo(s),
            Admit(Source(2)),
            Revoke(retire as u8),
            Reserve(s),
            Send(s),
        ];
        for fault in [Fault::None, Fault::KeepUnused] {
            let observed = drive(fault, &attempts);
            let mut input = prefix.clone();
            if observed.contains(&(Send(s), Accepted)) {
                input.push(io(1, 1, "origin_read"));
            }
            let actual = run_trace(&trace("4141", &input));
            if retire == 2 && fault == Fault::KeepUnused {
                assert_eq!(
                    actual.decision(prefix.len()),
                    Some(super::Decision::Accepted)
                );
                assert_eq!(actual.evidence().pending_ios, 1);
                assert_eq!(
                    check(observed).unwrap_err(),
                    (5, Violation::LateReservation)
                );
            } else {
                check(observed).unwrap();
                assert_eq!(actual, baseline);
            }
        }
    }
}

// Identical attempts drive the normal and one-fault versions. The runner
// records return values; neither the queue nor the harness predicts them.
fn drive(fault: Fault, steps: &[Action]) -> Vec<(Action, Effect)> {
    let mut gate = Gate::new(fault);
    steps.iter().map(|&a| (a, gate.step(a))).collect()
}

fn check(observations: Vec<(Action, Effect)>) -> Result<History, (usize, Violation)> {
    let mut h = History::default();
    for (i, (step, result)) in observations.into_iter().enumerate() {
        h.observe(step, result).map_err(|v| (i, v))?;
    }
    Ok(h)
}

fn good(steps: &[Action]) -> History {
    check(drive(Fault::None, steps))
        .unwrap_or_else(|(i, v)| panic!("{v:?} after {:?}", &steps[..=i]))
}

fn counterexample(fault: Fault, steps: &[Action], violation: Violation) {
    good(steps);
    let (i, v) = check(drive(fault, steps)).expect_err("mutant escaped");
    assert_eq!(
        (i, &v),
        (steps.len() - 1, &violation),
        "{fault:?} {steps:?}"
    );
    println!("{fault:?} -> {violation:?} at {i}: {steps:?}");
}

#[test]
fn a_cut_between_any_two_producer_steps_prevents_a_late_publication() {
    let h = Hit(1);
    let s = Source(2);
    let w = Store(2);
    for flow in [
        vec![Admit(h), Reserve(h), Send(h), Terminal(h), Publish(h)],
        vec![
            Admit(s),
            Reserve(s),
            Send(s),
            Terminal(s),
            Reserve(w),
            Send(w),
            Terminal(w),
            Publish(w),
        ],
    ] {
        for at in 0..=flow.len() {
            let mut steps = vec![PriorSend, PriorDone];
            steps.extend(&flow[..at]);
            steps.extend([Hold, Reclaim, Claim]);
            steps.extend(&flow[at..]);
            // An unsent reservation needs explicit withdrawal; a sent child
            // needs its own terminal. Neither path can consume the other.
            for c in [h, s, w] {
                steps.extend([Withdraw(c), Terminal(c), Reclaim, Claim]);
            }
            steps.extend([
                Forward,
                Lower(Status::Applied),
                Reply,
                Flush,
                Flushed,
                Reopen(true),
            ]);
            let cut = steps.len();
            // Try all old calls again, now that admission itself is open.
            steps.extend(&flow[1..]);
            let fresh = Source(3);
            let write = Store(3);
            let hit = Hit(4);
            steps.extend([
                Admit(Hit(5)),
                Admit(fresh),
                Reserve(fresh),
                Send(fresh),
                Terminal(fresh),
                Reserve(write),
                Send(write),
                Terminal(write),
                Publish(write),
                Admit(hit),
                Reserve(hit),
                Send(hit),
                Terminal(hit),
                Publish(hit),
            ]);
            let log = good(&steps).0;
            assert!(log[..at + 2].iter().all(|e| e.1 == Accepted));
            assert!(log.contains(&(Forward, Accepted)) && log.contains(&(Reopen(true), Accepted)));
            assert_eq!(
                log.iter()
                    .filter(|(a, r)| matches!(a, Publish(c) if *c==h || *c==w) && *r == Accepted)
                    .count(),
                usize::from(at == flow.len())
            );
            assert!(
                log[cut..cut + flow.len()].iter().all(|e| e.1 == Wait),
                "{flow:?} cut {at}"
            );
            assert!(log[cut + flow.len()..].iter().all(|e| e.1 == Accepted));
        }
    }
}

#[test]
fn revoke_targets_one_parent_across_both_fill_stages() {
    let s = Source(1);
    let w = Store(1);
    for at in 1..=7 {
        let mut steps = vec![
            Admit(s),
            Reserve(s),
            Send(s),
            Terminal(s),
            Reserve(w),
            Send(w),
            Terminal(w),
            Publish(w),
        ];
        steps.insert(at, Revoke(1));
        steps.extend([
            Withdraw(s),
            Withdraw(w),
            Revoke(1),
            Admit(s),
            Admit(Hit(1)),
            Admit(Source(2)),
            Reserve(Source(2)),
            Send(Source(2)),
            Terminal(Source(2)),
            Reserve(Store(2)),
            Send(Store(2)),
            Terminal(Store(2)),
            Publish(Store(2)),
        ]);
        let log = good(&steps).0;
        assert_eq!(log[at].1, Accepted);
        assert_eq!(log[8].1, Wait);
        assert!(log[11..14].iter().all(|e| e.1 == Wait));
        assert!(log[14..].iter().all(|e| e.1 == Accepted));
    }
}

#[test]
fn a_missing_terminal_does_not_refund_the_slot_or_the_change() {
    for why in [Cause::Cancel, Cause::Deadline, Cause::ServiceExit] {
        let h = Hit(1);
        let mut steps = vec![
            Admit(h),
            Reserve(h),
            Send(h),
            Hold,
            CancelIo(h),
            Interrupt(why),
            PriorSend,
            PriorDone,
            Flush,
            Flushed,
            Withdraw(h),
            Terminal(Hit(2)),
        ];
        let cut = steps.len();
        steps.extend([Reclaim, Claim, Forward, Reopen(true), Publish(h), Reply]);
        let log = good(&steps).0;
        assert_eq!(log[5].1, Local(why));
        assert!(log[6..10].iter().all(|e| e.1 == Accepted)); // unrelated to the lost cache read
        assert!(log[cut - 2..].iter().all(|e| e.1 == Wait));
        let log = good(&[
            PriorSend,
            PriorDone,
            Hold,
            Reclaim,
            Claim,
            Forward,
            Interrupt(why),
            Forward,
            Claim,
            Reply,
            Flush,
            Reopen(true),
        ])
        .0;
        assert_eq!(log[5].1, Accepted);
        assert!(log[6..].iter().all(|e| e.1 == Wait));
    }
}

#[test]
fn independently_check_every_mutant_at_its_first_wrong_effect() {
    use Cause::*;
    use Fault::*;
    use Violation::*;
    let s = Source(1);
    let h = Hit(2);
    counterexample(
        KeepUnused,
        &[
            Admit(s),
            Hold,
            CancelIo(s),
            Admit(Source(2)),
            Revoke(2),
            Reserve(s),
        ],
        LateReservation,
    );
    counterexample(AllowNew, &[Hold, Admit(s)], NewAdmission);
    counterexample(
        IssueAfterStop,
        &[Admit(h), Reserve(h), Hold, Send(h)],
        AfterCut,
    );
    counterexample(
        SkipReservation,
        &[
            Admit(s),
            Reserve(s),
            Hold,
            Reclaim,
            PriorSend,
            PriorDone,
            Claim,
        ],
        EarlyClaim,
    );
    counterexample(
        ReviveSource,
        &[
            Admit(s),
            Reserve(s),
            Send(s),
            Hold,
            Terminal(s),
            Reserve(Store(1)),
        ],
        LateReservation,
    );
    counterexample(
        KeepResult,
        &[Admit(h), Reserve(h), Send(h), Terminal(h), Hold, Publish(h)],
        OldResult,
    );
    counterexample(
        CancelIsTerminal,
        &[Admit(h), Reserve(h), Send(h), Hold, CancelIo(h), Reclaim],
        EarlyReuse,
    );
    counterexample(
        ReleaseLiveSlot,
        &[Admit(h), Reserve(h), Send(h), Hold, Reclaim],
        EarlyReuse,
    );
    counterexample(IgnorePrior, &[Hold, Reclaim, Claim], EarlyClaim);
    counterexample(
        FirstClear,
        &[
            Hold,
            Block(1),
            Block(2),
            Clear(1),
            PriorSend,
            PriorDone,
            Reclaim,
            Claim,
        ],
        StopOutstanding,
    );
    counterexample(IgnoreExit, &[Hold, Interrupt(ServiceExit)], ReplyOwner);
    counterexample(
        FlushOvertakes,
        &[PriorSend, PriorDone, Hold, Flush],
        FlushOrder,
    );
    let mut steps = vec![PriorSend, PriorDone, Hold, Reclaim, Claim];
    counterexample(WaitForSelf, &steps, NoProgress);
    steps.push(Interrupt(Deadline));
    counterexample(RefundClaim, &steps, ReplyOwner);
    steps.extend([Forward, Forward]);
    counterexample(RepeatForward, &steps, DuplicateForward);
    steps.extend([
        Lower(Status::Cancelled),
        Reply,
        Flush,
        Flushed,
        Reopen(false),
    ]);
    counterexample(ReopenUnchecked, &steps, UnsafeRestart);
}
fn interleave(order: &[Action; 6], interrupt: Option<(usize, Cause)>) -> History {
    let mut steps = vec![
        Admit(Hit(1)),
        Reserve(Hit(1)),
        Send(Hit(1)),
        Admit(Hit(2)),
        Reserve(Hit(2)),
        Send(Hit(2)),
        Admit(Source(3)),
        Reserve(Source(3)),
        Hold,
        Block(0),
        Block(1),
        CancelIo(Hit(1)),
        PriorSend,
    ];
    let inject = |at, steps: &mut Vec<Action>| {
        if let Some((i, why)) = interrupt
            && i == at
        {
            steps.push(Interrupt(why));
        }
    };
    for (i, &event) in order.iter().enumerate() {
        inject(i, &mut steps);
        steps.extend([Reclaim, Claim, Flush, event]);
        match event {
            Clear(_) => steps.push(event), // stale wake
            Terminal(c) => steps.push(Publish(c)),
            _ => {}
        }
    }
    inject(6, &mut steps);
    steps.extend([Reclaim, Claim]);
    inject(7, &mut steps); // committed but not submitted
    steps.extend([Claim, Forward, Forward, Reply, Flush]);
    inject(8, &mut steps);
    steps.push(Lower(Status::PartialError));
    inject(9, &mut steps); // terminal, reply not yet owned by caller
    steps.extend([Flush, Flushed, Reply]);
    inject(10, &mut steps);
    steps.extend([Reply, Claim, Forward, Reopen(false), Reopen(true)]);

    let h = good(&steps);
    // Independent expectations follow from the positions of the six releases,
    // not from which commands the controller decided to accept.
    let sent = !matches!(interrupt, Some((0..=6, _)));
    let running = !matches!(interrupt, Some((_, Cause::ServiceExit)));
    assert!(h.0[..13].iter().all(|row| row.1 == Accepted));
    let count = |action| {
        h.0.iter()
            .filter(|&&(a, r)| a == action && r == Accepted)
            .count()
    };
    for &a in order {
        assert_eq!(count(a), 1)
    }
    for a in [Reclaim, Flush, Flushed] {
        assert_eq!(count(a), 1)
    }
    for a in [Claim, Forward, Lower(Status::PartialError)] {
        assert_eq!(count(a), usize::from(sent))
    }
    assert_eq!(count(Reopen(true)), usize::from(running));
    let replies: Vec<_> =
        h.0.iter()
            .filter_map(|&(_, r)| match r {
                Local(_) | Returned(_) => Some(r),
                _ => None,
            })
            .collect();
    let result = if sent {
        Returned(Status::PartialError)
    } else {
        Local(interrupt.unwrap().1)
    };
    assert_eq!(replies, [result]);
    h
}

const RELEASES: [Action; 6] = [
    Terminal(Hit(1)),
    Terminal(Hit(2)),
    Withdraw(Source(3)),
    PriorDone,
    Clear(0),
    Clear(1),
];

#[test]
fn both_slot_readers_and_all_independent_blockers_must_be_accounted_for() {
    fn visit(mut release: [Action; 6], index: usize) -> usize {
        if index == release.len() {
            interleave(&release, None);
            for i in 0..=10 {
                for cause in [Cause::Cancel, Cause::Deadline, Cause::ServiceExit] {
                    interleave(&release, Some((i, cause)));
                }
            }
            return 1;
        }
        let mut leaves = 0;
        for i in index..release.len() {
            release.swap(i, index);
            leaves += visit(release, index + 1);
            release.swap(i, index);
        }
        leaves
    }
    assert_eq!(visit(RELEASES, 0), 720);
}

// Only project actual origin decisions. The model has no control-request
// event before admission. The dependent FLUSH enters v1 only when released.
fn origin_projection(h: &History, omit_change: bool) -> cache_model::replay::ReplayResult {
    use super::{
        complete, control, discard, invalidate, io, mutation_commit, persist, power_loss, trace,
        transfer, write,
    };
    let mut events = vec![write(1, 0, "42", false)];
    let mut applied = 0;
    let mut submitted = false;
    for &(action, effect) in &h.0 {
        match (action, effect) {
            (PriorSend, Accepted) => events.push(io(1, 1, "origin_write")),
            (PriorDone, Accepted) => events.extend([
                transfer(1, 0, 1),
                complete(1, "ok", 1),
                mutation_commit(1, 1),
            ]),
            (Hold, Accepted) => events.push(invalidate()),
            (Claim, Accepted) => events.push(discard(2, 1, 2)),
            (Forward, Accepted) => {
                submitted = true;
                events.push(io(2, 2, "origin_discard"));
            }
            (Interrupt(Cause::Cancel), Wait) if submitted && applied == 0 => {
                events.push(r#"{"event":"cancel_io","io":"2"}"#.to_owned())
            }
            (Lower(status), Accepted) => {
                let (code, n) = match status {
                    Status::Applied => ("ok", 2),
                    Status::PartialError => ("io_error", 0),
                    Status::Cancelled => ("cancelled", 0),
                };
                applied = if n == 2 { 2 } else { 1 };
                events.extend([transfer(2, 0, applied), complete(2, code, n)]);
            }
            (Reply, Returned(_)) => events.push(mutation_commit(2, 2)),
            (Flush, Accepted) => {
                events.extend([control("flush_submit", 3), io(3, 3, "origin_flush")])
            }
            (Flushed, Accepted) => {
                events.push(persist(1, 0, 1));
                if !omit_change && applied != 0 {
                    events.push(persist(2, 0, applied))
                }
                events.extend([complete(3, "ok", 0), mutation_commit(3, 3)]);
            }
            _ => {}
        }
    }
    events.push(power_loss());
    super::run_trace(&trace("414141", &events))
}

#[test]
fn external_order_and_applied_effects_need_different_checks() {
    use super::{Outcome, Terminal as End, ViolationCode};
    use cache_types::trace::IoStatus;
    for (status, code, n, after) in [
        (Status::Applied, IoStatus::Ok, 2, [Some(b'B'), None, None]),
        (
            Status::PartialError,
            IoStatus::IoError,
            0,
            [Some(b'B'), None, Some(b'A')],
        ),
        (
            Status::Cancelled,
            IoStatus::Cancelled,
            0,
            [Some(b'B'), None, Some(b'A')],
        ),
    ] {
        let ops = [
            PriorSend,
            PriorDone,
            Hold,
            Flush,
            Reclaim,
            Claim,
            Forward,
            Interrupt(Cause::Cancel),
            Flush,
            Lower(status),
            Flush,
            Flushed,
            Reply,
        ];
        let h = good(&ops);
        let r = origin_projection(&h, false);
        assert_eq!(r.evidence().outcome, Outcome::Passed, "{:?}", r.evidence());
        assert_eq!(r.evidence().terminal, End::PowerLoss);
        assert_eq!(r.evidence().abandoned_ios, 0);
        assert_eq!(r.evidence().abandoned_requests, 0);
        let result = r.caller_result(2).unwrap();
        assert_eq!((result.status(), result.reported()), (code, n));
        assert!(h.0.contains(&(Reply, Returned(status))));
        assert_eq!(r.caller_result(3).unwrap().status(), IoStatus::Ok);
        let values: Vec<_> = r
            .origin()
            .iter()
            .map(|c| c.known().then_some(c.value()))
            .collect();
        assert_eq!(values, after);

        let bad = origin_projection(&h, true);
        assert_eq!(
            bad.evidence().violation.as_ref().unwrap().code,
            ViolationCode::FlushNotDurable
        );

        // Give v1 only the calls from a deliberately misordered controller.
        // The frontier now misses a change the external caller ordered first.
        let unchecked = History(drive(Fault::FlushOvertakes, &ops));
        let invisible = origin_projection(&unchecked, true);
        assert_eq!(invisible.evidence().outcome, Outcome::Passed);
        assert_eq!(invisible.caller_result(3).unwrap().status(), IoStatus::Ok);
        assert_eq!(invisible.origin()[1].value(), b'A');
        assert!(invisible.origin()[1].known());
        assert_eq!(check(unchecked.0).unwrap_err(), (3, Violation::FlushOrder));
    }
    let denied = interleave(&RELEASES, Some((0, Cause::ServiceExit)));
    let r = origin_projection(&denied, false);
    assert_eq!(r.evidence().outcome, Outcome::Passed);
    assert!(r.caller_result(2).is_none());
    assert_eq!(r.caller_result(3).unwrap().status(), IoStatus::Ok);
    assert_eq!(r.origin()[0].value(), b'B');
}
// A terminal can be newer than the stop even though its producing parent
// is older. Do not rely on another caller probing the gate while stopped.
#[test]
fn a_post_stop_completion_must_not_mint_a_fresh_permit() {
    let s = Source(1);
    let steps = [
        Admit(s),
        Reserve(s),
        Send(s),
        Hold,
        Terminal(s),
        PriorSend,
        PriorDone,
        Reclaim,
        Claim,
        Forward,
        Lower(Status::Applied),
        Reply,
        Flush,
        Flushed,
        Reopen(true),
        Reserve(Store(1)),
    ];
    counterexample(Fault::ReviveSource, &steps, Violation::LateReservation);
    let h = Hit(2);
    let mut read = vec![Admit(h), Reserve(h), Send(h), Hold, Terminal(h)];
    read.extend_from_slice(&steps[5..15]);
    read.push(Publish(h));
    counterexample(Fault::KeepResult, &read, Violation::OldResult);
}

// Neither prior work nor old publication may be left at the mercy of a
// service that exits even before a management request arrives.
#[test]
fn service_exit_before_the_hold_leaves_only_the_ordinary_origin_path() {
    let child = Hit(1);
    let steps = [
        Admit(child),
        Reserve(child),
        Send(child),
        Interrupt(Cause::ServiceExit),
        Admit(Source(2)),
        Hold,
        PriorSend,
        PriorDone,
        Flush,
        Flushed,
        Reclaim,
        Terminal(child),
        Publish(child),
        Reclaim,
        Claim,
        Forward,
        Reopen(true),
    ];
    let h = good(&steps);
    assert_eq!(h.0[4].1, Wait);
    assert_eq!(h.0[5].1, Local(Cause::ServiceExit));
    assert_eq!(h.0[10].1, Wait);
    assert_eq!(h.0[11].1, Accepted);
    assert_eq!(h.0[12].1, Wait);
    assert_eq!(h.0[13].1, Accepted);
    assert!(h.0[14..].iter().all(|e| e.1 == Wait));
    let r = origin_projection(&h, false);
    assert_eq!(r.evidence().outcome, super::Outcome::Passed);
    assert_eq!(r.origin()[0].value(), b'B');
    assert!(r.caller_result(2).is_none());
}

// A reason may already be active before the change arrives, or it can
// arrive after the forward claim. Clearing a stale ID must never open the gate.
#[test]
fn overlapping_reasons_on_both_sides_of_the_claim() {
    let s = Source(1);
    let steps = [
        Admit(s),
        Block(1),
        Reserve(s),
        Hold,
        Block(2),
        PriorSend,
        PriorDone,
        Reclaim,
        Clear(1),
        Clear(1),
        Claim,
        Clear(2),
        Claim,
        Block(3),
        Forward,
        Lower(Status::Applied),
        Reply,
        Flush,
        Flushed,
        Clear(2),
        Reopen(true),
        Clear(3),
        Reopen(true),
    ];
    let h = good(&steps);
    for (i, &(op, out)) in h.0.iter().enumerate() {
        let expected = match i {
            2 | 9 | 10 | 19 | 20 => Wait,
            16 => Returned(Status::Applied),
            _ => Accepted,
        };
        assert_eq!(out, expected, "{i} {op:?}");
    }
}

// Tamper only with the external record. These controls would still have
// valid IDs, successful terminals and no live physical owners.
#[test]
fn monitor_checks_incarnation_even_when_the_slot_is_visible_again() {
    let mut cold = good(&[
        PriorSend,
        PriorDone,
        Hold,
        Reclaim,
        Claim,
        Forward,
        Lower(Status::Applied),
        Reply,
        Flush,
        Flushed,
        Reopen(true),
    ]);
    assert_eq!(
        cold.observe(Admit(Hit(7)), Accepted),
        Err(Violation::NewAdmission)
    );

    for stale in [Hit(1), Store(1)] {
        let mut steps = if stale == Hit(1) {
            vec![Admit(stale)]
        } else {
            vec![
                Admit(Source(1)),
                Reserve(Source(1)),
                Send(Source(1)),
                Terminal(Source(1)),
            ]
        };
        steps.extend([
            Reserve(stale),
            Send(stale),
            Terminal(stale),
            Admit(Source(2)),
            Reserve(Source(2)),
            Send(Source(2)),
            Terminal(Source(2)),
            Reserve(Store(2)),
            Send(Store(2)),
            Terminal(Store(2)),
            Publish(Store(2)),
        ]);
        let mut current = good(&steps);
        assert!(current.0.iter().all(|r| r.1 == Accepted));
        steps.push(Publish(stale));
        assert_eq!(good(&steps).0.last(), Some(&(Publish(stale), Wait)));
        assert_eq!(
            current.observe(Publish(stale), Accepted),
            Err(Violation::OldResult)
        );
    }
}

#[test]
fn rejected_id_does_not_become_a_new_request_after_revalidation() {
    let mut h = good(&[
        PriorSend,
        PriorDone,
        Hold,
        Admit(Source(4)),
        Reclaim,
        Claim,
        Forward,
        Lower(Status::Applied),
        Reply,
        Flush,
        Flushed,
        Reopen(true),
        Admit(Source(4)),
        Admit(Source(5)),
    ]);
    assert_eq!(h.0[3].1, Wait);
    assert_eq!(h.0[12].1, Wait);
    assert_eq!(h.0[13].1, Accepted);
    assert_eq!(
        h.observe(Admit(Source(4)), Accepted),
        Err(Violation::NewAdmission)
    );
}
