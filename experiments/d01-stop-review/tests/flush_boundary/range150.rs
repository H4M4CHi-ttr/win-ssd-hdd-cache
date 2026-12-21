//! No old freshness witness. Each segment must come from the newly
//! checked origin and jointly cover [0,2) without extending past it.
use super::*;
pub(super) fn covers(rows: &[(Origin, usize, usize)]) -> bool {
    let mut seen = [false; 2];
    for &(source, start, len) in rows {
        let Some(end) = start.checked_add(len) else {
            return false;
        };
        if source != EXPECTED || len == 0 || end > seen.len() {
            return false;
        }
        seen[start..end].fill(true);
    }
    seen == [true, true]
}
#[test]
fn cold_only_without_snapshot_witness() {
    let e = EXPECTED;
    let historical = interleaved();
    let current = Some(e);
    for (name, rows, complete_scope) in [
        ("full", vec![(e, 0, 2)], true),
        ("split", vec![(e, 1, 1), (e, 0, 1)], true),
        ("absent", vec![], false),
        ("prefix", vec![(e, 0, 1)], false),
        ("overlap", vec![(e, 0, 1), (e, 0, 1)], false),
        ("mixed", vec![(e, 0, 1), (STALE, 1, 1)], false),
        ("other", vec![(OTHER, 0, 2)], false),
        ("outside", vec![(e, 0, 3)], false),
        ("overflow", vec![(e, usize::MAX, 2)], false),
    ] {
        assert_eq!(covers(&rows), complete_scope);
        for (case, terminal, returned, before, sync, after) in [
            ("fresh", true, true, current, Sync::Verified, current),
            ("unknown", true, true, None, Sync::Verified, current),
            (
                "stale",
                true,
                true,
                Some(STALE),
                Sync::Verified,
                Some(STALE),
            ),
            ("changed", true, true, current, Sync::Verified, Some(STALE)),
            (
                "partial_sync",
                true,
                true,
                current,
                Sync::FalseSuccess,
                current,
            ),
            ("pending_io", false, false, current, Sync::Verified, current),
            (
                "pending_return",
                true,
                false,
                current,
                Sync::Verified,
                current,
            ),
        ] {
            // Control: the previous recovery gate has no scope input.
            let blind = recover(terminal, returned, false, before, sync, after);
            let r = through_check(terminal, returned, false, before, sync, after, |log| {
                if covers(&rows) {
                    commit_cold(log, Sync::Verified)
                } else {
                    Trial38 {
                        log,
                        sync: Sync::Verified,
                        result: Err(Stop::Blocked),
                    }
                }
            });
            let ok = r.result.is_ok();
            assert_eq!(ok, case == "fresh" && complete_scope);
            assert_eq!(blind.result.is_ok(), case == "fresh");
            assert_eq!(
                r.log.iter().filter(|x| **x == resume()).count(),
                usize::from(ok)
            );
            let disabled = r.log.iter().position(|x| *x == invalidate()).unwrap();
            assert_eq!(r.log[disabled + 1], cache_visible(false));
            assert!(!r.log[disabled..].contains(&cache_visible(true)));
            if ok {
                assert_cold_refill150(r.log);
            }
            assert!(matches!(
                assess(&historical, [6, 0, 0]),
                Counterexample { .. }
            ));
            println!("RNG150,{name},{case},{ok},{}", blind.result.is_ok() && !ok);
        }
    }
}

#[path = "between151.rs"]
mod between151;
