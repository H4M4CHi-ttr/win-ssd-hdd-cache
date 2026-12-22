//! Separate experiment. Never use the returned bytes of the cancelled child.
use super::*;
use cache_model::replay::run_cancel105;
use cache_types::trace::IoStatus;

pub(super) fn check(base: &[String], id: u64, kind: &str, sibling_first: bool, cancel: usize) {
    let issued = kind != "unissued";
    let other = 36 - id;
    let mut log = base.to_vec();
    let simulate = |events: &[String]| run_cancel105(&crate::trace("4141", events), id, cancel);
    let mut gate = ready_barrier();
    // Reuse the original first retirement attempt. For issued children it
    // must wait. A late success still gives no right to publish the bytes.
    let mut cut = log[..=cancel].to_vec();
    cut.push(if issued {
        commit(id, id + 1)
    } else {
        io(id + 1, id, "origin_read")
    });
    let stale = simulate(&cut);
    assert_eq!(stale.decision(cancel + 1), Some(D::Rejected));
    assert!(stale.caller_result(id).is_none());
    if issued {
        let pending = simulate(&log[..=cancel + 1]);
        assert_eq!(pending.decision(cancel + 1), Some(D::Pending));
        assert!(pending.caller_result(id).is_none());
        assert!(!gate.release(LIVE, pending.evidence().terminal == Terminal::Drained));
        let mut leak = log.clone();
        leak.push(commit(id, id + 1));
        let rejected = simulate(&leak);
        assert_eq!(rejected.decision(leak.len() - 1), Some(D::Rejected));
        assert!(rejected.caller_result(id).is_none());
        log.push(control("retire_request", id));
    }
    let at = log.len() - 1;
    let finalized = simulate(&log);
    assert_eq!(
        finalized.decision(at),
        Some(D::Accepted),
        "{:?}",
        finalized.evidence()
    );
    let result = finalized.caller_result(id).unwrap();
    assert_eq!(
        (result.status(), result.reported()),
        (IoStatus::Cancelled, 0)
    );
    assert!(result.cells().is_empty());
    assert_eq!(
        finalized.evidence().pending_requests,
        u64::from(!sibling_first)
    );
    log.extend([control("retire_request", id), commit(id, id)]);
    let duplicate = simulate(&log);
    assert_eq!(duplicate.decision(at + 1), Some(D::Rejected));
    assert_eq!(duplicate.decision(at + 2), Some(D::Rejected));
    assert_eq!(duplicate.caller_result(id), Some(result));
    assert_eq!(duplicate.resource_usage(), finalized.resource_usage());
    if !sibling_first {
        assert!(!gate.release(LIVE, duplicate.evidence().terminal == Terminal::Drained));
        log.push(complete(other, "ok", 2));
        fallback(&mut log, other, other + 1);
    }
    let end = simulate(&log);
    assert_eq!(
        end.evidence().outcome,
        Outcome::Passed,
        "{:?}",
        end.evidence()
    );
    assert_eq!(end.evidence().pending_requests, 0);
    assert_eq!(end.evidence().pending_ios, 0);
    assert_eq!(end.caller_result(other).unwrap().data(), [0x42, 0x43]);
    assert_eq!(
        end.resource_usage().owned_cells,
        end.resource_usage().oracle_owned_cells
    );
    assert!(gate.release(LIVE, end.evidence().terminal == Terminal::Drained));
    assert!(!gate.release(LIVE, true));
    let start = log.len();
    append_change105(&mut log);
    let changed = simulate(&log);
    assert_eq!(
        changed.evidence().outcome,
        Outcome::Passed,
        "{:?}",
        changed.evidence()
    );
    assert_eq!(changed.decision(start + 6), Some(D::Accepted));
    assert_eq!(changed.caller_result(51).unwrap().data(), [0x44, 0x45]);
    assert_eq!(changed.caller_result(id), Some(result));
    println!("END105,{id},{sibling_first},{kind},{issued},cancelled,0,0,0,1");
}

#[path = "race106.rs"]
mod race106;
