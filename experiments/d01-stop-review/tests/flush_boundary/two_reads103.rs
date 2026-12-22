//! Both READs are in the same replay, including their fallback children.
use super::*;

fn ready_barrier() -> Barrier {
    let mut b = Barrier {
        closed: [true, true],
        ..Barrier::default()
    };

    b.confirm(0, LIVE);
    b.confirm(1, LIVE);
    b
}

#[test]
fn last_admitted_read_blocks_change_until_fallback_and_return() {
    let (trial, _, _, _) = play(At::Never, false, Policy::Current);
    let mut warm = trial.log;
    warm.extend([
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
    ]);
    // Stop requested. Admission has not yet closed; include this child.
    let last = warm.len();
    warm.extend([read(21, 0, 2), cache_io(21, 21, None), transfer(21, 0, 2)]);
    let start = run_trace(&crate::trace("4141", &warm));
    assert_eq!(start.decision(last + 1), Some(D::Accepted));
    assert_eq!(start.evidence().pending_ios, 2);
    let mut schedules = 0;
    let mut wrong_old = 0;
    let mut wrong_count = 0;
    let mut waits = [0usize; 4];
    for mask in 0u16..256 {
        if mask.count_ones() != 4 {
            continue;
        }
        schedules += 1;
        let mut log = warm.clone();
        let mut gate = ready_barrier();
        let mut old_only = ready_barrier();
        let mut io_only = ready_barrier();
        let mut step = [0usize; 2];
        let mut outstanding = BTreeSet::from([15u64, 21]);
        let mut parents = BTreeSet::from([15u64, 21]);
        let mut old_fault = false;
        let mut count_fault = false;
        let mut released = 0;
        let mut seq = String::new();
        assert!(!gate.release(LIVE, drained(&log)));
        for pos in 0..8 {
            let j = usize::from((mask >> pos) & 1);
            let req = [15, 21][j];
            let origin_id = req + 1;
            let at = log.len();
            seq.push(if j == 0 { 'A' } else { 'B' });
            let stage = step[j];
            match stage {
                0 => {
                    assert!(outstanding.remove(&req));
                    log.push(complete(req, "ok", 2));
                }
                1 => {
                    assert!(parents.contains(&req) && outstanding.insert(origin_id));
                    log.extend([io(origin_id, req, "origin_read"), transfer(origin_id, 0, 2)]);
                }
                2 => {
                    assert!(outstanding.remove(&origin_id));
                    log.push(complete(origin_id, "ok", 2));
                }
                3 => {
                    assert!(parents.remove(&req));
                    log.extend([commit(req, origin_id), assert_read(req, "4243", "11")]);
                }
                _ => unreachable!(),
            }
            step[j] += 1;
            let r = run_trace(&crate::trace("4141", &log));
            assert_eq!(
                r.decision(at),
                Some(D::Accepted),
                "{seq} {:?}",
                r.evidence()
            );
            assert!(r.evidence().violation.is_none());
            assert_eq!(r.evidence().pending_ios as usize, outstanding.len());
            assert_eq!(r.evidence().pending_requests as usize, parents.len());
            let safe = outstanding.is_empty() && parents.is_empty() && drained(&log);
            // The independent reference is the final position in the two chains.
            let fire = gate.release(LIVE, safe);
            assert_eq!(fire, pos == 7);
            if old_only.release(LIVE, step[0] == 4) && pos != 7 {
                old_fault = true;
            }
            if io_only.release(LIVE, r.evidence().pending_ios == 0) && pos != 7 {
                count_fault = true;
            }
            if step[0] == 4 && step[1] < 4 {
                waits[step[1]] += 1;
                assert!(!fire);
            }
            if fire {
                assert!(outstanding.is_empty() && parents.is_empty());
                mutate(&mut log);
                released += 1;
            } else {
                assert!(!log.contains(&write(40, 0, "4445", false)));
            }
        }
        assert_eq!(released, 1);
        assert!(!gate.release(LIVE, true));
        assert!(drained(&log));
        for id in [15, 21] {
            assert!(!log.contains(&commit(id, id)));
            assert_eq!(log.iter().filter(|e| **e == commit(id, id + 1)).count(), 1);
        }
        wrong_old += usize::from(old_fault);
        wrong_count += usize::from(count_fault);
        println!("TWO103,{seq},{released},{old_fault},{count_fault}");
    }
    assert_eq!(schedules, 70);
    assert!(waits.iter().all(|&n| n > 0));
    assert_eq!(wrong_old, 35);
    assert!(wrong_count > 0);
    println!("SUM103 old_only={wrong_old} count_only={wrong_count} waits={waits:?}");
}

#[path = "cancel104.rs"]
mod cancel104;
