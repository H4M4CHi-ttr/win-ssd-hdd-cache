//! Synthetic evidence join, not a product wait on telemetry. The producer's
//! final count and loss decision are independent of the completion report.
//! The fixture owns the batch, so a callback cannot bypass this join.
use super::*;
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Event {
    Sent,
    Complete(End, usize),
    Fragment {
        seq: usize,
        offset: usize,
        len: usize,
        byte: u8,
    },
    Seal {
        count: usize,
        loss: bool,
    },
}
use Event::*;
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ResultCode {
    Pending,
    Applied,
    Duplicate,
    WrongTicket,
    Conflict,
}
use ResultCode::*;

#[derive(Default)]
struct Stream {
    sent: bool,
    end: Option<(End, usize)>,
    count: Option<usize>,
    fragments: BTreeMap<usize, (usize, usize, u8)>,
    conflict: bool,
    done: bool,
}
impl Stream {
    fn push(&mut self, event: Event, size: usize) -> ResultCode {
        if self.conflict {
            return Conflict;
        }
        let bad = match event {
            Sent if self.sent => return Duplicate,
            Sent => {
                self.sent = true;
                false
            }
            Complete(status, n) => {
                if self.end == Some((status, n)) {
                    return Duplicate;
                }
                if self.end.is_some() || n > size {
                    true
                } else {
                    self.end = Some((status, n));
                    false
                }
            }
            Seal { count, loss } => {
                if !loss && self.count == Some(count) {
                    return Duplicate;
                }
                if loss
                    || count > size
                    || self.count.is_some()
                    || self.fragments.keys().any(|&k| k >= count)
                {
                    true
                } else {
                    self.count = Some(count);
                    false
                }
            }
            Fragment {
                seq,
                offset,
                len,
                byte,
            } => {
                if self.fragments.get(&seq) == Some(&(offset, len, byte)) {
                    return Duplicate;
                }
                if len == 0
                    || offset.checked_add(len).is_none_or(|end| end > size)
                    || seq >= self.count.unwrap_or(size)
                    || self.fragments.contains_key(&seq)
                    || self
                        .fragments
                        .values()
                        .any(|&(o, n, _)| offset < o + n && o < offset + len)
                {
                    true
                } else {
                    self.fragments.insert(seq, (offset, len, byte));
                    false
                }
            }
        };
        if bad {
            self.conflict = true;
            return Conflict;
        }
        if !self.sent || self.count != Some(self.fragments.len()) {
            return Pending;
        }
        let Some((_, reported)) = self.end else {
            return Pending;
        };
        // Keys are unique and in [0,count). Check only the reported prefix;
        // all other witnessed fragments must still be preserved, even on error.
        let mut covered = vec![false; size];
        for &(o, n, _) in self.fragments.values() {
            covered[o..o + n].fill(true);
        }
        if covered[..reported].contains(&false) {
            self.conflict = true;
            return Conflict;
        }
        Applied
    }
}

struct Join {
    batch: Batch,
    streams: BTreeMap<u64, (Ticket, usize, Stream)>,
}
impl Join {
    fn new(old: Child) -> Self {
        let batch = super::before_transfers(old);
        let mut streams = BTreeMap::new();
        for ticket in [A, B] {
            let size = batch.split[&ticket.parent].dispatch_size(ticket).unwrap();
            streams.insert(ticket.child, (ticket, size, Stream::default()));
        }
        Self { batch, streams }
    }
    fn push(&mut self, t: Ticket, event: Event) -> ResultCode {
        let Some((ticket, size, s)) = self.streams.get_mut(&t.child) else {
            return WrongTicket;
        };
        if *ticket != t {
            return WrongTicket;
        }
        let result = s.push(event, *size);
        if result != Applied {
            return result;
        }
        assert!(!s.done);
        let (status, reported) = s.end.unwrap();
        for &(offset, n, byte) in s.fragments.values() {
            assert!(self.batch.record_fragment(t, offset, n, byte));
        }
        assert_eq!(self.batch.receive(t, status, reported), Notice::Buffered);
        assert!(self.batch.confirm_send(t));
        s.done = true;
        Applied
    }
    fn flush(&mut self) -> Effect {
        if self.streams.values().any(|(_, _, s)| s.conflict) {
            return Wait;
        }
        self.batch.flush()
    }
}
const EMPTY: Event = Seal {
    count: 0,
    loss: false,
};
const FIRST: Event = Fragment {
    seq: 0,
    offset: 0,
    len: 256,
    byte: 0x42,
};
const LAST: Event = Fragment {
    seq: 1,
    offset: 768,
    len: 256,
    byte: 0x43,
};
const TWO: Event = Seal {
    count: 2,
    loss: false,
};
fn finish_a(j: &mut Join) {
    for e in [
        Sent,
        Complete(End::Ok, 2048),
        Fragment {
            seq: 0,
            offset: 0,
            len: 2048,
            byte: 0x44,
        },
    ] {
        assert_eq!(j.push(A, e), Pending);
    }
    assert_eq!(
        j.push(
            A,
            Seal {
                count: 1,
                loss: false
            }
        ),
        Applied
    );
}

