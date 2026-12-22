//! Local corrected timestamps only. Segment labels identify a common
//! calibration, not an ordering between segments. No host clock is used.
use super::*;
use std::collections::BTreeSet;

#[derive(Clone, Copy)]
struct Local {
    segment: Option<u8>,
    display: i32,
    correction: i32,
    error: u8,
}
impl Local {
    fn limits(self) -> (i64, i64) {
        let t = i64::from(self.display) + i64::from(self.correction);
        (t - i64::from(self.error), t + i64::from(self.error))
    }
}
fn local_edges(records: [Local; 5]) -> Evidence47 {
    let mut edges = [0; 5];
    for (a, x) in records.iter().enumerate() {
        for (b, y) in records.iter().enumerate() {
            if x.segment.is_some() && x.segment == y.segment && x.limits().1 < y.limits().0 {
                edges[a] |= 1 << b;
            }
        }
    }
    fixture(edges)
}

fn fixture58(second: u8, ticks: [i32; 5], jump: i32) -> [Local; 5] {
    std::array::from_fn(|i| {
        let segment = (second >> i) & 1;
        Local {
            segment: Some(segment),
            display: ticks[i],
            correction: if segment == 0 { 0 } else { jump },
            error: 0,
        }
    })
}
fn decisions(r: [Local; 5]) -> [Outcome54; 2] {
    let e = local_edges(r);
    [verdict(e, 0), verdict(e, 1)]
}

#[test]
fn a_jump_cannot_be_filled_by_interpolation() {
    let before = [H, T, F1_END, N, F2_END];
    let after = [H, T, F1_END, F2_END, N];
    assert_eq!(exact(before, 1), Check::Covered);
    assert!(matches!(exact(after, 1), Check::Missing(_)));
    for jump in [-100, 100] {
        let r = fixture58(1 << N, [0, 1, 3, 2, 4], jump);
        assert_eq!(decisions(r), [Pass, Mixed]);
        // Fault: treating local corrections as one global time coordinate.
        let mut blind = r;
        blind[N].segment = Some(0);
        assert_eq!(decisions(blind)[1], if jump < 0 { Pass } else { GapOnly });
    }
    // A slope constraint between zero offsets at the two ends cannot
    // exclude an intermediate step. Linear interpolation would place N at 3.
    assert_eq!(verdict(build([0, 1, 3, 2, 4], &[]), 1), Pass);
    assert_eq!(decisions(fixture58(1 << N, [0, 1, 3, 2, 4], 0))[1], Mixed);
}

#[test]
fn each_cut_uses_only_its_own_sufficient_evidence() {
    // T is irrelevant to F2 when H and N are independently proven earlier.
    assert_eq!(
        decisions(fixture58(1 << T, [0, 1, 2, 3, 4], -20)),
        [Pass, Pass]
    );
    // H is required by both. Neither tail can repair the late head.
    assert_eq!(
        decisions(fixture58(1 << N, [5, 1, 2, 3, 4], 20)),
        [GapOnly, GapOnly]
    );
    // F2 is missing the new tail. F1 still has the old tail.
    assert_eq!(decisions(fixture58(0, [0, 1, 5, 3, 4], 0)), [Pass, GapOnly]);
    // A tie inside a valid segment and an event not assignable to either
    // segment are not grounds for an order. Two unknown labels never match.
    let mut r = fixture58(1 << T, [0, 1, 3, 1, 4], -10);
    r[N].error = 1;
    assert_eq!(decisions(r), [Mixed, Mixed]);
    r[N].segment = None;
    r[F2_END].segment = None;
    assert_eq!(decisions(r), [Mixed, Mixed]);
    // An actually missing event is different from a missing comparison.
    let mut incomplete = local_edges(r);
    incomplete.inventory = None;
    assert_eq!(verdict(incomplete, 0), Insufficient);
}

#[test]
fn independent_local_calibrations_can_reverse_raw_order() {
    let mut r = fixture58((1 << N) | (1 << F2_END), [0, 1, 7, 3, 4], -10);
    // N's display is from the synthetic persistence clock. Its calibrated
    // position in segment 1 precedes F2, but H is in segment 0.
    r[N].correction -= 6;
    let e = local_edges(r);
    assert_ne!(e.before[N] & (1 << F2_END), 0);
    assert_eq!(e.before[H] & (1 << F2_END), 0);
    assert_eq!(verdict(e, 0), Pass);
    assert_eq!(verdict(e, 1), Mixed);
    r[N].correction += 6;
    assert_eq!(decisions(r), [Pass, GapOnly]);
}

