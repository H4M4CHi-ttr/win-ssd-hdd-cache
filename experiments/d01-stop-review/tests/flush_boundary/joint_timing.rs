//! One shared world per row, two distinct FLUSH predicates and cut points.
use super::*;
use std::collections::BTreeMap;
const KEYS: [&str; 6] = ["H1", "H2", "T1", "T2", "N1", "N2"];
fn label(m: usize) -> String {
    (0..6)
        .filter(|k| m & (1 << k) != 0)
        .map(|k| KEYS[k])
        .collect::<Vec<_>>()
        .join("+")
}
fn signature49(o: Order) -> (usize, usize) {
    let pos = |x| o.iter().position(|&a| a == x).unwrap();
    let sig = (0..6).fold(0, |s, k| {
        s | ((pos(k / 2) < pos(F1_END + k % 2)) as usize) << k
    });
    (sig, if pos(F1_END) < pos(F2_END) { 1 } else { 2 })
}
fn eligible(sig: usize, terminal: usize, key: (usize, usize)) -> bool {
    (key.0 == 0 || terminal == key.0)
        && (0..6).all(|k| match key.1 >> (2 * k) & 3 {
            0 => true,
            1 => sig & (1 << k) != 0,
            2 => sig & (1 << k) == 0,
            _ => false,
        })
}

#[test]
fn same_head_record_does_not_imply_same_result() {
    for (order, first, second) in [
        ([T, N, F1_END, H, F2_END], false, true),
        ([T, N, F2_END, H, F1_END], true, false),
        ([T, N, H, F1_END, F2_END], true, true),
        ([T, N, F1_END, F2_END, H], false, false),
    ] {
        assert_eq!(exact(order, 0) == Check::Covered, first);
        assert_eq!(exact(order, 1) == Check::Covered, second);
    }
}

// Minimize fixed observations, not the number of questions along a lucky path.
// Outcome bit 0 belongs to F1, bit 1 to F2.
fn best(cases: &[(usize, u8)], target: u8) -> Vec<usize> {
    let mut diffs = [false; 64];
    for &(s, a) in cases {
        for &(t, b) in cases {
            if (a ^ b) & target != 0 {
                diffs[s ^ t] = true;
            }
        }
    }
    let mut best = vec![];
    let mut min = 7;
    for mask in 0usize..64 {
        let separates = (0..64).all(|d| !diffs[d] || mask & d != 0);
        let mut groups = [0u8; 64];
        for &(s, o) in cases {
            groups[s & mask] |= 1 << (o & target);
        }
        assert_eq!(separates, groups.iter().all(|g| g.count_ones() <= 1));
        let n = mask.count_ones();
        if separates && n <= min {
            if n < min {
                best.clear();
                min = n;
            }
            best.push(mask);
        }
    }
    assert!(!best.is_empty() && min > 0);
    best
}

#[test]
fn joint_minimal_observations() {
    // Use the saved ledger solely for membership and cross-checks.
    let mut ledger = BTreeMap::new();
    for line in include_str!("../../fixtures/flush-timing.csv")
        .lines()
        .skip(1)
    {
        let row: Vec<_> = line.split(',').collect();
        let number = |col: usize| row[col].parse::<usize>().unwrap();
        let target = match row[0] {
            "F1" => 0,
            "F2" => 1,
            _ => unreachable!(),
        };
        let key = (number(1), number(2));
        let entries = ledger.entry(key).or_insert([None, None]);
        assert!(
            entries[target]
                .replace((number(3), number(4), row[6]))
                .is_none()
        );
    }
    assert_eq!(ledger.len(), 810);
    let mut orders = vec![];
    fn permute(o: &mut Order, n: usize, out: &mut Vec<Order>) {
        if n == 5 {
            out.push(*o);
            return;
        }
        for i in n..5 {
            o.swap(n, i);
            permute(o, n + 1, out);
            o.swap(n, i);
        }
    }
    permute(&mut [H, T, N, F1_END, F2_END], 0, &mut orders);
    trial(|log| {
        let p = partial(log, 1, false);
        let worlds = orders
            .iter()
            .map(|&o| {
                let (s, t) = signature49(o);
                let mut result = 0u8;
                for i in 0..2 {
                    let pass = replay47(&p, o, i);
                    assert_eq!(pass, exact(o, i) == Check::Covered);
                    if pass {
                        result |= 1 << i;
                    }
                }
                (s, t, result)
            })
            .collect::<Vec<_>>();
        let mut count = 0;
        for (key, rows) in ledger {
            let [Some(a), Some(b)] = rows else {
                continue;
            };
            let cases: Vec<_> = worlds
                .iter()
                .filter(|&&(sig, t, _)| eligible(sig, t, key))
                .map(|&(sig, _, r)| (sig, r))
                .collect();
            let mut results = [0; 4];
            for &(_, r) in &cases {
                results[r as usize] += 1;
            }
            for (i, (pass, gap, sets)) in [a, b].into_iter().enumerate() {
                let n = cases.iter().filter(|(_, r)| r & (1 << i) != 0).count();
                assert_eq!((n, cases.len() - n), (pass, gap));
                assert_eq!(
                    best(&cases, 1 << i)
                        .into_iter()
                        .map(label)
                        .collect::<Vec<_>>()
                        .join("|"),
                    sets
                );
            }
            let best3 = best(&cases, 3);
            let size = best3[0].count_ones();
            assert_eq!(best3.len(), 1);
            adaptive::compare(key, &cases, best3[0]);
            let sets = best3.into_iter().map(label).collect::<Vec<_>>().join("|");
            let shared = ["H", "T", "N"]
                .into_iter()
                .filter(|s| a.2.contains(s) && b.2.contains(s))
                .collect::<Vec<_>>()
                .join("+");
            // A single direction may settle both without being a universal set.
            let mut shortcuts = vec![];
            for (k, key_name) in KEYS.iter().enumerate() {
                for before in [true, false] {
                    let outcomes = cases
                        .iter()
                        .filter(|(sig, _)| (sig & (1 << k) != 0) == before)
                        .fold(0u8, |bits, (_, o)| bits | (1 << o));
                    if outcomes.count_ones() == 1 {
                        let name = ["GG", "PG", "GP", "PP"][outcomes.trailing_zeros() as usize];
                        shortcuts.push(format!(
                            "{}{}={}",
                            key_name,
                            if before { "-before" } else { "-after" },
                            name
                        ));
                    }
                }
            }
            println!(
                "PAIR49,{},{},{},{},{},{},{},{},{},{},{},{}",
                key.0,
                key.1,
                a.2,
                b.2,
                size,
                sets,
                shared,
                shortcuts.join("|"),
                results[0],
                results[1],
                results[2],
                results[3]
            );
            count += 1;
        }
        assert_eq!(count, 200);
        off(p.window)
    });
}

#[path = "adaptive.rs"]
mod adaptive;

#[path = "loss_witness.rs"]
mod loss_witness;
