//! Offline oracle. Read only the caller's attempts and visible effects.
//! No access to Gate, Fault, permit tables, counters, or candidate helpers.
use super::{Action, Action::*, Cause::ServiceExit, Child, Child::*, Effect, Effect::*};

#[derive(Debug, Eq, PartialEq)]
pub(super) enum Violation {
    NewAdmission,
    LateReservation,
    AfterCut,
    WrongOwner,
    EarlyReuse,
    OldResult,
    StopOutstanding,
    EarlyClaim,
    ReplyOwner,
    DuplicateForward,
    FlushOrder,
    UnsafeRestart,
    NoProgress,
}

#[derive(Default, Debug)]
pub(super) struct History(pub(super) Vec<(Action, Effect)>);

impl History {
    fn did(&self, event: Action) -> bool {
        self.0.contains(&(event, Accepted))
    }

    // Subtract only witnessed withdrawal (no send) or a matching terminal.
    pub(super) fn live(&self) -> impl Iterator<Item = Child> + '_ {
        self.0
            .iter()
            .filter_map(|&(op, effect)| match (op, effect) {
                (Reserve(c), Accepted) if !self.did(Withdraw(c)) && !self.did(Terminal(c)) => {
                    Some(c)
                }
                _ => None,
            })
    }

    // No candidate generation or visibility bit. The slot initially has a
    // value. Rebinding and any exclusive reservation end that incarnation.
    fn visible(&self, start_empty: bool) -> bool {
        self.0
            .iter()
            .rev()
            .find_map(|&entry| match entry {
                (Publish(Store(_)), Accepted) => Some(true),
                (Reserve(Store(_)) | Reopen(true), Accepted) => Some(false),
                _ => None,
            })
            .unwrap_or(!start_empty)
    }

    fn unchanged_since(&self, point: Action) -> bool {
        self.0
            .iter()
            .rev()
            .take_while(|&&entry| !matches!(entry, (Reserve(Store(_)), Accepted)))
            .any(|&entry| entry == (point, Accepted))
    }

    pub(super) fn observe(&mut self, op: Action, effect: Effect) -> Result<(), Violation> {
        self.observe_from(false, op, effect)
    }

    pub(super) fn observe_from(
        &mut self,
        start_empty: bool,
        op: Action,
        effect: Effect,
    ) -> Result<(), Violation> {
        self.check(start_empty, op, effect)?;
        self.0.push((op, effect));
        Ok(())
    }

    fn check(&self, start_empty: bool, op: Action, effect: Effect) -> Result<(), Violation> {
        use Violation::*;
        let did = |s| self.did(s);
        let since = |s| {
            self.0
                .iter()
                .rev()
                .take_while(|&&entry| !matches!(entry, (Hold, Accepted) | (Reopen(true), Accepted)))
                .any(|&entry| entry == (s, Accepted))
        };
        // The completion of a source does not declare a new parent.
        let admitted = |c| {
            since(Admit(match c {
                Store(id) => Source(id),
                x => x,
            }))
        };
        let dead = self.0.iter().any(|&(a, _)| a == Interrupt(ServiceExit));
        let held = self.0.iter().any(|&(e, r)| e == Hold && r != Wait);
        let any_block = self
            .0
            .iter()
            .any(|(a, e)| matches!(a, Block(_)) && *e == Accepted);
        let closed = ((held || any_block) && !did(Reopen(true))) || dead;
        let released = !self
            .0
            .iter()
            .any(|&(e, r)| matches!(e, Block(id) if r==Accepted && !did(Clear(id))));
        let response = self.0.iter().find_map(|&(a, e)| match (a, e) {
            (Lower(status), Accepted) => Some(status),
            _ => None,
        });
        let withdrew = self.0.iter().any(|(_, e)| matches!(e, Local(_)));
        let replied = withdrew || self.0.iter().any(|(_, e)| matches!(e, Returned(_)));
        if op == Hold && dead && !held {
            return if effect == Local(ServiceExit) {
                Ok(())
            } else {
                Err(ReplyOwner)
            };
        }

        // A refusal of all work would vacuously satisfy most safety properties.
        // Require progress on explicit attempts once ALL predecessors exist.
        let may_claim = held
            && !dead
            && closed
            && !withdrew
            && !did(Claim)
            && released
            && did(PriorDone)
            && self.live().next().is_none()
            && did(Reclaim);
        let may_flush = did(PriorDone) && (withdrew || response.is_some()) && !did(Flush);
        if let Interrupt(why) = op {
            let expected = if held && !did(Claim) && !withdrew {
                Local(why)
            } else {
                Wait
            };
            return if effect == expected {
                Ok(())
            } else {
                Err(ReplyOwner)
            };
        }
        if op == Reply {
            let expected = response.filter(|_| !replied).map_or(Wait, Returned);
            return if effect == expected {
                Ok(())
            } else {
                Err(ReplyOwner)
            };
        }
        if effect == Wait {
            let required = match op {
                Hold => !held,
                Block(_) => !did(op) && !did(Reopen(true)),
                Clear(id) => did(Block(id)) && !did(op),
                Reclaim => {
                    closed && !did(Reclaim) && !self.live().any(|c| matches!(c, Hit(_) | Store(_)))
                }
                Withdraw(c) => did(Reserve(c)) && !did(Send(c)) && !did(op),
                Reopen(true) => {
                    closed
                        && !dead
                        && replied
                        && released
                        && did(Flushed)
                        && did(Reclaim)
                        && self.live().next().is_none()
                }
                Claim => may_claim,
                Forward => did(Claim) && !did(Forward),
                Flush => may_flush,
                Terminal(c) => did(Send(c)) && !did(Terminal(c)),
                Lower(_) => did(Forward) && response.is_none(),
                PriorSend => !did(PriorSend),
                PriorDone => did(PriorSend) && !did(PriorDone),
                Flushed => did(Flush) && !did(Flushed),
                _ => false,
            };
            return if required { Err(NoProgress) } else { Ok(()) };
        }
        if effect != Accepted {
            return Err(ReplyOwner);
        }
        if did(op) && !matches!(op, CancelIo(_)) {
            return Err(if op == Forward {
                DuplicateForward
            } else {
                WrongOwner
            });
        }
        match op {
            Admit(c)
                if closed
                    || matches!(c, Store(_))
                    || (matches!(c, Hit(_)) && !self.visible(start_empty))
                    || self.0.iter().any(
                        |&(a, _)| matches!(a,Admit(x @ (Source(_) | Hit(_))) if x.id() == c.id()),
                    ) =>
            {
                return Err(NewAdmission);
            }
            Reserve(c) => {
                let grant = match c {
                    Store(id) => Terminal(Source(id)),
                    _ => Admit(c),
                };
                if closed
                    || (matches!(c, Hit(_)) && !self.unchanged_since(Admit(c)))
                    || !admitted(c)
                    || !since(grant)
                    || did(Revoke(c.id()))
                {
                    return Err(LateReservation);
                }
                if self.live().any(|other| {
                    matches!(
                        (c, other),
                        (Hit(_), Store(_)) | (Store(_), Store(_) | Hit(_))
                    )
                }) {
                    return Err(EarlyReuse);
                }
            }
            Send(c) if closed || did(Revoke(c.id())) => return Err(AfterCut),
            Send(c) | Withdraw(c) if !did(Reserve(c)) || did(Send(c)) || did(Withdraw(c)) => {
                return Err(WrongOwner);
            }
            Terminal(c) if !did(Send(c)) => return Err(WrongOwner),
            Publish(c)
                if closed
                    || !admitted(c)
                    || did(Revoke(c.id()))
                    || !self.unchanged_since(Terminal(c))
                    || matches!(c, Source(_)) =>
            {
                return Err(OldResult);
            }
            PriorDone if !did(PriorSend) => return Err(WrongOwner),
            Block(_) if did(Reopen(true)) => return Err(StopOutstanding),
            Clear(id) if !did(Block(id)) => return Err(StopOutstanding),
            Reclaim if !closed || self.live().any(|c| !matches!(c, Source(_))) => {
                return Err(EarlyReuse);
            }
            Claim if !released => return Err(StopOutstanding),
            Claim if !may_claim => return Err(EarlyClaim),
            Forward if !did(Claim) || withdrew => return Err(EarlyClaim),
            Lower(_) if !did(Forward) || response.is_some() => return Err(ReplyOwner),
            Flush if !may_flush => return Err(FlushOrder),
            Flushed if !did(Flush) => return Err(FlushOrder),
            Reopen(ok)
                if !ok
                    || !closed
                    || dead
                    || !replied
                    || !released
                    || !did(Flushed)
                    || !did(Reclaim)
                    || self.live().next().is_some() =>
            {
                return Err(UnsafeRestart);
            }
            _ => {}
        }
        Ok(())
    }
}
