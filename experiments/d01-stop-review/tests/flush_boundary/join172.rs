//! Only a worker disappears. The unique live ticket and pending row survive.
//! The row and live binding are serialized with replacement. Count and bytes
//! derive from that single row. No relative counter update on replay.
use super::*;

fn settle(owner: &mut Owner170<'_>, key: (usize, u64)) -> bool {
    let t = owner.live;
    if (t.id, t.generation) != key
        || t.right.load(SeqCst) != TERMINATED171
        || owner.slots.pending != Some((t.id, t.bytes))
    {
        return false;
    }
    owner.slots.pending.take().is_some()
}
#[test]
fn recover_terminal_before_slot_release() {
    for size in [3, 4] {
        for cut in ["before", "between", "after"] {
            for restarts in [1, 3] {
                for arrival in ["none", "first", "late"] {
                    let make = |generation| Ticket170 {
                        id: 41,
                        generation,
                        bytes: size,
                        right: AtomicU8::new(FREE),
                    };
                    let t = make(8);
                    let next = make(9);
                    let mut owner = Owner170 {
                        slots: Slots {
                            pool: Pool168::default(),
                            pending: None,
                        },
                        live: &t,
                    };
                    assert!(owner.slots.pool.admit(10, 3) && owner.slots.pool.admit(11, 5));
                    owner.slots.pool.expire();
                    assert!(owner.slots.reserve(41, size) && t.issue());
                    let notice = Notice {
                        id: 41,
                        generation: 8,
                        terminal: true,
                        reported: 0,
                    };
                    let key = (41, 8);
                    let mut released = 0;
                    if cut != "before" {
                        assert!(owner.record172(notice));
                    }
                    if cut == "after" {
                        released += usize::from(settle(&mut owner, key));
                    }
                    let charged = (3, 8 + size);
                    assert_eq!(
                        owner.slots.usage(),
                        if cut == "after" { (2, 8) } else { charged }
                    );
                    if cut == "between" {
                        // Replay-only fault: the recorded transition cannot win SENT twice.
                        assert!(!owner.receive171(notice));
                        assert_eq!(owner.slots.usage(), charged);
                    }
                    // No local success flag survives. Only the test oracle counts releases.
                    for round in 0..restarts {
                        if arrival == "first" && round == 0 {
                            assert_eq!(owner.record172(notice), cut == "before");
                        }
                        released += usize::from(settle(&mut owner, key));
                        let held = cut == "before" && arrival != "first";
                        assert_eq!(owner.slots.usage(), if held { charged } else { (2, 8) });
                        assert_eq!(released, usize::from(!held));
                    }
                    let before_late = released;
                    if arrival == "late" {
                        assert_eq!(owner.record172(notice), cut == "before");
                        released += usize::from(settle(&mut owner, key));
                    }
                    let held = cut == "before" && arrival == "none";
                    assert_eq!(released, usize::from(!held));
                    assert_eq!(owner.slots.usage(), if held { charged } else { (2, 8) });
                    assert_eq!(owner.slots.reserve(41, size), !held);
                    if !held {
                        owner.live = &next;
                        assert!(next.issue());
                        assert!(!owner.record172(notice));
                        assert!(!settle(&mut owner, key));
                        assert_eq!(next.right.load(SeqCst), SENT);
                    }
                    assert_eq!(owner.slots.usage(), charged);
                    for id in [10, 11] {
                        assert!(owner.slots.pool.0[&id].1.retained.is_some());
                    }
                    println!(
                        "JON172,{size},{cut},{restarts},{arrival},{before_late},{released},{held}"
                    );
                }
            }
        }
    }
}

#[path = "join173.rs"]
mod join173;

#[path = "join175.rs"]
mod join175;
