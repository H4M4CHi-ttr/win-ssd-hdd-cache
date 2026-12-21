//! Resample both segments while an accepted writer has not advanced the stamp.
use super::super::range150::covers;
use super::*;
#[test]
fn resampling_does_not_clear_write_reservation() {
    for first in 0..2 {
        for busy in [false, true] {
            let r = trial(|log| {
                let mut w = Window::new(log, INITIAL);
                let cut = Cut::new();
                if busy {
                    assert!(cut.claim_write(cut.check_write().unwrap()));
                }
                // Entire recheck occurs after reservation, before submission.
                let rows = [first, 1 - first].map(|p| (w.live.unwrap().origin, p, 1));
                assert!(covers(&rows));
                assert!(w.eligible());
                let blind = commit_cold(w.log.clone(), Sync::Verified);
                assert_eq!(blind.result, Ok(2));
                let permitted =
                    covers(&rows) && cut.check_resume(&w).is_some_and(|s| cut.claim_resume(s));
                let activated = permitted && cut.activate(&mut w);
                assert_eq!(activated, !busy);
                assert_eq!(
                    w.log.iter().filter(|e| **e == resume()).count(),
                    usize::from(!busy)
                );
                if busy {
                    assert_eq!(cut.phase(), OFF_WRITER);
                }
                println!("JON152,{first},{busy},{},{activated}", blind.result.is_ok());
                Trial38 {
                    log: w.log,
                    sync: Sync::Verified,
                    result: if activated { Ok(2) } else { Err(Stop::Blocked) },
                }
            });
            assert_eq!(r.result.is_ok(), !busy);
        }
    }
}
