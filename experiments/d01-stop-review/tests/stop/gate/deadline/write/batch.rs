//! Couple the bounded order model to the existing single-FLUSH stop gate.
//! Three accepted synthetic writes and one optional later arrival.
//! The original prior writer and the retired management request remain in Gate.
use super::sequence::Sequence;
use super::*;
use std::collections::BTreeMap;

struct Batch {
    split: BTreeMap<u64, Split>,
    case: Case,
    order: Sequence,
    pending: BTreeMap<u64, Range<usize>>,
    active: BTreeMap<u64, Range<usize>>,
    flush_sent: bool,
    counts: [usize; 4],
}
impl Batch {
    fn new(old: Child) -> Self {
        Self {
            case: Case::new(old, 0..LINE),
            split: BTreeMap::new(),
            order: Sequence::default(),
            pending: BTreeMap::new(),
            active: BTreeMap::new(),
            flush_sent: false,
            counts: [0; 4],
        }
    }
    // Verified origin, independent buffers, no retries of old operations.
    fn enqueue(&mut self, id: u64, span: Range<usize>) -> bool {
        let Some(lines) = mask(&span) else {
            return false;
        };
        if self.flush_sent || !self.order.admit(id) {
            return false;
        }
        self.case.invalid |= lines;
        for (i, count) in self.counts.iter_mut().enumerate() {
            if lines & (1 << i) != 0 {
                *count += 1;
            }
        }
        self.pending.insert(id, span);
        true
    }
    fn start(&mut self, id: u64) -> Decision {
        let Some(span) = self.pending.get(&id) else {
            return Decision::NoRetry;
        };
        let lines = mask(span).unwrap();
        let g = &self.case.t.g;
        let old_lines = mask(self.case.old_range.as_ref().unwrap()).unwrap();
        if (g.children.busy() && lines & old_lines != 0)
            || (g.prior != Transfer::Done && lines & PRIOR != 0)
        {
            return Decision::WaitOrder;
        }
        assert!(self.order.send(id));
        assert_eq!(self.case.invalid & lines, lines);
        self.active.insert(id, self.pending.remove(&id).unwrap());
        Decision::Submit
    }
    fn effect(&mut self, id: u64, n: usize, value: u8) {
        assert!(!self.split.contains_key(&id));
        let span = &self.active[&id];
        assert!(n <= span.len());
        let lines = mask(span).unwrap();
        assert_eq!(self.case.invalid & lines, lines);
        self.case.origin[span.start..span.start + n].fill(value);
    }
    fn finish(&mut self, id: u64) -> bool {
        if self.split.get(&id).is_some_and(|s| !s.settled()) {
            return false;
        }
        if !self.order.complete(id) {
            return false;
        }
        let lines = mask(&self.active.remove(&id).unwrap()).unwrap();
        for (i, count) in self.counts.iter_mut().enumerate() {
            if lines & (1 << i) != 0 {
                *count = count.checked_sub(1).unwrap();
            }
        }
        true
    }
    fn flush(&mut self) -> Effect {
        if !self.order.ready(4) {
            return Wait;
        }
        let t = &mut self.case.t;
        let result = t.g.step(Flush);
        t.h.observe(Flush, result).unwrap();
        if result == Accepted {
            assert!(self.order.dispatch(4));
            self.flush_sent = true;
        }
        result
    }
    fn release_if_drained(&mut self) {
        if self.order.drained() {
            assert_eq!(self.counts, [0; 4]);
            self.case.t.accept(&[Clear(PENDING)]);
        }
    }
}

