//! Synthetic pre-issue boundary. Only the child-owned strong reference
//! can submit. Recovery sees the current ticket or None, never the oracle.
use super::*;
struct Pending177<'a> {
    owner: Owner170<'a>,
    expected: Weak<Issue<'a>>,
    child: Option<Rc<Issue<'a>>>,
}
impl Pending177<'_> {
    fn submit(&self) -> bool {
        let Some(c) = self.child.as_ref() else {
            return false;
        };
        let t = self.owner.live;
        self.expected.ptr_eq(&Rc::downgrade(c))
            && std::ptr::eq(c.ticket, t)
            && self.owner.slots.pending == Some((t.id, t.bytes))
            && t.issue()
    }
}
#[test]
fn bind_before_issue_or_keep_reservation() {
    for bytes in [3, 4] {
        for (case, will_send, will_release) in [
            ("no_binding", false, true),
            ("wrong_binding", false, true),
            ("failed_unknown", false, false),
            ("withdraw_first", false, true),
            ("sent_first", true, false),
            ("unknown_unsent", false, false),
            ("unknown_sent", true, false),
            ("stale_proof", false, false),
        ] {
            let make = || Ticket170 {
                id: 41,
                generation: 8,
                bytes,
                right: AtomicU8::new(FREE),
            };
            let t = make();
            let stale = make();
            let issuer = || {
                Rc::new(Issue {
                    ticket: &t,
                    issuer: 4,
                    serial: 101,
                })
            };
            let worker = issuer();
            let mut p = Pending177 {
                owner: Owner170 {
                    slots: Slots {
                        pool: Pool168::default(),
                        pending: None,
                    },
                    live: &t,
                },
                expected: Rc::downgrade(&worker),
                child: None,
            };
            assert!(p.owner.slots.pool.admit(10, 3) && p.owner.slots.pool.admit(11, 5));
            p.owner.slots.pool.expire();
            assert!(p.owner.slots.reserve(41, bytes));
            assert!(!p.submit()); // worker still alive, no child ownership
            p.child = match case {
                "no_binding" | "failed_unknown" => None,
                "wrong_binding" => Some(issuer()),
                _ => Some(Rc::clone(&worker)),
            };
            drop(worker);
            let attempt = matches!(
                case,
                "sent_first" | "unknown_sent" | "no_binding" | "wrong_binding" | "failed_unknown"
            );
            let sent = attempt && p.submit();
            assert_eq!(sent, will_send);
            if sent {
                assert_eq!(p.expected.strong_count(), 1);
            }
            let proof = match case {
                "failed_unknown" | "unknown_sent" | "unknown_unsent" => None,
                "stale_proof" => Some(&stale),
                _ => Some(&t),
            };
            let released = p.owner.reclaim(proof);
            assert_eq!(released, will_release);
            assert!(!p.owner.reclaim(proof));
            if released || sent {
                assert!(!p.submit());
            }
            assert_eq!(
                t.right.load(SeqCst),
                if released {
                    REVOKED
                } else if sent {
                    SENT
                } else {
                    FREE
                }
            );
            let usage = p.owner.slots.usage();
            assert_eq!(usage, if released { (2, 8) } else { (3, 8 + bytes) });
            assert_eq!(p.owner.slots.reserve(42, bytes), released);
            for id in [10, 11] {
                assert!(p.owner.slots.pool.0[&id].1.retained.is_some());
            }
            println!(
                "JON177,{bytes},{case},{sent},{released},{},{}",
                usage.0, usage.1
            );
        }
    }
}

#[path = "join178.rs"]
mod join178;

#[path = "join179.rs"]
mod join179;

#[path = "join180.rs"]
mod join180;