#[test]
fn every_two_segment_local_order_vs_replay() {
    fn enumerate(order: &mut Order, n: usize, v: &mut Vec<Order>) {
        if n == 5 {
            v.push(*order);
            return;
        }
        for j in n..5 {
            order.swap(n, j);
            enumerate(order, n + 1, v);
            order.swap(n, j);
        }
    }
    let mut orders = vec![];
    enumerate(&mut [H, T, N, F1_END, F2_END], 0, &mut orders);
    assert_eq!(orders.len(), 120);
    trial(|log| {
        let p = partial(log, 1, false);
        let truth: Vec<_> = orders
            .iter()
            .map(|&o| (o, [replay47(&p, o, 0), replay47(&p, o, 1)]))
            .collect();
        let mut totals = [[0; 3]; 2];
        let mut count = 0;
        // Enumerate distinct weak orders inside two nonempty segments.
        // H is always assigned to the first to eliminate label symmetry.
        for second in (2u8..32).step_by(2) {
            let mut groups = BTreeSet::new();
            for o in &orders {
                for cuts in 0u8..16 {
                    let mut ranks = [0i32; 5];
                    let mut seen = [false; 2];
                    let mut last = [0; 2];
                    let mut rank = [0; 2];
                    let mut tick = 0;
                    for (j, &x) in o.iter().enumerate() {
                        let seg = ((second >> x) & 1) as usize;
                        if seen[seg] && last[seg] != tick {
                            rank[seg] += 1;
                        }
                        seen[seg] = true;
                        last[seg] = tick;
                        ranks[x] = rank[seg];
                        tick += i32::from(cuts & (1 << j) != 0);
                    }
                    groups.insert(ranks);
                }
            }
            for ranks in groups {
                // Direct oracle: filter each global chronological permutation
                // by its two independent nondecreasing local subsequences.
                let allowed: Vec<_> = truth
                    .iter()
                    .copied()
                    .filter(|(o, _)| {
                        (0..2).all(|seg| {
                            o.iter()
                                .copied()
                                .filter(|&x| ((second >> x) & 1) == seg)
                                .map(|x| ranks[x])
                                .is_sorted()
                        })
                    })
                    .collect();
                assert!(!allowed.is_empty());
                let got = decisions(fixture58(second, ranks, -100));
                assert_eq!(got, decisions(fixture58(second, ranks, 100)));
                for i in 0..2 {
                    assert_eq!(got[i], reference(&allowed, i));
                    totals[i][match got[i] {
                        Pass => 0,
                        Mixed => 1,
                        GapOnly => 2,
                        _ => unreachable!(),
                    }] += 1;
                }
                println!(
                    "JUMP58,{second},{},{},{},{},{},{},{:?},{:?}",
                    ranks[H],
                    ranks[T],
                    ranks[N],
                    ranks[F1_END],
                    ranks[F2_END],
                    allowed.len(),
                    got[0],
                    got[1]
                );
                count += 1;
            }
        }
        // 5 splits of 1+4 and 10 of 2+3. Ordered partitions: 1,3,13,75.
        assert_eq!(count, 5 * 75 + 10 * 3 * 13);
        println!("SUM58 count={count} pass/mixed/gap={totals:?}");
        off(p.window)
    });
}

// Same displays. At persistence-clock reading 2, its correction may
// jump by +2 or -0.5. Neither magnitude is evidence supplied to the judge.
#[test]
fn step_change_has_two_concrete_explanations() {
    let readings = [0, 1, 3, 2, 4];
    let observed = fixture58(1 << N, readings, 0);
    assert_eq!(decisions(observed), [Pass, Mixed]);
    trial(|log| {
        let p = partial(log, 1, false);
        for (jump_halves, pass2) in [(-1, true), (4, false)] {
            let mut actual = readings.map(|x| x * 2);
            // Use half-ticks to keep the first explanation strictly after F1.
            actual[N] = 2 * readings[N] + jump_halves;
            let mut order = [H, T, N, F1_END, F2_END];
            order.sort_by_key(|&k| actual[k]);
            assert!(actual[H] < actual[T] && actual[T] < actual[N]);
            assert!(replay47(&p, order, 0));
            assert_eq!(replay47(&p, order, 1), pass2);
        }
        off(p.window)
    });
}

#[path = "unknown_jump.rs"]
mod unknown_jump;
