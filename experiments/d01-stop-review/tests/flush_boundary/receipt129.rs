//! Only the receiving side knows delivery. Neither a send nor a
//! timeout establishes receipt. A definitive negative is a fixture input.
use super::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Evidence129 {
    Unknown,
    Received,
    NotReceived,
    Conflict,
}
#[derive(Clone, Copy, PartialEq, Eq)]
struct Observation {
    id: Authority,
    result: Evidence129,
    expired: bool,
}
impl Observation {
    fn record(&mut self, id: Authority, accepted: bool) {
        use Evidence129::*;
        if id != self.id {
            return;
        }
        let answer = if accepted { Received } else { NotReceived };
        self.result = match self.result {
            Unknown => answer,
            v if v == answer => v,
            _ => Conflict,
        };
    }
}
struct Message(Authority); // one-shot simulated transport
fn lower(message: Message, accept: bool, log: &mut Vec<String>) -> (Authority, bool) {
    if accept {
        mutate(log);
    }
    (message.0, accept)
}
#[test]
fn consume_delivery_and_evidence_are_distinct() {
    use Evidence129::*;
    let ids = [21, 23].map(|request| Ticket { request, ..LIVE });
    let (trial, _, _, _) = play(At::Never, false, Policy::Current);
    let mut base = trial.log;
    for t in ids {
        base.push(read(t.request, 0, 2));
    }
    for t in ids {
        fallback(&mut base, t.request, t.request + 1);
    }
    let done = run_trace(&crate::trace("4141", &base));
    let mut pair = ids.map(|owner| Fence {
        expected: Receipt107 {
            owner,
            result: done.caller_result(owner.request).unwrap().clone(),
        },
        returned: false,
        retired: false,
        stop: None,
    });
    for j in 0..2 {
        let ack = pair[j].expected.clone();
        assert!(pair[j].receive(&ack));
        base.push(control("retire_request", ids[j].request));
        let r = run_trace(&crate::trace("4141", &base));
        assert!(pair[j].retire(ids[j], &base, &r, base.len() - 1));
    }
    let receipts = ready(&pair, &run_trace(&crate::trace("4141", &base)));
    assert!(receipts);
    let mut total = 0;
    for worker in [0, 1] {
        for yielded in [false, true] {
            for sealed in [false, true] {
                let mut hidden = None;
                for (case, expected) in [
                    ("accepted", Received),
                    ("refused", NotReceived),
                    ("accepted_silent", Unknown),
                    ("refused_silent", Unknown),
                    ("transport_lost", Unknown),
                    ("before_send", Unknown),
                    ("wrong_generation", Unknown),
                    ("conflicting", Conflict),
                    ("late_accept", Received),
                    ("late_refuse", NotReceived),
                ] {
                    let (mut store, last) = prepare120(ids, yielded);
                    let mut request = Request {
                        budget: Budget {
                            baseline: store.revision,
                            used: 0,
                            finished: false,
                            expired: false,
                        },
                        gate: ready_barrier(),
                    };
                    for _ in 1..MAX {
                        assert!(!request.budget.tick(&mut store, |_| {}, false));
                    }
                    assert!(store.install(store.prepare(Update::Publish(last))));
                    let mut slot = FinalSlot {
                        request,
                        active: None,
                        sampled: false,
                    };
                    let grant = slot.reserve(worker).unwrap();
                    let id = Authority {
                        grant,
                        generation: 7,
                    };
                    let mut image = slot.sample(grant, &store);
                    if sealed {
                        assert!(slot.finish(grant, &mut store, image.take()));
                    }
                    let mut s = Shared128 {
                        original: id,
                        current: id,
                        slot,
                        queued: None,
                        now: DEADLINE - 1,
                        receipts,
                        log: base.clone(),
                    };
                    if !sealed {
                        assert!(s.slot.finish(grant, &mut store, image.take()));
                    }
                    s.submit(id);
                    let token = s.consume().unwrap();
                    let persistent = restart130::record_before_send(token);
                    let mut observed = Observation {
                        id: token,
                        result: Unknown,
                        expired: false,
                    };
                    assert_eq!(s.effects(), 0);
                    assert!(s.slot.request.gate.dispatched);
                    let mut sent = 0;
                    let mut attempts = 0;
                    let mut retry = |s: &mut Shared128| {
                        for who in [
                            id,
                            Authority {
                                generation: 8,
                                ..id
                            },
                            id,
                        ] {
                            s.submit(who);
                            attempts += 1;
                            assert!(s.consume().is_none());
                        }
                    };
                    retry(&mut s);
                    let mut receiver_log = base.clone();
                    let receipt = if case == "before_send" {
                        None
                    } else {
                        sent += 1;
                        let message = Message(token);
                        if case == "transport_lost" {
                            None
                        } else {
                            let accept =
                                !matches!(case, "refused" | "refused_silent" | "late_refuse");
                            Some(lower(message, accept, &mut receiver_log))
                        }
                    };
                    // Force repeated polls before any acknowledgement.
                    assert!(observed.result == Unknown);
                    retry(&mut s);
                    if let Some((who, ok)) = receipt {
                        match case {
                            "accepted_silent" | "refused_silent" | "late_accept"
                            | "late_refuse" => {}
                            "wrong_generation" => observed.record(
                                Authority {
                                    generation: 8,
                                    ..who
                                },
                                ok,
                            ),
                            "conflicting" => {
                                observed.record(who, ok);
                                observed.record(who, !ok);
                                observed.record(who, ok);
                            }
                            _ => {
                                observed.record(who, ok);
                                observed.record(who, ok);
                            }
                        }
                    }
                    let at_deadline = observed.result;
                    if matches!(
                        case,
                        "accepted_silent" | "refused_silent" | "transport_lost"
                    ) {
                        let view = (
                            observed,
                            s.queued,
                            s.slot.request.budget.used,
                            s.slot.request.gate.dispatched,
                            s.effects(),
                            sent,
                        );
                        if let Some(first) = hidden {
                            assert!(view == first);
                        } else {
                            hidden = Some(view);
                        }
                    }
                    retry(&mut s);
                    s.now = DEADLINE;
                    s.slot.request.expire();
                    observed.expired = true;
                    if case.starts_with("late_") {
                        assert_eq!(at_deadline, Unknown);
                        let (who, ok) = receipt.unwrap();
                        observed.record(who, ok);
                    }
                    retry(&mut s);
                    assert_eq!(observed.result, expected);
                    assert!(observed.expired && s.slot.request.budget.expired);
                    assert_eq!(s.slot.request.budget.used, MAX);
                    assert_eq!(attempts, 12);
                    let effects = receiver_log
                        .iter()
                        .filter(|e| **e == write(40, 0, "4445", false))
                        .count();
                    assert_eq!(effects, usize::from(receipt.is_some_and(|(_, ok)| ok)));
                    assert_eq!(s.effects(), 0);
                    assert!(sent <= 1);
                    restart130::audit(persistent, id, observed, case, yielded, sealed, effects);
                    println!(
                        "ACK129,{worker},{yielded},{sealed},{case},{sent},{effects},{at_deadline:?},{expected:?},{attempts},0"
                    );
                    total += 1;
                }
            }
        }
    }
    assert_eq!(total, 80);
    println!("SUM129 cases={total}");
}

#[path = "restart130.rs"]
mod restart130;