#[test]
fn old_child_and_later_writer_have_separate_retirement() {
    for old in [Hit(9), Source(9), Store(9)] {
        for prior_first in [false, true] {
            let mut b = Batch::new(old);
            if prior_first {
                b.case.t.accept(&[PriorDone]);
            }
            // Distinct writes on one line must keep their own ownership.
            for (id, span) in [(7, 0..512), (2, 512..1536), (5, 12288..12800)] {
                assert!(b.enqueue(id, span));
            }
            assert!(!b.enqueue(7, 0..512));
            assert_eq!(b.case.invalid, 0b1001);
            assert_eq!(b.counts, [2, 0, 0, 1]);
            assert!(!b.enqueue(20, SIZE..SIZE + 1));
            assert_eq!(b.start(7), Decision::Submit);
            assert_eq!(b.start(2), Decision::Submit);
            assert!(b.order.barrier(4));
            assert!(b.enqueue(1, 1536..2048));
            assert_eq!(b.start(1), Decision::Submit);
            b.effect(7, 512, 7);
            b.effect(2, 512, 2); // partial effect, failed with zero reported
            assert!(b.finish(2));
            assert!(!b.finish(2) && !b.finish(99) && !b.finish(5));
            assert_eq!(b.start(2), Decision::NoRetry);
            assert!(b.active.contains_key(&7));
            assert_eq!(b.counts, [2, 0, 0, 1]);
            assert_eq!(b.flush(), Wait);
            assert!(b.finish(7));
            assert_eq!(b.flush(), Wait); // 5 is queued, not sent
            assert_eq!(b.start(5), Decision::Submit);
            b.effect(5, 512, 5);
            assert_eq!(b.flush(), Wait);
            assert!(b.finish(5));
            if !prior_first {
                assert_eq!(b.flush(), Wait);
                assert!(b.order.ready(4));
                b.case.t.accept(&[PriorDone]);
            }
            assert_eq!(b.flush(), Accepted);
            assert_eq!(b.flush(), Wait);
            b.case.t.accept(&[Flushed]);
            assert!(b.order.settle_flush(4));
            assert_eq!(b.counts, [1, 0, 0, 0]);
            assert_eq!(b.case.t.h.live().collect::<Vec<_>>(), vec![old]);
            assert_eq!(&b.case.origin[512..1024], &[2; 512]);
            assert_eq!(&b.case.origin[1024..1536], &[0x31; 512]);
            b.case.settle_old();
            b.release_if_drained();
            b.case.t.step(Reopen(true), Wait); // 1 did not delay FLUSH, still blocks cold entry
            b.effect(1, 512, 1);
            assert!(b.finish(1));
            b.release_if_drained();
            b.case.t.step(Reopen(true), Accepted);
        }
    }
}

#[test]
fn admitted_overlap_cannot_be_silently_removed() {
    for old in [Hit(9), Source(9), Store(9)] {
        let mut b = Batch::new(old);
        b.case.t.accept(&[PriorDone]);
        assert!(b.enqueue(7, 8192..12288));
        assert!(b.enqueue(2, 0..4096));
        assert!(b.order.barrier(4));
        assert_eq!(b.start(7), Decision::WaitOrder);
        assert_eq!(b.counts, [1, 0, 1, 0]);
        assert_eq!(b.case.invalid, 0b0101);
        assert_eq!(b.start(2), Decision::Submit);
        b.effect(2, 512, 2);
        assert!(b.finish(2));
        b.case.t.step(Interrupt(Cause::Deadline), Wait);
        assert_eq!(b.flush(), Wait);
        assert!(!b.finish(7));
        b.case.t.step(Reopen(true), Wait);
        b.case.settle_old();
        assert_eq!(b.start(7), Decision::Submit);
        b.effect(7, 4096, 7);
        assert_eq!(b.flush(), Wait);
        assert!(b.finish(7));
        assert_eq!(b.flush(), Accepted);
        b.case.t.accept(&[Flushed]);
        assert!(b.order.settle_flush(4));
        b.release_if_drained();
        b.case.t.step(Reopen(true), Accepted);
    }
}

// A split parent owns the original writer reservation until every child ends.
use super::split::{End, Notice, Split, Ticket};

