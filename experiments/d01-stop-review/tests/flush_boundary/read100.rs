//! Only admission to the cache path is revoked. Origin fallback remains
//! observable as a distinct child and commit even for identical bytes.
use super::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cut {
    Never,
    AfterCommit,
    BeforeRead,
    InFlight,
    Completed,
    BeforePublish,
    Published,
}
fn fallback(log: &mut Vec<String>, req: u64, child: u64) {
    log.extend([
        io(child, req, "origin_read"),
        transfer(child, 0, 2),
        complete(child, "ok", 2),
        commit(req, child),
        assert_read(req, "4243", "11"),
    ]);
}
fn probe(log: &[String], enabled: bool) {
    let base = run_trace(&crate::trace("4141", log));
    let mut probe = log.to_vec();
    let start = probe.len();
    probe.extend([read(21, 0, 2), cache_io(21, 21, None)]);
    if enabled {
        probe.extend([
            transfer(21, 0, 2),
            complete(21, "ok", 2),
            commit(21, 21),
            assert_read(21, "4243", "11"),
        ]);
    } else {
        fallback(&mut probe, 21, 22);
    }
    let r = run_trace(&crate::trace("4141", &probe));
    assert_eq!(
        r.decision(start + 1),
        Some(if enabled { D::Accepted } else { D::Rejected })
    );
    assert_eq!(r.decision(start + 2), Some(D::Accepted));
    assert!(r.evidence().violation.is_none());
    assert_eq!(r.evidence().pending_ios, base.evidence().pending_ios);
    assert_eq!(
        r.evidence().pending_requests,
        base.evidence().pending_requests
    );
    assert_eq!(r.evidence().terminal, base.evidence().terminal);
    assert_eq!(r.evidence().outcome, base.evidence().outcome);
    assert_eq!(r.decision(probe.len() - 2), Some(D::Accepted));
}

#[test]
fn revoked_epoch_rejects_new_read_and_old_publication() {
    use self::Cut::*;
    let (ok, _, _, _) = play(At::Never, false, Policy::Current);
    let (blocked, _, _, _) = play(At::AfterSnapshot, false, Policy::Current);
    assert_eq!(ok.result, Ok(2));
    assert_eq!(blocked.result, Err(Stop::Blocked));
    probe(&blocked.log, false);
    println!("RDS100,BeforeCommit,false,false,false,false,false");
    let mut warm_log = ok.log;
    let cold = warm_log.len();
    warm_log.extend([read(11, 0, 2), cache_io(11, 11, None)]);
    fallback(&mut warm_log, 11, 12);
    warm_log.extend([
        fill(13, 0),
        io(13, 13, "origin_read"),
        transfer(13, 0, 2),
        complete(13, "ok", 2),
        cache_io(14, 13, Some(13)),
        transfer(14, 0, 2),
        complete(14, "ok", 2),
        publish(14),
        cache_visible(true),
    ]);
    let r = run_trace(&crate::trace("4141", &warm_log));
    assert_eq!(r.decision(cold + 1), Some(D::Rejected));
    assert_eq!(r.evidence().outcome, Outcome::Passed);
    for cut in [
        Never,
        AfterCommit,
        BeforeRead,
        InFlight,
        Completed,
        BeforePublish,
        Published,
    ] {
        for renew in [false, true] {
            if cut == Never && renew {
                continue;
            }
            let mut log = if cut == AfterCommit {
                warm_log[..cold].to_vec()
            } else {
                warm_log.clone()
            };
            let mut live = Some(1u64);
            let mut revoked = 0;
            let mut expire = |at: Cut, log: &mut Vec<String>, live: &mut Option<u64>| {
                if cut != at {
                    return;
                }
                revoked += 1;
                *live = None;
                log.extend([invalidate(), cache_visible(false)]);
                if renew {
                    *live = Some(2);
                } // No new cold admission.
                probe(log, false);
            };
            expire(AfterCommit, &mut log, &mut live);
            let checked = live == Some(1);
            expire(BeforeRead, &mut log, &mut live);
            let start = log.len();
            let admitted = checked && live == Some(1);
            log.extend([read(15, 0, 2), cache_io(15, 15, None)]);
            let mut published = false;
            if admitted {
                log.push(transfer(15, 0, 2));
                expire(InFlight, &mut log, &mut live);
                log.push(complete(15, "ok", 2));
                expire(Completed, &mut log, &mut live);
                let prior = live == Some(1);
                expire(BeforePublish, &mut log, &mut live);
                let index = log.len();
                log.push(commit(15, 15));
                let actual = run_trace(&crate::trace("4141", &log));
                published = actual.decision(index) == Some(D::Accepted);
                assert_eq!(published, prior && live == Some(1));
                if published {
                    log.push(assert_read(15, "4243", "11"));
                } else {
                    assert_eq!(actual.decision(index), Some(D::Rejected));
                    fallback(&mut log, 15, 16);
                }
                expire(Published, &mut log, &mut live);
            } else {
                fallback(&mut log, 15, 16);
            }
            let end = run_trace(&crate::trace("4141", &log));
            assert_eq!(
                end.decision(start + 1),
                Some(if admitted { D::Accepted } else { D::Rejected })
            );
            assert_eq!(admitted, !matches!(cut, AfterCommit | BeforeRead));
            assert_eq!(published, matches!(cut, Never | Published));
            assert_eq!(revoked, usize::from(cut != Never));
            assert!(drained(&log));
            assert_eq!(
                end.evidence().outcome,
                Outcome::Passed,
                "{:?}",
                end.evidence()
            );
            probe(&log, cut == Never);
            println!(
                "RDS100,{cut:?},{renew},true,{admitted},{published},{}",
                cut == Never
            );
        }
    }
    // A stale allow flag without the epoch invalidation is insufficient.
    let mut stale = warm_log;
    stale.extend([
        read(15, 0, 2),
        cache_io(15, 15, None),
        transfer(15, 0, 2),
        complete(15, "ok", 2),
    ]);
    let i = stale.len();
    stale.push(commit(15, 15));
    assert_eq!(
        run_trace(&crate::trace("4141", &stale)).decision(i),
        Some(D::Accepted)
    );
    probe(&stale, true);
}

#[path = "notify101.rs"]
mod notify101;
