//! One reservation and one queued ordinary writer. A synthetic worker
//! disappearance has no effect on the surviving gate until explicit revocation.
use super::*;

const REVOKED: u8 = 7;
fn revoke(cut: &Cut) -> bool {
    cut.swap_if(STARTING, REVOKED)
}

#[test]
fn abandoned_cut_is_not_recycled() {
    held(trial(|log| {
        let mut w = Window::new(log, INITIAL);
        let cut = Cut::new();
        let stale = cut.check_resume(&w).unwrap();
        assert!(cut.claim_resume(stale));
        assert!(cut.check_write().is_none());
        assert!(revoke(&cut));
        // A delayed task with the original snapshot cannot reserve again.
        assert!(!cut.claim_resume(stale));
        assert!(!cut.activate(&mut w));
        assert!(!cut.claim_write(stale));
        assert!(!revoke(&cut));
        Trial38 {
            log: w.log,
            sync: Sync::Verified,
            result: Err(Stop::Changed),
        }
    }));
}

// The one-use cut includes the writer's obligation. No phase returns to
// REVOKED or SEALED. Once issued, a lower result is never synthesized.
const RECHECKED: u8 = 12;
const SUBMITTING: u8 = 8;
const ACKNOWLEDGED: u8 = 9;
const TERMINAL: u8 = 10;
const CANCELLED: u8 = 11;

fn recheck(cut: &Cut, w: &Window, live: Option<Stamp>) -> bool {
    // This fixture models one surviving request identity. STARTING and
    // REVOKED are reachable only before the writer obtains issuance rights.
    if live != Some(w.verified) || w.live != live || !drained(&w.log) {
        return false;
    }
    cut.swap_if(REVOKED, RECHECKED)
}
fn begin(cut: &Cut) -> bool {
    cut.swap_if(RECHECKED, SUBMITTING)
}
fn lose_binding(cut: &Cut) -> bool {
    // If issuance won first, never replace its obligation with a clean state.
    loop {
        let phase = cut.phase();
        if !matches!(phase, STARTING | REVOKED | RECHECKED) {
            return false;
        }
        if cut.swap_if(phase, CHANGED) {
            return true;
        }
    }
}
fn send_count(w: &Window) -> usize {
    w.log
        .iter()
        .filter(|e| **e == io(10, 10, "origin_write"))
        .count()
}
fn delayed(cut: &Cut, w: &mut Window) {
    let before = w.log.len();
    assert!(!cut.activate(w));
    assert!(!cut.claim_resume(SEALED));
    assert!(!revoke(cut));
    assert!(!cut.claim_write(SEALED));
    assert_eq!(w.log.len(), before);
}
fn no_reissue(cut: &Cut, w: &mut Window) {
    delayed(cut, w);
    assert!(!recheck(cut, w, Some(INITIAL)));
    assert!(!begin(cut));
    assert_eq!(send_count(w), 1);
}
fn off(w: Window) -> Trial38 {
    Trial38 {
        log: w.log,
        sync: Sync::Verified,
        result: Err(Stop::Changed),
    }
}

#[test]
fn abandoned_recheck_only_the_unissued_writer() {
    // A delayed activation competes with revocation, then with each
    // remaining transition. The same writer may be projected only once.
    for (status, n, bytes) in [("ok", 2, "4445"), ("io_error", 1, "4443")] {
        held(trial(|log| {
            let mut w = Window::new(log, INITIAL);
            let c = Cut::new();
            assert!(c.claim_resume(c.check_resume(&w).unwrap()));
            // A timeout or a lost heartbeat does not itself grant a write.
            assert!(!recheck(&c, &w, Some(INITIAL)));
            assert_eq!(send_count(&w), 0);
            assert!(revoke(&c));
            delayed(&c, &mut w);
            assert!(recheck(&c, &w, Some(INITIAL)));
            assert!(!recheck(&c, &w, Some(INITIAL)));
            delayed(&c, &mut w);
            assert_eq!(send_count(&w), 0);
            assert!(begin(&c));
            // Crossing this cut spends the right even if the log is empty.
            assert!(!recheck(&c, &w, Some(INITIAL)));
            assert!(!begin(&c));
            w.writer("4445");
            no_reissue(&c, &mut w);
            assert!(c.swap_if(SUBMITTING, ACKNOWLEDGED));
            assert!(!c.swap_if(SUBMITTING, ACKNOWLEDGED));
            no_reissue(&c, &mut w);
            apply_late(&mut w.log, status, n, bytes);
            assert!(c.swap_if(ACKNOWLEDGED, TERMINAL));
            assert!(!c.swap_if(ACKNOWLEDGED, TERMINAL));
            no_reissue(&c, &mut w);
            // Even a late duplicate with fresh observations cannot resubmit.
            assert_eq!(c.phase(), TERMINAL);
            assert_eq!(
                w.log
                    .iter()
                    .filter(|e| **e == write(10, 0, "4445", false))
                    .count(),
                1
            );
            off(w)
        }));
    }
}

