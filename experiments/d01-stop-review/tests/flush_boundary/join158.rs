//! One prior write, delayed error with zero reported bytes. The recovery
//! decision receives a separate sealed extent report, not the hidden trace.
use super::*;

#[derive(Clone, Copy)]
struct Report {
    key: (u64, u64),
    span: Option<usize>,
    sealed: bool,
}
fn verify(report: Report, snapshot: Option<(Origin, u8, [u8; 2])>, payload: [u8; 2]) -> bool {
    let Some(pos) = report.span else { return false };
    let Some((origin_id, mask, observed)) = snapshot else {
        return false;
    };
    if report.key != (7, 23) || !report.sealed || pos >= 2 || origin_id != EXPECTED || mask != 3 {
        return false;
    }
    let mut expected = *b"AA";
    expected[pos] = payload[pos];
    expected == observed
}

#[test]
fn delayed_partial_error_needs_extent_and_fresh_origin() {
    for pos in 0..2 {
        let payload = *b"BC";
        let hex = ["4241", "4143"][pos];
        let mut actual = *b"AA";
        actual[pos] = payload[pos];
        for case in [
            "verified",
            "unknown",
            "unsealed",
            "wrong_extent",
            "wrong_request",
            "missing",
            "early",
            "stale",
            "partial",
            "wrong_bytes",
            "sync_failed",
        ] {
            let cut = Cut::new();
            assert!(cut.claim_write(cut.check_write().unwrap()));
            let token = AtomicU8::new(AVAILABLE);
            assert!(
                token
                    .compare_exchange(AVAILABLE, SENT, SeqCst, SeqCst)
                    .is_ok()
            );
            let mut log = old_read(true, true);
            log.extend([write(7, 0, "4243", false), io(7, 7, "origin_write")]);
            assert_eq!(classify(None), Evidence::Unknown);
            assert_eq!(run_trace(&trace("4141", &log)).evidence().pending_ios, 1);
            let mut report = Report {
                key: (7, 23),
                span: Some(pos),
                sealed: true,
            };
            let mut sample = Some((EXPECTED, 3, actual));
            match case {
                "unknown" => report.span = None,
                "unsealed" => report.sealed = false,
                "wrong_extent" => report.span = Some(1 - pos),
                "wrong_request" => report.key.0 = 8,
                "missing" => sample = None,
                "stale" => sample = Some((STALE, 3, actual)),
                "partial" => sample = Some((EXPECTED, 1 << pos, actual)),
                "wrong_bytes" => sample = Some((EXPECTED, 3, payload)),
                _ => {}
            }
            // Early snapshot is discarded, even when it happens to match.
            let early = case == "early";
            if early {
                sample = None;
            }
            log.extend([
                transfer(7, pos as u64, 1),
                complete(7, "io_error", 0),
                mutation_commit(7, 7),
                r#"{"event":"assert_result","request":"7","status":"io_error","reported":"0"}"#
                    .to_owned(),
                origin(hex, "11"),
            ]);
            assert!(
                drained(&log),
                "{:?}",
                run_trace(&trace("4141", &log)).evidence()
            );
            assert_eq!(classify(Some(&token)), Evidence::Issued);
            let checked = verify(report, sample, payload);
            let mut active = false;
            if checked {
                log.extend([control("flush_submit", 9), io(9, 9, "origin_flush")]);
                let failed = case == "sync_failed";
                if !failed {
                    log.push(persist(7, report.span.unwrap() as u64, 1));
                }
                log.extend([
                    complete(9, if failed { "io_error" } else { "ok" }, 0),
                    mutation_commit(9, 9),
                ]);
                assert!(drained(&log));
                if !failed {
                    let mut crash = log.clone();
                    crash.extend([power_loss(), origin(hex, "11")]);
                    assert_eq!(
                        run_trace(&trace("4141", &crash)).evidence().outcome,
                        Outcome::Passed
                    );
                    assert!(cut.swap_if(OFF_WRITER, CHANGED));
                    let r = uninterrupted(log);
                    active = r.result.is_ok();
                    log = r.log;
                }
            }
            assert_eq!(active, case == "verified");
            assert_eq!(checked, matches!(case, "verified" | "sync_failed"));
            assert_eq!(cut.phase() == OFF_WRITER, !active);
            let sends = log
                .iter()
                .filter(|x| **x == io(7, 7, "origin_write"))
                .count();
            assert_eq!(sends, 1);
            assert_eq!(
                log.iter().filter(|x| **x == resume()).count(),
                usize::from(active)
            );
            if active {
                assert_refill158(log, hex);
            }
            println!("JON158,{pos},{case},{checked},{sends},{active}");
        }
    }
}

#[path = "join159.rs"]
mod join159;
