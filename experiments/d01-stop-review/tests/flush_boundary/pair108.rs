//! Two frozen parents, one change. A/B acknowledge caller return;
//! a/b confirm retirement of the corresponding parent. Delivery itself
//! precedes both receipt streams; retirement is not a return receipt.
use super::*;

fn ready(pair: &[Fence; 2], r: &ReplayResult) -> bool {
    pair[0].expected.owner.request != pair[1].expected.owner.request
        && r.evidence().terminal == Terminal::Drained
        && r.evidence().violation.is_none()
        && pair.iter().all(|f| {
            f.returned
                && f.retired
                && r.caller_result(f.expected.owner.request) == Some(&f.expected.result)
        })
}
fn permutations(prefix: &mut Vec<usize>, all: &mut Vec<Vec<usize>>) {
    if prefix.len() == 4 {
        all.push(prefix.clone());
        return;
    }
    for i in 0..4 {
        if !prefix.contains(&i) {
            prefix.push(i);
            permutations(prefix, all);
            prefix.pop();
        }
    }
}

#[test]
fn receipts_must_intersect_on_each_parent() {
    let (base, _, _, _) = play(At::Never, false, Policy::Current);
    let mut orders = Vec::new();
    permutations(&mut Vec::new(), &mut orders);
    assert_eq!(orders.len(), 24);
    let ids = [21, 23];
    let mut totals = [[0usize; 6]; 3];
    for outcomes in 0usize..4 {
        let mut common = base.log.clone();
        for (j, &id) in ids.iter().enumerate() {
            let child = id + 1;
            common.extend([read(id, 0, 2), io(child, id, "origin_read")]);
            if outcomes & (1 << j) != 0 {
                common.extend([transfer(child, 0, 2), complete(child, "ok", 2)]);
            } else {
                common.push(complete(child, "io_error", 0));
            }
            common.push(commit(id, child));
        }
        let initial = run_trace(&crate::trace("4141", &common));
        assert_eq!(initial.evidence().terminal, Terminal::Drained);
        let delivered = ids.map(|id| Receipt107 {
            owner: Ticket {
                request: id,
                ..LIVE
            },
            result: initial.caller_result(id).unwrap().clone(),
        });
        assert_eq!(
            delivered[0].result == delivered[1].result,
            matches!(outcomes, 0 | 3)
        );
        for order in &orders {
            for mode in 0..3 {
                let mut log = common.clone();
                let mut pair = delivered.clone().map(|expected| Fence {
                    expected,
                    returned: false,
                    retired: false,
                    stop: None,
                });
                let mut gate = ready_barrier();
                let mut naive = ready_barrier();
                let mut raw = ready_barrier();
                let mut receipts = [0usize; 2];
                let mut valid = 0usize;
                let mut releases = 0;
                let mut any_early = false;
                let mut raw_early = false;
                let mut crossed = false;
                let mut retired_at = [None; 2];
                for (step, &event) in order.iter().enumerate() {
                    let kind = event / 2;
                    let j = event % 2;
                    // Missing confirmations are replaced by a second copy of
                    // the other parent's record, without repeating retirement.
                    let owner = match mode {
                        0 => j,
                        1 => kind,
                        _ => 1 - kind,
                    };
                    receipts[kind] += 1;
                    let first = valid & (1 << (2 * kind + owner)) == 0;
                    let accepted = if kind == 0 {
                        assert!(!pair[1 - owner].receive(&delivered[owner]));
                        pair[owner].receive(&delivered[owner])
                    } else {
                        let at = *retired_at[owner].get_or_insert_with(|| {
                            log.push(control("retire_request", ids[owner]));
                            log.len() - 1
                        });
                        let r = run_trace(&crate::trace("4141", &log));
                        assert_eq!(r.decision(at), Some(D::Accepted));
                        // Even a rewritten owner cannot make the other log entry match.
                        assert!(!pair[1 - owner].retire(delivered[1 - owner].owner, &log, &r, at));
                        pair[owner].retire(delivered[owner].owner, &log, &r, at)
                    };
                    assert_eq!(accepted, first);
                    valid |= 1 << (2 * kind + owner);
                    let r = run_trace(&crate::trace("4141", &log));
                    assert_eq!(r.evidence().pending_requests, 0);
                    assert_eq!(r.evidence().pending_ios, 0);
                    let got_ack = pair.iter().any(|p| p.returned);
                    let got_retire = pair.iter().any(|p| p.retired);
                    let split =
                        got_ack && got_retire && !pair.iter().any(|p| p.retired && p.returned);
                    crossed |= split;
                    let should_release = mode == 0 && step == 3;
                    assert_eq!(valid == 15, should_release);
                    let fire = gate.release(LIVE, ready(&pair, &r));
                    assert_eq!(fire, should_release);
                    if split {
                        assert!(!fire);
                    }
                    any_early |= naive.release(LIVE, got_ack && got_retire) && !should_release;
                    raw_early |= raw.release(LIVE, receipts == [2, 2]) && !should_release;
                    if fire {
                        append_change105(&mut log);
                        releases += 1;
                    }
                }
                let end = run_trace(&crate::trace("4141", &log));
                assert_eq!(end.evidence().outcome, Outcome::Passed);
                for item in &delivered {
                    assert_eq!(end.caller_result(item.owner.request), Some(&item.result));
                }
                assert!(!gate.release(LIVE, ready(&pair, &end)));
                if mode == 0 {
                    assert_eq!(end.caller_result(51).unwrap().data(), [0x44, 0x45]);
                } else {
                    assert!(crossed && raw_early);
                    assert!(end.caller_result(51).is_none());
                }
                assert_eq!(releases, usize::from(mode == 0));
                assert!(any_early);
                let seq: String = order.iter().map(|&j| ['A', 'B', 'a', 'b'][j]).collect();
                println!(
                    "PR108,{outcomes},{mode},{seq},{valid},{crossed},{any_early},{raw_early},{releases}"
                );
                for (dst, x) in totals[mode].iter_mut().zip([
                    1,
                    crossed as usize,
                    any_early as usize,
                    raw_early as usize,
                    releases,
                    usize::from(mode != 0),
                ]) {
                    *dst += x;
                }
            }
        }
    }
    assert_eq!(
        totals,
        [
            [96, 32, 96, 0, 96, 0],
            [96, 96, 96, 96, 0, 96],
            [96, 96, 96, 96, 0, 96]
        ]
    );
    println!("SUM108 {totals:?}");
}

#[path = "freeze109.rs"]
mod freeze109;
