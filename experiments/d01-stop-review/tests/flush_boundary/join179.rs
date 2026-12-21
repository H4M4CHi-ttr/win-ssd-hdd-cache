//! Grant (G), register child (R), consume the right before crossing the
//! call boundary (B), hidden lower acceptance (L). A stop drops the worker.
//! SENT after B means possibly sent, never proof of lower acceptance.
use super::*;
#[test]
fn register_before_lower_call() {
    for policy in ["registered", "early_hold", "early_retry", "early_free"] {
        for cut in [
            "grant",
            "first_step",
            "before_lower",
            "after_lower",
            "late_terminal",
        ] {
            let safe = policy == "registered";
            let t = Ticket170 {
                id: 1,
                generation: 8,
                bytes: 4,
                right: AtomicU8::new(FREE),
            };
            let worker = Rc::new(Issue {
                ticket: &t,
                issuer: 4,
                serial: 101,
            });
            let mut p = Pending177 {
                owner: Owner170 {
                    slots: Slots {
                        pool: Pool168::default(),
                        pending: None,
                    },
                    live: &t,
                },
                expected: Rc::downgrade(&worker),
                child: Some(worker.clone()),
            };
            let mut work = Work {
                parent: Some(Parent {
                    remaining: 0,
                    issued: 0,
                    live: None,
                    retryable: false,
                    published: vec![],
                }),
                retained: None,
                expired: false,
                results: vec![],
                releases: 0,
            };
            assert!(p.owner.slots.pool.admit(10, 3) && p.owner.slots.pool.admit(11, 5));
            p.owner.slots.pool.expire();
            assert!(p.owner.slots.reserve(t.id, t.bytes));
            // G: one worker receives the revocable right. The parent's issued
            // count tracks local child records only. Lower sends are separate.
            let grant = Rc::clone(p.child.as_ref().unwrap());
            let mut sends = 0;
            let mut registered = false;
            let mut trace = String::from("G");
            if cut != "grant" && safe {
                let c = work
                    .parent
                    .as_mut()
                    .unwrap()
                    .issue(fresh(), 17, 66)
                    .unwrap();
                assert_eq!(c.id, t.id);
                registered = true;
                trace.push('R');
            }
            if cut != "grant" && !(safe && cut == "first_step") {
                assert!(p.expected.ptr_eq(&Rc::downgrade(&grant)));
                assert!(!safe || registered);
                assert!(p.submit());
                trace.push('B');
                if matches!(cut, "after_lower" | "late_terminal") {
                    sends += 1;
                    trace.push('L');
                }
            }
            drop(grant);
            drop(worker);
            // No L or sends input to recovery. Fresh proof of nonissue
            // requires winning FREE -> REVOKED against submission.
            let lost = sends > 0 && !registered;
            let visible = (registered, t.right.load(SeqCst));
            let revoked = p.owner.reclaim(Some(&t));
            if revoked {
                assert!(!p.submit());
                work.parent.as_mut().unwrap().live = None;
                work.resolve(Ownership::Private);
                drop(p.child.take());
            } else {
                assert!(!p.submit());
                if !registered {
                    match policy {
                        "early_retry" => sends += 1, // fault: bypass the spent right
                        "early_free" => {
                            p.owner.slots.pending.take();
                        } // fault: absence implies nonissue
                        _ => {}
                    }
                }
                work.expired = true;
                work.resolve(Ownership::Private);
            }
            let early = !revoked && p.owner.slots.pending.is_none();
            let held = p.owner.slots.usage() == (3, 12);
            assert_eq!(work.results, [Outcome167::Failed]);
            if cut == "late_terminal" && registered {
                let n = Notice {
                    id: 1,
                    generation: 8,
                    terminal: true,
                    reported: 1,
                };
                assert!(p.owner.record172(n));
                work.terminal(n.id, 17, Ownership::Private);
                assert!(settle(&mut p.owner, (1, 8)));
                assert!(!settle(&mut p.owner, (1, 8)));
                drop(p.child.take());
            }
            assert_eq!(work.results, [Outcome167::Failed]);
            assert_eq!(
                lost,
                !safe && matches!(cut, "after_lower" | "late_terminal")
            );
            assert_eq!(sends > 1, policy == "early_retry" && lost);
            assert_eq!(early, policy == "early_free" && cut != "grant");
            if safe {
                assert_eq!(revoked, matches!(cut, "grant" | "first_step"));
                assert_eq!(held, !revoked);
                let pending = matches!(cut, "before_lower" | "after_lower");
                assert_eq!(work.retained.is_some(), pending);
                assert_eq!(p.child.is_some(), pending);
                assert_eq!(
                    p.owner.slots.usage(),
                    if pending { (3, 12) } else { (2, 8) }
                );
                if pending {
                    assert_eq!(visible, (true, SENT));
                }
            }
            println!(
                "JON179,{policy},{cut},{trace},{registered},{revoked},{lost},{sends},{early},{held},{}",
                p.owner.slots.usage().0
            );
        }
    }
}
