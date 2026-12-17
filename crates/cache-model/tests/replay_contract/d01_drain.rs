//! D01 #113. Probe the frozen trace-v1 boundaries, without a product scheduler.
use super::*;
use cache_types::trace::IoStatus;

fn expect(events: &mut Vec<String>, event: String, decision: &str) {
    let index = events.len();
    events.push(event);
    events.push(format!(
        r#"{{"event":"assert_decision","index":"{index}","decision":"{decision}"}}"#
    ));
}

fn invalid_next(initial: &str, events: &[String], extra: String) {
    let mut copy = events.to_vec();
    copy.push(extra);
    let r = run_trace(&trace(initial, &copy));
    let v = r.evidence().violation.as_ref().unwrap();
    assert_eq!(v.code, ViolationCode::InvalidPhase);
    assert_eq!(v.event_index, events.len() as u64);
}

pub(super) fn before_first_child(retire: u64) -> Vec<String> {
    vec![
        bind(0),
        fill(1, 0),
        invalidate(),
        control("cancel_request", 1),
        fill(2, 0),
        control("retire_request", retire),
        cache_visible(false),
    ]
}

#[test]
fn identical_drained_reports_can_hide_a_fill_before_its_first_child() {
    // Only fill 1 was admitted. Retiring the rejected declaration instead
    // costs the same ownership check, but leaves a different producer live.
    let closed = before_first_child(1);
    let mut live = before_first_child(2);
    let a = run_trace(&trace("4141", &closed));
    let b = run_trace(&trace("4141", &live));
    assert_eq!(a.evidence(), b.evidence());
    assert_eq!(a.decisions(), b.decisions());
    assert_eq!(a.evidence().outcome, Outcome::Passed);
    assert_eq!(a.evidence().terminal, Terminal::Drained);
    assert_eq!(a.evidence().pending_requests, 0);
    assert_eq!(a.evidence().pending_ios, 0);
    assert_eq!(a.decision(1), Some(Decision::Accepted));
    assert_eq!(a.decision(4), Some(Decision::Rejected));
    assert_eq!(a.decision(5), Some(Decision::Accepted));

    // Without any resume, the same late origin READ distinguishes the cuts.
    invalid_next("4141", &closed, io(1, 1, "origin_read"));
    expect(&mut live, io(1, 1, "origin_read"), "accepted");
    expect(&mut live, control("retire_request", 1), "pending");
    let issued = run_trace(&trace("4141", &live));
    assert_eq!(issued.evidence().violation, None);
    assert_eq!(issued.evidence().pending_ios, 1);

    // If issue wins, the producer cannot retire until the actual terminal.
    live.extend([transfer(1, 0, 2), complete(1, "ok", 2)]);
    expect(&mut live, cache_io(2, 1, Some(1)), "rejected");
    expect(&mut live, control("retire_request", 1), "accepted");
    let r = run_trace(&trace("4141", &live));
    assert_eq!(r.evidence().outcome, Outcome::Passed, "{:?}", r.evidence());
    assert_eq!(r.evidence().terminal, Terminal::Drained);
}

