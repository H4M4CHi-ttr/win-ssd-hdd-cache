//! One verified cut in memory. The gate is never reset or reused.
//! Atomic steps are scheduled deterministically. No threads or OS calls.
use super::*;
use std::sync::atomic::{AtomicU8, Ordering::SeqCst};

const SEALED: u8 = 0;
const STARTING: u8 = 1;
const COLD: u8 = 2;
const OFF_WRITER: u8 = 3;
const COLD_WRITER: u8 = 4;
const DIRTY: u8 = 5;
const CHANGED: u8 = 6;

struct Cut(AtomicU8);
impl Cut {
    fn new() -> Self {
        Self(AtomicU8::new(SEALED))
    }
    fn phase(&self) -> u8 {
        self.0.load(SeqCst)
    }
    fn swap_if(&self, expected: u8, next: u8) -> bool {
        self.0
            .compare_exchange(expected, next, SeqCst, SeqCst)
            .is_ok()
    }
    fn check_resume(&self, w: &Window) -> Option<u8> {
        let snapshot = self.phase();
        (snapshot == SEALED && w.eligible()).then_some(snapshot)
    }
    fn check_write(&self) -> Option<u8> {
        let snapshot = self.phase();
        matches!(snapshot, SEALED | COLD).then_some(snapshot)
    }
    fn claim_resume(&self, snapshot: u8) -> bool {
        snapshot == SEALED && self.swap_if(snapshot, STARTING)
    }
    fn claim_write(&self, snapshot: u8) -> bool {
        match snapshot {
            SEALED => self.swap_if(SEALED, OFF_WRITER),
            COLD => self.swap_if(COLD, COLD_WRITER),
            _ => false,
        }
    }
    fn activate(&self, w: &mut Window) -> bool {
        // A STARTING reservation excludes WRITE acceptance until the new
        // mode is committed. The event projection is consumed in that order.
        if !self.swap_if(STARTING, COLD) {
            return false;
        }
        let at = w.log.len();
        w.log.extend([resume(), cache_visible(false)]);
        let r = run_trace(&trace("4141", &w.log));
        assert_eq!(r.decision(at), Some(D::Accepted));
        assert!(r.evidence().violation.is_none());
        true
    }
    fn invalidate_binding(&self) {
        assert!(self.swap_if(SEALED, CHANGED) || self.swap_if(STARTING, CHANGED));
    }
}

#[test]
fn write_after_generation_comparison_excludes_resume() {
    held(trial(|log| {
        let mut w = Window::new(log, INITIAL);
        let cut = Cut::new();
        let ready = cut.check_resume(&w).unwrap();
        let write_snapshot = cut.check_write().unwrap();
        assert!(cut.claim_write(write_snapshot));
        // Before submission the old model still sees the very same generation.
        assert!(w.eligible());
        assert!(!cut.claim_resume(ready));
        w.writer("4243");
        apply_late(&mut w.log, "ok", 2, "4243");
        assert!(cut.swap_if(OFF_WRITER, DIRTY));
        assert!(!cut.claim_resume(ready));
        assert!(!cut.activate(&mut w));
        Trial38 {
            log: w.log,
            sync: Sync::Verified,
            result: Err(Stop::Changed),
        }
    }));
}

#[test]
fn stale_writer_cannot_enter_the_new_epoch_as_an_offline_write() {
    trial(|log| {
        let mut w = Window::new(log, INITIAL);
        let cut = Cut::new();
        let stale = cut.check_write().unwrap();
        let ready = cut.check_resume(&w).unwrap();
        assert!(cut.claim_resume(ready));
        assert!(cut.check_write().is_none());
        assert!(!cut.claim_write(stale));
        assert!(cut.activate(&mut w));
        assert!(!cut.claim_write(stale));
        assert!(!cut.activate(&mut w));
        assert!(!cut.claim_resume(ready));
        // Only an unissued write may be classified again, now under the
        // active cache contract. Prove an actual fresh fill is invalidated.
        w.log.extend([
            fill(12, 0),
            io(12, 12, "origin_read"),
            transfer(12, 0, 2),
            complete(12, "ok", 2),
            cache_io(13, 12, Some(12)),
            transfer(13, 0, 2),
            complete(13, "ok", 2),
            publish(13),
            cache_visible(true),
        ]);
        let current = cut.check_write().unwrap();
        assert_eq!(current, COLD);
        assert!(cut.claim_write(current));
        assert!(!cut.claim_write(current));
        w.writer("4445");
        w.log.push(cache_visible(false));
        apply_late(&mut w.log, "ok", 2, "4445");
        assert_eq!(
            w.log
                .iter()
                .filter(|v| **v == write(10, 0, "4445", false))
                .count(),
            1
        );
        assert_eq!(
            w.log
                .iter()
                .filter(|v| **v == io(10, 10, "origin_write"))
                .count(),
            1
        );
        assert_eq!(w.log.iter().filter(|v| **v == resume()).count(), 1);
        assert_eq!(
            run_trace(&trace("4141", &w.log)).evidence().outcome,
            Outcome::Passed
        );
        Trial38 {
            log: w.log,
            sync: Sync::Verified,
            result: Ok(2),
        }
    });
}

