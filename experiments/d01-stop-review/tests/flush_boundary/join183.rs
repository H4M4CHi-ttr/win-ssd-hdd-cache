//! Q observation, O old worker attempts the effect, F revoke at the sink,
//! A successor decision. Rejection of old effects is atomic with execution.
//! No already-dispatched effect survives F. One successor, no epoch reuse.
use super::*;

#[test]
fn revocation_and_absence_are_distinct() {
    for result in [Outcome167::Data(66), Outcome167::Failed] {
        let msg = Completion {
            parent: 91,
            generation: 8,
            result,
        };
        for order in [
            "OQFA", "OFQA", "QOFA", "QFOA", "FOQA", "FQOA", "QFAO", "FQAO",
        ] {
            for mode in ["reuse", "strict", "refresh", "unknown"] {
                let mut sink = Sink::default();
                let mut epoch = 0;
                let mut sample = None;
                let mut confirmed = None;
                let mut new_applied = false;
                let mut old_applied = false;
                for event in order.chars() {
                    match event {
                        'O' => {
                            if epoch == 0 {
                                sink.0.push(msg);
                                old_applied = true;
                            }
                        }
                        'F' => epoch = 1,
                        'Q' => {
                            // Before F this is only an instantaneous observation.
                            sample = Some((
                                epoch,
                                if mode == "unknown" {
                                    Evidence::Unknown
                                } else if epoch == 0 {
                                    match sink.0.first() {
                                        Some(&m) => Evidence::Applied(m),
                                        None => Evidence::Unknown,
                                    }
                                } else {
                                    sink.inspect("authoritative", msg)
                                },
                                sink.0.is_empty(),
                            ));
                        }
                        'A' => {
                            assert_eq!(epoch, 1);
                            let (at, observed, was_empty) = sample.take().unwrap();
                            let proof = if at == epoch {
                                observed
                            } else if mode == "refresh" {
                                sink.inspect("authoritative", msg)
                            } else if mode == "reuse" && was_empty {
                                // Fault: relabel an old empty observation as fenced.
                                Evidence::FencedAbsent(msg)
                            } else {
                                Evidence::Unknown
                            };
                            confirmed = match proof {
                                Evidence::Applied(m) if m == msg => Some(m),
                                Evidence::FencedAbsent(m) if m == msg => {
                                    sink.0.push(msg);
                                    new_applied = true;
                                    Some(msg)
                                }
                                _ => None,
                            };
                        }
                        _ => unreachable!(),
                    }
                }
                let held = reconcile(Delivery180::Unknown, confirmed, msg) != Delivery180::Done;
                let pre = order.find('Q') < order.find('F');
                assert_eq!(old_applied, order.find('O') < order.find('F'));
                assert_eq!(
                    held,
                    mode == "unknown"
                        || (pre && (mode == "strict" || (mode == "reuse" && order == "OQFA")))
                );
                assert_eq!(sink.0.len() == 2, mode == "reuse" && order == "QOFA");
                if held {
                    assert!(!new_applied);
                }
                if mode == "refresh" {
                    assert_eq!(sink.0, vec![msg]);
                }
                assert_eq!(
                    sink.0.len(),
                    usize::from(new_applied) + usize::from(old_applied)
                );
                println!(
                    "JON183,{result:?},{order},{mode},{old_applied},{new_applied},{},{held}",
                    sink.0.len()
                );
            }
        }
    }
}
