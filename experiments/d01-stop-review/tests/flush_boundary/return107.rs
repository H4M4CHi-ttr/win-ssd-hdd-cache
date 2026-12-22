//! A result in the replay does not acknowledge delivery to the caller.
//! D is simulated delivery, A is its receipt, R is accepted retirement.
//! Both records outlive the corresponding parent in this experiment.
use super::*;
use cache_model::replay::{CallerResult, ReplayResult};

#[derive(Clone, PartialEq, Eq)]
struct Receipt107 {
    owner: Ticket,
    result: CallerResult,
}
struct Fence {
    expected: Receipt107,
    returned: bool,
    retired: bool,
    stop: Option<Barrier>,
}
impl Fence {
    fn receive(&mut self, record: &Receipt107) -> bool {
        if self.returned || record != &self.expected {
            return false;
        }
        self.returned = true;
        true
    }
    fn retire(&mut self, owner: Ticket, log: &[String], r: &ReplayResult, index: usize) -> bool {
        if self.retired
            || owner != self.expected.owner
            || log.get(index) != Some(&control("retire_request", owner.request))
            || r.decision(index) != Some(D::Accepted)
            || r.caller_result(owner.request) != Some(&self.expected.result)
        {
            return false;
        }
        self.retired = true;
        true
    }
    fn poll(&mut self, r: &ReplayResult) -> bool {
        let ready = r.evidence().violation.is_none()
            && self.returned
            && self.retired
            && r.evidence().terminal == Terminal::Drained
            && r.caller_result(self.expected.owner.request) == Some(&self.expected.result);
        self.stop.as_mut().is_some_and(|b| b.release(LIVE, ready))
    }
}

#[test]
fn hold_after_publication_until_return_and_retirement() {
    let (start, _, _, _) = play(At::Never, false, Policy::Current);
    let owner = Ticket {
        request: 21,
        ..LIVE
    };
    for ok in [true, false] {
        let mut published = start.log.clone();
        published.extend([read(21, 0, 2), io(22, 21, "origin_read")]);
        if ok {
            published.push(transfer(22, 0, 2));
        }
        published.push(if ok {
            complete(22, "ok", 2)
        } else {
            complete(22, "io_error", 0)
        });
        let cut = published.len();
        published.push(commit(21, 22));
        let replay = |log: &[String]| run_cancel105(&crate::trace("4141", log), 21, cut);
        let initial = replay(&published);
        assert_eq!(initial.decision(cut), Some(D::Accepted));
        assert_eq!(initial.evidence().terminal, Terminal::Drained);
        let frozen = initial.caller_result(21).unwrap().clone();
        assert_eq!(
            frozen.status(),
            if ok { IoStatus::Ok } else { IoStatus::IoError }
        );
        for order in ["SDAR", "SDRA", "DSAR", "DSRA", "DASR"] {
            for mode in [
                "valid",
                "missing_ack",
                "wrong_id",
                "stale_generation",
                "wrong_result",
                "missing_retire",
            ] {
                let mut log = published.clone();
                let mut fence = Fence {
                    expected: Receipt107 {
                        owner,
                        result: frozen.clone(),
                    },
                    returned: false,
                    retired: false,
                    stop: None,
                };
                let mut delivery = None;
                let mut count_only = false;
                let mut released = 0;
                for (pos, e) in order.chars().enumerate() {
                    match e {
                        'S' => {
                            fence.stop = Some(ready_barrier());
                            let at_stop = replay(&log);
                            assert_eq!(at_stop.evidence().pending_requests, 0);
                            assert_eq!(at_stop.evidence().pending_ios, 0);
                            count_only = ready_barrier()
                                .release(LIVE, at_stop.evidence().terminal == Terminal::Drained);
                            assert!(count_only && !fence.retired);
                            assert!(!fence.retire(owner, &log, &at_stop, cut));
                            log.push(control("cancel_request", 21));
                            assert_eq!(replay(&log).decision(log.len() - 1), Some(D::Rejected));
                        }
                        'D' => {
                            assert!(delivery.is_none());
                            delivery = Some(Receipt107 {
                                owner,
                                result: replay(&log).caller_result(21).unwrap().clone(),
                            });
                        }
                        'A' => {
                            let mut a = delivery.clone().unwrap();
                            match mode {
                                "missing_ack" => {}
                                "wrong_id" => a.owner.request = 22,
                                "stale_generation" => a.owner.generation -= 1,
                                "wrong_result" => {
                                    a.result = initial.caller_result(7).unwrap().clone()
                                }
                                _ => {}
                            }
                            if mode != "missing_ack" {
                                assert_eq!(
                                    fence.receive(&a),
                                    matches!(mode, "valid" | "missing_retire")
                                );
                                assert!(!fence.receive(&a));
                            }
                        }
                        'R' => {
                            assert!(delivery.is_some());
                            if mode != "missing_retire" {
                                log.push(control("retire_request", 21));
                                let r = replay(&log);
                                assert_eq!(r.decision(log.len() - 1), Some(D::Accepted));
                                assert!(!fence.retire(
                                    Ticket {
                                        generation: 22,
                                        ..owner
                                    },
                                    &log,
                                    &r,
                                    log.len() - 1
                                ));
                                assert!(fence.retire(owner, &log, &r, log.len() - 1));
                                assert!(!fence.retire(owner, &log, &r, log.len() - 1));
                            }
                        }
                        _ => unreachable!(),
                    }
                    let r = replay(&log);
                    assert_eq!(r.caller_result(21), Some(&frozen));
                    let release = fence.poll(&r);
                    assert_eq!(release, mode == "valid" && pos == 3);
                    if release {
                        append_change105(&mut log);
                        released += 1;
                    }
                }
                let end = replay(&log);
                assert!(count_only && !fence.poll(&end));
                assert_eq!(end.evidence().outcome, Outcome::Passed);
                assert_eq!(end.caller_result(21), Some(&frozen));
                assert_eq!(
                    log.iter()
                        .filter(|s| **s == write(40, 0, "4445", false))
                        .count(),
                    released
                );
                if mode == "valid" {
                    assert_eq!(end.caller_result(51).unwrap().data(), [0x44, 0x45]);
                } else {
                    assert!(end.caller_result(51).is_none());
                }
                println!(
                    "RET107,{ok},{order},{mode},{count_only},{},{},{released}",
                    fence.returned, fence.retired
                );
            }
        }
    }
}

#[path = "pair108.rs"]
mod pair108;
