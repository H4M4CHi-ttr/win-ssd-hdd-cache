//! No journal input. A trusted callback holds the actual originating context
//! until terminal delivery. Reference identity here is not a reusable address.
use super::*;
struct Issue<'a> {
    ticket: &'a Ticket170,
    issuer: u64,
    serial: u64,
}
struct Local<'a> {
    owner: Owner170<'a>,
    binding: Option<&'a Issue<'a>>,
}
impl Local<'_> {
    fn deliver(&mut self, from: Option<&Issue<'_>>, n: Notice) -> bool {
        let (Some(bound), Some(sender)) = (self.binding, from) else {
            return false;
        };
        if !std::ptr::eq(bound.ticket, self.owner.live)
            || sender.issuer != bound.issuer
            || sender.serial != bound.serial
            || !std::ptr::eq(sender, bound)
            || !self.owner.record172(n)
        {
            return false;
        }
        settle(&mut self.owner, (n.id, n.generation))
    }
}

#[test]
fn per_reservation_terminal_without_inventory() {
    for bytes in [3, 4] {
        for mode in [
            "valid",
            "lost_binding",
            "lost_sender",
            "both_lost",
            "foreign_issuer",
            "wrong_issue",
            "same_numbers",
            "old_generation",
            "wrong_request",
            "nonterminal",
            "unissued",
            "reused",
            "stale_binding",
        ] {
            let ticket = |generation| Ticket170 {
                id: 41,
                generation,
                bytes,
                right: AtomicU8::new(FREE),
            };
            let old = ticket(8);
            let new = ticket(9);
            let a = Issue {
                ticket: &old,
                issuer: 4,
                serial: 101,
            };
            let b = Issue {
                ticket: &new,
                issuer: 4,
                serial: 102,
            };
            let other = Issue {
                ticket: &old,
                issuer: if mode == "foreign_issuer" { 5 } else { 4 },
                serial: if mode == "wrong_issue" { 103 } else { 101 },
            };
            let mut s = Local {
                owner: Owner170 {
                    slots: Slots {
                        pool: Pool168::default(),
                        pending: None,
                    },
                    live: &old,
                },
                binding: Some(&a),
            };
            assert!(s.owner.slots.pool.admit(10, 3) && s.owner.slots.pool.admit(11, 5));
            s.owner.slots.pool.expire();
            assert!(s.owner.slots.reserve(41, bytes));
            if mode != "unissued" {
                assert!(old.issue());
            }
            let original = Notice {
                id: 41,
                generation: 8,
                reported: 0,
                terminal: true,
            };
            let mut n = original;
            let mut source = Some(&a);
            match mode {
                "lost_binding" => s.binding = None,
                "lost_sender" => source = None,
                "both_lost" => {
                    s.binding = None;
                    source = None;
                }
                "foreign_issuer" | "wrong_issue" | "same_numbers" => source = Some(&other),
                "old_generation" => n.generation = 7,
                "wrong_request" => n.id = 10,
                "nonterminal" => n.terminal = false,
                "reused" | "stale_binding" => {
                    assert!(s.deliver(Some(&a), original));
                    s.owner.live = &new;
                    assert!(s.owner.slots.reserve(41, bytes) && new.issue());
                    if mode == "reused" {
                        s.binding = Some(&b);
                    } else {
                        n.generation = 9;
                    }
                }
                _ => {}
            }
            let released = s.deliver(source, n);
            assert_eq!(released, mode == "valid");
            assert!(!s.deliver(source, n));
            let usage = s.owner.slots.usage();
            assert_eq!(usage, if released { (2, 8) } else { (3, 8 + bytes) });
            let state = s.owner.live.right.load(SeqCst);
            assert_eq!(
                state,
                match mode {
                    "unissued" => FREE,
                    "valid" => TERMINATED171,
                    _ => SENT,
                }
            );
            for id in [10, 11] {
                assert!(s.owner.slots.pool.0[&id].1.retained.is_some());
            }
            println!("JON175,{bytes},{mode},{released},{},{}", usage.0, usage.1);
        }
    }
}

#[path = "join176.rs"]
mod join176;
