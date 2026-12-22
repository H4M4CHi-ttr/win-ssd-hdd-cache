//! One parent incarnation per Sink. I dispatches before F fences new dispatch;
//! F cannot recall a queued invocation. D delayed effect, T known terminal,
//! X definitive no-effect terminal, Q successor poll. Old resources are pinned
//! until T/X even when the parent's effect has been confirmed independently.
use super::*;
#[test]
fn delayed_effect_after_fence() {
    for result in [Outcome167::Data(66), Outcome167::Failed] {
        let msg = Completion {
            parent: 91,
            generation: 8,
            result,
        };
        for events in [
            "FQQ", "IFQDTQ", "IFDQTQ", "IFQXQ", "IFQQ", "IFQDQ", "IFDQQ", "IFDTQQ",
        ] {
            for mode in ["fence_only", "wait", "dedup"] {
                let mut sink = Sink::default();
                let mut fenced = false;
                let mut queued = false;
                let mut in_flight = false;
                let mut confirmed = None;
                let mut pending_polls = 0;
                let mut trace = String::new();
                for event in events.chars() {
                    match event {
                        'I' => {
                            assert!(!fenced);
                            queued = true;
                            in_flight = true;
                        }
                        'F' => {
                            fenced = true;
                        }
                        'D' => {
                            assert!(fenced && queued && in_flight);
                            queued = false;
                            if mode == "dedup" {
                                assert_eq!(sink.apply_once(msg), msg);
                            } else {
                                sink.0.push(msg);
                            }
                        }
                        'T' => {
                            assert!(in_flight && !queued);
                            in_flight = false;
                        }
                        'X' => {
                            assert!(in_flight && queued);
                            queued = false;
                            in_flight = false;
                        }
                        'Q' => {
                            assert!(fenced);
                            if confirmed.is_none() {
                                confirmed = match mode {
                                    "dedup" => resume("atomic", msg, &mut sink),
                                    "wait" if in_flight => {
                                        pending_polls += 1;
                                        None
                                    }
                                    // Fault control: a momentarily empty sink is mistaken
                                    // for proof that no previously dispatched work can land.
                                    _ => resume("authoritative", msg, &mut sink),
                                };
                            }
                            if mode == "wait" && in_flight {
                                assert!(confirmed.is_none());
                            }
                        }
                        _ => unreachable!(),
                    }
                    if mode != "fence_only" {
                        assert!(sink.0.len() <= 1);
                    }
                    trace.push_str(&format!(
                        "{event}{}{}{} ",
                        sink.0.len(),
                        u8::from(confirmed.is_some()),
                        u8::from(in_flight)
                    ));
                }
                let outstanding = matches!(events, "IFQQ" | "IFQDQ" | "IFDQQ");
                assert_eq!(in_flight, outstanding);
                assert_eq!(confirmed.is_none(), mode == "wait" && outstanding);
                let doubled = mode == "fence_only" && matches!(events, "IFQDTQ" | "IFQDQ");
                let missed = mode == "wait" && events == "IFQQ";
                assert_eq!(
                    sink.0,
                    vec![
                        msg;
                        if doubled {
                            2
                        } else if missed {
                            0
                        } else {
                            1
                        }
                    ]
                );
                if mode == "wait" {
                    assert_eq!(
                        pending_polls > 0,
                        events.starts_with("IFQ") || events.starts_with("IFDQ")
                    );
                }
                println!(
                    "JON184,{result:?},{events},{mode},{},{},{in_flight},{pending_polls},{}",
                    sink.0.len(),
                    confirmed.is_some(),
                    trace.trim()
                );
            }
        }
    }
}
