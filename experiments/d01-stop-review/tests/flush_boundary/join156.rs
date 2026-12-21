//! Registration failure after exclusive admission of one synthetic WRITE.
//! Lower activity is hidden from the recovery trace until independently known.
use super::*;
#[derive(Debug, PartialEq, Eq)]
enum Evidence {
    WithdrawnBeforeIssue,
    Issued,
    Unknown,
}
const AVAILABLE: u8 = 0;
const SENT: u8 = 1;
const WITHDRAWN: u8 = 2;

fn classify(token: Option<&AtomicU8>) -> Evidence {
    let Some(t) = token else {
        return Evidence::Unknown;
    };
    match t.compare_exchange(AVAILABLE, WITHDRAWN, SeqCst, SeqCst) {
        Ok(_) => Evidence::WithdrawnBeforeIssue,
        Err(SENT) => Evidence::Issued,
        Err(_) => Evidence::Unknown,
    }
}

#[test]
fn failed_registration_after_exclusive_admission() {
    for sent in [false, true] {
        for visible in [false, true] {
            let old = Cut::new();
            let token = AtomicU8::new(AVAILABLE);
            let issue = || {
                token
                    .compare_exchange(AVAILABLE, SENT, SeqCst, SeqCst)
                    .is_ok()
            };
            let mut evidence = Evidence::Unknown;
            trial(|log| {
                let w = Window::new(log, INITIAL);
                let stale = old.check_resume(&w).unwrap();
                assert!(old.claim_write(old.check_write().unwrap()));
                if sent {
                    assert!(issue());
                }
                // Registration failed. Missing token evidence must not imply nonissue.
                evidence = classify(visible.then_some(&token));
                if evidence == Evidence::WithdrawnBeforeIssue {
                    assert!(old.swap_if(OFF_WRITER, CHANGED));
                    assert!(!issue()); // delayed attempt cannot use the revoked right
                }
                assert!(!old.claim_resume(stale));
                assert!(old.check_resume(&w).is_none());
                // Control: ignoring the surviving obligation allows a false cold start.
                assert_eq!(commit_cold(w.log.clone(), Sync::Verified).result, Ok(2));
                Trial38 {
                    log: w.log,
                    sync: Sync::Verified,
                    result: Err(Stop::Blocked),
                }
            });
            // Never reset the spent cut. Only a withdrawn right permits fresh checks.
            let mut active = false;
            if old.phase() == CHANGED {
                let r = trial(|log| {
                    let mut w = Window::new(log, INITIAL);
                    let fresh = Cut::new();
                    active = fresh
                        .check_resume(&w)
                        .is_some_and(|s| fresh.claim_resume(s))
                        && fresh.activate(&mut w);
                    Trial38 {
                        log: w.log,
                        sync: Sync::Verified,
                        result: if active { Ok(2) } else { Err(Stop::Blocked) },
                    }
                });
                assert_eq!(r.result, Ok(2));
            }
            assert_eq!(active, visible && !sent);
            assert_eq!(old.phase() == OFF_WRITER, !active);
            assert_eq!(token.load(SeqCst) == SENT, sent);
            assert_eq!(
                evidence,
                match (visible, sent) {
                    (false, _) => Evidence::Unknown,
                    (true, true) => Evidence::Issued,
                    (true, false) => Evidence::WithdrawnBeforeIssue,
                }
            );
            println!("JON156,{sent},{visible},{evidence:?},{active}");
        }
    }
}

#[path = "join157.rs"]
mod join157;

#[path = "join158.rs"]
mod join158;
