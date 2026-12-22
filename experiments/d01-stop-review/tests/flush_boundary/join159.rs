//! Equal-value WRITE from 151, partial error from 158. Only the independent
//! transfer observation can discriminate the two histories. It is a fixture.
use super::*;

#[test]
fn identical_bytes_after_partial_error() {
    let mut previous = None;
    for pos in 0..2usize {
        let mut history = old_read(true, true);
        history.extend([write(7, 0, "4141", false), io(7, 7, "origin_write")]);
        assert_eq!(classify(None), Evidence::Unknown);
        let hidden = history.len();
        history.extend([
            transfer(7, pos as u64, 1),
            complete(7, "io_error", 0),
            mutation_commit(7, 7),
            r#"{"event":"assert_result","request":"7","status":"io_error","reported":"0"}"#
                .to_owned(),
            origin("4141", "11"),
        ]);
        assert!(drained(&history));
        let visible: Vec<_> = history
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != hidden)
            .map(|(_, e)| e.clone())
            .collect();
        if let Some((old, old_transfer)) = previous.take() {
            assert_eq!(visible, old);
            assert_ne!(history[hidden], old_transfer);
        }
        previous = Some((visible, history[hidden].clone()));
        let actual = Report {
            key: (7, 23),
            span: Some(pos),
            sealed: true,
        };
        let sample = Some((EXPECTED, 3, *b"AA"));
        for (case, claim, independent) in [
            (
                "missing",
                Report {
                    span: None,
                    ..actual
                },
                None,
            ),
            (
                "guessed_first",
                Report {
                    span: Some(0),
                    ..actual
                },
                None,
            ),
            (
                "opposite",
                Report {
                    span: Some(1 - pos),
                    ..actual
                },
                Some(actual),
            ),
            ("matched", actual, Some(actual)),
        ] {
            let mut log = history.clone();
            let value_check = verify(claim, sample, *b"AA");
            let corroborated =
                independent.is_some_and(|r| r.sealed && r.key == claim.key && r.span == claim.span);
            let mut resumed = false;
            if value_check && corroborated {
                log.extend([
                    control("flush_submit", 9),
                    io(9, 9, "origin_flush"),
                    persist(7, claim.span.unwrap() as u64, 1),
                    complete(9, "ok", 0),
                    mutation_commit(9, 9),
                ]);
                assert!(drained(&log));
                let mut crash = log.clone();
                crash.extend([power_loss(), origin("4141", "11")]);
                assert_eq!(
                    run_trace(&trace("4141", &crash)).evidence().outcome,
                    Outcome::Passed
                );
                let r = uninterrupted(log);
                resumed = r.result.is_ok();
                log = r.log;
            }
            assert_eq!(value_check, case != "missing");
            assert_eq!(resumed, case == "matched");
            assert_eq!(
                log.iter()
                    .filter(|v| **v == io(7, 7, "origin_write"))
                    .count(),
                1
            );
            assert_eq!(
                log.iter().filter(|v| **v == resume()).count(),
                usize::from(resumed)
            );
            if resumed {
                assert_refill158(log, "4141");
            }
            println!("JON159,{pos},{case},{value_check},{corroborated},{resumed}");
        }
    }
}
