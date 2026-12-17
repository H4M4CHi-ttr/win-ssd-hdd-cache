use super::{Action, Action::*, Cause, Child, Child::*, Effect, Effect::*, Status};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Fault {
    None,
    KeepUnused,
    AllowNew,
    IssueAfterStop,
    SkipReservation,
    ReviveSource,
    KeepResult,
    CancelIsTerminal,
    FirstClear,
    IgnorePrior,
    ReleaseLiveSlot,
    IgnoreExit,
    RefundClaim,
    RepeatForward,
    FlushOvertakes,
    ReopenUnchecked,
    WaitForSelf,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Transfer {
    Reserved,
    Sent,
    Done,
}

#[derive(Debug, Eq, PartialEq)]
enum Change {
    Before,
    Held,
    Committed,
    Sent,
    Finished(Status),
    Replied,
}

// A permit and its one potential next child belong to the same ID.
// Revoking the permit cannot erase the child or its slot reference.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Phase {
    Retired,
    Available,
    Reserved,
    Sent,
    Ready,
}

struct Job {
    child: Child,
    permitted: bool,
    phase: Phase,
}

impl Job {
    fn busy(&self) -> bool {
        matches!(self.phase, Phase::Reserved | Phase::Sent)
    }

    fn owns_slot(&self) -> bool {
        self.busy() && !matches!(self.child, Source(_))
    }
}

pub(super) struct Gate {
    fault: Fault,
    jobs: BTreeMap<u8, Job>,
    blockers: BTreeMap<u8, bool>,
    prior: Transfer,
    change: Change,
    flush: Transfer,
    service: bool,
    reclaimed: bool,
    cold: bool,
    visible: bool,
}

impl Gate {
    pub(super) fn new(fault: Fault) -> Self {
        Self {
            fault,
            jobs: BTreeMap::new(),
            blockers: BTreeMap::new(),
            prior: Transfer::Reserved,
            change: Change::Before,
            flush: Transfer::Reserved,
            service: true,
            reclaimed: false,
            cold: false,
            visible: true,
        }
    }

    fn blocked(&self) -> bool {
        self.blockers.values().any(|active| *active)
    }

    fn seal(&mut self) {
        self.visible = false;
        for j in self.jobs.values_mut() {
            if (self.fault == Fault::KeepUnused && j.phase == Phase::Available)
                || (self.fault == Fault::KeepResult
                    && matches!(j.phase, Phase::Ready | Phase::Sent)
                    && !matches!(j.child, Source(_)))
            {
                continue;
            }
            j.permitted = false;
        }
    }

