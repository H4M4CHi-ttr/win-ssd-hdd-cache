//! At the cold-entry cut only. Reservations are unissued, cancellation is
//! already confirmed. Project one serialized snapshot onto a fresh Cut.
use super::super::range150::covers;
use super::*;
use std::collections::BTreeSet;

fn attempt(log: Vec<String>, first: usize, busy: bool) -> Trial38 {
    let mut w = Window::new(log, INITIAL);
    let cut = Cut::new();
    if busy {
        assert!(cut.claim_write(cut.check_write().unwrap()));
    }
    let rows = [first, 1 - first].map(|p| (w.live.unwrap().origin, p, 1));
    assert!(covers(&rows) && w.eligible());
    let ok = covers(&rows)
        && cut.check_resume(&w).is_some_and(|s| cut.claim_resume(s))
        && cut.activate(&mut w);
    assert_eq!(
        w.log.iter().filter(|e| **e == resume()).count(),
        usize::from(ok)
    );
    assert_eq!(cut.phase(), if ok { COLD } else { OFF_WRITER });
    Trial38 {
        log: w.log,
        sync: Sync::Verified,
        result: if ok { Ok(2) } else { Err(Stop::Blocked) },
    }
}

#[test]
fn one_cancelled_writer_does_not_release_the_other() {
    for first in 0..2 {
        for (cancelled, survivor) in [(41, 42), (42, 41)] {
            let r = trial(|log| {
                let mut pending = BTreeSet::from([41, 42]);
                let confirmed = pending.remove(&cancelled);
                assert!(confirmed);
                assert_eq!(pending, BTreeSet::from([survivor]));
                // Fault: any cancellation clears the shared busy flag.
                let blind = attempt(log.clone(), first, !confirmed);
                let safe = attempt(log, first, !pending.is_empty());
                assert_eq!(blind.result, Ok(2));
                assert_eq!(safe.result, Err(Stop::Blocked));
                println!(
                    "JON153,{first},{cancelled},{survivor},{},{}",
                    blind.result.is_ok(),
                    safe.result.is_ok()
                );
                safe
            });
            assert_eq!(r.result, Err(Stop::Blocked));
        }
    }
}
