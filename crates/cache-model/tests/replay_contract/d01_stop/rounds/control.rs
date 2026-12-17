//! Two initial writers. Up to two more can arrive between the ordered pairs.
//! The first hold closes the cohort. A later hold cannot acquire a new one.
use super::super::gate::{Children, Fault as ChildFault};
use super::{Cause, Command::*, Effect, Effect::*, Stamp, Status};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Fault {
    None,
    OldTerminal,
    OldPermit,
    OldRelease,
    OldFlush,
    WarmAgain,
    OneWriter,
    IgnoreArrival(u8),
    ForgetPrefix,
    DropStop,
    ReconnectOpens,
    ReuseFailed,
    WaitForSuffix,
    IgnoreLoss,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Transfer {
    Absent,
    Owed,
    Sent,
    Done,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Change {
    Held,
    Owned,
    Sent,
    LocalOnly(Cause),
    Finished(Status),
    Answered,
}

#[derive(Clone)]
struct Pair {
    id: u8,
    change: Change,
    flush: Transfer,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Owner {
    Live,
    Gone,
    Standby,
}

#[derive(Clone)]
pub(super) struct Machine {
    fault: Fault,
    generation: u8,
    children: Children,
    writers: [Transfer; 4],
    sync: Option<Transfer>,
    pairs: Vec<Pair>,
    // A released reason stays retired in this generation. If the table
    // fills, a separate sticky stop does not require a new tracking entry.
    reasons: [Option<(u8, bool)>; 2],
    retired: Option<Cause>,
    sealed: bool,
    reclaimed: bool,
    owner: Owner,
}

impl Machine {
    pub(super) fn new(fault: Fault) -> Self {
        Self::window(1, fault, true)
    }

    fn window(generation: u8, fault: Fault, warm: bool) -> Self {
        Self {
            fault,
            generation,
            children: Children::new(ChildFault::None, warm),
            writers: [
                Transfer::Owed,
                Transfer::Owed,
                Transfer::Absent,
                Transfer::Absent,
            ],
            sync: None,
            pairs: Vec::with_capacity(2),
            reasons: [None; 2],
            retired: None,
            sealed: false,
            reclaimed: false,
            owner: Owner::Live,
        }
    }

    fn seal(&mut self) {
        self.sealed = true;
        self.children.seal();
    }

    fn abort_unclaimed(&mut self, cause: Cause) {
        for pair in &mut self.pairs {
            if pair.change == Change::Held {
                pair.change = Change::LocalOnly(cause);
            }
        }
    }

    fn retire(&mut self, cause: Cause) {
        self.seal();
        self.retired.get_or_insert(cause);
        self.abort_unclaimed(cause);
    }

    fn writers_done(&self) -> bool {
        self.writers.iter().enumerate().all(|(index, phase)| {
            matches!(phase, Transfer::Absent | Transfer::Done)
                || (index == 1 && self.fault == Fault::OneWriter)
                || self.fault == Fault::IgnoreArrival(index as u8)
        })
    }

    fn drained(&self) -> bool {
        self.reclaimed
            && self.synchronized()
            && !self.children.busy()
            && self.writers_done()
            && !self.reasons.iter().flatten().any(|&(_, active)| active)
    }

    fn synchronized(&self) -> bool {
        matches!(self.sync, None | Some(Transfer::Done))
    }

    pub(super) fn step(&mut self, Stamp(gen_id, op): Stamp) -> Effect {
        if self.generation != gen_id {
            if self.fault == Fault::OldPermit && matches!(op, Cache(super::Reserve(_))) {
                return self.step(Stamp(self.generation, op));
            }
            // Negative controls: even a discarded *return value* must not
            // let a late duplicate affect a new owner's state.
            if matches!(
                (self.fault, op),
                (Fault::OldTerminal, Cache(super::Terminal(_)))
                    | (Fault::OldRelease, Clear(_))
                    | (Fault::OldFlush, Flushed(..))
            ) {
                self.step(Stamp(self.generation, op));
            }
            return Wait;
        }

        match op {
            Cache(a) => return self.children.step(a, !self.sealed),
            CacheFailed(c) if self.children.fail(c) => self.retire(Cause::CacheFault),
            OrderWrite(i)
                if self.pairs.len() == 1
                    && self.pairs[0].flush == Transfer::Sent
                    && self.writers.get(i as usize) == Some(&Transfer::Absent) =>
            {
                self.writers[i as usize] = Transfer::Owed;
            }
            Write(i) if self.writers.get(i as usize) == Some(&Transfer::Owed) => {
                self.writers[i as usize] = Transfer::Sent
            }
            Written(i) if self.writers.get(i as usize) == Some(&Transfer::Sent) => {
                self.writers[i as usize] = Transfer::Done
            }
            OrderSync if self.sync.is_none() && self.pairs.is_empty() => {
                self.sync = Some(Transfer::Owed)
            }
            SendSync if self.writers_done() && self.sync == Some(Transfer::Owed) => {
                self.sync = Some(Transfer::Sent)
            }
            SyncDone(status) if self.sync == Some(Transfer::Sent) => {
                self.sync = Some(Transfer::Done);
                if status != Status::Applied {
                    self.retire(Cause::SyncFailed);
                }
            }
            Stop(id) if !self.reasons.iter().flatten().any(|&(v, _)| v == id) => {
                self.seal();
                if let Some(r) = self.reasons.iter_mut().find(|r| r.is_none()) {
                    *r = Some((id, true));
                } else if self.fault != Fault::DropStop {
                    self.retire(Cause::NoCapacity);
                }
            }
            Clear(id) => {
                let Some(reason) = self.reasons.iter_mut().find(|r| **r == Some((id, true))) else {
                    return Wait;
                };
                *reason = Some((id, false));
            }
            Hold(id) if id < 2 && !self.pairs.iter().any(|p| p.id == id) => {
                self.seal();
                let change = if let Some(c) = self.retired {
                    Change::LocalOnly(c)
                } else if self.owner != Owner::Live {
                    Change::LocalOnly(Cause::ServiceExit)
                } else {
                    Change::Held
                };
                self.pairs.push(Pair {
                    id,
                    change,
                    flush: Transfer::Owed,
                });
            }
            Exit if self.owner != Owner::Gone => {
                self.seal();
                self.owner = Owner::Gone;
                if self.fault != Fault::IgnoreLoss {
                    self.abort_unclaimed(Cause::ServiceExit);
                }
            }
            Reconnect if self.owner == Owner::Gone => {
                self.owner = Owner::Standby;
                if self.fault == Fault::ReconnectOpens {
                    self.sealed = false;
                }
            }
            Reclaim if self.sealed && !self.reclaimed && !self.children.leases() => {
                self.reclaimed = true
            }
            Cold(true)
                if self.sealed
                    && self.retired.is_none()
                    && self.owner != Owner::Gone
                    && self.drained()
                    && self
                        .pairs
                        .iter()
                        .all(|p| p.change == Change::Answered && p.flush == Transfer::Done) =>
            {
                let Some(next) = self.generation.checked_add(1) else {
                    return Wait;
                };
                *self = Self::window(next, self.fault, self.fault == Fault::WarmAgain);
            }
            Interrupt(id, _)
            | Claim(id)
            | Forward(id)
            | Lower(id, _)
            | Reply(id)
            | Flush(id)
            | Flushed(id, _) => {
                let Some(index) = self.pairs.iter().position(|p| p.id == id) else {
                    return Wait;
                };
                let prefix = self.synchronized()
                    && self.pairs[..index]
                        .iter()
                        .all(|p| p.flush == Transfer::Done)
                    || self.fault == Fault::ForgetPrefix;
                let drained = self.drained();
                let written = self.writers_done();
                let no_cycle = self.fault != Fault::WaitForSuffix || index + 1 == self.pairs.len();
                let p = &mut self.pairs[index];
                match op {
                    Interrupt(_, c @ (Cause::Cancel | Cause::Deadline | Cause::PolicyDenied))
                        if p.change == Change::Held =>
                    {
                        p.change = Change::LocalOnly(c)
                    }
                    Claim(_) if p.change == Change::Held && drained && prefix && no_cycle => {
                        p.change = Change::Owned
                    }
                    Forward(_) if p.change == Change::Owned => p.change = Change::Sent,
                    Lower(_, r) if p.change == Change::Sent => p.change = Change::Finished(r),
                    Reply(_) => {
                        let result = match p.change {
                            Change::LocalOnly(reason) => Local(reason),
                            Change::Finished(s) => Returned(s),
                            _ => return Wait,
                        };
                        p.change = Change::Answered;
                        return result;
                    }
                    Flush(_)
                        if p.flush == Transfer::Owed
                            && written
                            && prefix
                            && matches!(
                                p.change,
                                Change::LocalOnly(_) | Change::Finished(_) | Change::Answered
                            ) =>
                    {
                        p.flush = Transfer::Sent
                    }
                    Flushed(_, status) if p.flush == Transfer::Sent => {
                        p.flush = Transfer::Done;
                        if status != Status::Applied && self.fault != Fault::ReuseFailed {
                            self.retire(Cause::SyncFailed);
                        }
                        // The input is the externally observed FLUSH terminal.
                        // Accept the receipt without inventing a second reply.
                        return Accepted;
                    }
                    _ => return Wait,
                }
            }
            _ => return Wait,
        }
        Accepted
    }
}
