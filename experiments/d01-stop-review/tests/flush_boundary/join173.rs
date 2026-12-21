//! Terminal serial survives without a reservation ID. A separate synthetic
//! issue journal and live ticket binding must agree. Never narrow by liveness.
use super::*;
type Key = (usize, u64);
#[derive(Clone, Copy)]
struct Link {
    serial: u64,
    issue: u64,
    key: Key,
    bytes: u64,
}
struct Journal {
    complete: bool,
    rows: Vec<Link>,
}
fn recover(owner: &mut Owner170<'_>, live_issue: u64, terminal: u64, j: &Journal) -> bool {
    if !j.complete {
        return false;
    }
    let mut matches = j.rows.iter().filter(|l| l.serial == terminal);
    let Some(link) = matches.next() else {
        return false;
    };
    if matches.next().is_some()
        || link.issue != live_issue
        || link.bytes != owner.live.bytes
        || j.rows.iter().filter(|l| l.issue == link.issue).count() != 1
        || j.rows.iter().filter(|l| l.key == link.key).count() != 1
    {
        return false;
    }
    settle(owner, link.key)
}
#[test]
fn reconstruct_missing_reservation_binding() {
    for size in [3, 4] {
        for reverse in [false, true] {
            for case in [
                "unique",
                "ambiguous",
                "mixed_old",
                "stale",
                "missing",
                "incomplete",
                "other",
                "wrong_issue",
                "wrong_size",
                "returned",
                "reused",
            ] {
                let make = |generation| Ticket170 {
                    id: 41,
                    generation,
                    bytes: size,
                    right: AtomicU8::new(TERMINATED171),
                };
                let t = make(8);
                let replacement = make(9);
                let mut owner = Owner170 {
                    live: &t,
                    slots: Slots {
                        pool: Pool168::default(),
                        pending: None,
                    },
                };
                assert!(owner.slots.pool.admit(10, 3) && owner.slots.pool.admit(11, 5));
                owner.slots.pool.expire();
                assert!(owner.slots.reserve(41, size));
                let a = Link {
                    serial: 71,
                    issue: 101,
                    key: (41, 8),
                    bytes: size,
                };
                let b = Link {
                    serial: 72,
                    issue: 102,
                    key: (10, 8),
                    bytes: 3,
                };
                let old = Link {
                    serial: 71,
                    issue: 99,
                    key: (41, 7),
                    bytes: size,
                };
                let mut j = Journal {
                    complete: true,
                    rows: vec![a, b],
                };
                let mut current = 101;
                match case {
                    "ambiguous" => j.rows[1].serial = 71,
                    "mixed_old" => j.rows.push(old),
                    "stale" => j.rows[0] = old,
                    "missing" => j.rows = vec![b],
                    "incomplete" => j.complete = false,
                    "other" => j.rows = vec![Link { serial: 71, ..b }],
                    "wrong_issue" => j.rows[0].issue = 103,
                    "wrong_size" => j.rows[0].bytes = 7 - size,
                    "returned" | "reused" => {
                        assert!(settle(&mut owner, (41, 8)));
                        if case == "reused" {
                            owner.live = &replacement;
                            current = 104;
                            assert!(owner.slots.reserve(41, size));
                        }
                    }
                    _ => {}
                }
                if reverse {
                    j.rows.reverse();
                }
                let before = owner.slots.usage();
                let released = recover(&mut owner, current, 71, &j);
                assert_eq!(released, case == "unique");
                assert!(!recover(&mut owner, current, 71, &j));
                let after = owner.slots.usage();
                assert_eq!(after, if released { (2, 8) } else { before });
                assert_eq!(
                    owner.slots.pending.is_none(),
                    released || case == "returned"
                );
                for (id, n) in [(10, 3), (11, 5)] {
                    let (bytes, work) = &owner.slots.pool.0[&id];
                    assert_eq!(
                        (*bytes, work.releases, work.retained.unwrap().id),
                        (n, 0, 1)
                    );
                }
                println!(
                    "JON173,{size},{reverse},{case},{released},{},{}",
                    after.0, after.1
                );
            }
        }
    }
}

#[path = "join174.rs"]
mod join174;
