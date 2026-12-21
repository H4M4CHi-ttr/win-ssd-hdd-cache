//! Race at the parent after the origin child is terminal. P publishes,
//! C claims cancellation, R attempts retirement and finalizes a won cancel.
use super::*;

#[test]
fn publication_and_cancel_have_one_winner() {
    let (trial, _, _, _) = play(At::Never, false, Policy::Current);
    for status in ["ok", "io_error"] {
        let mut base = trial.log.clone();
        base.extend([read(21, 0, 2), io(22, 21, "origin_read")]);
        if status == "ok" {
            base.push(transfer(22, 0, 2));
        }
        base.push(complete(22, status, if status == "ok" { 2 } else { 0 }));
        let start = base.len();
        let replay = |events: &[String]| run_cancel105(&crate::trace("4141", events), 21, start);
        let child = replay(&base);
        assert_eq!(child.evidence().pending_ios, 0);
        assert_eq!(child.evidence().pending_requests, 1);
        assert!(child.caller_result(21).is_none());
        for order in ["PCR", "CPR", "PRC", "CRP", "RPC", "RCP"] {
            let mut log = base.clone();
            let publish_first = order.find('P') < order.find('C');
            let mut winner = None;
            let mut finalized = None;
            let mut retired = false;
            let mut accepted = [0; 3];
            let mut stable_usage = None;
            let mut barrier = ready_barrier();
            for event in order.chars().chain("RCPR".chars()) {
                let (slot, line) = match event {
                    'P' => (0, commit(21, 22)),
                    'C' => (1, control("cancel_request", 21)),
                    'R' => (2, control("retire_request", 21)),
                    _ => unreachable!(),
                };
                log.push(line);
                let result = replay(&log);
                let expected = match (event, winner, retired) {
                    ('R', None, false) => D::Pending,
                    ('R', Some(_), false) => {
                        retired = true;
                        D::Accepted
                    }
                    ('P' | 'C', None, false) => {
                        winner = Some(event);
                        D::Accepted
                    }
                    _ => D::Rejected,
                };
                assert_eq!(
                    result.decision(log.len() - 1),
                    Some(expected),
                    "{order} {event} {:?}",
                    result.evidence()
                );
                assert!(result.evidence().violation.is_none());
                accepted[slot] += usize::from(expected == D::Accepted);
                let ready = winner == Some('P') || retired;
                if !ready {
                    assert!(result.caller_result(21).is_none());
                    assert_eq!(result.evidence().pending_requests, 1);
                } else {
                    let r = result.caller_result(21).unwrap();
                    let required = if !publish_first {
                        IoStatus::Cancelled
                    } else if status == "ok" {
                        IoStatus::Ok
                    } else {
                        IoStatus::IoError
                    };
                    assert_eq!(r.status(), required);
                    if required == IoStatus::Ok {
                        assert_eq!(r.data(), [0x42, 0x43]);
                        assert_eq!(r.reported(), 2);
                    } else {
                        assert!(r.cells().is_empty());
                        assert_eq!(r.reported(), 0);
                    }
                    assert_eq!(finalized.get_or_insert_with(|| r.clone()), r);
                    assert_eq!(result.evidence().pending_requests, 0);
                }
                if retired {
                    let usage = result.resource_usage();
                    assert_eq!(*stable_usage.get_or_insert(usage), usage);
                    assert_eq!(usage.owned_cells, usage.oracle_owned_cells);
                } else {
                    assert!(!barrier.release(LIVE, false));
                }
            }
            assert_eq!(
                accepted,
                [usize::from(publish_first), usize::from(!publish_first), 1]
            );
            let end = replay(&log);
            assert_eq!(end.evidence().outcome, Outcome::Passed);
            assert!(barrier.release(
                LIVE,
                retired && end.evidence().terminal == Terminal::Drained
            ));
            assert!(!barrier.release(LIVE, true));
            append_change105(&mut log);
            let after = replay(&log);
            assert_eq!(after.evidence().outcome, Outcome::Passed);
            assert_eq!(after.caller_result(21), finalized.as_ref());
            assert_eq!(after.caller_result(51).unwrap().data(), [0x44, 0x45]);
            println!(
                "RCE106,{status},{order},{},{:?},{},{},{},{}",
                winner.unwrap(),
                finalized.unwrap().status(),
                accepted[0],
                accepted[1],
                accepted[2],
                end.evidence().pending_requests
            );
        }
    }
}

#[path = "return107.rs"]
mod return107;
