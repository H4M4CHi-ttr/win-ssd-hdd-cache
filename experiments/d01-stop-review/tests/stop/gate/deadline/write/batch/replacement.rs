//! Single live parent. Only the worker is replaced, not the gate or its IDs.
use super::super::split::Ticket;
use super::*;
const ORIGINAL: Ticket = Ticket {
    parent: 7,
    child: 12,
    epoch: 0,
};

fn stopped(old: Child) -> Batch {
    let mut b = Batch::new(old);
    b.case.t.accept(&[PriorDone]);
    assert!(b.enqueue_split(
        7,
        0..4096,
        &[(31, 0..1024), (12, 1024..3072), (8, 3072..4096)]
    ));
    assert_eq!(b.start(7), Decision::Submit);
    assert!(b.order.barrier(4));
    assert!(b.child_send(7, 31));
    assert!(b.split.get_mut(&7).unwrap().reserve(12));
    b
}

fn finish_peer(b: &mut Batch) {
    assert!(b.fragment(7, 31, 0, 512, 0x42));
    assert!(b.child_end(7, 31, End::Error, 0));
}

fn check_end(b: &mut Batch, withdrawn: bool) {
    let summary = b.split[&7].summary().unwrap();
    if withdrawn {
        assert_eq!(summary.withdrawn, [8, 12]);
        assert_eq!(summary.terminals, [(31, End::Error, 0)]);
        assert_eq!(summary.affected, vec![0..512]);
    } else {
        assert_eq!(summary.withdrawn, [8]);
        assert_eq!(
            summary.terminals,
            [(12, End::Cancelled, 0), (31, End::Error, 0)]
        );
        assert_eq!(summary.affected, vec![0..512, 1024..1536]);
    }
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

#[test]
fn replacement_excludes_late_worker_after_cancel() {
    for old in [Hit(9), Source(9), Store(9)] {
        for claimed in [false, true] {
            for cancel_first in [false, true] {
                for peer_first in [false, true] {
                    let mut b = stopped(old);
                    if claimed {
                        assert!(b.split.get_mut(&7).unwrap().claim(12));
                    }
                    if peer_first {
                        finish_peer(&mut b);
                    }
                    if cancel_first {
                        assert!(b.cancel_active(7));
                    }
                    let s = b.split.get_mut(&7).unwrap();
                    assert!(
                        s.replace(Ticket {
                            parent: 77,
                            ..ORIGINAL
                        })
                        .is_none()
                    );
                    let next = s.replace(ORIGINAL).unwrap();
                    assert!(s.replace(ORIGINAL).is_none());
                    assert!(!s.claim(12));
                    assert!(!s.dispatch(12));
                    if !cancel_first {
                        assert!(b.cancel_active(7));
                    }
                    assert!(!b.unsent(7, 12)); // old worker, ID alone
                    assert!(!b.owner_unsent(ORIGINAL));
                    assert!(!b.child_send(7, 12));
                    assert!(!b.child_send(7, 8));
                    assert_eq!(b.flush(), Wait);
                    if claimed {
                        assert!(!b.owner_unsent(next));
                        let s = b.split.get_mut(&7).unwrap();
                        assert!(s.begin_send(next));
                        assert!(!s.begin_send(next));
                        assert!(!s.sent(ORIGINAL));
                        assert!(s.sent(next));
                        assert!(b.record_fragment(next, 0, 512, 0x44));
                        assert_eq!(b.flush(), Wait);
                        assert_eq!(b.receive(next, End::Cancelled, 0), Notice::Applied);
                    } else {
                        assert!(!b.split.get_mut(&7).unwrap().begin_send(next));
                        assert!(b.owner_unsent(next));
                        assert!(!b.owner_unsent(next));
                    }
                    if !peer_first {
                        assert_eq!(b.flush(), Wait);
                        finish_peer(&mut b);
                    }
                    check_end(&mut b, !claimed);
                }
            }
        }
    }
}

#[test]
fn ambiguous_send_is_never_reassigned_or_withdrawn() {
    let mut b = stopped(Source(9));
    finish_peer(&mut b);
    let s = b.split.get_mut(&7).unwrap();
    assert!(s.claim(12) && s.begin_send(ORIGINAL));
    assert!(b.cancel_active(7));
    assert!(!b.unsent(7, 12));
    let s = b.split.get_mut(&7).unwrap();
    assert!(s.replace(ORIGINAL).is_none());
    assert!(!s.dispatch(12));
    assert!(!s.sent(Ticket {
        epoch: 1,
        ..ORIGINAL
    }));
    assert!(!b.finish(7));
    b.case.t.step(Interrupt(Cause::Deadline), Wait);
    assert_eq!(b.flush(), Wait);
    assert_eq!(b.counts, [1, 0, 0, 0]);
    // Only a later matching observation resolves the unknown lower issue.
    let s = b.split.get_mut(&7).unwrap();
    assert!(s.sent(ORIGINAL));
    assert!(!s.sent(ORIGINAL));
    assert!(s.replace(ORIGINAL).is_none());
    assert!(b.fragment(7, 12, 0, 512, 0x44));
    assert_eq!(b.flush(), Wait);
    assert!(b.child_end(7, 12, End::Cancelled, 0));
    check_end(&mut b, false);
}
impl Batch {
    fn owner_unsent(&mut self, t: Ticket) -> bool {
        if !self.active.contains_key(&t.parent) {
            return false;
        }
        let Some(s) = self.split.get_mut(&t.parent) else {
            return false;
        };
        if !s.withdraw(t) {
            return false;
        }
        if s.settled() {
            assert!(self.finish(t.parent));
        }
        true
    }
}
#[test]
fn successor_may_also_stop_after_the_commit() {
    let mut b = stopped(Store(9));
    finish_peer(&mut b);
    let s = b.split.get_mut(&7).unwrap();
    let second = s.replace(ORIGINAL).unwrap();
    assert!(!s.owner_claim(ORIGINAL));
    assert!(s.owner_claim(second));
    assert!(b.cancel_active(7));
    let s = b.split.get_mut(&7).unwrap();
    let third = s.replace(second).unwrap();
    for t in [ORIGINAL, second] {
        assert!(!s.begin_send(t));
        assert!(!s.withdraw(t));
        assert!(!s.sent(t));
    }
    assert!(s.begin_send(third));
    assert!(!s.sent(second));
    assert!(!s.withdraw(third));
    assert!(!s.begin_send(third));
    assert!(s.replace(third).is_none());
    assert_eq!(b.flush(), Wait);
    let s = b.split.get_mut(&7).unwrap();
    assert!(s.sent(third));
    assert!(!s.sent(third));
    assert!(b.record_fragment(third, 0, 512, 0x44));
    assert_eq!(b.flush(), Wait);
    assert_eq!(b.receive(third, End::Cancelled, 0), Notice::Applied);
    check_end(&mut b, false);
}

#[test]
fn withdrawal_ack_lost_after_cancel_is_not_a_second_withdrawal() {
    let mut b = stopped(Hit(9));
    assert!(b.cancel_active(7));
    assert!(b.owner_unsent(ORIGINAL));
    let s = b.split.get_mut(&7).unwrap();
    assert!(s.replace(ORIGINAL).is_none());
    assert!(!s.begin_send(ORIGINAL));
    assert!(!b.owner_unsent(ORIGINAL));
    assert_eq!(b.flush(), Wait);
    finish_peer(&mut b);
    check_end(&mut b, true);
}
