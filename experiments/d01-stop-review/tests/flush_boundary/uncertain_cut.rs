//! The same three persistence events are present in the closed history.
//! Only their order relative to each other and F1/F2 is uncertain.
//! H=old head, T=old tail, N=new tail, after both FLUSH submissions.
use super::*;
const H: usize = 0;
const T: usize = 1;
const N: usize = 2;
const F1_END: usize = 3;
const F2_END: usize = 4;
type Order = [usize; 5];
type Edges = [u8; 5];

fn exact(order: Order, i: usize) -> Check {
    let at = |e| 5 + order.iter().position(|&k| k == e).unwrap() as u8;
    let cut = at(F1_END + i);
    let snap = snapshot46(1, i, cut, [Some(at(H)), Some(at(T)), Some(at(N))]);
    assess_cut(1, i, Some((BARRIERS[i], cut, true)), Some(&snap))
}

#[derive(Debug, PartialEq)]
enum Finding47 {
    Established,
    Gap(Order, Vec<Version>),
    Contradiction,
    Incomplete,
}
use self::Finding47::{Contradiction as Cycle, Established as All, Gap, Incomplete as Unknown};

fn extend(edges: Edges) -> Option<Order> {
    let mut left = 0b11111u8;
    let mut out = [0; 5];
    for slot in &mut out {
        let mut blocked = 0;
        for (i, targets) in edges.iter().enumerate() {
            if left & (1 << i) != 0 {
                blocked |= *targets;
            }
        }
        let ready = left & !blocked;
        if ready == 0 {
            return None;
        }
        *slot = ready.trailing_zeros() as usize;
        left &= !(1 << *slot);
    }
    Some(out)
}

#[derive(Clone, Copy)]
struct Evidence47 {
    // An external closure witness certifies all three effect identities.
    inventory: Option<[Version; 3]>,
    success: [Option<Key>; 2],
    before: Edges,
}

fn fixture(before: Edges) -> Evidence47 {
    Evidence47 {
        inventory: Some(versions(1)),
        success: BARRIERS.map(Some),
        before,
    }
}

fn assess47(e: Evidence47, i: usize) -> Finding47 {
    if e.inventory != Some(versions(1))
        || e.success[i] != Some(BARRIERS[i])
        || e.before.iter().any(|v| v & !31 != 0)
    {
        return Unknown;
    }
    if extend(e.before).is_none() {
        return Cycle;
    }
    let effects = versions(1);
    for need in &effects[..2 + i] {
        // An admissible gap requires ALL versions covering this byte to
        // persist after this particular FLUSH. Preserve every other edge.
        let mut witness = e.before;
        for (j, candidate) in effects.iter().enumerate() {
            if candidate.offset == need.offset && candidate.applied >= need.applied {
                witness[F1_END + i] |= 1 << j;
            }
        }
        if let Some(order) = extend(witness) {
            let Check::Missing(gaps) = exact(order, i) else {
                panic!("invalid witness");
            };
            assert!(gaps.contains(need));
            return Gap(order, gaps);
        }
    }
    All
}

#[test]
fn unknown_timing_is_not_early_persistence() {
    let early = [H, T, F1_END, N, F2_END];
    let late = [H, T, F1_END, F2_END, N];
    assert_eq!(exact(early, 1), Check::Covered);
    assert_eq!(exact(late, 1), Check::Missing(vec![versions(1)[N]]));
    let mut e = fixture([1 << T, 1 << F1_END, 0, (1 << F2_END) | (1 << N), 0]);
    assert_eq!(assess47(e, 0), All);
    assert_eq!(assess47(e, 1), Gap(late, vec![versions(1)[N]]));
    e.before[N] |= 1 << F2_END;
    assert_eq!(assess47(e, 1), All);
    e.before[F2_END] |= 1 << N;
    assert_eq!(assess47(e, 1), Cycle);
    assert_eq!(assess47(e, 0), Cycle);
}

#[test]
fn incomplete_records_never_turn_into_order_constraints() {
    let mut e = fixture([24, 24, 24, 0, 0]);
    assert_eq!(assess47(e, 1), All);
    e.success[1] = None;
    assert_eq!(assess47(e, 1), Unknown);
    assert_eq!(assess47(e, 0), All);
    e.success[1] = Some(FLUSH);
    assert_eq!(assess47(e, 1), Unknown);
    e.inventory = None;
    assert_eq!(assess47(e, 0), Unknown);
    let mut wrong = versions(1);
    wrong[N].writer.generation += 1;
    e.inventory = Some(wrong);
    assert_eq!(assess47(e, 0), Unknown);
}

