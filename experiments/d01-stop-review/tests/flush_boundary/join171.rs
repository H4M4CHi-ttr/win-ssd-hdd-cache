//! One serialized delivery. A terminal receipt is independently validated
//! in this fixture. Its reported transfer length is not the reservation cost.
use super::*;

const TERMINATED171: u8 = 3;
#[derive(Clone, Copy)]
struct Notice {
    id: usize,
    generation: u64,
    terminal: bool,
    reported: u64,
}
impl Owner170<'_> {
    fn receive171(&mut self, n: Notice) -> bool {
        if !self.record172(n) {
            return false;
        }
        self.slots.pending = None;
        true
    }
    fn record172(&mut self, n: Notice) -> bool {
        if !n.terminal
            || (n.id, n.generation) != (self.live.id, self.live.generation)
            || self.slots.pending != Some((n.id, self.live.bytes))
            || n.reported > self.live.bytes
        {
            return false;
        }
        // The terminal delivery makes the corresponding issue token available.
        if self
            .live
            .right
            .compare_exchange(SENT, TERMINATED171, SeqCst, SeqCst)
            .is_err()
        {
            return false;
        }

        true
    }
}
#[test]
fn delayed_terminal_returns_only_its_own_charge() {
    for bytes in [3, 4] {
        for next_bytes in [3, 4] {
            for reported in [0, bytes] {
                let make = |generation, bytes| Ticket170 {
                    id: 41,
                    generation,
                    bytes,
                    right: AtomicU8::new(FREE),
                };
                let first = make(8, bytes);
                let next = make(9, next_bytes);
                let mut owner = Owner170 {
                    slots: Slots {
                        pool: Pool168::default(),
                        pending: None,
                    },
                    live: &first,
                };
                assert!(owner.slots.pool.admit(10, 3) && owner.slots.pool.admit(11, 5));
                owner.slots.pool.expire();
                let mut releases = 0;
                for ticket in [&first, &next] {
                    owner.live = ticket;
                    assert!(owner.slots.reserve(ticket.id, ticket.bytes));
                    let n = Notice {
                        id: 41,
                        generation: ticket.generation,
                        terminal: true,
                        reported: reported.min(ticket.bytes),
                    };
                    let charged = (3, 8 + ticket.bytes);
                    // Matching ID alone cannot terminalize a never-issued reservation.
                    assert!(!owner.receive171(n));
                    assert!(ticket.issue());
                    assert!(!owner.reclaim(None));
                    assert_eq!(owner.slots.usage(), charged);
                    for bad in [
                        Notice { id: 42, ..n },
                        Notice {
                            generation: ticket.generation - 1,
                            ..n
                        },
                        Notice {
                            generation: ticket.generation + 1,
                            ..n
                        },
                        Notice {
                            terminal: false,
                            ..n
                        },
                        Notice {
                            reported: ticket.bytes + 1,
                            ..n
                        },
                    ] {
                        assert!(!owner.receive171(bad));
                        assert_eq!(owner.slots.usage(), charged);
                        assert_eq!(ticket.right.load(SeqCst), SENT);
                    }
                    if ticket.generation == 9 {
                        let late = Notice {
                            id: 41,
                            generation: 8,
                            terminal: true,
                            reported,
                        };
                        assert!(!owner.receive171(late));
                        assert_eq!(owner.slots.usage(), charged);
                    }
                    assert!(!owner.slots.reserve(42, 1));
                    assert!(owner.receive171(n));
                    releases += 1;
                    assert_eq!(owner.slots.usage(), (2, 8));
                    assert!(!owner.receive171(n));
                    assert!(!owner.reclaim(Some(ticket)));
                    assert_eq!(owner.slots.usage(), (2, 8));
                    assert!(!ticket.issue());
                    for id in [10, 11] {
                        assert!(owner.slots.pool.0[&id].1.retained.is_some());
                    }
                }
                assert_eq!(releases, 2);
                println!(
                    "JON171,{bytes},{next_bytes},{reported},{releases},{}",
                    owner.slots.usage().1
                );
            }
        }
    }
}

#[path = "join172.rs"]
mod join172;