impl Batch {
    fn enqueue_split(
        &mut self,
        id: u64,
        span: Range<usize>,
        parts: &[(u64, Range<usize>)],
    ) -> bool {
        let Some(split) = Split::new(id, span.len(), parts) else {
            return false;
        };
        if !self.enqueue(id, span) {
            return false;
        }
        self.split.insert(id, split);
        true
    }
    fn child_send(&mut self, parent: u64, id: u64) -> bool {
        self.active.contains_key(&parent) && self.split.get_mut(&parent).is_some_and(|s| s.send(id))
    }
    fn fragment(&mut self, parent: u64, id: u64, offset: usize, n: usize, value: u8) -> bool {
        self.record_fragment(
            Ticket {
                parent,
                child: id,
                epoch: 0,
            },
            offset,
            n,
            value,
        )
    }
    fn record_fragment(&mut self, t: Ticket, offset: usize, n: usize, value: u8) -> bool {
        let Some(span) = self.active.get(&t.parent) else {
            return false;
        };
        let Some(range) = self
            .split
            .get_mut(&t.parent)
            .and_then(|s| s.transfer(t, offset, n))
        else {
            return false;
        };
        let lines = mask(span).unwrap();
        assert_eq!(self.case.invalid & lines, lines);
        self.case.origin[span.start + range.start..span.start + range.end].fill(value);
        true
    }
    fn child_end(&mut self, parent: u64, id: u64, status: End, reported: usize) -> bool {
        self.receive(
            Ticket {
                parent,
                child: id,
                epoch: 0,
            },
            status,
            reported,
        ) == Notice::Applied
    }
    fn receive(&mut self, t: Ticket, status: End, reported: usize) -> Notice {
        let Some(s) = self.split.get_mut(&t.parent) else {
            return Notice::Rejected;
        };
        let result = s.notify(t, status, reported);
        if result == Notice::Applied && s.settled() {
            assert!(self.finish(t.parent));
        }
        result
    }
    fn confirm_send(&mut self, t: Ticket) -> bool {
        let Some(s) = self.split.get_mut(&t.parent) else {
            return false;
        };
        if !s.sent(t) {
            return false;
        }
        if s.settled() {
            assert!(self.finish(t.parent));
        }
        true
    }
}

#[test]
fn split_retains_writer_and_flush_until_last_terminal() {
    for old in [Hit(9), Source(9), Store(9)] {
        for order in [
            [31, 12, 8],
            [31, 8, 12],
            [8, 12, 31],
            [8, 31, 12],
            [12, 31, 8],
            [12, 8, 31],
        ] {
            let mut b = Batch::new(old);
            b.case.t.accept(&[PriorDone]);
            let base = 1024;
            assert!(b.enqueue_split(
                7,
                base..base + 6144,
                &[(12, 2048..4096), (31, 0..2048), (8, 4096..6144)]
            ));
            assert!(b.order.barrier(4));
            assert!(!b.child_send(7, 31));
            assert_eq!(b.start(7), Decision::Submit);
            assert!(b.child_send(7, 31) && b.child_send(7, 12));
            assert!(!b.child_send(7, 31));
            assert!(!b.child_end(7, 8, End::Cancelled, 0));
            assert!(b.fragment(7, 31, 0, 2048, 0x42));
            assert!(b.fragment(7, 12, 1536, 512, 0x43));
            assert!(b.fragment(7, 12, 0, 512, 0x43));
            assert!(!b.fragment(7, 12, 511, 2, 0x55));
            assert!(!b.child_end(7, 12, End::Error, 1024));
            assert!(!b.child_end(70, 31, End::Ok, 2048));
            assert!(!b.child_end(7, 70, End::Ok, 2048));
            assert!(!b.child_end(7, 31, End::Ok, 2049));
            for id in order {
                assert!(b.split[&7].summary().is_none());
                assert_eq!(b.counts, [1, 1, 0, 0]);
                assert_eq!(b.flush(), Wait);
                assert!(!b.finish(7));
                if id == 8 {
                    assert!(b.child_send(7, 8));
                    assert!(b.fragment(7, 8, 0, 512, 0x44));
                    b.case.t.step(Interrupt(Cause::Deadline), Wait);
                    assert_eq!(b.flush(), Wait);
                }
                let (status, n) = match id {
                    31 => (End::Ok, 2048),
                    12 => (End::Error, 0),
                    _ => (End::Cancelled, 512),
                };
                assert!(b.child_end(7, id, status, n));
                assert!(!b.child_end(7, id, status, n));
                assert!(!b.fragment(7, id, 512, 1, 0x99));
            }
            assert_eq!(b.counts, [0; 4]);
            let summary = b.split[&7].summary().unwrap();
            assert!(!summary.full_success);
            assert_eq!(
                summary.terminals,
                [
                    (8, End::Cancelled, 512),
                    (12, End::Error, 0),
                    (31, End::Ok, 2048)
                ]
            );
            assert_eq!(summary.affected, [0..2560, 3584..4608]);
            for (i, &v) in b.case.origin.iter().enumerate() {
                let expected = match i {
                    1024..3072 => 0x42,
                    3072..3584 | 4608..5120 => 0x43,
                    5120..5632 => 0x44,
                    _ => 0x31,
                };
                assert_eq!(v, expected, "byte {i}");
            }
            assert_eq!(b.flush(), Accepted);
            assert_eq!(b.flush(), Wait);
            b.case.t.accept(&[Flushed]);
            assert!(b.order.settle_flush(4));
            b.release_if_drained();
            b.case.t.step(Reopen(true), Wait);
            assert_eq!(b.case.t.h.live().collect::<Vec<_>>(), vec![old]);
        }
    }
}