    // Each call denotes one linearization point. No wait spans two calls.
    pub(super) fn step(&mut self, cmd: Action) -> Effect {
        let fault = self.fault;
        let open = self.service
            && ((self.change == Change::Before && self.blockers.is_empty()) || self.cold);
        match cmd {
            Admit(c @ (Source(_) | Hit(_))) => {
                if self.jobs.contains_key(&c.id()) {
                    return Wait;
                }
                // A denied declaration consumes the ID, like a v1 tombstone.
                let permitted =
                    (open || fault == Fault::AllowNew) && (!matches!(c, Hit(_)) || self.visible);
                let phase = if permitted {
                    Phase::Available
                } else {
                    Phase::Retired
                };
                self.jobs.insert(
                    c.id(),
                    Job {
                        child: c,
                        permitted,
                        phase,
                    },
                );
                if !permitted {
                    return Wait;
                }
            }
            Revoke(id) => {
                let Some(job) = self.jobs.get_mut(&id) else {
                    return Wait;
                };
                if !std::mem::take(&mut job.permitted) {
                    return Wait;
                }
            }
            Reserve(c) => {
                if !self
                    .jobs
                    .get(&c.id())
                    .is_some_and(|j| j.permitted && j.child == c && j.phase == Phase::Available)
                {
                    return Wait;
                }
                if self.jobs.values().any(|j| {
                    j.owns_slot()
                        && (matches!(c, Store(_)) || matches!((c, j.child), (Hit(_), Store(_))))
                }) {
                    return Wait;
                }
                // The exclusive reservation invalidates existing late results
                // and unissued hits for the old incarnation of this slot.
                if matches!(c, Store(_)) {
                    self.visible = false;
                    for j in self.jobs.values_mut() {
                        if matches!(j.child, Hit(_)) || j.phase == Phase::Ready {
                            j.permitted = false;
                        }
                    }
                }
                self.jobs.get_mut(&c.id()).unwrap().phase = Phase::Reserved;
            }
            Send(c) | Withdraw(c) | CancelIo(c) | Terminal(c) | Publish(c) => {
                let Some(job) = self.jobs.get_mut(&c.id()) else {
                    return Wait;
                };
                if job.child != c {
                    return Wait;
                }
                match cmd {
                    Send(_)
                        if job.phase == Phase::Reserved
                            && (job.permitted || fault == Fault::IssueAfterStop) =>
                    {
                        job.phase = Phase::Sent;
                    }
                    Withdraw(_) if job.phase == Phase::Reserved => {
                        job.permitted = false;
                        job.phase = Phase::Retired;
                    }
                    CancelIo(_) if !matches!(job.phase, Phase::Ready | Phase::Retired) => {
                        // A request to cancel has no terminal effect.
                        if fault == Fault::CancelIsTerminal && job.busy() {
                            job.permitted = false;
                            job.phase = Phase::Ready;
                        }
                    }
                    Terminal(_) if job.phase == Phase::Sent => {
                        if let Source(id) = c {
                            job.child = Store(id);
                            job.phase = Phase::Available;
                            if fault == Fault::ReviveSource {
                                job.permitted = true
                            }
                        } else {
                            job.phase = Phase::Ready;
                        }
                    }
                    Publish(_) if job.phase == Phase::Ready && job.permitted => {
                        job.permitted = false;
                        job.phase = Phase::Retired;
                        if matches!(c, Store(_)) {
                            self.visible = true
                        }
                    }
                    _ => return Wait,
                }
            }
            PriorSend if self.prior == Transfer::Reserved => self.prior = Transfer::Sent,
            PriorDone if self.prior == Transfer::Sent => self.prior = Transfer::Done,
            Hold if self.change == Change::Before => {
                self.seal();
                if !self.service {
                    self.change = Change::Replied;
                    return Local(Cause::ServiceExit);
                }
                self.change = Change::Held;
            }
            Block(id) if !self.cold && !self.blockers.contains_key(&id) => {
                self.seal();
                self.blockers.insert(id, true);
            }
            Clear(id) if self.blockers.get(&id) == Some(&true) => {
                self.blockers.insert(id, false);
                if fault == Fault::FirstClear {
                    self.blockers
                        .values_mut()
                        .for_each(|active| *active = false);
                }
            }
            Interrupt(cause) => {
                if cause == Cause::ServiceExit {
                    if fault == Fault::IgnoreExit {
                        return Wait;
                    }
                    self.service = false;
                    self.seal();
                }
                if self.change == Change::Held
                    || (fault == Fault::RefundClaim && self.change == Change::Committed)
                {
                    self.change = Change::Replied;
                    return Local(cause);
                }
                return Wait;
            }
            Reclaim if !open && !self.reclaimed => {
                if fault != Fault::ReleaseLiveSlot && self.jobs.values().any(Job::owns_slot) {
                    return Wait;
                }
                self.reclaimed = true;
            }
            Claim if self.change == Change::Held => {
                if !self.reclaimed
                    || self.blocked()
                    || (self.prior != Transfer::Done && fault != Fault::IgnorePrior)
                    || self.jobs.values().any(|j| {
                        j.busy() && (j.phase == Phase::Sent || fault != Fault::SkipReservation)
                    })
                    || (fault == Fault::WaitForSelf && self.flush != Transfer::Done)
                {
                    return Wait;
                }
                self.change = Change::Committed;
            }
            Forward
                if self.change == Change::Committed
                    || (fault == Fault::RepeatForward && self.change == Change::Sent) =>
            {
                self.change = Change::Sent;
            }
            Lower(status) if self.change == Change::Sent => self.change = Change::Finished(status),
            Reply => {
                let Change::Finished(status) = self.change else {
                    return Wait;
                };
                self.change = Change::Replied;
                return Returned(status);
            }
            Flush
                if self.flush == Transfer::Reserved
                    && self.prior == Transfer::Done
                    && (matches!(self.change, Change::Finished(_) | Change::Replied)
                        || (fault == Fault::FlushOvertakes && self.change == Change::Held)) =>
            {
                self.flush = Transfer::Sent;
            }
            Flushed if self.flush == Transfer::Sent => self.flush = Transfer::Done,
            Reopen(verified)
                if !open
                    && self.service
                    && self.reclaimed
                    && !self.jobs.values().any(Job::busy)
                    && !self.blocked()
                    && self.change == Change::Replied
                    && self.flush == Transfer::Done
                    && (verified || fault == Fault::ReopenUnchecked) =>
            {
                self.cold = true
            }
            _ => return Wait,
        }
        Accepted
    }
}
