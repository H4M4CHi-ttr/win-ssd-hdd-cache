//! Entirely synthetic clocks. Persistence clock readings H,T,N are 0,4,8.
//! One bounded integer correction change per adjacent four-tick interval.
//! Residual errors are separate and ties admit either order.
use super::*;
use Source::Verified as V;

type Edge = (usize, usize, Source);
fn sample56(start: (i16, i16), f1: i16, f2: i16, noise: u8) -> Case55 {
    Case55 {
        display: [0, 4, 8, f1, f2],
        correction: Some(start),
        error: [noise; 5],
    }
}
fn assess56(c: Case55, step: Option<u8>, extra: &[Edge]) -> [Outcome54; 2] {
    let (Some((lo, hi)), Some(bound)) = (c.correction, step) else {
        return [Insufficient; 2];
    };
    // Only this fixture's sample spacing and strictly increasing clock map.
    if c.display[..3] != [0, 4, 8] || bound >= 4 {
        return [Insufficient; 2];
    }
    if lo > hi {
        return [Conflict; 2];
    }
    let mut outcomes = [0u8; 2];
    let b = i32::from(bound);
    for h in i32::from(lo)..=i32::from(hi) {
        for t in h - b..=h + b {
            for n in t - b..=t + b {
                let shifts = [h, t, n, 0, 0];
                let at = |x: usize| i32::from(c.display[x]) + shifts[x];
                let mut e = build([0; 5], extra);
                for a in 0..5 {
                    for z in 0..5 {
                        if at(a) + i32::from(c.error[a]) < at(z) - i32::from(c.error[z]) {
                            e.before[a] |= 1 << z;
                        }
                    }
                }
                // Both terminals share this single correction path.
                for (i, mask) in outcomes.iter_mut().enumerate() {
                    *mask |= match verdict(e, i) {
                        Pass => 1,
                        GapOnly => 2,
                        Mixed => 3,
                        Conflict => 0,
                        Insufficient => unreachable!(),
                    };
                }
            }
        }
    }
    outcomes.map(|v| match v {
        0 => Conflict,
        1 => Pass,
        2 => GapOnly,
        3 => Mixed,
        _ => unreachable!(),
    })
}

#[test]
fn fixed_offset_can_hide_a_tail_gap() {
    let c = sample56((0, 0), 4, 10, 0);
    assert_eq!(judge(c, &[], 1), Pass);
    assert_eq!(assess56(c, Some(0), &[])[1], Pass);
    assert_eq!(assess56(c, Some(1), &[])[1], Mixed);
    assert_eq!(
        exact([H, F1_END, T, F2_END, N], 1),
        Check::Missing(vec![versions(1)[N]])
    );
    let anchor = [(T, F1_END, V)];
    assert_eq!(assess56(c, Some(1), &anchor), [Pass, Pass]);
    assert_eq!(assess56(c, Some(2), &anchor), [Pass, Mixed]);
    assert_eq!(
        assess56(sample56((0, 0), 4, 10, 1), Some(1), &anchor)[1],
        Mixed
    );
    for source in [Source::Delivery, Source::OtherSession] {
        assert_eq!(assess56(c, Some(1), &[(T, F1_END, source)])[1], Mixed);
    }
    assert_eq!(
        assess56(c, Some(1), &[(T, F1_END, V), (F2_END, N, V)]),
        [Conflict; 2]
    );
    assert_eq!(assess56(c, None, &anchor), [Insufficient; 2]);
    assert_eq!(
        assess56(
            Case55 {
                correction: None,
                ..c
            },
            Some(1),
            &anchor
        ),
        [Insufficient; 2]
    );
}

#[test]
fn independent_anchor_can_prove_a_gap_too() {
    let c = sample56((2, 5), 8, 10, 0);
    assert_eq!(assess56(c, Some(1), &[])[1], Mixed);
    assert_eq!(assess56(c, Some(1), &[(F1_END, T, V)])[1], GapOnly);
    assert_eq!(assess56(c, Some(2), &[(F1_END, T, V)])[1], Mixed);
}

