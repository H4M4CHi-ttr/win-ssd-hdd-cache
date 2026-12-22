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
// Independent of the replay in this bounded fixture. At most one additional
// prior FLUSH. Missing inventory is not equivalent to a proven empty list.
#[derive(Clone, Copy)]
enum PriorFlush {
    ConfirmedEmpty,
    Issued { request: u64, child: u64 },
}

struct StopCut {
    // Trusted, already-settled history before the two-parent fixture.
    prefix: Vec<String>,
    serial: u64,
    inventory: Option<PriorFlush>,
    returns: [Option<(u64, Receipt107)>; 2],
}

impl StopCut {
    fn new(serial: u64, inventory: PriorFlush, prefix: &[String]) -> Self {
        Self {
            prefix: prefix.to_vec(),
            serial,
            inventory: Some(inventory),
            returns: [None, None],
        }
    }

    fn receive(
        &mut self,
        pair: &mut [Fence; 2],
        index: usize,
        serial: u64,
        receipt: &Receipt107,
    ) -> bool {
        if serial != self.serial || self.returns[index].is_some() || !pair[index].receive(receipt) {
            return false;
        }
        self.returns[index] = Some((serial, receipt.clone()));
        true
    }

    // Check and dispatch on the same exclusively borrowed log. Never take
    // a replay report or a caller-supplied "drained" bit as authorization.
    fn release(&self, gate: &mut Barrier, pair: &[Fence; 2], log: &mut Vec<String>) -> bool {
        use cache_types::trace::{IoTarget, TraceEvent};
        if !log.starts_with(&self.prefix) {
            return false;
        }
        let trace = crate::trace("4141", log);
        let current = run_trace(&trace);
        let mut issued = trace
            .events()
            .iter()
            .enumerate()
            .skip(self.prefix.len())
            .filter_map(|(i, event)| match event {
                TraceEvent::IoSubmit {
                    io,
                    request,
                    target: IoTarget::OriginFlush,
                    ..
                } if current.decision(i) == Some(D::Accepted) => Some((*request, *io)),
                _ => None,
            });
        let accepted = |event: String| {
            log.iter()
                .enumerate()
                .any(|(i, e)| *e == event && current.decision(i) == Some(D::Accepted))
        };
        let prior = match self.inventory {
            None => false,
            Some(PriorFlush::ConfirmedEmpty) => issued.next().is_none(),
            Some(PriorFlush::Issued { request, child }) => {
                issued.eq([(request, child)])
                    && accepted(complete(child, "ok", 0))
                    && accepted(mutation_commit(request, child))
            }
        };
        let here = pair.iter().zip(&self.returns).all(|(f, record)| {
            let id = f.expected.owner;
            id.target == LIVE.target
                && id.generation == LIVE.generation
                && record
                    .as_ref()
                    .is_some_and(|(serial, r)| *serial == self.serial && r == &f.expected)
                && accepted(control("retire_request", id.request))
        });
        if !gate.release(LIVE, prior && here && ready(pair, &current)) {
            return false;
        }
        append_change105(log);
        true
    }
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
            for (mode, tally) in totals.iter_mut().enumerate() {
                let mut log = common.clone();
                let mut pair = delivered.clone().map(|expected| Fence {
                    expected,
                    returned: false,
                    retired: false,
                    stop: None,
                });
                let mut cut = StopCut::new(1, PriorFlush::ConfirmedEmpty, &base.log);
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
                        cut.receive(&mut pair, owner, 1, &delivered[owner])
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
                    let fire = cut.release(&mut gate, &pair, &mut log);
                    assert_eq!(fire, should_release);
                    if split {
                        assert!(!fire);
                    }
                    any_early |= naive.release(LIVE, got_ack && got_retire) && !should_release;
                    raw_early |= raw.release(LIVE, receipts == [2, 2]) && !should_release;
                    if fire {
                        releases += 1;
                    }
                }
                let end = run_trace(&crate::trace("4141", &log));
                assert_eq!(end.evidence().outcome, Outcome::Passed);
                for item in &delivered {
                    assert_eq!(end.caller_result(item.owner.request), Some(&item.result));
                }
                assert!(!cut.release(&mut gate, &pair, &mut log));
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
                for (dst, x) in tally.iter_mut().zip([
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

// The two histories have the same target, generation, parent receipts,
// submitted FLUSH, length and retirement positions. Only one has its terminal.
#[test]
fn stop_cannot_borrow_a_drained_sibling_history() {
    let (base, _, _, _) = play(At::Never, false, Policy::Current);
    let mut log = base.log.clone();
    let ids = [21, 23];
    for id in ids {
        log.extend([
            read(id, 0, 2),
            io(id + 1, id, "origin_read"),
            transfer(id + 1, 0, 2),
            complete(id + 1, "ok", 2),
            commit(id, id + 1),
        ]);
    }
    log.extend([control("flush_submit", 31), io(32, 31, "origin_flush")]);
    let replay = |v: &[String]| run_trace(&crate::trace("4141", v));
    let sent = replay(&log);
    assert_eq!(sent.decision(log.len() - 1), Some(D::Accepted));
    let prior = PriorFlush::Issued {
        request: 31,
        child: 32,
    };
    let mut cut = StopCut::new(2, prior, &base.log);
    let mut pair = ids.map(|id| {
        let expected = Receipt107 {
            owner: Ticket {
                request: id,
                ..LIVE
            },
            result: sent.caller_result(id).unwrap().clone(),
        };
        Fence {
            expected,
            returned: false,
            retired: false,
            stop: None,
        }
    });
    for index in 0..2 {
        let receipt = pair[index].expected.clone();
        assert!(!cut.receive(&mut pair, index, 1, &receipt));
        assert!(cut.receive(&mut pair, index, 2, &receipt));
    }
    let mut sibling = log.clone();
    sibling.extend([complete(32, "ok", 0), mutation_commit(31, 32)]);
    log.extend([mutation_commit(31, 32), mutation_commit(31, 32)]);
    for f in &mut pair {
        let id = f.expected.owner;
        let retire = control("retire_request", id.request);
        log.push(retire.clone());
        sibling.push(retire);
        assert!(f.retire(id, &log, &replay(&log), log.len() - 1));
    }
    assert_eq!(log.len(), sibling.len());
    let old = replay(&sibling);
    let here = replay(&log);
    assert!(old.evidence().violation.is_none() && here.evidence().violation.is_none());
    assert_eq!(old.evidence().terminal, Terminal::Drained);
    assert_eq!(here.evidence().terminal, Terminal::Pending);
    assert_eq!(here.evidence().pending_ios, 1);
    assert!(here.caller_result(31).is_none());
    for id in ids {
        assert_eq!(here.caller_result(id), old.caller_result(id));
    }
    assert!(ready(&pair, &old) && !ready(&pair, &here));
    let mut gate = ready_barrier();
    // Fault control only: the foreign report would mark this barrier released.
    assert!(ready_barrier().release(LIVE, ready(&pair, &old)));
    // Remove only the independent FLUSH stream. Both retirements survive.
    let mut missing = log.clone();
    missing.retain(|e| {
        ![
            control("flush_submit", 31),
            io(32, 31, "origin_flush"),
            mutation_commit(31, 32),
        ]
        .contains(e)
    });
    assert!(ready(&pair, &replay(&missing)));
    assert!(
        !cut.release(&mut ready_barrier(), &pair, &mut missing),
        "missing prior FLUSH was mistaken for an empty obligation set"
    );
    let before = log.clone();
    assert!(!cut.release(&mut gate, &pair, &mut log));
    assert!(!gate.dispatched);
    assert_eq!(log, before);
    // Lower completion by itself is not a caller result.
    log.push(complete(32, "ok", 0));
    let partial = replay(&log);
    assert_eq!(partial.evidence().pending_ios, 0);
    assert_eq!(partial.evidence().pending_requests, 1);
    assert!(!cut.release(&mut gate, &pair, &mut log));
    log.push(mutation_commit(31, 32));
    let start = log.len();
    cut.inventory = None;
    assert!(!cut.release(&mut gate, &pair, &mut log));
    cut.inventory = Some(PriorFlush::Issued {
        request: 31,
        child: 33,
    });
    assert!(!cut.release(&mut gate, &pair, &mut log));
    cut.inventory = Some(PriorFlush::ConfirmedEmpty);
    assert!(
        !cut.release(&mut gate, &pair, &mut log),
        "unlisted FLUSH released"
    );
    cut.inventory = Some(prior);
    cut.returns[1].as_mut().unwrap().0 = 1;
    assert!(!cut.release(&mut gate, &pair, &mut log));
    cut.returns[1].as_mut().unwrap().0 = 2;
    assert_eq!(log.len(), start);
    assert!(cut.release(&mut gate, &pair, &mut log));
    check_change105(&log, start);
    assert!(!cut.release(&mut gate, &pair, &mut log));
    assert_eq!(
        log.iter()
            .filter(|s| **s == io(40, 40, "origin_write"))
            .count(),
        1
    );
}

#[path = "freeze109.rs"]
mod freeze109;
