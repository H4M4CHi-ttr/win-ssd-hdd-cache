//! The only additional evidence is the projection onto H, T, N.
//! Complete orders are offline witnesses; neither terminal is in the key.
use super::*;
use std::collections::BTreeSet;

fn name92(o: Order) -> String {
    o.iter().map(|&x| ['H', 'T', 'N', '1', '2'][x]).collect()
}
fn key92(o: Order) -> String {
    name92(o).chars().filter(|x| x.is_alphabetic()).collect()
}
fn class92(v: impl Iterator<Item = u8>) -> usize {
    let mut decided = false;
    let mut held = false;
    for bits in v {
        assert!((1..=3).contains(&bits));
        held |= bits == 3;
        decided |= bits != 3;
    }
    match (decided, held) {
        (true, false) => 0,
        (true, true) => 1,
        (false, true) => 2,
        _ => unreachable!(),
    }
}
pub(super) fn verify(oracle: &[(Order, [bool; 2])]) {
    let mut stats = [[0usize; 17]; 3];
    let mut seen = BTreeSet::new();
    for line in include_str!("../../fixtures/membership91.csv")
        .lines()
        .skip(1)
    {
        let f: Vec<_> = line.split(',').collect();
        let ticks: [i32; 5] = std::array::from_fn(|j| f[j].parse().unwrap());
        let num = |j: usize| f[j].parse::<usize>().unwrap();
        let (lost, visible, m, answers) = (num(5), num(6), num(7), num(8));
        assert!(seen.insert((ticks, lost, visible, m, answers)));
        let a = &mut stats[[8, 16, 32].iter().position(|&b| b == m).unwrap()];
        let mut signatures = BTreeMap::<usize, Vec<(Order, u8)>>::new();
        let mut observable = BTreeMap::<String, u8>::new();
        for cut in 1..=4 {
            for &(o, result) in oracle {
                let sig = world(cut - 1, o, 0, result[0]).sig;
                if sig & !lost != visible || sig & (56 ^ m) != answers {
                    continue;
                }
                if ![&INDEX[..cut], &INDEX[cut..]].iter().all(|g| {
                    o.iter()
                        .filter(|x| g.contains(x))
                        .map(|&x| ticks[x])
                        .is_sorted()
                }) {
                    continue;
                }
                let label = if result[0] { 1 } else { 2 };
                signatures.entry(sig).or_default().push((o, label));
                *observable.entry(key92(o)).or_default() |= label;
            }
        }
        // Cross-check projection completeness against the direct constraints.
        let direct = Input {
            ticks,
            target: 0,
            lost: (lost & 7) | m,
            visible: visible | answers,
            cuts: 15,
        }
        .derive()
        .unwrap();
        assert_eq!(
            signatures.keys().copied().collect::<Vec<_>>(),
            direct.iter().map(|r| r.0).collect::<Vec<_>>()
        );
        for (s, v) in direct {
            assert!(signatures[&s].iter().all(|r| r.1 == v));
        }
        if f[12].is_empty() {
            continue;
        }
        let record = class92(observable.values().copied());
        a[3 + record] += 1;
        let mut summary = vec![];
        for (order, &v) in &observable {
            a[6 + v as usize - 1] += 1;
            summary.push(format!("{order}={v}"));
        }
        for pair in f[12].split('|') {
            let (left, right) = pair.split_once('/').unwrap();
            let pass = left.parse::<usize>().unwrap();
            let gap = right.parse::<usize>().unwrap();
            assert_eq!(pass ^ gap, m);
            let mut local = BTreeMap::<String, u8>::new();
            for s in [pass, gap] {
                for &(o, v) in &signatures[&s] {
                    assert_eq!(v, if s == pass { 1 } else { 2 });
                    *local.entry(key92(o)).or_default() |= v;
                }
            }
            let mut same = 0;
            let mut diff = 0;
            let mut equal = None;
            let mut separated = None;
            for &(p, _) in &signatures[&pass] {
                for &(g, _) in &signatures[&gap] {
                    if key92(p) == key92(g) {
                        same += 1;
                        equal.get_or_insert((p, g));
                    } else {
                        diff += 1;
                        separated.get_or_insert((p, g));
                    }
                }
            }
            let kind = class92(local.values().copied());
            assert_eq!(same == 0, kind == 0);
            a[kind] += 1;
            a[9] += same;
            a[10] += diff;
            a[11 + if same == 0 {
                0
            } else if diff > 0 {
                1
            } else {
                2
            }] += 1;
            for (&v, k) in local.values().zip(local.keys()) {
                assert_eq!(observable[k] & v, v);
                a[14 + v as usize - 1] += 1;
            }
            let fmt = |w: Option<(Order, Order)>| {
                w.map_or(String::new(), |(p, g)| {
                    format!("{}/{}", name92(p), name92(g))
                })
            };
            let [h, t, n, x, y] = ticks;
            let desc = local
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join("|");
            println!(
                "ORD92,{h},{t},{n},{x},{y},{lost},{visible},{m},{answers},{pass},{gap},{same},{diff},{},{},{desc},{}",
                fmt(equal),
                fmt(separated),
                summary.join("|")
            );
        }
    }
    assert_eq!(seen.len(), 725);
    later93::verify(oracle);
    for (j, a) in stats.iter().enumerate() {
        assert_eq!(a[..3].iter().sum::<usize>(), [640, 176, 218][j]);
        assert_eq!(a[3..6].iter().sum::<usize>(), [435, 110, 145][j]);
        println!("SUM92 missing={} {a:?}", 8 << j);
    }
}

#[path = "later93.rs"]
mod later93;