// Three steps on each side. A failed speculative check or claim has no
// external effect. The winner must not be undone by a stale observer.
#[test]
fn all_order_preserving_interleavings() {
    let mut counts = [0usize; 3];
    for schedule in 0u8..64 {
        if schedule.count_ones() != 3 {
            continue;
        }
        trial(|log| {
            let mut w = Window::new(log, INITIAL);
            let cut = Cut::new();
            let (mut ri, mut wi) = (0, 0);
            let (mut rs, mut ws) = (None, None);
            let (mut reserved, mut accepted, mut activated) = (false, false, false);
            for i in 0..6 {
                if schedule & (1 << i) != 0 {
                    match ri {
                        0 => rs = cut.check_resume(&w),
                        1 => reserved = rs.is_some_and(|s| cut.claim_resume(s)),
                        2 => activated = reserved && cut.activate(&mut w),
                        _ => unreachable!(),
                    }
                    ri += 1;
                } else {
                    match wi {
                        0 => ws = cut.check_write(),
                        1 => accepted = ws.is_some_and(|s| cut.claim_write(s)),
                        2 if accepted => {
                            w.writer("4445");
                            apply_late(&mut w.log, "ok", 2, "4445");
                            if ws == Some(SEALED) {
                                assert!(cut.swap_if(OFF_WRITER, DIRTY));
                            }
                        }
                        2 => {}
                        _ => unreachable!(),
                    }
                    wi += 1;
                }
            }
            // Independent expectation from the event positions.
            let r: Vec<_> = (0..6).filter(|i| schedule & (1 << i) != 0).collect();
            let wr: Vec<_> = (0..6).filter(|i| schedule & (1 << i) == 0).collect();
            let write_first = wr[1] < r[1];
            let fresh_writer = wr[0] > r[2];
            assert_eq!(activated, !write_first, "schedule={schedule:06b}");
            assert_eq!(accepted, write_first || fresh_writer);
            assert_eq!(
                w.log.iter().filter(|v| **v == resume()).count(),
                usize::from(activated)
            );
            assert_eq!(
                w.log
                    .iter()
                    .filter(|v| **v == io(10, 10, "origin_write"))
                    .count(),
                usize::from(accepted)
            );
            if write_first {
                counts[0] += 1;
                assert_eq!(cut.phase(), DIRTY);
                assert!(cut.check_resume(&w).is_none());
            } else if fresh_writer {
                counts[1] += 1;
                assert_eq!(cut.phase(), COLD_WRITER);
            } else {
                counts[2] += 1;
                // No lower send was made. The caller can make a fresh decision.
                assert_eq!(cut.check_write(), Some(COLD));
                assert!(cut.claim_write(COLD));
                w.writer("4445");
                apply_late(&mut w.log, "ok", 2, "4445");
            }
            assert_eq!(
                w.log
                    .iter()
                    .filter(|v| **v == io(10, 10, "origin_write"))
                    .count(),
                1
            );
            assert!(drained(&w.log));
            Trial38 {
                log: w.log,
                sync: Sync::Verified,
                result: if activated { Ok(2) } else { Err(Stop::Changed) },
            }
        });
    }
    assert_eq!(counts, [10, 1, 9]);
}

#[test]
fn reconnect_during_the_reservation_cancels_activation() {
    for reserved in [false, true] {
        held(trial(|log| {
            let mut w = Window::new(log, INITIAL);
            let cut = Cut::new();
            let ready = cut.check_resume(&w).unwrap();
            let stale = cut.check_write().unwrap();
            if reserved {
                assert!(cut.claim_resume(ready));
            }
            cut.invalidate_binding();
            w.connect(EXPECTED);
            assert!(!cut.claim_resume(ready));
            assert!(!cut.activate(&mut w));
            assert!(!cut.claim_write(stale));
            assert!(cut.check_write().is_none());
            Trial38 {
                log: w.log,
                sync: Sync::Verified,
                result: Err(Stop::Changed),
            }
        }));
    }
}

#[path = "abandon.rs"]
mod abandon;

#[path = "join152.rs"]
mod join152;

#[path = "join153.rs"]
mod join153;

#[path = "join154.rs"]
mod join154;

#[path = "join155.rs"]
mod join155;

#[path = "join156.rs"]
mod join156;