#[test]
fn parent_cancel_requires_a_real_withdrawal_path() {
    let mut b = Batch::new(Source(9));
    b.case.t.accept(&[PriorDone]);
    assert!(b.enqueue_split(7, 0..4096, &[(1, 0..2048), (2, 2048..4096)]));
    assert_eq!(b.start(7), Decision::Submit);
    assert!(b.order.barrier(4));
    assert!(b.child_send(7, 1));
    assert!(b.cancel_active(7));
    assert!(!b.child_send(7, 2));
    assert_eq!(b.flush(), Wait);
    assert!(b.fragment(7, 1, 0, 512, 0x46));
    assert!(b.child_end(7, 1, End::Error, 0));
    assert_eq!(b.flush(), Accepted);
}
impl Batch {
    fn cancel_active(&mut self, parent: u64) -> bool {
        if !self.active.contains_key(&parent) {
            return false;
        }
        let Some(s) = self.split.get_mut(&parent) else {
            return false;
        };
        if !s.cancel(parent) {
            return false;
        }
        if s.settled() {
            assert!(self.finish(parent));
        }
        true
    }
    fn unsent(&mut self, parent: u64, id: u64) -> bool {
        if !self.active.contains_key(&parent) {
            return false;
        }
        let Some(s) = self.split.get_mut(&parent) else {
            return false;
        };
        if !s.confirm_unsent(parent, id) {
            return false;
        }
        if s.settled() {
            assert!(self.finish(parent));
        }
        true
    }
}

