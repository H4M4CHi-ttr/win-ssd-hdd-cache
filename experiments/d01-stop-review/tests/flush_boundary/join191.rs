//! Both paths already authorized for the same stable, independent scope.
//! Each observes, claims, attempts the effect, and reconciles the receipt.
//! 0 = resumed FIFO, 1 = independent. Low bit first. Shared claim is
//! indivisible for one parent incarnation and is never recycled on doubt.
use super::*;
#[test]
fn simultaneous_fifo_and_independent_completion() {
    for mask in 0u16..256 {
        if mask.count_ones() != 4 {
            continue;
        }
        for result in [Outcome167::Data(66), Outcome167::Failed] {
            for mode in ["confirmed", "unknown_applied", "unknown_absent"] {
                let msg = |parent| Completion {
                    parent,
                    generation: 8,
                    result,
                };
                let target = msg(92);
                let mut q = Queue {
                    pool: Pool::default(),
                    owner: Some((91, 2)),
                    wait: VecDeque::from([92]),
                    order: vec![],
                };
                for id in [91, 92] {
                    assert!(q.pool.admit(id, 2));
                }
                let mut charge = Charge {
                    outstanding: Some(target),
                    returns: 0,
                };
                let mut step = [0; 2];
                let mut observed = [false; 2];
                let mut owner = None;
                let mut receipt = None;
                let mut attempts = 0;
                let mut advances = 0;
                // Separate fault control: trust cached availability at claim.
                let mut stale = [false; 2];
                let mut busy = false;
                let mut fault_effects = 0;
                let mut fault_returns = 0;
                for tick in 0..8 {
                    let i = ((mask >> tick) & 1) as usize;
                    match step[i] {
                        0 => {
                            if i == 0 {
                                assert!(q.service(
                                    (91, 2),
                                    Evidence::FencedAbsent(msg(91)),
                                    result
                                ));
                                assert_eq!(q.owner, Some((92, 3)));
                            }
                            observed[i] = owner.is_none();
                            stale[i] = !busy;
                        }
                        1 => {
                            if observed[i] && owner.is_none() {
                                owner = Some(i);
                            }
                            if stale[i] {
                                busy = true;
                            }
                        }
                        2 => {
                            if owner == Some(i) {
                                attempts += 1;
                                // The oracle sees the effect. Neither path reads it back.
                                if mode != "unknown_absent" {
                                    assert!(q.pool.terminal(target));
                                }
                                if mode == "confirmed" {
                                    receipt = Some(target);
                                }
                            }
                            if stale[i] && mode != "unknown_absent" {
                                fault_effects += 1;
                            }
                        }
                        3 => {
                            if i == 1 {
                                charge.settle(receipt);
                            }
                            advances +=
                                usize::from(revisit(&mut q, (92, 3), target, receipt, &mut charge));
                            if stale[i] && mode == "confirmed" {
                                fault_returns += 1;
                            }
                        }
                        _ => unreachable!(),
                    }
                    step[i] += 1;
                    assert!(attempts <= 1 && charge.returns <= 1 && advances <= 1);
                    if receipt.is_none() {
                        assert!(charge.outstanding.is_some());
                    }
                    assert!(
                        q.pool.cells.len()
                            + usize::from(q.owner.is_some())
                            + usize::from(charge.outstanding.is_some())
                            <= LIMIT
                    );
                }
                let known = mode == "confirmed";
                assert_eq!(attempts, 1);
                assert_eq!(
                    q.pool.cells[&92].0.len(),
                    usize::from(mode != "unknown_absent")
                );
                assert_eq!(q.pool.cells[&91].0, vec![msg(91)]);
                assert_eq!(q.owner.is_none(), known);
                assert_eq!(advances, usize::from(known));
                assert_eq!(charge.returns, usize::from(known));
                assert_eq!(charge.outstanding.is_some(), !known);
                let collision = matches!(mask & 3, 1 | 2);
                assert_eq!(
                    fault_effects,
                    if mode == "unknown_absent" {
                        0
                    } else {
                        1 + usize::from(collision)
                    }
                );
                assert_eq!(fault_returns, if known { fault_effects } else { 0 });
                println!(
                    "JON191,{mask:08b},{result:?},{mode},{},{attempts},{},{},{advances},{fault_effects},{fault_returns}",
                    owner.unwrap(),
                    q.pool.cells[&92].0.len(),
                    charge.returns
                );
            }
        }
    }
}

#[path = "join192.rs"]
mod join192;