#[test]
fn zero_report_does_not_end_the_transfer_stream() {
    let mut j = Join::new(Source(9));
    finish_a(&mut j);
    assert_eq!(j.push(B, Sent), Pending);
    assert_eq!(j.push(B, Complete(End::Error, 0)), Pending);
    assert_eq!(j.flush(), Wait);
    assert_eq!(j.push(B, EMPTY), Applied);
    assert_eq!(j.batch.split[&7].summary().unwrap().affected, vec![0..2048]);
    assert_eq!(j.flush(), Accepted);
}

fn permute(events: &mut [Event], i: usize, visit: &mut impl FnMut(&[Event])) {
    if i == events.len() {
        visit(events);
        return;
    }
    for k in i..events.len() {
        events.swap(i, k);
        permute(events, i + 1, visit);
        events.swap(i, k);
    }
}

#[test]
fn fragmented_receipts_in_all_orders() {
    let mut cases = 0;
    for old in [Source(9), Store(9), Hit(9)] {
        for (status, n) in [(End::Error, 0), (End::Cancelled, 256), (End::Ok, 256)] {
            permute(
                &mut [Sent, Complete(status, n), TWO, FIRST, LAST],
                0,
                &mut |events| {
                    let mut j = Join::new(old);
                    finish_a(&mut j);
                    for (idx, &event) in events.iter().enumerate() {
                        assert_eq!(j.flush(), Wait);
                        assert_eq!(j.batch.counts, [1, 0, 0, 0]);
                        assert!(!j.batch.finish(7));
                        assert_eq!(j.push(B, event), if idx == 4 { Applied } else { Pending });
                        assert_eq!(j.push(B, event), Duplicate);
                        if idx != 4 {
                            assert!(j.batch.split[&7].summary().is_none());
                        }
                    }
                    let summary = j.batch.split[&7].summary().unwrap();
                    assert_eq!(summary.affected, [0..2304, 2816..3072]);
                    assert_eq!(summary.terminals, [(12, End::Ok, 2048), (31, status, n)]);
                    assert_eq!(summary.withdrawn, [8]);
                    let data = &j.batch.case.origin;
                    for (range, value) in [
                        (0..2048, 0x44),
                        (2048..2304, 0x42),
                        (2304..2816, 0x31),
                        (2816..3072, 0x43),
                        (3072..4096, 0x31),
                    ] {
                        assert!(data[range].iter().all(|&x| x == value));
                    }
                    assert_eq!(j.flush(), Accepted);
                    assert_eq!(j.flush(), Wait);
                    j.batch.case.t.accept(&[Flushed]);
                    assert!(j.batch.order.settle_flush(4));
                    j.batch.release_if_drained();
                    j.batch.case.t.step(Reopen(true), Wait);
                    j.batch.case.settle_old();
                    j.batch.case.t.step(Reopen(true), Accepted);
                    cases += 1;
                },
            );
        }
    }
    assert_eq!(cases, 1080);
}

#[test]
fn holes_are_not_filled_from_a_report_or_another_ticket() {
    let mut j = Join::new(Hit(9));
    finish_a(&mut j);
    for event in [Complete(End::Error, 0), Sent, TWO, LAST] {
        assert_eq!(j.push(B, event), Pending);
    }
    for ticket in [
        Ticket { epoch: 1, ..B },
        Ticket { parent: 99, ..B },
        Ticket { child: 8, ..B },
    ] {
        assert_eq!(j.push(ticket, FIRST), WrongTicket);
    }
    j.batch.case.t.step(Interrupt(Cause::Deadline), Wait);
    assert_eq!(j.flush(), Wait);
    assert!(!j.batch.finish(7));
    assert_eq!(j.push(B, FIRST), Applied);
    assert_eq!(j.flush(), Accepted);
}

