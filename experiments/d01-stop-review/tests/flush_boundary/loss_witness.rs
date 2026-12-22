//! Fixed comparisons sufficient for all observable branches, plus the
//! smaller conditional problem after the surviving observations are known.
use super::*;
use std::collections::BTreeSet;

#[derive(Clone, Copy)]
struct World {
    sig: usize,
    answer: u8,
    order: Order,
}
fn describe(w: World) -> String {
    let mut text: String = w
        .order
        .iter()
        .map(|&i| ['H', 'T', 'N', '1', '2'][i])
        .collect();
    text.push(':');
    text.push_str(["GG", "PG", "GP", "PP"][w.answer as usize]);
    text
}

// Which missing comparisons would have to be obtained, given all retained?
// Empty set of additional observations and no possible world are distinct.
fn choices(rows: &[World], retained: usize, allowed: usize, target: u8) -> Vec<usize> {
    assert!(!rows.is_empty());
    let mut pairs = 0u64;
    for (i, a) in rows.iter().enumerate() {
        for b in &rows[..i] {
            if (a.answer ^ b.answer) & target != 0 {
                pairs |= 1u64 << (a.sig ^ b.sig);
            }
        }
    }
    let mut result = vec![];
    let mut min = 7;
    for add in 0usize..64 {
        if add & !allowed != 0 || add.count_ones() > min {
            continue;
        }
        let known = retained | add;
        let separates = (0..64).all(|d| pairs & (1u64 << d) == 0 || d & known != 0);
        let mut buckets = [0u8; 64];
        for w in rows {
            buckets[w.sig & known] |= 1 << (w.answer & target);
        }
        assert_eq!(separates, buckets.iter().all(|v| v.count_ones() <= 1));
        if separates {
            if add.count_ones() < min {
                result.clear();
                min = add.count_ones();
            }
            result.push(add);
        }
    }
    result
}

fn labels(sets: &[usize]) -> String {
    sets.iter()
        .map(|&s| if s == 0 { "none".into() } else { label(s) })
        .collect::<Vec<_>>()
        .join("|")
}

fn witness(group: &[World], flag: u8) -> String {
    let mut pair = None;
    for &p in group.iter().filter(|w| w.answer & flag != 0) {
        for &g in group.iter().filter(|w| w.answer & flag == 0) {
            let d = p.sig ^ g.sig;
            let score = (
                d.count_ones(),
                (p.answer ^ g.answer).count_ones(),
                signature49(p.order).1 != signature49(g.order).1,
            );
            if pair.is_none_or(|(best, _, _)| score < best) {
                pair = Some((score, p, g));
            }
        }
    }
    if let Some((_, p, g)) = pair {
        assert!(matches!(
            exact(p.order, flag.trailing_zeros() as usize),
            Check::Covered
        ));
        assert!(matches!(
            exact(g.order, flag.trailing_zeros() as usize),
            Check::Missing(_)
        ));
        format!("{} / {}", describe(p), describe(g))
    } else {
        String::new()
    }
}

#[test]
fn one_missing_bit_can_hide_opposite_results() {
    let a = [T, H, F1_END, N, F2_END];
    let b = [T, F1_END, H, N, F2_END];
    assert_eq!(signature49(a).0 ^ signature49(b).0, 1);
    assert_eq!(exact(a, 0), Check::Covered);
    assert_eq!(exact(b, 0), Check::Missing(vec![versions(1)[H]]));
    assert_eq!(exact(a, 1), Check::Covered);
    assert_eq!(exact(b, 1), Check::Covered);
}

#[test]
fn minimum_recovery_and_witnesses() {
    let mut orders = Vec::new();
    fn permute(o: &mut Order, k: usize, all: &mut Vec<Order>) {
        if k == 5 {
            all.push(*o);
            return;
        }
        for j in k..5 {
            o.swap(k, j);
            permute(o, k + 1, all);
            o.swap(k, j);
        }
    }
    permute(&mut [H, T, N, F1_END, F2_END], 0, &mut orders);
    trial(|log| {
        let p = partial(log, 1, false);
        let worlds: Vec<_> = orders
            .into_iter()
            .map(|order| {
                let sig = signature49(order).0;
                let mut answer = 0;
                for f in 0..2 {
                    let pass = replay47(&p, order, f);
                    assert_eq!(pass, exact(order, f) == Check::Covered);
                    answer |= u8::from(pass) << f;
                }
                World { sig, answer, order }
            })
            .collect();
        let mut seen = BTreeSet::new();
        let mut totals = [0usize; 7];
        let mut conditional = [0usize; 7];
        for row in include_str!("../../fixtures/loss-patterns.csv")
            .lines()
            .skip(1)
        {
            let cols: Vec<_> = row.split(',').collect();
            let num = |k: usize| cols[k].parse::<usize>().unwrap();
            let (t, b, lost) = (num(0), num(1), num(4));
            assert!(seen.insert((t, b, lost)));
            let keep = 63 ^ lost;
            let rows: Vec<World> = worlds
                .iter()
                .copied()
                .filter(|w| eligible(w.sig, signature49(w.order).1, (t, b)))
                .collect();
            assert_eq!(rows.len(), num(8));
            let available = choices(&rows, 0, keep, 3);
            let add = choices(&rows, keep, lost, 3);
            let n = add[0].count_ones() as usize;
            assert_eq!(n == 0, !available.is_empty());
            totals[n] += 1;
            let mut groups: BTreeMap<usize, Vec<World>> = BTreeMap::new();
            for w in rows {
                groups.entry(w.sig & keep).or_default().push(w);
            }
            let mut counts = [0usize; 9];
            let mut held = 0;
            for (value, group) in &groups {
                assert!(group.iter().all(|w| w.sig & keep == *value));
                let fixed = choices(group, 0, lost, 3);
                let count = fixed[0].count_ones() as usize;
                conditional[count] += 1;
                let a = witness(group, 1);
                let z = witness(group, 2);
                let state = |flag: u8| match group
                    .iter()
                    .fold(0u8, |v, w| v | if w.answer & flag != 0 { 1 } else { 2 })
                {
                    1 => 0usize,
                    2 => 1,
                    _ => 2,
                };
                let (f1, f2) = (state(1), state(2));
                assert_eq!((!a.is_empty(), !z.is_empty()), (f1 == 2, f2 == 2));
                counts[f1 * 3 + f2] += group.len();
                assert_eq!(count == 0, a.is_empty() && z.is_empty());
                if count > 0 {
                    held += 1;
                    let one = choices(group, 0, lost, 1);
                    let two = choices(group, 0, lost, 2);
                    println!(
                        "PAIR53,{t},{b},{lost},{value},{},{count},{},{},{},{a},{z}",
                        group.len(),
                        labels(&fixed),
                        labels(&one),
                        labels(&two)
                    );
                }
            }
            for (i, &count) in counts.iter().enumerate() {
                assert_eq!(count, num(12 + i));
            }
            assert_eq!(held == 0, n == 0);
            println!(
                "MIN53,{t},{b},{lost},{},{n},{},{},{held}",
                labels(&available),
                labels(&add),
                groups.len()
            );
        }
        assert_eq!(seen.len(), 12800);
        println!("SUMMARY53 fixed={totals:?} conditional={conditional:?}");
        off(p.window)
    });
}
