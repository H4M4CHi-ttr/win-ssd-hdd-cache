//! Synthetic completion and submission receipt may arrive in either order.
//! Transfer evidence is independently available before each terminal.
use super::*;

const A: Ticket = Ticket {
    parent: 7,
    child: 12,
    epoch: 1,
};
const B: Ticket = Ticket {
    parent: 7,
    child: 31,
    epoch: 0,
};
fn before_transfers(old: Child) -> Batch {
    let mut b = Batch::new(old);
    b.case.t.accept(&[PriorDone]);
    assert!(b.enqueue_split(
        7,
        0..4096,
        &[(12, 0..2048), (31, 2048..3072), (8, 3072..4096)]
    ));
    assert_eq!(b.start(7), Decision::Submit);
    assert!(b.order.barrier(4));
    let s = b.split.get_mut(&7).unwrap();
    assert!(s.reserve(12));
    assert_eq!(s.replace(Ticket { epoch: 0, ..A }), Some(A));
    assert!(s.owner_claim(A) && s.begin_send(A));
    assert!(s.reserve(31) && s.owner_claim(B) && s.begin_send(B));
    assert!(b.cancel_active(7));
    b
}
fn in_flight(old: Child) -> Batch {
    let mut b = before_transfers(old);
    assert!(!b.record_fragment(Ticket { epoch: 0, ..A }, 0, 512, 0x99));
    assert!(b.record_fragment(A, 0, 2048, 0x42));
    assert!(b.record_fragment(B, 512, 512, 0x43));
    b
}

fn schedule(order: &[usize], old: Child) {
    let mut b = in_flight(old);
    let mut seen = [false; 4];
    for &op in order {
        assert_eq!(b.flush(), Wait);
        assert_eq!(b.counts, [1, 0, 0, 0]);
        assert!(!b.finish(7));
        let (ticket, status, n) = if op < 2 {
            (A, End::Ok, 2048)
        } else {
            (B, End::Error, 0)
        };
        if op % 2 == 0 {
            assert!(b.confirm_send(ticket));
            assert!(!b.confirm_send(ticket));
        } else {
            let want = if seen[op - 1] {
                Notice::Applied
            } else {
                Notice::Buffered
            };
            assert_eq!(b.receive(ticket, status, n), want);
            assert_eq!(b.receive(ticket, status, n), Notice::Duplicate);
            assert!(!b.record_fragment(ticket, 0, 1, 0xee));
        }
        seen[op] = true;
        if !seen.iter().all(|v| *v) {
            assert!(b.split[&7].summary().is_none());
        }
    }
    let summary = b.split[&7].summary().unwrap();
    assert_eq!(
        summary.terminals,
        [(12, End::Ok, 2048), (31, End::Error, 0)]
    );
    assert_eq!(summary.withdrawn, [8]);
    assert_eq!(summary.affected, [0..2048, 2560..3072]);
    assert_eq!(b.counts, [0; 4]);
    assert_eq!(b.flush(), Accepted);
    assert_eq!(b.flush(), Wait);
    b.case.t.accept(&[Flushed]);
    assert!(b.order.settle_flush(4));
    b.release_if_drained();
    b.case.t.step(Reopen(true), Wait);
    b.case.settle_old();
    b.case.t.step(Reopen(true), Accepted);
}

#[test]
fn all_confirmation_and_completion_orders() {
    fn permute(a: &mut [usize], k: usize) -> usize {
        if k == a.len() {
            for old in [Hit(9), Source(9), Store(9)] {
                schedule(a, old);
            }
            return 3;
        }
        let mut n = 0;
        for i in k..a.len() {
            a.swap(k, i);
            n += permute(a, k + 1);
            a.swap(k, i);
        }
        n
    }
    assert_eq!(permute(&mut [0, 1, 2, 3], 0), 72);
}

#[test]
fn wrong_owner_missing_confirmation_and_conflicting_status() {
    for bad in [
        Ticket { parent: 77, ..A },
        Ticket { child: 88, ..A },
        Ticket { epoch: 0, ..A },
        Ticket { epoch: 2, ..A },
    ] {
        let mut b = in_flight(Source(9));
        assert_eq!(b.receive(bad, End::Ok, 2048), Notice::Rejected);
        assert_eq!(b.receive(B, End::Ok, 512), Notice::Rejected); // no prefix evidence
        assert_eq!(b.receive(B, End::Error, 0), Notice::Buffered);
        assert!(b.confirm_send(B));
        assert_eq!(b.receive(A, End::Ok, 2048), Notice::Buffered);
        assert!(!b.confirm_send(bad));
        b.case.t.step(Interrupt(Cause::Deadline), Wait);
        assert!(!b.split.get_mut(&7).unwrap().begin_send(A));
        assert!(!b.unsent(7, 12));
        assert_eq!(b.flush(), Wait);
        assert!(b.confirm_send(A));
        assert_eq!(b.flush(), Accepted);
    }
    for (status, n) in [(End::Error, 2048), (End::Ok, 512)] {
        let mut b = in_flight(Hit(9));
        assert!(b.confirm_send(B));
        assert_eq!(b.receive(B, End::Error, 0), Notice::Applied);
        assert_eq!(b.receive(A, End::Ok, 2048), Notice::Buffered);
        assert_eq!(b.receive(A, status, n), Notice::Conflict);
        assert!(b.confirm_send(A));
        assert_eq!(b.receive(A, End::Ok, 2048), Notice::Conflict);
        assert!(!b.finish(7));
        assert!(b.split[&7].summary().is_none());
        assert_eq!(b.flush(), Wait);
        assert_eq!(b.counts, [1, 0, 0, 0]);
    }
}

mod delayed;
