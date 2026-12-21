//! Synthetic cancellation owner alongside the unmodified replay engine.
use super::*;
use cache_model::completion::{CompletionQueue, QueueError, RequestToken};
use std::sync::Arc;

#[derive(Default)]
struct Owner {
    cancelled: bool,
    issued: bool,
    pending: Option<RequestToken>,
    returned: bool,
}
impl Owner {
    fn issue(&mut self, q: &mut CompletionQueue) -> bool {
        if self.cancelled || self.issued || self.returned {
            return false;
        }
        self.pending = Some(q.reserve(Arc::from([0x42, 0x43])).unwrap());
        self.issued = true;
        true
    }
    fn cancel(&mut self, q: &mut CompletionQueue) {
        self.cancelled = true;
        if let Some(t) = self.pending {
            q.request_cancel(t).unwrap();
        }
    }
    fn finish_cancel(&mut self) -> bool {
        if !self.cancelled || self.pending.is_some() || self.returned {
            return false;
        }
        self.returned = true;
        true
    }
    fn terminal(&mut self, q: &mut CompletionQueue, t: RequestToken) -> bool {
        if self.pending != Some(t) {
            return false;
        }
        let done = q.deliver(t).unwrap();
        assert!(done.cancel_requested);
        self.pending = None;
        true
    }
}

#[path = "finish105.rs"]
mod finish105;
#[test]
fn cancel_on_both_sides_of_origin_issue() {
    let (trial, _, _, _) = play(At::Never, false, Policy::Current);
    let mut start = trial.log;
    start.extend([
        fill(13, 0),
        io(13, 13, "origin_read"),
        transfer(13, 0, 2),
        complete(13, "ok", 2),
        cache_io(14, 13, Some(13)),
        transfer(14, 0, 2),
        complete(14, "ok", 2),
        publish(14),
        cache_visible(true),
        read(15, 0, 2),
        cache_io(15, 15, None),
        transfer(15, 0, 2),
        read(21, 0, 2),
        cache_io(21, 21, None),
        transfer(21, 0, 2),
    ]);
    for id in [15, 21] {
        let sibling = 36 - id;
        for sibling_first in [false, true] {
            for kind in ["unissued", "cancelled", "late_ok", "io_error"] {
                let mut log = start.clone();
                let mut q = CompletionQueue::new();
                let mut owner = Owner::default();
                let mut barrier = ready_barrier();
                let mut sibling_done = false;
                let finish_sibling = |log: &mut Vec<String>| {
                    log.push(complete(sibling, "ok", 2));
                    fallback(log, sibling, sibling + 1);
                };
                if sibling_first {
                    finish_sibling(&mut log);
                    sibling_done = true;
                }
                log.push(complete(id, "ok", 2));
                let child = id + 1;
                let issued = kind != "unissued";
                if issued {
                    assert!(owner.issue(&mut q));
                    log.push(io(child, id, "origin_read"));
                }
                owner.cancel(&mut q);
                log.push(control("cancel_request", id));
                assert!(!owner.issue(&mut q)); // stale worker
                let parent_cancel = log.len() - 1;
                log.push(control("retire_request", id));
                let r = run_trace(&crate::trace("4141", &log));
                assert_eq!(r.decision(parent_cancel), Some(D::Accepted));
                assert_eq!(r.decision(parent_cancel + 1), Some(D::Pending));
                assert_eq!(
                    r.evidence().pending_ios as usize,
                    usize::from(issued) + usize::from(!sibling_done)
                );
                assert!(!barrier.release(LIVE, owner.returned && sibling_done));
                if let Some(token) = owner.pending {
                    assert!(!owner.finish_cancel());
                    log.push(format!(r#"{{"event":"cancel_io","io":"{child}"}}"#));
                    let waiting = run_trace(&crate::trace("4141", &log));
                    assert_eq!(waiting.evidence().pending_ios, r.evidence().pending_ios);
                    assert!(!drained(&log));
                    let wrong = q.reserve(Arc::from([])).unwrap();
                    assert!(!owner.terminal(&mut q, wrong));
                    assert!(q.deliver(wrong).is_ok());
                    assert!(!owner.finish_cancel());
                    if kind == "late_ok" {
                        log.push(transfer(child, 0, 2));
                    }
                    log.push(complete(
                        child,
                        if kind == "late_ok" { "ok" } else { kind },
                        if kind == "late_ok" { 2 } else { 0 },
                    ));
                    let done = run_trace(&crate::trace("4141", &log));
                    assert_eq!(
                        done.decision(log.len() - 1),
                        Some(D::Accepted),
                        "{kind} {:?}",
                        done.evidence()
                    );
                    assert_eq!(
                        done.evidence().pending_ios as usize,
                        usize::from(!sibling_done)
                    );
                    assert!(owner.terminal(&mut q, token));
                    assert!(!owner.terminal(&mut q, token));
                    assert!(matches!(q.deliver(token), Err(QueueError::UnknownToken)));
                    assert!(!barrier.release(LIVE, owner.returned && sibling_done));
                    if kind == "cancelled" {
                        log.extend([commit(id, child), control("retire_request", id)]);
                        let end = run_trace(&crate::trace("4141", &log));
                        assert_eq!(end.decision(log.len() - 1), Some(D::Accepted));
                    }
                } else {
                    // Fault control: replay cancellation alone does not revoke submission.
                    let mut blind = log.clone();
                    blind.push(io(child, id, "origin_read"));
                    assert_eq!(
                        run_trace(&crate::trace("4141", &blind)).decision(blind.len() - 1),
                        Some(D::Accepted)
                    );
                }
                if kind != "cancelled" {
                    finish105::check(&log, id, kind, sibling_first, parent_cancel);
                }
                assert!(owner.finish_cancel());
                assert!(!owner.finish_cancel());
                assert!(!owner.issue(&mut q));
                if !sibling_done {
                    assert!(!barrier.release(LIVE, owner.returned && sibling_done));
                    finish_sibling(&mut log);
                    sibling_done = true;
                }
                let trace_end = run_trace(&crate::trace("4141", &log));
                assert!(
                    trace_end.evidence().violation.is_none(),
                    "{kind} {:?}",
                    trace_end.evidence()
                );
                assert_eq!(trace_end.evidence().pending_ios, 0);
                assert_eq!(
                    log.iter()
                        .filter(|s| **s == io(child, id, "origin_read"))
                        .count(),
                    usize::from(issued)
                );
                assert_eq!(log.contains(&commit(id, child)), kind == "cancelled");
                let replay_ready = drained(&log);
                assert_eq!(replay_ready, kind == "cancelled");
                let release = barrier.release(LIVE, owner.returned && sibling_done && replay_ready);
                assert_eq!(release, replay_ready);
                if release {
                    mutate(&mut log);
                }
                assert!(!barrier.release(LIVE, replay_ready));
                println!(
                    "CAN104,{id},{sibling_first},{kind},{issued},{},{replay_ready},{release}",
                    owner.returned
                );
            }
        }
    }
}
