//! Single pending slot from 169. Worker disappearance never proves nonissue.
//! Only the live owner's one-use right can authorize submission or withdrawal.
use super::*;
use std::sync::atomic::{AtomicU8, Ordering::SeqCst};
const FREE: u8 = 0;
const SENT: u8 = 1;
const REVOKED: u8 = 2;
struct Ticket170 {
    id: usize,
    generation: u64,
    bytes: u64,
    right: AtomicU8,
}
impl Ticket170 {
    fn issue(&self) -> bool {
        self.right
            .compare_exchange(FREE, SENT, SeqCst, SeqCst)
            .is_ok()
    }
}
struct Owner170<'a> {
    slots: Slots,
    live: &'a Ticket170,
}
impl Owner170<'_> {
    fn reclaim(&mut self, proof: Option<&Ticket170>) -> bool {
        let Some(record) = proof else { return false };
        if record.generation != self.live.generation
            || record.id != self.live.id
            || self.slots.pending != Some((record.id, record.bytes))
            || !std::ptr::eq(record, self.live)
        {
            return false;
        }
        if record
            .right
            .compare_exchange(FREE, REVOKED, SeqCst, SeqCst)
            .is_err()
        {
            return false;
        }
        self.slots.finish(record.id, true);
        assert!(self.slots.pending.is_none());
        true
    }
}

#[test]
fn stopped_owner_keeps_unknown_charged() {
    for size in [3, 4] {
        for issued in [false, true] {
            for mode in ["live", "unknown", "old_generation", "stale_snapshot"] {
                let make = |generation| Ticket170 {
                    id: 41,
                    generation,
                    bytes: size,
                    right: AtomicU8::new(FREE),
                };
                let current = make(8);
                let old = make(7);
                let snapshot = make(8);
                let next = make(9);
                let mut s = Owner170 {
                    slots: Slots {
                        pool: Pool168::default(),
                        pending: None,
                    },
                    live: &current,
                };
                assert!(s.slots.pool.admit(10, 3) && s.slots.pool.admit(11, 5));
                s.slots.pool.expire();
                assert!(s.slots.reserve(current.id, size));
                if issued {
                    assert!(current.issue());
                }
                // Worker stopped. Hidden issued flag is used by the oracle only.
                let evidence = match mode {
                    "live" => Some(&current),
                    "old_generation" => Some(&old),
                    "stale_snapshot" => Some(&snapshot),
                    _ => None,
                };
                let recovered = s.reclaim(evidence);
                assert_eq!(recovered, mode == "live" && !issued);
                let usage = s.slots.usage();
                assert_eq!(usage, if recovered { (2, 8) } else { (3, 8 + size) });
                assert!(!s.reclaim(evidence));
                assert_eq!(s.slots.usage(), usage);
                if recovered {
                    assert!(!current.issue());
                    assert!(s.slots.reserve(next.id, next.bytes));
                    s.live = &next;
                    assert!(!s.reclaim(Some(&current)));
                    assert_eq!(next.right.load(SeqCst), FREE);
                } else {
                    assert!(!s.slots.reserve(42, 1));
                    assert_eq!(current.right.load(SeqCst), if issued { SENT } else { FREE });
                }
                assert_eq!(s.slots.usage(), (3, 8 + size));
                for id in [10, 11] {
                    assert!(s.slots.pool.0[&id].1.retained.is_some());
                }
                println!(
                    "JON170,{size},{issued},{mode},{recovered},{},{}",
                    usage.0, usage.1
                );
            }
        }
    }
}

#[path = "join171.rs"]
mod join171;