// Independent oracle: given a concrete strict order, solve integer difference
// constraints, not a separate offset interval per event. Node 0 is a common
// reference, 1..3 are corrections and 4..8 are possible event ticks.
fn possible56(c: Case55, b: u8, extra: &[Edge], o: Order) -> bool {
    possible_steps(c, [i32::from(b); 2], extra, o)
}
fn possible_steps(c: Case55, bounds: [i32; 2], extra: &[Edge], o: Order) -> bool {
    let position = |x| o.iter().position(|&v| v == x).unwrap();
    if extra
        .iter()
        .any(|&(a, z, s)| matches!(s, V) && position(a) >= position(z))
    {
        return false;
    }
    let (lo, hi) = c.correction.unwrap();
    let mut edges = vec![(0, 1, i32::from(hi)), (1, 0, -i32::from(lo))];
    for k in 1..3 {
        edges.extend([(k, k + 1, bounds[k - 1]), (k + 1, k, bounds[k - 1])]);
    }
    for i in 0..5 {
        let base = if i < 3 { i + 1 } else { 0 };
        let d = i32::from(c.display[i]);
        let r = i32::from(c.error[i]);
        edges.extend([(base, 4 + i, d + r), (4 + i, base, r - d)]);
    }
    for pair in o.windows(2) {
        edges.push((4 + pair[1], 4 + pair[0], 0));
    }
    let mut dist = [0i32; 9];
    for _ in 0..9 {
        let mut changed = false;
        for &(a, z, k) in &edges {
            if dist[z] > dist[a] + k {
                dist[z] = dist[a] + k;
                changed = true;
            }
        }
        if !changed {
            return true;
        }
    }
    false
}

#[test]
fn compare_drift_bounds_to_concrete_replay() {
    fn gen56(o: &mut Order, i: usize, v: &mut Vec<Order>) {
        if i == 5 {
            v.push(*o);
            return;
        }
        for j in i..5 {
            o.swap(i, j);
            gen56(o, i + 1, v);
            o.swap(i, j);
        }
    }
    let mut orders = vec![];
    gen56(&mut [H, T, N, F1_END, F2_END], 0, &mut orders);
    assert_eq!(orders.len(), 120);
    trial(|log| {
        let p = partial(log, 1, false);
        let truth: Vec<_> = orders
            .iter()
            .map(|&o| (o, [replay47(&p, o, 0), replay47(&p, o, 1)]))
            .collect();
        let mut counts = [[[0usize; 4]; 2]; 4];
        let mut improvements = [[0usize; 2]; 4];
        for start in [(0, 0), (-1, 1), (2, 5)] {
            for noise in 0..=1 {
                for f1 in [4, 8] {
                    for f2 in [7, 10, 13] {
                        let c = sample56(start, f1, f2, noise);
                        let constraints: [&[Edge]; 4] = [
                            &[],
                            &[(T, F1_END, V)],
                            &[(F1_END, T, V)],
                            &[(T, F1_END, V), (F2_END, N, V)],
                        ];
                        let mut prev = [0u128; 4];
                        for b in 0..=3 {
                            let baseline = assess56(c, Some(b), &[]);
                            for (kind, &extra) in constraints.iter().enumerate() {
                                let mut mask = 0u128;
                                let valid: Vec<_> = truth
                                    .iter()
                                    .enumerate()
                                    .filter_map(|(k, &(o, results))| {
                                        if !possible56(c, b, extra, o) {
                                            return None;
                                        }
                                        mask |= 1u128 << k;
                                        Some((o, results))
                                    })
                                    .collect();
                                // A wider drift allowance cannot remove a feasible order.
                                assert_eq!(prev[kind] & !mask, 0);
                                prev[kind] = mask;
                                let observed = assess56(c, Some(b), extra);
                                for i in 0..2 {
                                    assert_eq!(observed[i], reference(&valid, i));
                                    if b == 0 {
                                        assert_eq!(observed[i], judge(c, extra, i));
                                    }
                                    if kind == 0 {
                                        counts[b as usize][i][match observed[i] {
                                            Pass => 0,
                                            Mixed => 1,
                                            GapOnly => 2,
                                            Conflict => 3,
                                            Insufficient => unreachable!(),
                                        }] += 1;
                                    } else if kind < 3
                                        && baseline[i] == Mixed
                                        && matches!(observed[i], Pass | GapOnly)
                                    {
                                        improvements[b as usize][i] += 1;
                                    }
                                }
                                let tag = |v: Outcome54| match v {
                                    Pass => "pass",
                                    GapOnly => "gap",
                                    Mixed => "mixed",
                                    Conflict => "conflict",
                                    Insufficient => "unknown",
                                };
                                println!(
                                    "DRIFT56,{},{},{noise},{f1},{f2},{b},{kind},{},{},{}",
                                    start.0,
                                    start.1,
                                    valid.len(),
                                    tag(observed[0]),
                                    tag(observed[1])
                                );
                            }
                        }
                    }
                }
            }
        }
        println!("SUM56 {counts:?} resolved={improvements:?}");
        off(p.window)
    });
}

#[path = "uneven.rs"]
mod uneven;