#[test]
fn cancellation_between_admission_and_issue_does_not_withdraw_the_change() {
    // Use discard for a validated change committed to forwarding. Neither
    // it nor the dependent FLUSH has an issued child. Global drain would
    // wait for the very request the caller is holding back.
    let mut events = vec![invalidate()];
    expect(&mut events, discard(1, 0, 1), "accepted");
    expect(&mut events, control("cancel_request", 1), "accepted");
    expect(&mut events, control("retire_request", 1), "pending");
    expect(&mut events, resume(), "pending");
    expect(&mut events, control("flush_submit", 2), "accepted");
    expect(&mut events, io(1, 2, "origin_flush"), "pending");
    let r = run_trace(&trace("4141", &events));
    assert_eq!(r.evidence().violation, None);
    assert_eq!(r.evidence().pending_ios, 0);
    assert_eq!(r.evidence().pending_requests, 2);

    // An unrelated origin READ can still progress. The cancelled parent's
    // lower operation applies a byte despite its eventual zero count.
    events.extend([
        read(3, 1, 1),
        io(2, 3, "origin_read"),
        transfer(2, 0, 1),
        complete(2, "ok", 1),
        commit(3, 2),
        assert_read(3, "41", "1"),
        control("retire_request", 3),
    ]);
    expect(&mut events, io(3, 1, "origin_discard"), "accepted");
    events.push(transfer(3, 0, 1));
    expect(&mut events, mutation_commit(1, 3), "pending");
    expect(&mut events, io(4, 2, "origin_flush"), "pending");
    let issued = run_trace(&trace("4141", &events));
    assert_eq!(issued.evidence().violation, None);
    assert_eq!(issued.evidence().pending_ios, 1);
    assert!(issued.caller_result(1).is_none());
    invalid_next("4141", &events, io(5, 1, "origin_discard"));

    events.push(complete(3, "cancelled", 0));
    // Separate probe. Eligibility for cold resume does not certify a reply.
    let mut probe = events.clone();
    expect(&mut probe, control("retire_request", 1), "pending");
    expect(&mut probe, resume(), "accepted");
    let lower_done = run_trace(&trace("4141", &probe));
    assert_eq!(lower_done.evidence().violation, None);
    assert_eq!(lower_done.evidence().pending_ios, 0);
    assert_eq!(lower_done.evidence().pending_requests, 2);
    assert!(lower_done.caller_result(1).is_none());

    events.extend([mutation_commit(1, 3), control("retire_request", 1)]);
    expect(&mut events, io(5, 2, "origin_flush"), "accepted");
    events.extend([
        persist(3, 0, 1),
        complete(5, "ok", 0),
        mutation_commit(2, 5),
        control("retire_request", 2),
        power_loss(),
        origin("0041", "01"),
    ]);
    let r = run_trace(&trace("4141", &events));
    assert_eq!(r.evidence().outcome, Outcome::Passed, "{:?}", r.evidence());
    assert_eq!(r.evidence().terminal, Terminal::PowerLoss);
    let reply = r.caller_result(1).unwrap();
    assert_eq!(reply.status(), IoStatus::Cancelled);
    assert_eq!(reply.reported(), 0);
    assert_eq!(r.caller_result(2).unwrap().status(), IoStatus::Ok);
}

#[test]
fn reusing_the_same_slot_after_terminal_cannot_restore_an_old_read_result() {
    // Both cache children sampled A and completed in their respective runs.
    // Only one caller committed before the stop. Refill the same slot with B.
    for early in [false, true] {
        let mut e = warm(0, 1);
        e.extend([
            control("retire_request", 1),
            read(2, 0, 1),
            cache_io(3, 2, None),
            transfer(3, 0, 1),
            complete(3, "ok", 1),
        ]);
        if early {
            expect(&mut e, commit(2, 3), "accepted");
        }
        e.extend([
            invalidate(),
            write(3, 0, "42", false),
            io(4, 3, "origin_write"),
            transfer(4, 0, 1),
            complete(4, "ok", 1),
            mutation_commit(3, 4),
            control("retire_request", 3),
        ]);
        expect(&mut e, resume(), "accepted");
        expect(&mut e, bind(0), "accepted");
        e.extend([
            fill(4, 0),
            io(5, 4, "origin_read"),
            transfer(5, 0, 1),
            complete(5, "ok", 1),
            cache_io(6, 4, Some(5)),
            transfer(6, 0, 1),
            complete(6, "ok", 1),
        ]);
        expect(&mut e, publish(6), "accepted");
        e.extend([control("retire_request", 4), cache_visible(true)]);
        let fresh = run_trace(&trace("41", &e));
        assert_eq!(fresh.evidence().violation, None);
        assert_eq!(fresh.evidence().pending_ios, 0);
        assert_eq!(fresh.caller_result(2).is_some(), early);
        if !early {
            expect(&mut e, commit(2, 3), "rejected");
            e.extend([
                io(7, 2, "origin_read"),
                transfer(7, 0, 1),
                complete(7, "ok", 1),
                commit(2, 7),
            ]);
        }
        e.extend([
            assert_read(2, if early { "41" } else { "42" }, "1"),
            control("retire_request", 2),
            read(5, 0, 1),
            cache_io(8, 5, None),
            transfer(8, 0, 1),
            complete(8, "ok", 1),
            commit(5, 8),
            assert_read(5, "42", "1"),
            control("retire_request", 5),
        ]);
        let r = run_trace(&trace("41", &e));
        assert_eq!(r.evidence().outcome, Outcome::Passed, "{:?}", r.evidence());
        assert_eq!(r.evidence().terminal, Terminal::Drained);
    }
}
