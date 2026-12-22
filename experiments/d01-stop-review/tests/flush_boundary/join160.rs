//! Independent fixed domain [0,2). No old span is supplied to the new gate.
//! The synthetic backend alone knows which byte the failed request changed.
use super::*;
use range150::covers;

#[derive(Debug, PartialEq, Eq)]
struct Renewal {
    invalidated: u8,
    sync_receipt: Option<(Origin, usize, usize)>,
    rechecked: Vec<(Origin, usize, usize)>,
}
impl Renewal {
    fn permits(&self) -> bool {
        self.invalidated == 3
            && self.sync_receipt == Some((EXPECTED, 0, 2))
            && covers(&self.rechecked)
    }
}

#[test]
fn full_domain_recovery_without_extent() {
    for equal in [true, false] {
        for case in [
            "whole",
            "partial_invalidation",
            "no_receipt",
            "partial_receipt",
            "partial_read",
            "mixed_epoch",
        ] {
            let mut previous = None;
            for pos in 0..2 {
                let payload = if equal { "4141" } else { "4243" };
                let image = if equal { "4141" } else { ["4241", "4143"][pos] };
                let mut log = old_read(true, true);
                let error =
                    r#"{"event":"assert_result","request":"7","status":"io_error","reported":"0"}"#
                        .to_owned();
                log.extend([
                    write(7, 0, payload, false),
                    io(7, 7, "origin_write"),
                    transfer(7, pos as u64, 1),
                    complete(7, "io_error", 0),
                    mutation_commit(7, 7),
                    error.clone(),
                    origin(image, "11"),
                ]);
                assert!(drained(&log));
                let old = log.clone();
                // A fresh whole-target sync. persist is lower oracle history only.
                log.extend([
                    control("flush_submit", 9),
                    io(9, 9, "origin_flush"),
                    persist(7, pos as u64, 1),
                    complete(9, "ok", 0),
                    mutation_commit(9, 9),
                ]);
                assert!(drained(&log));
                let mut evidence = Renewal {
                    invalidated: 3,
                    sync_receipt: Some((EXPECTED, 0, 2)),
                    rechecked: vec![(EXPECTED, 0, 1), (EXPECTED, 1, 1)],
                };
                match case {
                    "partial_invalidation" => evidence.invalidated = 1,
                    "no_receipt" => evidence.sync_receipt = None,
                    "partial_receipt" => evidence.sync_receipt = Some((EXPECTED, 0, 1)),
                    "partial_read" => evidence.rechecked.truncate(1),
                    "mixed_epoch" => evidence.rechecked[1].0 = STALE,
                    _ => {}
                }
                if let Some(ref prior) = previous {
                    assert_eq!(prior, &evidence);
                }
                let allowed = evidence.permits();
                previous = Some(evidence);
                if allowed {
                    let mut crash = log.clone();
                    crash.extend([power_loss(), origin(image, "11")]);
                    assert_eq!(
                        run_trace(&trace("4141", &crash)).evidence().outcome,
                        Outcome::Passed
                    );
                    let r = commit_window::uninterrupted(log);
                    assert_eq!(r.result, Ok(2));
                    log = r.log;
                    assert_refill158(log.clone(), image);
                }
                assert_eq!(allowed, case == "whole");
                assert!(log.starts_with(&old));
                assert_eq!(log.iter().filter(|e| **e == error).count(), 1);
                assert_eq!(
                    log.iter()
                        .filter(|e| **e == io(7, 7, "origin_write"))
                        .count(),
                    1
                );
                assert_eq!(
                    log.iter().filter(|e| **e == resume()).count(),
                    usize::from(allowed)
                );
                println!("JON160,{equal},{case},{pos},io_error,unknown,1,{allowed}");
            }
        }
    }
}

#[path = "join161.rs"]
mod join161;
