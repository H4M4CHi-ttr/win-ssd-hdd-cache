//! Bounded synthetic parent. No child ID reuse within this parent.
//! Explicit transfer fragments, completion reports and persistence are distinct.
use std::collections::BTreeMap;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum End {
    Ok,
    Error,
    Cancelled,
}

// Each transition is one serialized decision within the surviving parent.
// Claimed is irreversible even before lower submission. A reservation is not.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    Queued,
    Reserved,
    Claimed,
    Dispatching,
    Sent,
    Withdrawn,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Ticket {
    pub parent: u64,
    pub child: u64,
    pub epoch: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Notice {
    Buffered,
    Applied,
    Duplicate,
    Conflict,
    Rejected,
}

struct Part {
    early: Option<(End, usize)>,
    conflict: bool,
    epoch: u64,
    span: Range<usize>,
    state: State,
    end: Option<(End, usize)>,
}

pub(crate) struct Split {
    parent: u64,
    cancelling: bool,
    children: BTreeMap<u64, Part>,
    applied: Vec<bool>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Summary {
    pub affected: Vec<Range<usize>>,
    pub withdrawn: Vec<u64>,
    pub terminals: Vec<(u64, End, usize)>,
    pub full_success: bool,
}

impl Split {
    // Require an exact partition. Offsets are parent-relative, never absolute.
    pub(crate) fn new(parent: u64, len: usize, parts: &[(u64, Range<usize>)]) -> Option<Self> {
        if len == 0 || len > 16384 || parts.is_empty() {
            return None;
        }
        let mut children = BTreeMap::new();
        let mut ordered = parts.to_vec();
        ordered.sort_by_key(|(_, s)| s.start);
        let mut next = 0;
        for (id, span) in ordered {
            if span.start != next || span.is_empty() || span.end > len {
                return None;
            }
            next = span.end;
            if children
                .insert(
                    id,
                    Part {
                        early: None,
                        conflict: false,
                        span,
                        state: State::Queued,
                        epoch: 0,
                        end: None,
                    },
                )
                .is_some()
            {
                return None;
            }
        }
        if next != len {
            return None;
        }
        Some(Self {
            parent,
            cancelling: false,
            children,
            applied: vec![false; len],
        })
    }
    fn transition(&mut self, id: u64, from: State, to: State) -> bool {
        let Some(c) = self.children.get_mut(&id) else {
            return false;
        };
        if c.state != from {
            return false;
        }
        c.state = to;
        true
    }
    pub(crate) fn reserve(&mut self, id: u64) -> bool {
        !self.cancelling && self.transition(id, State::Queued, State::Reserved)
    }
    // Compatibility calls belong to the original worker only.
    fn original(&self, id: u64) -> Ticket {
        Ticket {
            parent: self.parent,
            child: id,
            epoch: 0,
        }
    }
    fn current(&self, t: Ticket) -> bool {
        self.parent == t.parent
            && self
                .children
                .get(&t.child)
                .is_some_and(|c| c.epoch == t.epoch)
    }
    // Serialized compare-and-replace against surviving shared state.
    // Once dispatch starts, local absence of a receipt is never proof of nonissue.
    pub(crate) fn replace(&mut self, t: Ticket) -> Option<Ticket> {
        if !self.current(t) {
            return None;
        }
        let c = self.children.get_mut(&t.child)?;
        if !matches!(c.state, State::Reserved | State::Claimed) {
            return None;
        }
        c.epoch = c.epoch.checked_add(1)?;
        Some(Ticket {
            epoch: c.epoch,
            ..t
        })
    }
    pub(crate) fn owner_claim(&mut self, t: Ticket) -> bool {
        self.current(t)
            && !self.cancelling
            && self.transition(t.child, State::Reserved, State::Claimed)
    }
    pub(crate) fn claim(&mut self, id: u64) -> bool {
        self.owner_claim(self.original(id))
    }
    pub(crate) fn begin_send(&mut self, t: Ticket) -> bool {
        self.current(t) && self.transition(t.child, State::Claimed, State::Dispatching)
    }
    pub(crate) fn sent(&mut self, t: Ticket) -> bool {
        if !self.current(t) || !self.transition(t.child, State::Dispatching, State::Sent) {
            return false;
        }
        let c = self.children.get_mut(&t.child).unwrap();
        // Confirmation is recorded even when contradictory receipts forbid retirement.
        if !c.conflict {
            c.end = c.early.take();
        }
        true
    }
    pub(crate) fn dispatch(&mut self, id: u64) -> bool {
        let t = self.original(id);
        self.begin_send(t) && self.sent(t)
    }
    pub(crate) fn send(&mut self, id: u64) -> bool {
        self.reserve(id) && self.claim(id) && self.dispatch(id)
    }
    pub(crate) fn cancel(&mut self, parent: u64) -> bool {
        if parent != self.parent || self.cancelling || self.settled() {
            return false;
        }
        self.cancelling = true;
        for c in self.children.values_mut() {
            // Only a child still wholly owned by this queue is provably unsent.
            if c.state == State::Queued {
                c.state = State::Withdrawn;
            }
        }
        true
    }
    // Explicit acknowledgement from the owner of a revocable reservation.
    pub(crate) fn confirm_unsent(&mut self, parent: u64, id: u64) -> bool {
        self.withdraw(Ticket {
            parent,
            child: id,
            epoch: 0,
        })
    }
    pub(crate) fn withdraw(&mut self, t: Ticket) -> bool {
        self.current(t)
            && self.cancelling
            && self.transition(t.child, State::Reserved, State::Withdrawn)
    }
    pub(crate) fn fragment(&mut self, id: u64, offset: usize, len: usize) -> Option<Range<usize>> {
        self.transfer(self.original(id), offset, len)
    }
    pub(crate) fn transfer(
        &mut self,
        t: Ticket,
        offset: usize,
        len: usize,
    ) -> Option<Range<usize>> {
        if !self.current(t) {
            return None;
        }
        let c = self.children.get(&t.child)?;
        if !matches!(c.state, State::Dispatching | State::Sent)
            || c.early.is_some()
            || c.end.is_some()
            || c.conflict
            || offset.checked_add(len)? > c.span.len()
        {
            return None;
        }
        let start = c.span.start + offset;
        let range = start..start + len;
        if self.applied[range.clone()].contains(&true) {
            return None;
        }
        self.applied[range.clone()].fill(true);
        Some(range)
    }
    pub(crate) fn terminal(&mut self, parent: u64, id: u64, status: End, reported: usize) -> bool {
        let t = Ticket {
            parent,
            child: id,
            epoch: 0,
        };
        // Legacy synchronous replay has no way to report a pending receipt.
        if !self
            .children
            .get(&id)
            .is_some_and(|c| c.state == State::Sent)
        {
            return false;
        }
        self.notify(t, status, reported) == Notice::Applied
    }
    pub(crate) fn notify(&mut self, t: Ticket, status: End, reported: usize) -> Notice {
        if !self.current(t) {
            return Notice::Rejected;
        }
        let c = self.children.get_mut(&t.child).unwrap();
        if !matches!(c.state, State::Dispatching | State::Sent) {
            return Notice::Rejected;
        }
        if c.conflict {
            return Notice::Conflict;
        }
        if let Some(previous) = c.early.or(c.end) {
            if previous == (status, reported) {
                return Notice::Duplicate;
            }
            // A contradictory pending receipt is sticky. Never overwrite a
            // previously committed terminal or attempt a second retirement.
            if c.early.is_some() {
                c.conflict = true;
            }
            return Notice::Conflict;
        }
        if reported > c.span.len()
            || self.applied[c.span.start..c.span.start + reported].contains(&false)
        {
            return Notice::Rejected;
        }
        if c.state == State::Dispatching {
            c.early = Some((status, reported));
            Notice::Buffered
        } else {
            c.end = Some((status, reported));
            Notice::Applied
        }
    }
    pub(crate) fn settled(&self) -> bool {
        self.children
            .values()
            .all(|c| c.state == State::Withdrawn || c.end.is_some())
    }
    pub(crate) fn summary(&self) -> Option<Summary> {
        if !self.settled() {
            return None;
        }
        let mut affected = Vec::new();
        let mut start = None;
        for (i, set) in self.applied.iter().copied().chain([false]).enumerate() {
            if set {
                start.get_or_insert(i);
            } else if let Some(lo) = start.take() {
                affected.push(lo..i);
            }
        }
        let terminals = self
            .children
            .iter()
            .filter_map(|(&id, c)| c.end.map(|(status, n)| (id, status, n)))
            .collect();
        let full_success = self
            .children
            .values()
            .all(|c| c.end == Some((End::Ok, c.span.len())));
        Some(Summary {
            affected,
            terminals,
            withdrawn: self
                .children
                .iter()
                .filter_map(|(&id, c)| (c.state == State::Withdrawn).then_some(id))
                .collect(),
            full_success,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_partition_and_identity_are_required() {
        for invalid in [
            vec![],
            vec![(1, 0..2), (1, 2..4)],
            vec![(1, 0..3), (2, 2..4)],
            vec![(1, 0..1), (2, 2..4)],
            vec![(1, 0..4), (2, 4..4)],
            vec![(1, 0..5)],
            vec![(1, 0..3)],
        ] {
            assert!(Split::new(7, 4, &invalid).is_none());
        }
        let mut s = Split::new(7, 4, &[(1, 0..2), (2, 2..4)]).unwrap();
        assert!(s.send(1));
        assert!(s.fragment(1, usize::MAX, 1).is_none());
        assert_eq!(s.fragment(1, 1, 1), Some(1..2));
        assert!(!s.terminal(7, 1, End::Ok, 1)); // a tail cannot cover the prefix
        assert!(!s.terminal(8, 1, End::Error, 0));
        assert!(s.terminal(7, 1, End::Error, 0));
        assert!(!s.terminal(7, 1, End::Error, 0));
        assert!(s.summary().is_none());
        assert!(s.send(2));
        assert!(s.summary().is_none());
        assert!(s.terminal(7, 2, End::Ok, 0));
        let result = s.summary().unwrap();
        assert!(!result.full_success);
        assert_eq!(result.affected, vec![1..2]);
    }

    #[test]
    fn all_small_fragment_maps_match_a_byte_oracle() {
        // Three unequal spans, out-of-order fragments and a missing-middle case.
        for bits in 0u16..512 {
            let parts = [(4, 0..2), (2, 2..6), (7, 6..9)];
            let mut s = Split::new(6, 9, &parts).unwrap();
            for (id, range) in parts {
                assert!(s.send(id));
                let mut full = true;
                for p in range.clone().rev() {
                    if bits & (1 << p) != 0 {
                        assert_eq!(s.fragment(id, p - range.start, 1), Some(p..p + 1));
                    } else {
                        full = false;
                    }
                }
                assert!(s.terminal(
                    6,
                    id,
                    if full { End::Ok } else { End::Error },
                    if full { range.len() } else { 0 }
                ));
            }
            let result = s.summary().unwrap();
            assert_eq!(result.full_success, bits == 511);
            let expected: Vec<usize> = (0..9).filter(|p| bits & (1 << p) != 0).collect();
            let actual: Vec<usize> = result.affected.iter().flat_map(|r| r.clone()).collect();
            assert_eq!(actual, expected);
            assert!(
                result
                    .affected
                    .windows(2)
                    .all(|pair| pair[0].end < pair[1].start)
            );
        }
    }
}

#[test]
fn stale_worker_cannot_reclaim_another_reservation_or_wrap_its_epoch() {
    let mut s = Split::new(7, 4, &[(1, 0..2), (2, 2..4)]).unwrap();
    assert!(s.reserve(1) && s.reserve(2));
    let original = s.original(1);
    let next = s.replace(original).unwrap();
    assert!(!s.owner_claim(original));
    assert!(!s.owner_claim(Ticket { parent: 8, ..next }));
    assert!(s.cancel(7));
    assert!(!s.withdraw(Ticket { child: 2, ..next }));
    assert!(s.withdraw(next));
    assert!(!s.settled());
    s.children.get_mut(&2).unwrap().epoch = u64::MAX;
    let last = Ticket {
        parent: 7,
        child: 2,
        epoch: u64::MAX,
    };
    assert!(s.replace(last).is_none());
    assert!(!s.confirm_unsent(7, 2));
    assert!(s.withdraw(last));
    assert_eq!(s.summary().unwrap().withdrawn, [1, 2]);
}

impl Split {
    pub(crate) fn dispatch_size(&self, t: Ticket) -> Option<usize> {
        let c = self.children.get(&t.child)?;
        (self.current(t) && c.state == State::Dispatching).then(|| c.span.len())
    }
}

#[test]
fn delayed_stream_is_bound_to_the_active_dispatch() {
    let mut s = Split::new(7, 8, &[(1, 0..3), (2, 3..8)]).unwrap();
    let old = s.original(2);
    assert!(s.reserve(2));
    let next = s.replace(old).unwrap();
    assert_eq!(s.dispatch_size(next), None);
    assert!(s.owner_claim(next) && s.begin_send(next));
    assert_eq!(s.dispatch_size(old), None);
    assert_eq!(s.dispatch_size(next), Some(5));
    assert!(s.sent(next));
    assert_eq!(s.dispatch_size(next), None);
}
