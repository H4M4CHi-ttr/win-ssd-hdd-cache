//! Synthetic integer ticks only. H,T,N share one correction relative to
//! the F1/F2 clock. Local residual bounds include timestamp quantization.
//! A shared tick leaves either strict order possible within that tick.
use super::*;

#[derive(Clone, Copy)]
struct Case55 {
    display: [i16; 5],
    correction: Option<(i16, i16)>,
    error: [u8; 5],
}
fn example(lo: i16, hi: i16) -> Case55 {
    Case55 {
        display: [0, 1, 10, 6, 11],
        correction: Some((lo, hi)),
        error: [0; 5],
    }
}
fn interval(c: Case55, event: usize, delta: i16) -> (i32, i32) {
    let center = i32::from(c.display[event]) + if event <= N { i32::from(delta) } else { 0 };
    let r = i32::from(c.error[event]);
    (center - r, center + r)
}
fn judge(c: Case55, relations: &[(usize, usize, Source)], i: usize) -> Outcome54 {
    let Some((lo, hi)) = c.correction else {
        return Insufficient;
    };
    if lo > hi {
        return Conflict;
    }
    let mut pass = false;
    let mut gap = false;
    for delta in lo..=hi {
        let mut e = build([0; 5], relations);
        for a in 0..5 {
            for b in 0..5 {
                // Strict separation only. Never break ties by event index.
                if interval(c, a, delta).1 < interval(c, b, delta).0 {
                    e.before[a] |= 1 << b;
                }
            }
        }
        match verdict(e, i) {
            Pass => pass = true,
            GapOnly => gap = true,
            Mixed => return Mixed,
            Conflict => continue,
            Insufficient => return Insufficient,
        }
        if pass && gap {
            return Mixed;
        }
    }
    match (pass, gap) {
        (true, false) => Pass,
        (false, true) => GapOnly,
        _ => Conflict,
    }
}

#[test]
fn displayed_order_is_not_a_proof() {
    let c = example(0, 2);
    assert_eq!(verdict(build([0, 1, 10, 6, 11], &[]), 1), Pass);
    assert_eq!(judge(c, &[], 1), Mixed);
    assert_eq!(judge(c, &[], 0), Pass);
    assert_eq!(judge(example(0, 0), &[], 1), Pass);
    assert_eq!(judge(example(2, 2), &[], 1), GapOnly);
    assert_eq!(judge(example(1, 1), &[], 1), Mixed);
    assert_eq!(judge(example(0, 1), &[], 1), Mixed);
    assert_eq!(judge(example(1, 2), &[], 1), Mixed);
    assert_eq!(
        judge(
            Case55 {
                correction: None,
                ..c
            },
            &[],
            1
        ),
        Insufficient
    );
    assert_eq!(judge(example(2, 1), &[], 1), Conflict);
}
#[test]
fn strict_separation_and_common_offset_constraint() {
    let mut c = example(0, 0);
    c.error[N] = 1;
    c.error[F2_END] = 1;
    for (f2, expected) in [
        (13, Pass),
        (12, Mixed),
        (11, Mixed),
        (8, Mixed),
        (7, GapOnly),
    ] {
        c.display[F2_END] = f2;
        assert_eq!(judge(c, &[], 1), expected);
    }
    // The individual H/N envelopes overlap the terminals. The independently
    // observed H before F1 constrains their single common offset to zero.
    let shared = Case55 {
        display: [9, 1, 10, 9, 12],
        ..example(0, 4)
    };
    assert_eq!(judge(shared, &[], 1), Mixed);
    assert_eq!(judge(shared, &[(H, F1_END, Source::Verified)], 1), Pass);
    for source in [Source::Delivery, Source::OtherSession] {
        assert_eq!(judge(shared, &[(H, F1_END, source)], 1), Mixed);
    }
    assert_eq!(
        judge(
            shared,
            &[(H, F1_END, Source::Verified), (F2_END, N, Source::Verified)],
            1
        ),
        Conflict
    );
}

// Independent oracle enumerates candidate strict histories. For each one,
// choose the earliest feasible tick in order. Equal assigned ticks can be
// refined in either direction. The same offset must work for all events.
fn feasible(c: Case55, o: Order, extra: &[(usize, usize, Source)]) -> bool {
    let (lo, hi) = c.correction.unwrap();
    let pos = |x| o.iter().position(|&e| e == x).unwrap();
    if extra
        .iter()
        .any(|&(a, b, source)| matches!(source, Source::Verified) && pos(a) >= pos(b))
    {
        return false;
    }
    (lo..=hi).any(|d| {
        let mut current = i32::MIN;
        for x in o {
            let center = c.display[x] as i32 + if [H, T, N].contains(&x) { d as i32 } else { 0 };
            current = current.max(center - c.error[x] as i32);
            if current > center + c.error[x] as i32 {
                return false;
            }
        }
        true
    })
}

#[test]
fn bounded_clock_sweep_matches_concrete_replay() {
    fn generate(a: &mut Order, n: usize, out: &mut Vec<Order>) {
        if n == 5 {
            out.push(*a);
            return;
        }
        for j in n..5 {
            a.swap(n, j);
            generate(a, n + 1, out);
            a.swap(n, j);
        }
    }
    let mut orders = vec![];
    generate(&mut [H, T, N, F1_END, F2_END], 0, &mut orders);
    assert_eq!(orders.len(), 120);
    trial(|log| {
        let p = partial(log, 1, false);
        let truth: Vec<_> = orders
            .into_iter()
            .map(|o| (o, [replay47(&p, o, 0), replay47(&p, o, 1)]))
            .collect();
        let mut counts = [[0usize; 4]; 2];
        let mut compared = 0;
        for center in -2..=2 {
            for radius in 0..=2 {
                for noise in [0, 1] {
                    for f2 in 7..=13 {
                        let mut c = example(center - radius, center + radius);
                        c.error = [noise; 5];
                        c.display[F2_END] = f2;
                        for extra in [
                            &[][..],
                            &[(N, F2_END, Source::Verified)],
                            &[(F2_END, N, Source::Verified)],
                        ] {
                            let valid: Vec<_> = truth
                                .iter()
                                .copied()
                                .filter(|(o, _)| feasible(c, *o, extra))
                                .collect();
                            for (i, tally) in counts.iter_mut().enumerate() {
                                let got = judge(c, extra, i);
                                assert_eq!(got, reference(&valid, i));
                                tally[match got {
                                    Pass => 0,
                                    Mixed => 1,
                                    GapOnly => 2,
                                    Conflict => 3,
                                    Insufficient => unreachable!(),
                                }] += 1;
                            }
                            compared += 1;
                        }
                    }
                }
            }
        }
        assert_eq!(compared, 630);
        println!("CLOCK55 pass/mixed/gap_only/conflict {counts:?}");
        off(p.window)
    });
}

#[path = "drift.rs"]
mod drift;
