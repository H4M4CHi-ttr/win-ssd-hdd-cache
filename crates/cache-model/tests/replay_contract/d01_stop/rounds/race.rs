//! Host contention at the final metadata decision. No kernel lock, external
//! I/O, wall clock, sleep or implicit retry. The ordered receipts are the
//! observations the history oracle checks after threads have joined.
use super::super::oracle::Violation;
use super::*;
use std::sync::Mutex;
use std::thread;

struct Host {
    gate: Machine,
    journal: Vec<(Stamp, Effect)>,
    revision: Option<u16>, // only for work performed outside the final decision
}

impl Host {
    fn start(prefix: &[Command]) -> Self {
        let mut h = Self {
            gate: Machine::new(Fault::None),
            journal: Vec::new(),
            revision: Some(0),
        };
        for &cmd in prefix {
            assert_ne!(h.call(Stamp(1, cmd)), Wait, "{cmd:?}");
        }
        h
    }

    fn call(&mut self, stamp: Stamp) -> Effect {
        let effect = self.gate.step(stamp);
        if effect != Wait {
            self.revision = self.revision.and_then(|v| v.checked_add(1));
        }
        self.journal.push((stamp, effect));
        effect
    }

    // A speculative check has no authority. Clone only the bounded host
    // fixture, so the negative control can actually apply the old decision.
    fn prepare(&self, op: Command) -> Ticket {
        let mut snapshot = self.gate.clone();
        let stamp = Stamp(1, op);
        let proposed = snapshot.step(stamp);
        assert_ne!(proposed, Wait);
        Ticket {
            stamp,
            old: snapshot,
            proposed,
            at: self.revision,
        }
    }

    fn commit(&mut self, ticket: Ticket, policy: Policy) -> Effect {
        let Ticket {
            stamp,
            old,
            proposed,
            at,
        } = ticket;
        if policy == Policy::Blind {
            self.gate = old;
            self.journal.push((stamp, proposed));
            return proposed;
        }
        // A new lookup can validate a live issuer again. It cannot make
        // the result of an earlier external check current.
        if policy == Policy::Recheck
            && stamp.1 == Cold(true)
            && (at.is_none() || at != self.revision)
        {
            return self.call(Stamp(stamp.0, Cold(false)));
        }
        self.call(stamp)
    }

    fn audit(&self) -> Result<(), Problem> {
        let mut check = Log::default();
        for &(stamp, result) in &self.journal {
            check.record(stamp, result)?;
        }
        Ok(())
    }
}

