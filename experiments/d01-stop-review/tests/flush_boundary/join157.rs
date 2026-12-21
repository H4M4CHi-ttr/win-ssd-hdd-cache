//! I: issue evidence, T: terminal, R: fresh origin snapshot after both.
//! X/G: foreign terminal (request / generation), S: stale origin.
//! The hidden lower trace is prior history, never replayed as a new submission.
use super::*;

#[test]
fn delayed_issue_proof_after_registration_failure() {
    for (events, sync, expected) in [
        ("ITR", Sync::Verified, true),
        ("TIR", Sync::Verified, true),
        ("IITTRR", Sync::Verified, true),
        ("IRT", Sync::Verified, false),
        ("IRTR", Sync::Verified, true),
        ("TR", Sync::Verified, false),
        ("IR", Sync::Verified, false),
        ("IT", Sync::Verified, false),
        ("IXR", Sync::Verified, false),
        ("IGR", Sync::Verified, false),
        ("ITS", Sync::Verified, false),
        ("ITR", Sync::Failed, false),
        ("ITR", Sync::FalseSuccess, false),
        ("ITR", Sync::Pending, false),
    ] {
        let cut = Cut::new();
        assert!(cut.claim_write(cut.check_write().unwrap()));
        let token = AtomicU8::new(AVAILABLE);
        let mut history = old_read(true, true);
        assert!(
            token
                .compare_exchange(AVAILABLE, SENT, SeqCst, SeqCst)
                .is_ok()
        );
        history.extend([write(7, 0, "4243", false), io(7, 7, "origin_write")]);
        assert_eq!(classify(None), Evidence::Unknown);
        assert_eq!(
            run_trace(&trace("4141", &history)).evidence().pending_ios,
            1
        );
        assert!(cut.check_write().is_none());
        let key = (7, 23);
        let mut issued = false;
        let mut terminal = false;
        let mut result = None;
        let mut live = history.clone();
        for e in events.chars() {
            match e {
                'I' => issued = classify(Some(&token)) == Evidence::Issued,
                'T' | 'X' | 'G' => {
                    let id = match e {
                        'X' => (8, 23),
                        'G' => (7, 22),
                        _ => key,
                    };
                    if id == key && !terminal {
                        terminal = true;
                        history.extend([
                            transfer(7, 0, 2),
                            complete(7, "ok", 2),
                            mutation_commit(7, 7),
                        ]);
                        assert!(drained(&history));
                    }
                }
                'R' | 'S' if issued && terminal && result.is_none() => {
                    let snapshot = if e == 'R' { EXPECTED } else { STALE };
                    let mut checked = history.clone();
                    checked.push(origin("4243", "11"));
                    let trial =
                        after_write157(checked, Some(snapshot), sync, Some(EXPECTED), |log| {
                            assert!(cut.swap_if(OFF_WRITER, CHANGED));
                            uninterrupted(log)
                        });
                    result = Some(trial.result);
                    live = trial.log;
                }
                'R' | 'S' => {}
                _ => unreachable!(),
            }
            assert_eq!(
                cut.phase(),
                if result == Some(Ok(2)) {
                    CHANGED
                } else {
                    OFF_WRITER
                }
            );
            assert_eq!(
                live.iter()
                    .filter(|x| **x == io(7, 7, "origin_write"))
                    .count(),
                1
            );
            assert_eq!(
                live.iter().filter(|x| **x == resume()).count(),
                usize::from(result == Some(Ok(2)))
            );
            if !issued || !terminal {
                assert!(result.is_none());
            }
        }
        let ok = result == Some(Ok(2));
        assert_eq!(ok, expected);
        assert_eq!(token.load(SeqCst), SENT);
        let log = if result.is_some() { live } else { history };
        let sends = log
            .iter()
            .filter(|x| **x == io(7, 7, "origin_write"))
            .count();
        assert_eq!(sends, 1);
        assert!(
            log.iter()
                .filter(|x| **x == control("flush_submit", 9))
                .count()
                <= 1
        );
        if ok {
            assert_cold_refill150(log);
        }
        println!("JON157,{events},{sync:?},{issued},{terminal},{sends},{ok}");
    }
}
