//! Check the public attempts and effects, never the machine's queues, epoch,
//! counters, fault selector or predicates. A new child history begins only
//! after an independently justified Cold receipt. Retain all old commands.
use super::super::oracle::{History, Violation};
use super::{Action, Cause, Command, Command::*, Effect, Effect::*, Stamp, Status::Applied};

#[derive(Debug, Eq, PartialEq)]
pub(super) enum Problem {
    Stale,
    Child(Violation),
    Owner,
    PrematureClaim,
    RepeatedSend,
    FlushPrefix,
    UnsafeCold,
    NoProgress,
}

#[derive(Debug, Default)]
pub(super) struct Log {
    pub(super) records: Vec<(Stamp, Effect)>,
    window: Vec<Command>, // accepted this generation, in caller order
    children: History,
    boundaries: usize,
}

impl Log {
    fn did(&self, c: Command) -> bool {
        self.window.contains(&c)
    }

    fn holds(&self) -> impl Iterator<Item = u8> + '_ {
        self.window
            .iter()
            .filter_map(|c| if let Hold(i) = *c { Some(i) } else { None })
    }

    fn reasons(&self) -> impl Iterator<Item = u8> + '_ {
        self.window
            .iter()
            .filter_map(|c| if let Stop(i) = *c { Some(i) } else { None })
    }

    fn flushed(&self, i: u8) -> bool {
        self.window
            .iter()
            .any(|&c| matches!(c, Flushed(j,_) if i==j))
    }

    fn lost(&self) -> bool {
        self.window
            .iter()
            .rev()
            .find_map(|&c| match c {
                Exit => Some(true),
                Reconnect => Some(false),
                _ => None,
            })
            .unwrap_or(false)
    }

    // External reason arrivals, failed cache receipts, and sync outcomes
    // define retirement. No state or capacity value is read from the gate.
    fn retirement(&self, index: usize) -> Option<Cause> {
        match self.window[index] {
            CacheFailed(_) => Some(Cause::CacheFault),
            Flushed(_, s) | SyncDone(s) if s != Applied => Some(Cause::SyncFailed),
            Stop(_)
                if self.window[..index]
                    .iter()
                    .filter(|a| matches!(a, Stop(_)))
                    .count()
                    >= 2 =>
            {
                Some(Cause::NoCapacity)
            }
            _ => None,
        }
    }

    fn withdrawal(&self, id: u8) -> Option<Cause> {
        if self.did(Claim(id)) {
            return None;
        }
        let pos = self.window.iter().position(|&e| e == Hold(id))?;
        let before = (0..pos).find_map(|i| self.retirement(i));
        before
            .or_else(|| {
                self.window[..pos]
                    .contains(&Exit)
                    .then_some(Cause::ServiceExit)
            })
            .or_else(|| {
                (pos + 1..self.window.len()).find_map(|i| match self.window[i] {
                    Interrupt(j, why) if j == id => Some(why),
                    Exit => Some(Cause::ServiceExit),
                    _ => self.retirement(i),
                })
            })
    }

    fn expected(&self, op: Command) -> Effect {
        let done = |i| {
            self.window.iter().find_map(|&c| match c {
                Lower(j, s) if j == i => Some(s),
                _ => None,
            })
        };
        let sync_done = self.window.iter().any(|e| matches!(e, SyncDone(_)));
        let prefix_ready = !self.did(OrderSync) || sync_done;
        let before = |i| {
            prefix_ready
                && self
                    .holds()
                    .take_while(|&j| j != i)
                    .all(|j| self.flushed(j))
        };
        let available =
            |i| self.did(Hold(i)) && !self.did(Claim(i)) && self.withdrawal(i).is_none();
        let writers = self.did(Written(0))
            && self.did(Written(1))
            && self
                .window
                .iter()
                .filter_map(|&o| match o {
                    OrderWrite(i) => Some(i),
                    _ => None,
                })
                .all(|i| self.did(Written(i)));
        let barrier = prefix_ready
            && self.did(Reclaim)
            && writers
            && self.children.live().next().is_none()
            && self.reasons().all(|i| self.did(Clear(i)));
        let yes = match op {
            OrderWrite(i) => {
                matches!(i, 2 | 3)
                    && !self.did(op)
                    && self.holds().count() == 1
                    && self.holds().any(|h| self.did(Flush(h)) && !self.flushed(h))
            }
            Write(i) => (i < 2 || self.did(OrderWrite(i))) && !self.did(op),
            Written(i) => self.did(Write(i)) && !self.did(op),
            OrderSync => !self.did(op) && self.holds().next().is_none(),
            SendSync => self.did(OrderSync) && writers && !self.did(op),
            SyncDone(_) => self.did(SendSync) && !sync_done,
            Hold(i) => i < 2 && !self.did(op),
            Stop(i) => !self.reasons().take(2).any(|r| r == i),
            Clear(i) => self.reasons().take(2).any(|r| r == i) && !self.did(op),
            Exit => !self.lost(),
            Reconnect => self.lost(),
            Interrupt(i, Cause::Cancel | Cause::Deadline | Cause::PolicyDenied) => available(i),
            Interrupt(..) => false,
            Claim(i) => barrier && before(i) && available(i),
            Forward(i) => self.did(Claim(i)) && !self.did(op),
            Lower(i, _) => self.did(Forward(i)) && done(i).is_none(),
            Reply(i) if !self.did(op) => {
                return done(i)
                    .map(Returned)
                    .or_else(|| self.withdrawal(i).map(Local))
                    .unwrap_or(Wait);
            }
            Reply(_) => false,
            Flush(i) => {
                writers
                    && before(i)
                    && !self.did(op)
                    && (done(i).is_some() || self.withdrawal(i).is_some())
            }
            Flushed(i, _) => self.did(Flush(i)) && !self.flushed(i),
            Cold(valid) => {
                valid
                    && barrier
                    && !self.lost()
                    && (0..self.window.len()).all(|i| self.retirement(i).is_none())
                    && self.holds().all(|i| self.did(Reply(i)) && self.flushed(i))
                    && self.boundaries + 1 < u8::MAX as usize
            }
            Cache(_) | CacheFailed(_) | Reclaim => unreachable!("verified as child events"),
        };
        if yes { Accepted } else { Wait }
    }

    pub(super) fn record(&mut self, stamp: Stamp, result: Effect) -> Result<(), Problem> {
        let Stamp(tag, op) = stamp;
        self.records.push((stamp, result));
        if usize::from(tag) != self.boundaries + 1 {
            return if result == Wait {
                Ok(())
            } else {
                Err(Problem::Stale)
            };
        }
        // Projection to the original lease oracle. The first cut becomes
        // one Hold marker. No synthetic physical submission or completion.
        let empty = self.boundaries != 0;
        let child = match op {
            Cache(a) => Some(a),
            CacheFailed(c) => Some(Action::Terminal(c)),
            Reclaim => Some(Action::Reclaim),
            _ => None,
        };
        if let Some(a) = child {
            self.children
                .observe_from(empty, a, result)
                .map_err(Problem::Child)?;
        } else if result != self.expected(op) {
            return Err(match op {
                _ if result == Wait => Problem::NoProgress,
                Claim(_) => Problem::PrematureClaim,
                Forward(_) => Problem::RepeatedSend,
                Flush(_) | Flushed(..) => Problem::FlushPrefix,
                Cold(_) => Problem::UnsafeCold,
                _ => Problem::Owner,
            });
        }
        if result == Wait {
            return Ok(());
        }
        if (matches!(op, Hold(_) | Stop(_) | Exit | CacheFailed(_))
            || matches!(op,SyncDone(status) if status!=Applied))
            && !self.children.0.contains(&(Action::Hold, Accepted))
        {
            self.children
                .observe_from(empty, Action::Hold, Accepted)
                .map_err(Problem::Child)?;
        }
        if let Cold(true) = op {
            self.boundaries += 1;
            self.window.clear();
            self.children = History::default();
        } else {
            self.window.push(op);
        }
        Ok(())
    }
}
