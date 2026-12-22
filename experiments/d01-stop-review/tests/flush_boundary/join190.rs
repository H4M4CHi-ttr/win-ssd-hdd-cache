//! Resume the original FIFO. One live dedicated charge is separate from
//! the FIFO execution token and from the retained duplicate suppression cell.
//! Serialized reconciliation; no scan of hidden effects to infer a receipt.
use super::*;
struct Charge {
    outstanding: Option<Completion>,
    returns: usize,
}
impl Charge {
    fn settle(&mut self, receipt: Option<Completion>) {
        if receipt.is_some() && self.outstanding == receipt {
            self.outstanding = None;
            self.returns += 1;
        }
    }
}
fn revisit(
    q: &mut Queue,
    token: (u64, u64),
    expected: Completion,
    evidence: Option<Completion>,
    charge: &mut Charge,
) -> bool {
    if q.owner != Some(token) || token.0 != expected.parent || evidence != Some(expected) {
        return false;
    }
    charge.settle(evidence);
    charge.outstanding.is_none() && q.service(token, Evidence::Applied(expected), expected.result)
}
#[test]
fn resume_fifo_after_independent_terminal() {
    for head_done in [false, true] {
        for result in [Outcome167::Data(66), Outcome167::Failed] {
            for already_returned in [false, true] {
                for mode in ["confirmed", "missing", "old", "late", "wrong_result"] {
                    let head = (91, 2);
                    let tail = (92, 3);
                    let msg = |parent| Completion {
                        parent,
                        generation: 8,
                        result,
                    };
                    let expected = msg(92);
                    let mut q = Queue {
                        pool: Pool::default(),
                        owner: Some(head),
                        wait: VecDeque::from([92]),
                        order: vec![],
                    };
                    for id in [91, 92] {
                        assert!(q.pool.admit(id, 2));
                    }
                    if head_done {
                        assert!(q.pool.terminal(msg(91)));
                    }
                    let scopes = BTreeMap::from([
                        (
                            91,
                            Scope {
                                span: Some((0, 2)),
                                dependencies: Some(1),
                                slot: Some(1),
                            },
                        ),
                        (
                            92,
                            Scope {
                                span: Some((2, 4)),
                                dependencies: Some(2),
                                slot: Some(2),
                            },
                        ),
                    ]);
                    let mut charge = Charge {
                        outstanding: Some(expected),
                        returns: 0,
                    };
                    assert!(advance(&mut q, &scopes, Some((92, 2)), expected));
                    if already_returned {
                        charge.settle(Some(expected));
                    }
                    assert_eq!(q.wait, VecDeque::from([92]));
                    // Head now has authoritative evidence, with old invocations fenced.
                    let proof = q.pool.cells[&91].inspect("authoritative", msg(91));
                    assert!(q.service(head, proof, result));
                    assert_eq!(q.owner, Some(tail));
                    let record = match mode {
                        "confirmed" => Some(expected),
                        "old" => Some(Completion {
                            generation: 7,
                            ..expected
                        }),
                        "wrong_result" => Some(Completion {
                            result: if result == Outcome167::Failed {
                                Outcome167::Data(66)
                            } else {
                                Outcome167::Failed
                            },
                            ..expected
                        }),
                        _ => None,
                    };
                    let mut advanced = 0;
                    for round in 0..3 {
                        let evidence = if mode == "late" && round > 0 {
                            Some(expected)
                        } else {
                            record
                        };
                        advanced +=
                            usize::from(revisit(&mut q, tail, expected, evidence, &mut charge));
                        let authorized = mode == "confirmed" || (mode == "late" && round > 0);
                        assert_eq!(advanced, usize::from(authorized));
                        assert_eq!(q.owner.is_none(), authorized);
                        assert_eq!(charge.returns, usize::from(already_returned || authorized));
                        assert_eq!(
                            charge.outstanding.is_some(),
                            !already_returned && !authorized
                        );
                        assert!(q.wait.is_empty());
                        assert!(
                            q.pool.cells.len()
                                + usize::from(q.owner.is_some())
                                + usize::from(charge.outstanding.is_some())
                                <= LIMIT
                        );
                        assert_eq!(q.pool.cells[&91].0, vec![msg(91)]);
                        assert_eq!(q.pool.cells[&92].0, vec![expected]);
                        assert!(!q.order.contains(&92));
                    }
                    println!(
                        "JON190,{head_done},{result:?},{already_returned},{mode},{advanced},{},{}",
                        charge.returns,
                        charge.outstanding.is_some()
                    );
                }
            }
        }
    }
}

#[path = "join191.rs"]
mod join191;
