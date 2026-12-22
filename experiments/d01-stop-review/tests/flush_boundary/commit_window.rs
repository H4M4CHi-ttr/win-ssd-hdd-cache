//! Synthetic, serialized boundary. Real interception and OS synchronization
//! are not assumed. Recovery proof is local to the sealed interval.
use super::*;
fn trial(f: impl FnOnce(Vec<String>) -> Trial38) -> Trial38 {
    through_check(
        true,
        true,
        false,
        Some(EXPECTED),
        Sync::Verified,
        Some(EXPECTED),
        f,
    )
}
fn apply_late(log: &mut Vec<String>, status: &str, n: u64, value: &str) {
    log.extend([
        transfer(10, 0, n),
        complete(10, status, if status == "ok" { n } else { 0 }),
        mutation_commit(10, 10),
        origin(value, "11"),
    ]);
    assert!(drained(log));
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    origin: Origin,
    link: u64,
    writes: u64,
}

const INITIAL: Stamp = Stamp {
    origin: EXPECTED,
    link: 71,
    writes: 1,
};

struct Window {
    log: Vec<String>,
    verified: Stamp,
    live: Option<Stamp>,
}

impl Window {
    // Only called at the successful verification cut. No re-sampling of
    // verified on a later poll, even if the bind or content looks unchanged.
    fn new(log: Vec<String>, stamp: Stamp) -> Self {
        Self {
            log,
            verified: stamp,
            live: Some(stamp),
        }
    }
    fn writer(&mut self, data: &str) {
        // Invalidate evidence at acceptance, not on successful completion.
        self.live = self.live.and_then(|mut s| {
            s.writes = s.writes.checked_add(1)?;
            Some(s)
        });
        self.log
            .extend([write(10, 0, data, false), io(10, 10, "origin_write")]);
        let r = run_trace(&trace("4141", &self.log));
        assert_eq!(r.decision(self.log.len() - 1), Some(D::Accepted));
        assert_eq!(r.evidence().pending_ios, 1);
    }
    fn connect(&mut self, new: Origin) {
        self.live = self.live.and_then(|mut s| {
            s.link = s.link.checked_add(1)?;
            s.origin = new;
            Some(s)
        });
    }
    fn eligible(&self) -> bool {
        self.live == Some(self.verified) && drained(&self.log)
    }
    // In this model the last comparison and activation are one indivisible
    // step. Consuming self prevents reuse of a stale verification.
    fn commit(self) -> Trial38 {
        self.commit_if(|| true)
    }
    fn commit_if(self, permit: impl FnOnce() -> bool) -> Trial38 {
        if !self.eligible() {
            return Trial38 {
                log: self.log,
                sync: Sync::Verified,
                result: Err(Stop::Changed),
            };
        }
        if !permit() {
            return Trial38 {
                log: self.log,
                sync: Sync::Verified,
                result: Err(Stop::Blocked),
            };
        }
        commit_cold(self.log, Sync::Verified)
    }
}

pub(super) fn checked99(log: Vec<String>, permit: impl FnOnce() -> bool) -> Trial38 {
    Window::new(log, INITIAL).commit_if(permit)
}
pub(super) fn uninterrupted(log: Vec<String>) -> Trial38 {
    Window::new(log, INITIAL).commit()
}

fn held(r: Trial38) {
    assert_eq!(r.result, Err(Stop::Changed));
    assert_eq!(r.sync, Sync::Verified); // success belonged to the previous cut
    assert!(!r.log.contains(&resume()));
    assert_eq!(
        r.log
            .iter()
            .filter(|e| **e == control("flush_submit", 9))
            .count(),
        1
    );
    let mut log = r.log;
    let i = log.len();
    log.extend([
        cache_visible(false),
        fill(20, 0),
        read(21, 0, 2),
        cache_io(21, 21, None),
    ]);
    let checked = run_trace(&trace("4141", &log));
    assert!(checked.evidence().violation.is_none());
    assert_eq!(checked.decision(i + 1), Some(D::Rejected));
    assert_eq!(checked.decision(i + 3), Some(D::Rejected));
}

