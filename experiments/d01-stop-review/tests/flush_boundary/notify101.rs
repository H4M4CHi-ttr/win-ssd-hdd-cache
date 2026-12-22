//! Synthetic ordering only. E is known only to the oracle. N closes
//! admission/publication together in the candidate. I invalidates the epoch.
use super::*;

fn origin_probe(log: &[String]) {
    let mut copy = log.to_vec();
    let start = copy.len();
    copy.push(read(30, 0, 2));
    fallback(&mut copy, 30, 31);
    let r = run_trace(&crate::trace("4141", &copy));
    assert_eq!(r.decision(start + 1), Some(D::Accepted));
    assert_eq!(r.decision(start + 4), Some(D::Accepted));
    assert!(r.evidence().violation.is_none());
}

#[test]
fn notification_gap() {
    let (base, _, _, _) = play(At::Never, false, Policy::Current);
    let mut warm = base.log;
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
    let pre = run_trace(&crate::trace("4141", &warm));
    assert_eq!(pre.evidence().pending_ios, 1);
    // All permutations preserving E<N<I and C<P. A is independently placed.
    let mut schedules = BTreeSet::new();
    for e in 0..6 {
        for n in e + 1..6 {
            for i in n + 1..6 {
                for a in 0..6 {
                    if [e, n, i].contains(&a) {
                        continue;
                    }
                    let mut order = [' '; 6];
                    order[e] = 'E';
                    order[n] = 'N';
                    order[i] = 'I';
                    order[a] = 'A';
                    for (slot, event) in order.iter_mut().filter(|x| **x == ' ').zip(['C', 'P']) {
                        *slot = event;
                    }
                    assert!(schedules.insert(order));
                }
            }
        }
    }
    assert_eq!(schedules.len(), 60);
    for order in schedules {
        let pos = |event| order.iter().position(|&v| v == event).unwrap();
        for (mode, close_a, close_p) in [
            ("both", true, true),
            ("epoch", false, false),
            ("admit_only", true, false),
            ("publish_only", false, true),
        ] {
            let mut log = warm.clone();
            let (mut notified, mut applied) = (false, false);
            let (mut admitted, mut published, mut deferred) = (false, false, false);
            let mut origin_new = None;
            let mut origin_old = None;
            for event in order {
                match event {
                    'E' => {} // no local state change
                    'N' => {
                        notified = true;
                        origin_probe(&log);
                    }
                    'I' => {
                        assert!(notified);
                        log.extend([invalidate(), cache_visible(false)]);
                        applied = true;
                        if deferred {
                            origin_old = Some(log.len());
                            fallback(&mut log, 15, 16);
                        }
                    }
                    'A' => {
                        log.push(read(21, 0, 2));
                        admitted = !(applied || (close_a && notified));
                        if admitted {
                            let at = log.len();
                            log.push(cache_io(21, 21, None));
                            let r = run_trace(&crate::trace("4141", &log));
                            assert_eq!(r.decision(at), Some(D::Accepted));
                        } else {
                            origin_new = Some(log.len());
                            fallback(&mut log, 21, 22);
                        }
                    }
                    'C' => log.push(complete(15, "ok", 2)),
                    'P' => {
                        if applied || (close_p && notified) {
                            if applied {
                                origin_old = Some(log.len());
                                fallback(&mut log, 15, 16);
                            } else {
                                // Keep the request; no old commit may escape.
                                deferred = true;
                            }
                        } else {
                            let at = log.len();
                            log.extend([commit(15, 15), assert_read(15, "4243", "11")]);
                            let r = run_trace(&crate::trace("4141", &log));
                            assert_eq!(r.decision(at), Some(D::Accepted));
                            published = true;
                        }
                    }
                    _ => unreachable!(),
                }
            }
            if admitted {
                log.extend([transfer(21, 0, 2), complete(21, "ok", 2)]);
                origin_new = Some(log.len());
                fallback(&mut log, 21, 22);
            }
            let r = run_trace(&crate::trace("4141", &log));
            assert_eq!(
                r.evidence().outcome,
                Outcome::Passed,
                "{:?} {mode} {:?}",
                order,
                r.evidence()
            );
            assert!(drained(&log));
            assert_eq!(origin_old.is_some(), !published);
            for at in [origin_new, origin_old].into_iter().flatten() {
                assert_eq!(r.decision(at), Some(D::Accepted));
                assert_eq!(r.decision(at + 3), Some(D::Accepted));
            }
            assert_eq!(admitted, pos('A') < pos(if close_a { 'N' } else { 'I' }));
            assert_eq!(published, pos('P') < pos(if close_p { 'N' } else { 'I' }));
            assert_eq!(
                deferred,
                close_p && pos('N') < pos('P') && pos('P') < pos('I')
            );
            assert_eq!(log.contains(&commit(15, 15)), published);
            assert!(!log.contains(&commit(21, 21)));
            println!(
                "NTF101,{mode},{},{},{},{},{},{},{},{admitted},{published},{deferred},{}",
                order.iter().collect::<String>(),
                pos('E'),
                pos('N'),
                pos('I'),
                pos('A'),
                pos('C'),
                pos('P'),
                !published
            );
        }
    }
}

#[path = "prestop102.rs"]
mod prestop102;
