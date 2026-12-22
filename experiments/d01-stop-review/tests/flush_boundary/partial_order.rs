//! Three transfers: H=A[0,1), B[0,2), T=A[1,2). Each index always
//! denotes the same transfer, including B on both bytes.
use super::super::super::universal::{Proof, prove};
use super::*;

#[derive(Debug, PartialEq)]
enum Verdict {
    Established,
    Counterexample { order: [usize; 3], missing: Gaps },
    Contradiction,
    Incomplete,
}
use Verdict::*;

fn assess(e: &Evidence, edges: [u8; 3]) -> Verdict {
    // Unknown records, identities or incomplete parents must not be
    // interpreted as gaps in an otherwise complete transfer order.
    if !e.complete
        || e.front == 0
        || e.front & !3 != 0
        || e.terminal & !3 != 0
        || e.front & !e.terminal != 0
        || e.effects != [(7, 0, 1), (2, 0, 2), (7, 1, 2)]
        || edges.iter().any(|v| v & !7 != 0)
        || e.fragment_gaps(&[0, 1, 2]).is_none()
    {
        return Incomplete;
    }
    // Check existence before any claim of universal coverage.
    if prove(7, 0, 0, edges).is_none() {
        return Contradiction;
    }
    for byte in 0..2 {
        let mut required = 0;
        let mut durable = 0;
        for (index, &(owner, start, end)) in e.effects.iter().enumerate() {
            if !(start..end).contains(&byte) {
                continue;
            }
            let parent_bit = if owner == 7 { 1 } else { 2 };
            if e.front & parent_bit != 0 {
                required |= 1 << index;
            }
            if e.durable
                .iter()
                .any(|&(id, l, h)| id == owner && (l..h).contains(&byte))
            {
                durable |= 1 << index;
            }
        }
        // Keep all nodes so even a path through a non-touching fragment
        // constrains this byte. Never piece together incompatible orders.
        match prove(7, required, durable, edges) {
            Some(Proof::Covered) => {}
            Some(Proof::Counterexample { order, .. }) => {
                let missing = e.fragment_gaps(&order).unwrap();
                assert!(!missing.is_empty());
                return Counterexample { order, missing };
            }
            None => return Contradiction,
        }
    }
    Established
}

#[test]
fn one_allowed_success_does_not_prove_all() {
    let mut e = interleaved();
    let edges = [6, 0, 0]; // H precedes B and T, no B/T ordering
    assert!(replay_fragments(&e, &[0, 2, 1], true));
    assert!(!replay_fragments(&e, &[0, 1, 2], true));
    assert_eq!(
        assess(&e, edges),
        Counterexample {
            order: [0, 1, 2],
            missing: vec![(7, 1, 2)]
        }
    );
    // If T also precedes B, either head/tail order is safe.
    assert_eq!(assess(&e, [2, 0, 2]), Established);
    // Alternatively, persist the missing byte itself, leaving order unknown.
    e.durable.push((7, 1, 2));
    assert_eq!(assess(&e, edges), Established);
    assert_eq!(assess(&e, [2, 4, 1]), Contradiction);
}

#[test]
fn incomplete_inputs_cannot_prove_any_order() {
    let mut e = interleaved();
    e.durable = e.effects.clone();
    assert_eq!(assess(&e, [8, 0, 0]), Incomplete);
    e.terminal = 2;
    assert_eq!(assess(&e, [0; 3]), Incomplete);
    e.terminal = 3;
    e.complete = false;
    assert_eq!(assess(&e, [0; 3]), Incomplete);
    e.complete = true;
    e.effects.pop();
    assert_eq!(assess(&e, [0; 3]), Incomplete);
}

#[test]
fn every_partial_order_vs_concrete_replay() {
    let mut totals = [0usize; 3];
    let mut mixed = 0;
    // Independent reference: replay each concrete order once per completion
    // order, then filter by the given precedences, without using prove().
    for front in 1..=3 {
        for mask in 0..16 {
            let mut e = interleaved();
            e.front = front;
            e.durable = [(7, 0, 1), (7, 1, 2), (2, 0, 1), (2, 1, 2)]
                .into_iter()
                .enumerate()
                .filter_map(|(i, span)| (mask & (1 << i) != 0).then_some(span))
                .collect();
            let ok = PERM25.map(|order| {
                let a = replay_fragments(&e, &order, true);
                assert_eq!(a, replay_fragments(&e, &order, false));
                a
            });
            for bits in 0..64 {
                let mut edges = [0u8; 3];
                let pairs = [(0, 1), (0, 2), (1, 0), (1, 2), (2, 0), (2, 1)];
                for (k, &(a, b)) in pairs.iter().enumerate() {
                    if bits & (1 << k) != 0 {
                        edges[a] |= 1 << b;
                    }
                }
                let allowed: Vec<_> = (0..6)
                    .filter(|&i| {
                        let pos = |v| PERM25[i].iter().position(|&x| v == x).unwrap();
                        pairs
                            .iter()
                            .enumerate()
                            .all(|(k, &(a, b))| bits & (1 << k) == 0 || pos(a) < pos(b))
                    })
                    .collect();
                let verdict = assess(&e, edges);
                if allowed.is_empty() {
                    assert_eq!(verdict, Contradiction);
                    totals[2] += 1;
                } else if allowed.iter().all(|&i| ok[i]) {
                    assert_eq!(verdict, Established);
                    totals[0] += 1;
                } else {
                    let Counterexample { order, missing } = verdict else {
                        panic!("missed failing order")
                    };
                    let n = PERM25.iter().position(|&p| p == order).unwrap();
                    assert!(allowed.contains(&n) && !ok[n]);
                    // Check exact gap attribution with byte versions independently.
                    let mut versions = [[0usize; 2]; 2];
                    for (i, &f) in order.iter().enumerate() {
                        match f {
                            0 => versions[0][0] = i + 1,
                            1 => versions[1] = [i + 1; 2],
                            2 => versions[0][1] = i + 1,
                            _ => unreachable!(),
                        }
                    }
                    for byte in [0, 1] {
                        let latest = (0..2)
                            .filter(|&w| mask & (1 << (2 * w + byte)) != 0)
                            .map(|w| versions[w][byte])
                            .max()
                            .unwrap_or(0);
                        for w in 0..2 {
                            let need = front & (1 << w) != 0 && versions[w][byte] > latest;
                            assert_eq!(
                                missing
                                    .iter()
                                    .any(|&(id, l, h)| id == IDS[w] && l <= byte && byte < h),
                                need
                            );
                        }
                    }
                    totals[1] += 1;
                    mixed += usize::from(allowed.iter().any(|&i| ok[i]));
                }
            }
        }
    }
    assert_eq!(totals.iter().sum::<usize>(), 3072);
    assert!(mixed > 0);
    println!("established / counterexample / contradiction = {totals:?}; mixed={mixed}");
}

#[path = "distinguish.rs"]
mod distinguish;

#[path = "conservative.rs"]
mod conservative;