// Replay a target success with the OTHER response explicitly unsuccessful
// so that an earlier backend violation cannot mask the case under test.
// Response status does not change the persistence events of either writer.
fn replay47(p: &Pending, order: Order, target: usize) -> bool {
    let mut log = p.window.log.clone();
    let mut cut = None;
    for event in order {
        match event {
            H => log.push(persist(10, 0, 1)),
            T => log.push(persist(10, 1, 1)),
            N => log.push(persist(12, 0, 1)),
            F1_END | F2_END => {
                let i = event - F1_END;
                if i == target {
                    cut = Some(log.len());
                }
                log.extend(result(BARRIERS[i].child, i == target));
            }
            _ => unreachable!(),
        }
    }
    log.extend([power_loss(), origin("4446", "11")]);
    let r = run_trace(&trace("4141", &log));
    if let Some(v) = r.evidence().violation.as_ref() {
        assert_eq!(v.event_index, cut.unwrap() as u64);
        assert_eq!(v.code, ViolationCode::FlushNotDurable);
        false
    } else {
        assert_eq!(r.evidence().outcome, Outcome::Passed);
        true
    }
}

#[test]
fn every_timing_claim_matches_the_concrete_orders() {
    fn permutations(order: &mut Order, i: usize, out: &mut Vec<Order>) {
        if i == 5 {
            out.push(*order);
            return;
        }
        for j in i..5 {
            order.swap(i, j);
            permutations(order, i + 1, out);
            order.swap(i, j);
        }
    }
    trial(|log| {
        let p = partial(log, 1, false);
        let mut orders = vec![];
        permutations(&mut [H, T, N, F1_END, F2_END], 0, &mut orders);
        assert_eq!(orders.len(), 120);
        // Independent byte-order oracle, using sets of actual permutations.
        let mut precedes = [[0u128; 5]; 5];
        let mut good = [0u128; 2];
        for (k, &order) in orders.iter().enumerate() {
            for (pos, &a) in order.iter().enumerate() {
                for &b in &order[pos + 1..] {
                    precedes[a][b] |= 1 << k;
                }
            }
            for (i, bits) in good.iter_mut().enumerate() {
                let pass = replay47(&p, order, i);
                assert_eq!(exact(order, i) == Check::Covered, pass);
                if pass {
                    *bits |= 1 << k;
                }
            }
        }
        let mut totals = [[0usize; 4]; 2];
        // At each persistence/terminal pair: unknown, before, after,
        // or both asserted. Also allow either or neither terminal order.
        for terminal_order in 0..3 {
            for bits in 0usize..4096 {
                let mut possible = (1u128 << 120) - 1;
                let mut edges = [0u8; 5];
                let mut relation = |a: usize, b: usize| {
                    edges[a] |= 1 << b;
                    possible &= precedes[a][b];
                };
                if terminal_order == 1 {
                    relation(F1_END, F2_END);
                }
                if terminal_order == 2 {
                    relation(F2_END, F1_END);
                }
                for x in 0..3 {
                    for f in 0..2 {
                        let state = (bits >> (2 * (2 * x + f))) & 3;
                        if state & 1 != 0 {
                            relation(x, F1_END + f);
                        }
                        if state & 2 != 0 {
                            relation(F1_END + f, x);
                        }
                    }
                }
                for i in 0..2 {
                    let verdict = assess47(fixture(edges), i);
                    if possible == 0 {
                        assert_eq!(verdict, Cycle);
                        totals[i][3] += 1;
                    } else if possible & !good[i] == 0 {
                        assert_eq!(verdict, All);
                        totals[i][0] += 1;
                    } else {
                        let Gap(witness, _) = verdict else {
                            panic!("lost gap");
                        };
                        let k = orders.iter().position(|o| *o == witness).unwrap();
                        assert_ne!(possible & !good[i] & (1 << k), 0);
                        totals[i][if possible & good[i] != 0 { 1 } else { 2 }] += 1;
                        if possible & good[i] != 0 {
                            minimum_timing::analyze(
                                i,
                                terminal_order,
                                bits,
                                &orders,
                                possible,
                                good[i],
                            );
                        }
                    }
                }
            }
        }
        for t in totals {
            assert_eq!(t.iter().sum::<usize>(), 12288);
        }
        println!("F1,F2 all/mixed/all_fail/contradictory = {totals:?}");
        off(p.window)
    });
}

#[path = "minimum_timing.rs"]
mod minimum_timing;

#[path = "joint_timing.rs"]
mod joint_timing;

#[path = "rounded.rs"]
mod rounded;