#[test]
fn parent_cancel_cut_vs_reservation_claim_and_dispatch() {
    // 31 was sent. 12 races cancellation. 8 remains queued.
    for old in [Hit(9), Source(9), Store(9)] {
        for cut in 0..=3 {
            for first_done in 0..=2 {
                let mut b = Batch::new(old);
                b.case.t.accept(&[PriorDone]);
                assert!(b.enqueue_split(
                    7,
                    0..4096,
                    &[(31, 0..1024), (12, 1024..3072), (8, 3072..4096)]
                ));
                assert_eq!(b.start(7), Decision::Submit);
                assert!(b.child_send(7, 31));
                assert!(b.fragment(7, 31, 256, 256, 0x42));
                assert!(b.order.barrier(4));
                let s = b.split.get_mut(&7).unwrap();
                if cut >= 1 {
                    assert!(s.reserve(12));
                }
                if cut >= 2 {
                    assert!(s.claim(12));
                }
                if cut >= 3 {
                    assert!(s.dispatch(12));
                }
                if first_done == 0 {
                    assert!(b.child_end(7, 31, End::Error, 0));
                }
                assert!(!b.cancel_active(88));
                assert!(!b.unsent(7, 12));
                assert_eq!(b.flush(), Wait);
                assert!(b.cancel_active(7));
                assert!(!b.cancel_active(7));
                assert!(!b.child_send(7, 8));
                assert!(!b.child_send(7, 31));
                assert!(!b.child_send(7, 12));
                assert!(!b.unsent(7, 31));
                assert!(!b.unsent(7, 8));
                assert!(!b.unsent(77, 12));
                assert!(!b.child_end(7, 8, End::Cancelled, 0));
                if first_done != 0 || cut != 0 {
                    assert_eq!(b.flush(), Wait);
                }
                if first_done == 1 {
                    assert!(b.child_end(7, 31, End::Error, 0));
                }
                if cut != 0 {
                    assert_eq!(b.flush(), Wait);
                    assert!(!b.finish(7));
                    assert_eq!(b.counts, [1, 0, 0, 0]);
                }
                let s = b.split.get_mut(&7).unwrap();
                assert!(!s.claim(12));
                assert_eq!(s.dispatch(12), cut == 2);
                assert!(!s.dispatch(12));
                if cut == 1 {
                    assert!(!b.child_end(7, 12, End::Cancelled, 0));
                    assert!(b.unsent(7, 12));
                } else {
                    assert!(!b.unsent(7, 12));
                }
                assert!(!b.unsent(7, 12));
                if cut >= 2 {
                    assert!(b.fragment(7, 12, 0, 512, 0x43));
                    assert_eq!(b.flush(), Wait);
                    assert!(b.child_end(7, 12, End::Cancelled, 0));
                    assert!(!b.child_end(7, 12, End::Cancelled, 0));
                }
                if first_done == 2 {
                    assert_eq!(b.flush(), Wait);
                    assert!(b.child_end(7, 31, End::Error, 0));
                }
                let summary = b.split[&7].summary().unwrap();
                assert_eq!(
                    summary.withdrawn,
                    if cut >= 2 { vec![8] } else { vec![8, 12] }
                );
                assert_eq!(
                    summary.affected,
                    if cut >= 2 {
                        vec![256..512, 1024..1536]
                    } else {
                        std::iter::once(256..512).collect::<Vec<_>>()
                    }
                );
                assert_eq!(summary.terminals.len(), if cut >= 2 { 2 } else { 1 });
                assert!(!summary.full_success);
                assert_eq!(b.counts, [0; 4]);
                assert!(!b.finish(7));
                assert_eq!(b.flush(), Accepted);
                assert_eq!(b.flush(), Wait);
                b.case.t.accept(&[Flushed]);
                assert!(b.order.settle_flush(4));
                b.release_if_drained();
                b.case.t.step(Reopen(true), Wait);
                b.case.settle_old();
                b.case.t.step(Reopen(true), Accepted);
            }
        }
    }
}

mod replacement;

#[test]
fn early_terminal_must_survive_confirmation_without_replay() {
    let mut b = Batch::new(Source(9));
    b.case.t.accept(&[PriorDone]);
    assert!(b.enqueue_split(7, 0..4096, &[(12, 0..2048), (8, 2048..4096)]));
    assert_eq!(b.start(7), Decision::Submit);
    assert!(b.order.barrier(4));
    let ticket = super::split::Ticket {
        parent: 7,
        child: 12,
        epoch: 0,
    };
    let s = b.split.get_mut(&7).unwrap();
    assert!(s.reserve(12) && s.claim(12) && s.begin_send(ticket));
    assert!(b.cancel_active(7));
    assert_eq!(b.receive(ticket, End::Cancelled, 0), Notice::Buffered);
    assert_eq!(b.flush(), Wait);
    assert!(b.confirm_send(ticket));
    assert_eq!(b.flush(), Accepted);
}
mod early;
