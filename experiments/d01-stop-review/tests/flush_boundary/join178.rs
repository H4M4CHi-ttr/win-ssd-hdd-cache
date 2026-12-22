//! One ticket and one pool throughout. S is a single issue transition:
//! Parent::issue mirrors the accepted ticket in the existing read model.
//! T consumes the terminal and child together, R separately settles the slot.
//! Serialized synthetic callbacks, private child storage, surviving owner.
use super::*;
#[test]
fn whole_read_lifetime() {
    use Outcome167::*;
    // H transfer, D issuer exit, C revoke, U unknown, X expiry,
    // B wrong generation, T valid terminal, R return charge.
    for (events, issues, terminals, refunds, outcome) in [
        ("DSCCSR", 0, 0, 1, Failed),
        ("HCDSCR", 0, 0, 1, Failed),
        ("HDSCXXBRTTRR", 1, 1, 1, Failed),
        ("HDSUBTXXRR", 1, 1, 1, Data(66)),
        ("HDSUTRRTX", 1, 1, 1, Data(66)),
        ("HDSUXXBR", 1, 0, 0, Failed),
        ("HDSUXTRR", 1, 1, 1, Failed),
        ("HDSUT", 1, 1, 0, Data(66)),
    ] {
        let t = Ticket170 {
            id: 1,
            generation: 8,
            bytes: 4,
            right: AtomicU8::new(FREE),
        };
        let mut issuer = Some(Rc::new(Issue {
            ticket: &t,
            issuer: 4,
            serial: 101,
        }));
        let mut pending = Pending177 {
            owner: Owner170 {
                slots: Slots {
                    pool: Pool168::default(),
                    pending: None,
                },
                live: &t,
            },
            expected: Rc::downgrade(issuer.as_ref().unwrap()),
            child: None,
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
        assert!(pending.owner.slots.pool.admit(10, 3) && pending.owner.slots.pool.admit(11, 5));
        pending.owner.slots.pool.expire();
        assert!(pending.owner.slots.reserve(t.id, t.bytes));
        let mut sent = 0;
        let mut ended = 0;
        let mut returned = 0;
        let mut path = String::new();
        for event in events.chars() {
            match event {
                'H' => pending.child = issuer.clone(),
                'D' => drop(issuer.take()),
                'S' => {
                    if pending.submit() {
                        sent += 1;
                        let child = work
                            .parent
                            .as_mut()
                            .unwrap()
                            .issue(fresh(), 17, 66)
                            .unwrap();
                        assert_eq!(child.id, t.id);
                    }
                }
                'C' | 'U' => {
                    if pending.owner.reclaim((event == 'C').then_some(&t)) {
                        returned += 1;
                        assert_eq!(sent, 0);
                        work.resolve(Ownership::Private);
                        drop(pending.child.take());
                    }
                }
                'X' => {
                    work.expired = true;
                    work.resolve(Ownership::Private);
                }
                'T' | 'B' => {
                    let n = Notice {
                        id: t.id,
                        generation: if event == 'B' { 7 } else { 8 },
                        terminal: true,
                        reported: 1,
                    };
                    if pending
                        .child
                        .as_ref()
                        .is_some_and(|c| pending.expected.ptr_eq(&Rc::downgrade(c)))
                        && pending.owner.record172(n)
                    {
                        ended += 1;
                        work.terminal(n.id, 17, Ownership::Private);
                        drop(pending.child.take());
                    }
                }
                'R' => {
                    if settle(&mut pending.owner, (t.id, t.generation)) {
                        returned += 1;
                    }
                }
                _ => unreachable!(),
            }
            let status = t.right.load(SeqCst);
            assert!(sent <= 1 && ended <= sent && returned <= 1 && work.results.len() <= 1);
            assert_eq!(work.releases, ended);
            assert_eq!(
                pending.owner.slots.usage(),
                if returned == 0 { (3, 12) } else { (2, 8) }
            );
            if returned > 0 {
                assert!(status == REVOKED || (status == TERMINATED171 && ended == 1));
            }
            if sent > ended {
                assert!(pending.child.is_some() && pending.expected.strong_count() >= 1);
                assert!(work.retained.is_some() || work.parent.as_ref().unwrap().live.is_some());
                assert_eq!(returned, 0);
            }
            if let Some(value) = work.results.first() {
                assert_eq!(*value, outcome);
            }
            for id in [10, 11] {
                assert!(pending.owner.slots.pool.0[&id].1.retained.is_some());
            }
            path.push_str(&format!(
                "{event}{}{}{}{} ",
                sent,
                work.results.len(),
                ended,
                returned
            ));
        }
        assert_eq!((sent, ended, returned), (issues, terminals, refunds));
        assert_eq!(work.results, [outcome]);
        println!(
            "JON178,{events},{sent},{},{ended},{returned},{outcome:?},{}",
            work.results.len(),
            path.trim()
        );
    }
}
