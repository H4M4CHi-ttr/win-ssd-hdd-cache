//! Compare the same visible answers. The unknown-cut branch never receives
//! the fixture's cut mask. No extra questions or tree re-selection.
use super::*;

fn orders73(a: &mut Order, i: usize, out: &mut Vec<Order>) {
    if i == a.len() {
        out.push(*a);
        return;
    }
    for j in i..a.len() {
        a.swap(i, j);
        orders73(a, i + 1, out);
        a.swap(i, j);
    }
}

fn join(v: [u8; 4], mask: u8) -> u8 {
    (0..4)
        .filter(|&k| mask & (1 << k) != 0)
        .fold(0, |a, k| a | v[k])
}

#[test]
fn four_positions_same_observations() {
    let mut readings: BTreeMap<([i32; 5], usize), Vec<u8>> = BTreeMap::new();
    for line in include_str!("../../fixtures/minimum-partial.csv")
        .lines()
        .skip(1)
    {
        let mut f = line.split(',');
        let ticks = std::array::from_fn(|_| f.next().unwrap().parse().unwrap());
        let mask = f.next().unwrap().parse::<u8>().unwrap();
        let target = match f.next().unwrap() {
            "F1" => 0,
            "F2" => 1,
            _ => unreachable!(),
        };
        readings.entry((ticks, target)).or_default().push(mask);
    }
    assert_eq!(readings.values().map(Vec::len).sum::<usize>(), 9313);
    let mut stats = [[0usize; 10]; 2];
    let mut examples = [false; 2];
    let mut audit = cut_resolution::Audit::default();
    trial(|log| {
        let p = partial(log, 1, false);
        let mut orders = vec![];
        orders73(&mut [H, T, N, F1_END, F2_END], 0, &mut orders);
        assert_eq!(orders.len(), 120);
        let oracle: Vec<_> = orders
            .iter()
            .map(|&o| (o, [replay47(&p, o, 0), replay47(&p, o, 1)]))
            .collect();
        persistence92::verify(&oracle);
        for (&(ticks, target), masks) in &readings {
            let base = Input {
                ticks,
                target,
                cuts: 15,
                lost: 63,
                visible: 0,
            };
            let rows = base.derive().unwrap();
            let mut reference = BTreeMap::new();
            for cut in 1..=4 {
                for &(o, answers) in &oracle {
                    if [&INDEX[..cut], &INDEX[cut..]].iter().all(|g| {
                        o.iter()
                            .filter(|x| g.contains(x))
                            .map(|&x| ticks[x])
                            .is_sorted()
                    }) {
                        let sig = world(cut - 1, o, target, answers[target]).sig;
                        let label = if answers[target] { 1 } else { 2 };
                        if let Some(old) = reference.insert(sig, label) {
                            assert_eq!(old, label);
                        }
                    }
                }
            }
            assert_eq!(rows, reference.into_iter().collect::<Rows>());
            let a = &mut stats[target];
            for lost in 1usize..63 {
                if lost & 7 == 0 || lost & 56 == 0 {
                    continue;
                }
                let mut buckets = [[0u8; 4]; 64];
                for &(sig, v) in &rows {
                    buckets[sig & !lost][(sig & 7).count_ones() as usize] |= v;
                }
                for (visible, by_cut) in buckets.into_iter().enumerate() {
                    let full = join(by_cut, 15);
                    if full == 0 {
                        continue;
                    }
                    let projected = Input {
                        lost,
                        visible,
                        ..base
                    }
                    .derive()
                    .unwrap();
                    assert_eq!(outcome(&projected, 0, 0), full);
                    a[full as usize - 1] += 1;
                    audit.add(
                        Input {
                            lost,
                            visible,
                            ..base
                        },
                        by_cut,
                    );
                    for (k, v) in by_cut.into_iter().enumerate() {
                        if v == 0 {
                            continue;
                        } // incompatible, not a hold or success
                        assert_eq!(v & full, v);
                        match (v, full) {
                            (1, 1) | (2, 2) | (3, 3) => a[2 + v as usize] += 1,
                            (1, 3) | (2, 3) => {
                                a[5 + v as usize] += 1;
                                let opposite = projected.iter().find(|&&(_, r)| r != v).unwrap();
                                let same = projected
                                    .iter()
                                    .find(|&&(s, _)| (s & 7).count_ones() as usize == k)
                                    .unwrap();
                                if !examples[v as usize - 1] {
                                    println!(
                                        "PAIR73 F{} ticks={ticks:?} lost={lost} visible={visible} cut={} {same:?} vs {opposite:?}",
                                        target + 1,
                                        k + 1
                                    );
                                    examples[v as usize - 1] = true;
                                }
                            }
                            _ => panic!("widening reversed or invented a conclusion"),
                        }
                    }
                    for &mask in masks {
                        let v = join(by_cut, mask);
                        if v == 0 {
                            continue;
                        }
                        assert_eq!(v & full, v);
                        if v == 3 {
                            assert_eq!(full, 3);
                            a[8] += 1;
                        }
                        if v != 3 && full == 3 {
                            a[9] += 1;
                        }
                    }
                }
            }
        }
        off(p.window)
    });
    assert!(examples.into_iter().all(|x| x));
    audit.report(&stats);
    for (i, a) in stats.iter().enumerate() {
        assert_eq!(a[8], [334471, 163058][i]);
        assert!(a[6] > 0 && a[7] > 0);
        println!(
            "ALL73,F{},{}",
            i + 1,
            a.iter()
                .map(|x| x.to_string())
                .collect::<Vec<_>>()
                .join(",")
        );
    }
}

#[test]
fn disagreement_and_contradiction_are_never_success() {
    assert_eq!(join([1, 2, 0, 0], 15), 3);
    assert_eq!(join([1, 3, 1, 0], 15), 3);
    assert_eq!(join([0; 4], 15), 0);
    assert_eq!(join([2, 0, 2, 0], 15), 2);
    assert_eq!(join([1, 0, 1, 0], 15), 1);
}

#[path = "cut_resolution.rs"]
mod cut_resolution;

#[path = "persistence92.rs"]
mod persistence92;
