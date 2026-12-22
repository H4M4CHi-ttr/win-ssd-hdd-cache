//! T terminal recorded; X parent expiry; C process child; S worker stops;
//! Y restart, reconcile and try parent delivery; N independent parent notifier;
//! R settle charge. Shared work and single-use return state survive S.
//! Unknown delivery means the effect might have occurred, never retry it.
use super::*;
#[derive(PartialEq, Copy, Clone)]
enum Delivery180 {
    Ready,
    Done,
    Unknown,
}

#[test]
fn split_completion_recovery() {
    use Outcome167::*;
    for (events, mode, expected, processed, returned, notifications) in [
        ("TSRNYNRY", "ok", Data(66), 1, 1, 1),
        ("TSRYNNRY", "ok", Data(66), 1, 1, 1),
        ("XTSNRYNR", "ok", Failed, 1, 1, 1),
        ("TXNSRYYR", "ok", Failed, 1, 1, 1),
        ("TCSNYRYR", "ok", Data(66), 1, 1, 1),
        ("TCSYNNRR", "ok", Data(66), 1, 1, 1),
        ("TCNSYNRR", "ok", Data(66), 1, 1, 1),
        ("XTSRNYRY", "missing_binding", Failed, 0, 0, 1),
        ("XTSYNRRY", "missing_terminal", Failed, 0, 0, 1),
        ("TCSYNRRY", "missing_processing", Data(66), 1, 0, 1),
        ("TCNSYNRR", "uncertain_sent", Data(66), 1, 0, 1),
        ("TCNSYNRR", "uncertain_unsent", Data(66), 1, 0, 0),
    ] {
        let t = Ticket170 {
            id: 1,
            generation: 8,
            bytes: 4,
            right: AtomicU8::new(FREE),
        };
        let issuer = Rc::new(Issue {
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
            expected: Rc::downgrade(&issuer),
            child: Some(issuer.clone()),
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
        assert_eq!(
            work.parent
                .as_mut()
                .unwrap()
                .issue(fresh(), 17, 66)
                .unwrap()
                .id,
            t.id
        );
        assert!(p.submit());
        drop(issuer);
        let mut marker = None;
        let mut delivery = Delivery180::Ready;
        let mut observed = vec![];
        let mut refunds = 0;
        let mut early = false;
        let mut local = false;
        let mut path = String::new();
        for ev in events.chars() {
            match ev {
                'T' => {
                    assert!(p.owner.record172(Notice {
                        id: 1,
                        generation: 8,
                        terminal: true,
                        reported: 1
                    }));
                    local = true;
                }
                'X' => {
                    work.expired = true;
                    work.resolve(Ownership::Private);
                }
                'S' => {
                    local = false;
                    if mode == "missing_processing" {
                        marker = None;
                    }
                }
                'C' | 'Y' => {
                    if ev == 'Y' {
                        local = mode != "missing_terminal" && t.right.load(SeqCst) == TERMINATED171;
                    }
                    let bound = mode != "missing_binding"
                        && p.child
                            .as_ref()
                            .is_some_and(|c| p.expected.ptr_eq(&Rc::downgrade(c)));
                    if local && bound && marker.is_none() && work.releases == 0 {
                        work.terminal(1, 17, Ownership::Private);
                        assert_eq!(work.releases, 1);
                        marker = Some((1, 8, 101));
                    }
                }
                'N' => {}
                'R' => {
                    // Fault control uses 172's terminal-only predicate on a separate slot.
                    let mut blind = Owner170 {
                        slots: Slots {
                            pool: Pool168::default(),
                            pending: p.owner.slots.pending,
                        },
                        live: &t,
                    };
                    early |= settle(&mut blind, (1, 8)) && work.releases == 0;
                    if marker == Some((1, 8, 101))
                        && delivery == Delivery180::Done
                        && settle(&mut p.owner, (1, 8))
                    {
                        refunds += 1;
                        drop(p.child.take());
                    }
                }
                _ => unreachable!(),
            }
            if matches!(ev, 'Y' | 'N') && delivery == Delivery180::Ready && !work.results.is_empty()
            {
                delivery = if mode.starts_with("uncertain") {
                    Delivery180::Unknown
                } else {
                    Delivery180::Done
                };
                if mode != "uncertain_unsent" {
                    observed.push(work.results[0]);
                }
            }
            assert!(
                observed.len() <= 1
                    && work.results.len() <= 1
                    && work.releases <= 1
                    && refunds <= 1
            );
            if refunds == 1 {
                assert_eq!(work.releases, 1);
                assert_eq!(observed, [expected]);
            }
            assert_eq!(
                p.owner.slots.usage(),
                if refunds == 1 { (2, 8) } else { (3, 12) }
            );
            assert_eq!(p.child.is_some(), refunds == 0);
            path.push_str(&format!(
                "{ev}{}{}{} ",
                work.releases,
                observed.len(),
                refunds
            ));
        }
        assert_eq!(work.results, [expected]);
        assert_eq!(
            (work.releases, refunds, observed.len()),
            (processed, returned, notifications)
        );
        assert_eq!(
            early,
            events.find('R').unwrap() < events.find(['C', 'Y']).unwrap() || processed == 0
        );
        println!(
            "JON180,{events},{mode},{early},{processed},{notifications},{returned},{}",
            path.trim()
        );
    }
}

#[path = "join181.rs"]
mod join181;
