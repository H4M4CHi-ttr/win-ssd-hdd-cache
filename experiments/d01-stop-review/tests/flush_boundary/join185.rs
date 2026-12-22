//! Continue IFQQ from 184: parent complete, old dispatch still queued.
//! E elapsed interval; D original delivery; T local terminal only;
//! R previously queued duplicate; B independent all-deliveries barrier;
//! X definitive cancellation including all copies. No new send after F.
//! Effect oracle is separate from the optional deduplication record.
use super::*;

#[test]
fn retention_after_parent_completion() {
    let prior = include_str!("../../fixtures/join184.csv");
    for result in [Outcome167::Data(66), Outcome167::Failed] {
        let msg = Completion {
            parent: 91,
            generation: 8,
            result,
        };
        let prefix = format!("{result:?},IFQQ,dedup,1,true,true,");
        assert_eq!(prior.lines().filter(|l| l.starts_with(&prefix)).count(), 1);
        for events in ["EEE", "EED", "EDTB", "DTERRB", "DTRB", "DTE", "DEB", "EX"] {
            for mode in ["timer", "local_terminal", "closed"] {
                let mut record = Some(Sink::default());
                assert_eq!(record.as_mut().unwrap().apply_once(msg), msg);
                let mut effects = 1;
                let mut local_terminal = false;
                let mut closed = false;
                let mut delivered = false;
                let mut retired_at = 0;
                let mut trace = String::new();
                for (step, event) in events.chars().enumerate() {
                    match event {
                        'D' | 'R' => {
                            assert!(!closed);
                            if event == 'D' {
                                assert!(!delivered);
                                delivered = true;
                            } else {
                                assert!(delivered && local_terminal);
                            }
                            if let Some(cell) = record.as_mut() {
                                let before = cell.0.len();
                                assert_eq!(cell.apply_once(msg), msg);
                                effects += cell.0.len() - before;
                            } else {
                                // A late copy re-creates a record after the first one expired.
                                let mut cell = Sink::default();
                                cell.apply_once(msg);
                                effects += cell.0.len();
                                record = Some(cell);
                            }
                        }
                        'T' => {
                            assert!(delivered);
                            local_terminal = true;
                        }
                        'B' => {
                            assert!(delivered);
                            closed = true;
                        }
                        'X' => {
                            assert!(!delivered);
                            closed = true;
                            local_terminal = true;
                        }
                        'E' => {}
                        _ => unreachable!(),
                    }
                    // One retirement of the initial record. No expiration of a replacement.
                    let retire = match mode {
                        "timer" => event == 'E',
                        "local_terminal" => local_terminal,
                        _ => closed,
                    };
                    if retire && retired_at == 0 {
                        retired_at = step + 1;
                        record = None;
                    }
                    if mode == "closed" {
                        assert_eq!(effects, 1);
                        assert_eq!(record.is_some(), !closed);
                    }
                    trace.push_str(&format!(
                        "{event}{}{} ",
                        effects,
                        u8::from(record.is_some())
                    ));
                }
                let duplicate = match mode {
                    "timer" => matches!(events, "EED" | "EDTB" | "DTERRB"),
                    "local_terminal" => matches!(events, "DTERRB" | "DTRB"),
                    _ => false,
                };
                assert_eq!(effects, 1 + usize::from(duplicate));
                assert_eq!(
                    closed,
                    matches!(events, "EDTB" | "DTERRB" | "DTRB" | "DEB" | "EX")
                );
                println!(
                    "JON185,{result:?},{events},{mode},{effects},{retired_at},{},{},{}",
                    record.is_some(),
                    !local_terminal,
                    trace.trim()
                );
            }
        }
    }
}

#[path = "join186.rs"]
mod join186;