struct Ticket {
    stamp: Stamp,
    old: Machine,
    proposed: Effect,
    at: Option<u16>,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Policy {
    Recheck,
    Blind,
    ReuseProof,
}

fn interpose(prefix: &[Command], op: Command, interference: &[Command], policy: Policy) -> Host {
    let h = Mutex::new(Host::start(prefix));
    let ticket = h.lock().unwrap().prepare(op);
    thread::scope(|s| {
        s.spawn(|| {
            for &other in interference {
                let got = h.lock().unwrap().call(Stamp(1, other));
                assert_ne!(got, Wait, "{other:?}");
            }
        })
        .join()
        .unwrap();
    });
    h.lock().unwrap().commit(ticket, policy);
    h.into_inner().unwrap()
}

#[test]
fn a_cold_proof_cannot_cross_an_intervening_loss_and_reconnection() {
    let req = Cold(true);
    let interruption = [Exit, Reconnect];
    let mut normal = interpose(&close_round(), req, &interruption, Policy::Recheck);
    assert_eq!(normal.journal.last(), Some(&(Stamp(1, Cold(false)), Wait)));
    proof_history(&normal, close_round().len()).unwrap();
    let fresh = normal.prepare(req);
    let point = normal.journal.len();
    assert_eq!(normal.commit(fresh, Policy::Recheck), Accepted);
    proof_history(&normal, point).unwrap();
    let steady = interpose(&close_round(), req, &[], Policy::Recheck);
    assert_eq!(steady.journal.last(), Some(&(Stamp(1, req), Accepted)));
    proof_history(&steady, close_round().len()).unwrap();
    normal.audit().unwrap();
    for seq in [&interruption[..], &[Stop(8), Clear(8)][..]] {
        let stale = interpose(&close_round(), req, seq, Policy::ReuseProof);
        // Even the checks at each *individual* step accept this history.
        stale.audit().unwrap();
        assert_eq!(
            proof_history(&stale, close_round().len()),
            Err(Problem::UnsafeCold)
        );
    }
}

// The external observer knows when the precheck was made. It does not read
// the implementation's revision. A reconnect or a cleared stop can leave
// the final snapshot looking ready again.
fn proof_history(h: &Host, checked_after: usize) -> Result<(), Problem> {
    let (commit, earlier) = h.journal.split_last().unwrap();
    let changed = earlier[checked_after..]
        .iter()
        .any(|&(Stamp(_, op), e)| matches!(op, Exit | Stop(_) | Hold(_)) && e == Accepted);
    if changed && matches!(commit, (Stamp(_, Cold(true)), Accepted)) {
        return Err(Problem::UnsafeCold);
    }
    h.audit()
}

#[test]
fn a_second_lookup_is_required_for_the_reservation_result_and_irrevocable_claim() {
    let h = Hit(1);
    let ready = [
        Cache(Admit(h)),
        Cache(Reserve(h)),
        Cache(Send(h)),
        Cache(Terminal(h)),
    ];
    let proposal = close_round();
    let store = refill();
    let cases: &[(&[Command], Command, &[Command], Problem)] = &[
        (
            &ready[..1],
            Cache(Reserve(h)),
            &[Hold(0)],
            Problem::Child(Violation::LateReservation),
        ),
        (
            &ready[..2],
            Cache(Send(h)),
            &[Exit],
            Problem::Child(Violation::AfterCut),
        ),
        (
            &ready,
            Cache(Publish(h)),
            &[Hold(0)],
            Problem::Child(Violation::OldResult),
        ),
        (
            &ready,
            Cache(Publish(h)),
            &store,
            Problem::Child(Violation::OldResult),
        ),
        (
            &store[..7],
            Cache(Publish(Store(2))),
            &[Stop(4)],
            Problem::Child(Violation::OldResult),
        ),
        (
            &proposal[..6],
            Claim(0),
            &[Interrupt(0, Cause::Cancel)],
            Problem::PrematureClaim,
        ),
        (
            &proposal[..6],
            Claim(0),
            &[Stop(9)],
            Problem::PrematureClaim,
        ),
        (
            &proposal[..7],
            Forward(0),
            &[Forward(0)],
            Problem::RepeatedSend,
        ),
    ];
    for (prefix, op, between, expected) in cases {
        let checked = interpose(prefix, *op, between, Policy::Recheck);
        checked.audit().unwrap();
        assert_eq!(checked.journal.last(), Some(&(Stamp(1, *op), Wait)));
        let stale = interpose(prefix, *op, between, Policy::Blind);
        assert_eq!(stale.audit().as_ref().err(), Some(expected), "{op:?}");
    }
    // Unrelated work must not prevent normal progress. A service exit after
    // ownership belongs to the existing irreversible path.
    let ok = interpose(&ready[..1], Cache(Reserve(h)), &[Write(0)], Policy::Recheck);
    ok.audit().unwrap();
    assert_eq!(ok.journal.last().unwrap().1, Accepted);
    let owned = interpose(&proposal[..7], Forward(0), &[Exit], Policy::Recheck);
    owned.audit().unwrap();
    assert_eq!(owned.journal.last().unwrap().1, Accepted);
}

#[test]
fn one_ordered_forward_when_two_host_threads_compete() {
    for policy in [Policy::Recheck, Policy::Blind] {
        let h = Mutex::new(Host::start(&close_round()[..7]));
        let a = h.lock().unwrap().prepare(Forward(0));
        let b = h.lock().unwrap().prepare(Forward(0));
        thread::scope(|s| {
            for ticket in [a, b] {
                let shared = &h;
                s.spawn(move || shared.lock().unwrap().commit(ticket, policy));
            }
        });
        let h = h.into_inner().unwrap();
        let submitted = h
            .journal
            .iter()
            .filter(|&&(Stamp(_, op), e)| op == Forward(0) && e == Accepted)
            .count();
        if policy == Policy::Recheck {
            assert_eq!(submitted, 1);
            h.audit().unwrap();
        } else {
            assert_eq!(submitted, 2);
            assert_eq!(h.audit(), Err(Problem::RepeatedSend));
        }
    }
}

#[test]
fn no_split_proof_when_the_revision_would_wrap() {
    let mut h = Host::start(&close_round());
    h.revision = Some(u16::MAX);
    let old = h.prepare(Cold(true));
    assert_eq!(h.call(Stamp(1, Stop(9))), Accepted);
    assert_eq!(h.call(Stamp(1, Clear(9))), Accepted);
    assert_eq!(h.commit(old, Policy::Recheck), Wait);
    let fresh = h.prepare(Cold(true));
    assert_eq!(h.commit(fresh, Policy::Recheck), Wait);
    h.audit().unwrap();
}