#[test]
fn ambiguous_issue_is_not_proof_of_nonissue() {
    for call_made in [false, true] {
        trial(|log| {
            let mut w = Window::new(log, INITIAL);
            let c = Cut::new();
            assert!(c.claim_resume(SEALED));
            assert!(revoke(&c));
            assert!(recheck(&c, &w, Some(INITIAL)));
            assert!(begin(&c));
            if call_made {
                w.writer("4445");
            }
            assert!(!lose_binding(&c));
            // No acknowledgement. The two worlds share the same dispatch state.
            delayed(&c, &mut w);
            assert!(!recheck(&c, &w, Some(INITIAL)));
            assert!(!begin(&c));
            assert_eq!(send_count(&w), usize::from(call_made));
            assert_eq!(c.phase(), SUBMITTING);
            assert!(!w.log.contains(&resume()));
            let r = run_trace(&trace("4141", &w.log));
            assert_eq!(r.evidence().pending_ios, if call_made { 1 } else { 0 });
            assert!(r.evidence().violation.is_none());
            off(w)
        });
    }
}

#[test]
fn activation_first_or_binding_loss_never_reclassifies_as_disabled() {
    trial(|log| {
        let mut w = Window::new(log, INITIAL);
        let c = Cut::new();
        assert!(c.claim_resume(SEALED));
        assert!(c.activate(&mut w));
        assert!(!revoke(&c));
        assert!(!recheck(&c, &w, Some(INITIAL)));
        assert!(!begin(&c));
        assert_eq!(c.check_write(), Some(COLD));
        assert_eq!(send_count(&w), 0);
        Trial38 {
            log: w.log,
            sync: Sync::Verified,
            result: Ok(2),
        }
    });
    for before_revoke in [true, false] {
        held(trial(|log| {
            let mut w = Window::new(log, INITIAL);
            let c = Cut::new();
            assert!(c.claim_resume(SEALED));
            if !before_revoke {
                assert!(revoke(&c));
            }
            assert!(lose_binding(&c));
            w.connect(EXPECTED);
            delayed(&c, &mut w);
            assert!(!recheck(&c, &w, Some(INITIAL)));
            assert!(!recheck(&c, &w, w.live));
            assert_eq!(send_count(&w), 0);
            off(w)
        }));
    }
}

#[test]
fn unverified_target_or_withdrawn_request_cannot_issue() {
    held(trial(|log| {
        let mut w = Window::new(log, INITIAL);
        let c = Cut::new();
        assert!(c.claim_resume(SEALED));
        assert!(revoke(&c));
        for stamp in [
            None,
            Some(Stamp {
                origin: OTHER,
                ..INITIAL
            }),
            Some(Stamp {
                link: 72,
                ..INITIAL
            }),
            Some(Stamp {
                writes: 2,
                ..INITIAL
            }),
        ] {
            assert!(!recheck(&c, &w, stamp));
        }
        assert!(c.swap_if(REVOKED, CANCELLED));
        assert!(!recheck(&c, &w, Some(INITIAL)));
        assert!(!begin(&c));
        delayed(&c, &mut w);
        assert_eq!(send_count(&w), 0);
        off(w)
    }));
}
#[test]
fn recheck_is_spent_by_a_subsequent_binding_change() {
    held(trial(|log| {
        let mut w = Window::new(log, INITIAL);
        let c = Cut::new();
        assert!(c.claim_resume(SEALED));
        assert!(revoke(&c));
        assert!(recheck(&c, &w, Some(INITIAL)));
        assert!(lose_binding(&c));
        w.connect(EXPECTED);
        assert!(!begin(&c));
        assert!(!recheck(&c, &w, w.live));
        assert_eq!(send_count(&w), 0);
        delayed(&c, &mut w);
        off(w)
    }));
}

#[path = "late_write.rs"]
mod late_write;
