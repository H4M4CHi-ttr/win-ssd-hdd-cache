//! Synthetic one-child origin writes. IDs are opaque and not reused.
//! Admission order survives delayed submit, errors, cancellation and later writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Queued,
    Sent,
    Terminal,
}

#[derive(Default)]
pub(crate) struct Sequence {
    writes: Vec<(u64, Phase)>,
    cuts: Vec<(u64, usize, Phase)>,
}

impl Sequence {
    fn fresh(&self, id: u64) -> bool {
        !self.writes.iter().any(|w| w.0 == id) && !self.cuts.iter().any(|f| f.0 == id)
    }

    // Only accepted parents enter this sequence. A queued parent remains
    // an obligation even if the lower operation has not been constructed.
    pub(crate) fn admit(&mut self, id: u64) -> bool {
        if !self.fresh(id) {
            return false;
        }
        self.writes.push((id, Phase::Queued));
        true
    }
    pub(crate) fn barrier(&mut self, id: u64) -> bool {
        if !self.fresh(id) {
            return false;
        }
        self.cuts.push((id, self.writes.len(), Phase::Queued));
        true
    }
    fn transition(&mut self, id: u64, from: Phase, to: Phase) -> bool {
        let Some(w) = self.writes.iter_mut().find(|w| w.0 == id && w.1 == from) else {
            return false;
        };
        w.1 = to;
        true
    }
    pub(crate) fn send(&mut self, id: u64) -> bool {
        self.transition(id, Phase::Queued, Phase::Sent)
    }
    // Call only on actual matched terminal. Neither an applied prefix nor
    // the reported count proves termination.
    pub(crate) fn complete(&mut self, id: u64) -> bool {
        self.transition(id, Phase::Sent, Phase::Terminal)
    }
    pub(crate) fn ready(&self, id: u64) -> bool {
        self.cuts.iter().any(|&(f, n, state)| {
            f == id
                && state == Phase::Queued
                && self.writes[..n].iter().all(|w| w.1 == Phase::Terminal)
        })
    }
    pub(crate) fn dispatch(&mut self, id: u64) -> bool {
        if !self.ready(id) {
            return false;
        }
        self.cuts.iter_mut().find(|f| f.0 == id).unwrap().2 = Phase::Sent;
        true
    }
    // Terminal only. Status and durability are checked by replay, never inferred from drain.
    pub(crate) fn settle_flush(&mut self, id: u64) -> bool {
        let Some(f) = self
            .cuts
            .iter_mut()
            .find(|f| f.0 == id && f.2 == Phase::Sent)
        else {
            return false;
        };
        f.2 = Phase::Terminal;
        true
    }
    pub(crate) fn drained(&self) -> bool {
        self.writes.iter().all(|w| w.1 == Phase::Terminal)
            && self.cuts.iter().all(|f| f.2 == Phase::Terminal)
    }
}
