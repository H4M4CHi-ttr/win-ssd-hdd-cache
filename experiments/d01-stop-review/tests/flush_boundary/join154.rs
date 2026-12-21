//! C cancels the last preexisting unissued reservation, W accepts a new one,
//! Q samples eligibility, R attempts cold entry. Only Q must precede R.
use super::super::range150::covers;
use super::*;
use std::collections::BTreeSet;

#[test]
fn transient_zero_is_not_a_cold_permit() {
    let mut totals = [0usize; 3];
    for c in 0..4 {
        for w in 0..4 {
            if c == w {
                continue;
            }
            let mut events = ['R'; 4];
            events[c] = 'C';
            events[w] = 'W';
            let q = events.iter().position(|&e| e == 'R').unwrap();
            events[q] = 'Q';
            let r = events.iter().position(|&e| e == 'R').unwrap();
            let schedule = events.iter().collect::<String>();
            trial(|log| {
                let mut window = Window::new(log, INITIAL);
                let cut = Cut::new();
                let mut pending = BTreeSet::from([41]);
                let mut vote = None;
                let mut blind = false;
                let mut active = false;
                for event in events {
                    match event {
                        'C' => assert!(pending.remove(&41)),
                        'W' => {
                            // Acceptance and registration form one synthetic step.
                            let phase = cut.check_write().unwrap();
                            assert!(cut.claim_write(phase));
                            assert!(pending.insert(42));
                            assert_eq!(phase, if active { COLD } else { SEALED });
                        }
                        'Q' => {
                            let rows = [0, 1].map(|p| (window.live.unwrap().origin, p, 1));
                            assert!(covers(&rows) && window.eligible());
                            if pending.is_empty() {
                                vote = cut.check_resume(&window);
                            }
                        }
                        'R' => {
                            if let Some(saved) = vote {
                                blind = commit_cold(window.log.clone(), Sync::Verified)
                                    .result
                                    .is_ok();
                                // A stale zero cannot claim the same cut after W.
                                active = cut.claim_resume(saved) && cut.activate(&mut window);
                            }
                            if active {
                                assert!(pending.is_empty());
                            }
                        }
                        _ => unreachable!(),
                    }
                }
                assert_eq!(pending, BTreeSet::from([42]));
                assert_eq!(active, c < q && r < w);
                assert_eq!(blind && !active, c < q && q < w && w < r);
                assert_eq!(cut.phase(), if active { COLD_WRITER } else { OFF_WRITER });
                assert_eq!(
                    window.log.iter().filter(|e| **e == resume()).count(),
                    usize::from(active)
                );
                totals[if active {
                    0
                } else if blind {
                    1
                } else {
                    2
                }] += 1;
                println!(
                    "JON154,{schedule},{blind},{active},{}",
                    if active { "cold" } else { "offline" }
                );
                Trial38 {
                    log: window.log,
                    sync: Sync::Verified,
                    result: if active { Ok(2) } else { Err(Stop::Blocked) },
                }
            });
        }
    }
    assert_eq!(totals, [1, 1, 10]);
}
