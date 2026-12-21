//! Begin at the empty reservation set. A accepts, G registers, F is a
//! definitive rejection before ownership. Q checks, R commits cold entry.
use super::super::range150::covers;
use super::*;

#[test]
fn admission_precedes_registration_at_cold_cut() {
    for schedule in [
        "AGQR", "AQGR", "AQRG", "QAGR", "QARG", "QRAG", "FQR", "QFR", "QRF",
    ] {
        trial(|log| {
            let mut w = Window::new(log, INITIAL);
            let cut = Cut::new();
            let mut accepted = None;
            let mut registered = None;
            let mut failed = false;
            let mut vote = None;
            let mut active = false;
            let mut state = "";
            let mut blind = false;
            for event in schedule.chars() {
                match event {
                    'A' => {
                        let phase = cut.check_write().unwrap();
                        assert!(cut.claim_write(phase));
                        accepted = Some(phase);
                    }
                    'G' => {
                        let owner = accepted.unwrap();
                        assert_eq!(
                            cut.phase(),
                            if owner == SEALED {
                                OFF_WRITER
                            } else {
                                COLD_WRITER
                            }
                        );
                        assert!(registered.replace(owner).is_none());
                    }
                    'F' => {
                        assert!(accepted.is_none() && registered.is_none());
                        failed = true;
                    }
                    'Q' => {
                        let rows = [0, 1].map(|p| (w.live.unwrap().origin, p, 1));
                        assert!(covers(&rows) && w.eligible());
                        vote = cut.check_resume(&w);
                    }
                    'R' => {
                        state = if failed {
                            "rejected"
                        } else if registered.is_some() {
                            "registered"
                        } else if accepted.is_some() {
                            "accepted_unregistered"
                        } else {
                            "before"
                        };
                        // Control even rechecks the list at R, but omits admission ownership.
                        blind = registered.is_none()
                            && commit_cold(w.log.clone(), Sync::Verified).result.is_ok();
                        active = vote.is_some_and(|v| cut.claim_resume(v)) && cut.activate(&mut w);
                    }
                    _ => unreachable!(),
                }
            }
            let r = schedule.find('R').unwrap();
            let must_block = schedule.find('A').is_some_and(|a| a < r);
            assert_eq!(active, !must_block);
            assert_eq!(blind && !active, state == "accepted_unregistered");
            assert_eq!(registered, accepted);
            assert_eq!(failed, schedule.contains('F'));
            assert_eq!(
                cut.phase(),
                if failed {
                    COLD
                } else if must_block {
                    OFF_WRITER
                } else {
                    COLD_WRITER
                }
            );
            assert_eq!(
                w.log.iter().filter(|x| **x == resume()).count(),
                usize::from(active)
            );
            println!("JON155,{schedule},{state},{blind},{active}");
            Trial38 {
                log: w.log,
                sync: Sync::Verified,
                result: if active { Ok(2) } else { Err(Stop::Blocked) },
            }
        });
    }
}