#[test]
fn contradictions_or_loss_are_sticky() {
    for bad in [
        Seal {
            count: 2,
            loss: true,
        },
        Seal {
            count: 1,
            loss: false,
        },
        EMPTY,
        Complete(End::Cancelled, 0),
        Complete(End::Error, 2048),
        Fragment {
            seq: 0,
            offset: 0,
            len: 256,
            byte: 1,
        },
        Fragment {
            seq: 1,
            offset: 255,
            len: 1,
            byte: 2,
        },
        Fragment {
            seq: 2,
            offset: 768,
            len: 256,
            byte: 3,
        },
        Fragment {
            seq: 1,
            offset: usize::MAX,
            len: 1,
            byte: 4,
        },
    ] {
        let mut j = Join::new(Store(9));
        finish_a(&mut j);
        for event in [Complete(End::Error, 0), Sent, FIRST, TWO] {
            assert_eq!(j.push(B, event), Pending);
        }
        assert_eq!(j.push(B, bad), Conflict);
        assert_eq!(j.push(B, LAST), Conflict);
        assert_eq!(j.flush(), Wait);
        assert!(!j.batch.finish(7));
        assert!(j.batch.split[&7].summary().is_none());
    }
    let mut j = Join::new(Source(9));
    finish_a(&mut j);
    for event in [Complete(End::Error, 257), Sent, FIRST, TWO] {
        assert_eq!(j.push(B, event), Pending);
    }
    assert_eq!(j.push(B, LAST), Conflict);
    assert_eq!(j.flush(), Wait);
}

#[test]
fn conflicting_late_record_before_flush_blocks_dispatch() {
    let mut j = Join::new(Store(9));
    finish_a(&mut j);
    assert_eq!(j.push(B, Sent), Pending);
    assert_eq!(j.push(B, EMPTY), Pending);
    assert_eq!(j.push(B, Complete(End::Cancelled, 0)), Applied);
    assert_eq!(j.push(B, FIRST), Conflict);
    assert_eq!(j.flush(), Wait);
    assert!(!j.batch.order.drained());
}
#[test]
fn simultaneous_gaps_are_scoped_to_their_own_child() {
    for first in [A, B] {
        let mut j = Join::new(Source(9));
        for t in [A, B] {
            assert_eq!(j.push(t, Complete(End::Error, 0)), Pending);
            assert_eq!(j.push(t, TWO), Pending);
            assert_eq!(j.push(t, FIRST), Pending);
            assert_eq!(j.push(t, Sent), Pending);
        }
        let last = if first == A { B } else { A };
        assert_eq!(j.push(first, LAST), Applied);
        assert_eq!(j.push(first, LAST), Duplicate);
        assert_eq!(j.flush(), Wait);
        assert!(!j.batch.finish(7));
        assert_eq!(j.batch.counts, [1, 0, 0, 0]);
        assert!(j.batch.split[&7].summary().is_none());
        assert_eq!(j.push(last, LAST), Applied);
        let summary = j.batch.split[&7].summary().unwrap();
        assert_eq!(
            summary.affected,
            [0..256, 768..1024, 2048..2304, 2816..3072]
        );
        assert_eq!(j.flush(), Accepted);
        assert_eq!(j.flush(), Wait);
    }
}

#[test]
fn every_missing_input_keeps_the_parent_open() {
    let events = [Sent, Complete(End::Error, 0), TWO, FIRST, LAST];
    for missing in 0..events.len() {
        let mut j = Join::new(Store(9));
        finish_a(&mut j);
        for (i, e) in events.into_iter().enumerate() {
            if i != missing {
                assert_eq!(j.push(B, e), Pending);
            }
        }
        j.batch.case.t.step(Interrupt(Cause::Deadline), Wait);
        assert!(!j.batch.finish(7));
        assert_eq!(j.flush(), Wait);
        assert!(j.batch.split[&7].summary().is_none());
        assert_eq!(j.batch.counts, [1, 0, 0, 0]);
        assert_eq!(j.batch.case.t.g.blocker_state(PENDING), Some(true));
    }
}

mod tail_loss;
