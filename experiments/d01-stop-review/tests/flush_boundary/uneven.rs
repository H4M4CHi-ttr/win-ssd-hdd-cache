//! Synthetic timestamps only. Elapsed time here is measured in displayed
//! persistence-clock ticks. Rate k/4 bounds correction change per such tick.
//! All computations use quarter-ticks, never truncating a segment's budget.
use super::*;

fn uneven(t: i16, n: i16, margin: i16, noise: u8) -> Case55 {
    Case55 {
        display: [0, t, n, t, n + margin],
        correction: Some((0, 0)),
        error: [noise; 5],
    }
}
fn decide(c: Case55, rate: Option<u8>, extra: &[Edge]) -> [Outcome54; 2] {
    let (Some((lo, hi)), Some(k)) = (c.correction, rate) else {
        return [Insufficient; 2];
    };
    if lo > hi {
        return [Conflict; 2];
    }
    let x = c.display.map(i32::from);
    let dt = [x[T] - x[H], x[N] - x[T]];
    if k >= 4 || dt.iter().any(|&v| v < 0) {
        return [Insufficient; 2];
    }
    let [a, b] = dt.map(|d| d * i32::from(k));
    // This enumerator is a small-fixture oracle, not a production clock.
    if a > 32 || b > 32 || i32::from(hi) - i32::from(lo) > 4 {
        return [Insufficient; 2];
    }
    let mut outcomes = [0u8; 2];
    for h in i32::from(lo) * 4..=i32::from(hi) * 4 {
        for t in h - a..=h + a {
            for n in t - b..=t + b {
                let offsets = [h, t, n, 0, 0];
                let center = |j: usize| 4 * x[j] + offsets[j];
                let mut e = build([0; 5], extra);
                for i in 0..5 {
                    for j in 0..5 {
                        if center(i) + 4 * i32::from(c.error[i])
                            < center(j) - 4 * i32::from(c.error[j])
                        {
                            e.before[i] |= 1 << j;
                        }
                    }
                }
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
    outcomes.map(|m| match m {
        0 => Conflict,
        1 => Pass,
        2 => GapOnly,
        _ => Mixed,
    })
}

#[test]
fn rounding_each_interval_inward_hides_a_possible_gap() {
    let steps = [3, 5];
    let truncated: i32 = steps.iter().map(|d| d / 4).sum();
    assert!(8 + truncated < 10);
    assert_eq!(decide(uneven(3, 8, 2, 0), Some(1), &[])[1], Mixed);
    assert_eq!(
        exact([H, T, F1_END, F2_END, N], 1),
        Check::Missing(vec![versions(1)[N]])
    );
    assert_eq!(exact([H, T, F1_END, N, F2_END], 1), Check::Covered);
}

#[test]
fn elapsed_time_and_anchor_boundaries() {
    for (margin, short, anchor) in [(2, Pass, (T, F1_END, V)), (-2, GapOnly, (F1_END, T, V))] {
        for n in [7, 8, 9] {
            assert_eq!(
                decide(uneven(3, n, margin, 0), Some(1), &[])[1],
                if n < 8 { short } else { Mixed }
            );
        }
        // With a verified directional anchor at T, only the final
        // interval can extend uncertainty in the adverse direction.
        for last in [7, 8, 9] {
            let c = uneven(3, 3 + last, margin, 0);
            assert_eq!(decide(c, Some(1), &[])[1], Mixed);
            assert_eq!(
                decide(c, Some(1), &[anchor])[1],
                if last < 8 { short } else { Mixed }
            );
            for s in [Source::Delivery, Source::OtherSession] {
                assert_eq!(decide(c, Some(1), &[(anchor.0, anchor.1, s)])[1], Mixed);
            }
        }
    }
    let c = uneven(3, 10, 2, 0);
    assert_eq!(
        decide(c, Some(1), &[(T, F1_END, V), (F2_END, N, V)]),
        [Conflict; 2]
    );
    assert_eq!(decide(c, None, &[]), [Insufficient; 2]);
    assert_eq!(
        decide(
            Case55 {
                correction: None,
                ..c
            },
            Some(1),
            &[]
        ),
        [Insufficient; 2]
    );
    assert_eq!(decide(uneven(3, 7, 2, 1), Some(1), &[])[1], Mixed);
}

// Independently check each concrete order using the previous difference
// constraint solver, scaling the bounds and the time variables by four.
fn fits(c: Case55, k: u8, extra: &[Edge], o: Order) -> bool {
    let mut scaled = c;
    scaled.display = c.display.map(|x| x.checked_mul(4).unwrap());
    scaled.error = c.error.map(|x| x.checked_mul(4).unwrap());
    scaled.correction = c.correction.map(|(a, b)| (4 * a, 4 * b));
    let mut bounds = [0; 2];
    for (j, bound) in bounds.iter_mut().enumerate() {
        *bound = (i32::from(c.display[j + 1]) - i32::from(c.display[j])) * i32::from(k);
    }
    possible_steps(scaled, bounds, extra, o)
}

#[test]
fn all_elapsed_bounds_match_feasible_histories() {
    fn generate(o: &mut Order, n: usize, out: &mut Vec<Order>) {
        if n == 5 {
            out.push(*o);
            return;
        }
        for j in n..5 {
            o.swap(n, j);
            generate(o, n + 1, out);
            o.swap(n, j);
        }
    }
    let mut orders = Vec::new();
    generate(&mut [H, T, N, F1_END, F2_END], 0, &mut orders);
    assert_eq!(orders.len(), 120);
    trial(|log| {
        let p = partial(log, 1, false);
        let truth: Vec<_> = orders
            .iter()
            .map(|&o| (o, [replay47(&p, o, 0), replay47(&p, o, 1)]))
            .collect();
        let mut total = 0;
        let tags = |v| match v {
            Pass => "pass",
            Mixed => "mixed",
            GapOnly => "gap",
            Conflict => "conflict",
            Insufficient => "unknown",
        };
        for first in [1, 3, 5] {
            for last in [2, 4, 5, 7, 8, 9] {
                if first == last {
                    continue;
                }
                for margin in [-2, 2] {
                    for noise in [0, 1] {
                        let c = uneven(first, first + last, margin, noise);
                        let constraints: [&[Edge]; 3] = [&[], &[(T, F1_END, V)], &[(F1_END, T, V)]];
                        for (kind, &extra) in constraints.iter().enumerate() {
                            let mut previous = 0u128;
                            for k in 0..=2 {
                                let mut bits = 0u128;
                                let valid: Vec<_> = truth
                                    .iter()
                                    .enumerate()
                                    .filter_map(|(i, &(o, results))| {
                                        if !fits(c, k, extra, o) {
                                            return None;
                                        }
                                        bits |= 1u128 << i;
                                        Some((o, results))
                                    })
                                    .collect();
                                assert_eq!(previous & !bits, 0);
                                previous = bits;
                                let got = decide(c, Some(k), extra);
                                for (i, &value) in got.iter().enumerate() {
                                    assert_eq!(value, reference(&valid, i));
                                    if k == 0 {
                                        assert_eq!(value, judge(c, extra, i));
                                    }
                                }
                                println!(
                                    "UNEQUAL57,{first},{last},{margin},{noise},{kind},{k},{},{},{}",
                                    valid.len(),
                                    tags(got[0]),
                                    tags(got[1])
                                );
                                total += 1;
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(total, 612);
        off(p.window)
    });
}

#[path = "discontinuous.rs"]
mod discontinuous;