#[test]
fn completed_writer_after_check_must_prevent_commit() {
    for (data, status, n, expected) in [
        ("4445", "ok", 2, "4445"),
        ("4243", "ok", 2, "4243"),
        ("4445", "io_error", 1, "4443"),
    ] {
        held(trial(|log| {
            let mut w = Window::new(log, INITIAL);
            let cached = w.eligible();
            assert!(cached);
            w.writer(data);
            apply_late(&mut w.log, status, n, expected);
            // Fault control: even a positive extra poll can become stale.
            let blind = commit_cold(w.log.clone(), Sync::Verified);
            assert_eq!(blind.result, Ok(2));
            let mut crash = w.log.clone();
            crash.extend([power_loss(), origin("4243", "11")]);
            assert_eq!(
                run_trace(&trace("4141", &crash)).evidence().outcome,
                Outcome::Passed
            );
            w.commit()
        }));
    }
}

#[test]
fn pending_and_unconfirmed_writes_stay_closed() {
    held(trial(|log| {
        let mut w = Window::new(log, INITIAL);
        w.writer("4445");
        let mut probe = w.log.clone();
        probe.push(resume());
        assert_eq!(
            run_trace(&trace("4141", &probe)).decision(w.log.len()),
            Some(D::Pending)
        );
        w.commit()
    }));
}

#[test]
fn same_identity_after_reconnect_does_not_restore_the_ticket() {
    for path in [
        &[EXPECTED][..],
        &[OTHER],
        &[OTHER, EXPECTED],
        &[STALE, EXPECTED],
    ] {
        held(trial(|log| {
            let mut w = Window::new(log, INITIAL);
            assert!(w.eligible());
            for &device in path {
                w.connect(device);
            }
            assert!(drained(&w.log));
            if path.last() == Some(&EXPECTED) {
                assert_eq!(w.live.unwrap().origin, w.verified.origin);
                assert_ne!(w.live.unwrap().link, w.verified.link);
            }
            w.commit()
        }));
    }
}

#[test]
fn interleaved_write_and_reconnect_keep_the_old_proof_spent() {
    for cut in 0..=2 {
        held(trial(|log| {
            let mut w = Window::new(log, INITIAL);
            if cut == 0 {
                w.connect(EXPECTED);
            }
            w.writer("4243");
            if cut == 1 {
                w.connect(EXPECTED);
            }
            apply_late(&mut w.log, "ok", 2, "4243");
            if cut == 2 {
                w.connect(EXPECTED);
            }
            assert_eq!(w.live.unwrap().writes, 2);
            assert_eq!(w.live.unwrap().link, 72);
            w.commit()
        }));
    }
}

#[test]
fn unknown_or_exhausted_generation_never_wraps() {
    for kind in 0..3 {
        held(trial(|log| {
            let mut stamp = INITIAL;
            if kind == 0 {
                stamp.writes = u64::MAX;
            }
            if kind == 1 {
                stamp.link = u64::MAX;
            }
            let mut w = Window::new(log, stamp);
            match kind {
                0 => {
                    w.writer("4243");
                    apply_late(&mut w.log, "ok", 2, "4243");
                }
                1 => w.connect(EXPECTED),
                _ => w.live = None,
            }
            assert_eq!(w.live, None);
            w.commit()
        }));
    }
}

#[test]
fn quiescent_cut_allows_cold_entry_without_old_visibility() {
    let r = trial(uninterrupted);
    assert_eq!(r.result, Ok(2));
    assert_eq!(r.log.iter().filter(|s| **s == resume()).count(), 1);
    let mut log = r.log;
    let i = log.len();
    log.extend([
        read(12, 0, 2),
        cache_io(12, 12, None),
        io(13, 12, "origin_read"),
        transfer(13, 0, 2),
        complete(13, "ok", 2),
        commit(12, 13),
        assert_read(12, "4243", "11"),
    ]);
    let r = run_trace(&trace("4141", &log));
    assert_eq!(r.decision(i + 1), Some(D::Rejected));
    assert_eq!(r.evidence().outcome, Outcome::Passed);
}

#[path = "exclusive.rs"]
mod exclusive;
