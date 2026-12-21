//! Only synthetic ownership, serialized events. The ticket outlives both
//! workers. A Weak lookup cannot keep an untransferred association alive.
use super::*;
use std::rc::{Rc, Weak};
#[derive(Clone, Copy, PartialEq)]
enum Source {
    Parent,
    Old,
    Replacement,
    Child,
}
struct Held<'a> {
    slots: Slots,
    ticket: &'a Ticket170,
    binding: Weak<Issue<'a>>,
}
impl Held<'_> {
    fn notify(&mut self, role: Source, sender: Option<&Issue<'_>>, notice: Option<Notice>) -> bool {
        if role != Source::Child {
            return false;
        }
        let (Some(bound), Some(n)) = (self.binding.upgrade(), notice) else {
            return false;
        };
        let mut local = Local {
            owner: Owner170 {
                slots: Slots {
                    pool: Pool168::default(),
                    pending: None,
                },
                live: self.ticket,
            },
            binding: Some(bound.as_ref()),
        };
        std::mem::swap(&mut local.owner.slots, &mut self.slots);
        let released = local.deliver(sender, n);
        std::mem::swap(&mut local.owner.slots, &mut self.slots);
        released
    }
}
#[test]
fn child_binding_survives_issuer_exit() {
    for bytes in [3, 4] {
        for order in ["exit_before", "exit_after", "exit_after_capture"] {
            for evidence in ["complete", "missing", "incomplete", "replacement"] {
                let t = Ticket170 {
                    id: 41,
                    generation: 8,
                    bytes,
                    right: AtomicU8::new(FREE),
                };
                let make = || {
                    Rc::new(Issue {
                        ticket: &t,
                        issuer: 4,
                        serial: 101,
                    })
                };
                let mut old = Some(make());
                let weak = Rc::downgrade(old.as_ref().unwrap());
                let mut h = Held {
                    ticket: &t,
                    binding: weak.clone(),
                    slots: Slots {
                        pool: Pool168::default(),
                        pending: None,
                    },
                };
                assert!(h.slots.pool.admit(10, 3) && h.slots.pool.admit(11, 5));
                h.slots.pool.expire();
                assert!(h.slots.reserve(41, bytes) && t.issue());
                let n = Notice {
                    id: 41,
                    generation: 8,
                    reported: 0,
                    terminal: true,
                };
                assert!(!h.notify(Source::Old, old.as_deref(), Some(n)));
                if order == "exit_before" {
                    drop(old.take());
                }
                let captured = weak.upgrade();
                if order == "exit_after_capture" {
                    drop(old.take());
                }
                let mut child = captured;
                drop(old.take());
                let transferred = order != "exit_before";
                assert_eq!(weak.strong_count(), usize::from(transferred));
                let replacement = make();
                for (role, context) in [
                    (Source::Parent, child.as_deref()),
                    (Source::Old, child.as_deref()),
                    (Source::Replacement, Some(replacement.as_ref())),
                ] {
                    assert!(!h.notify(role, context, Some(n)));
                    assert_eq!(h.slots.usage(), (3, 8 + bytes));
                }
                let src = if evidence == "replacement" {
                    Some(replacement.as_ref())
                } else {
                    child.as_deref()
                };
                let event = match evidence {
                    "missing" => None,
                    "incomplete" => Some(Notice {
                        terminal: false,
                        ..n
                    }),
                    _ => Some(n),
                };
                let released = h.notify(Source::Child, src, event);
                assert_eq!(released, transferred && evidence == "complete");
                assert!(!h.notify(Source::Child, src, event));
                if released {
                    drop(child.take());
                }
                assert_eq!(weak.strong_count(), usize::from(transferred && !released));
                assert_eq!(
                    h.slots.usage(),
                    if released { (2, 8) } else { (3, 8 + bytes) }
                );
                assert_eq!(
                    t.right.load(SeqCst),
                    if released { TERMINATED171 } else { SENT }
                );
                for id in [10, 11] {
                    assert!(h.slots.pool.0[&id].1.retained.is_some());
                }
                println!(
                    "JON176,{bytes},{order},{evidence},{transferred},{released},{}",
                    weak.strong_count()
                );
            }
        }
    }
}

#[path = "join177.rs"]
mod join177;
