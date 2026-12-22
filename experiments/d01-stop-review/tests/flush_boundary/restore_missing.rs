//! Additional comparisons after fixing the actual available answers.
//! Group identical sets of complete signatures for a compact lookup.
//! Never supply a hidden answer to the decision rule.
use super::*;
use std::collections::BTreeMap;
type Rows = Vec<(usize, u8)>;

fn outcome(rows: &Rows, observed: usize, value: usize) -> u8 {
    rows.iter()
        .filter(|(s, _)| s & observed == value)
        .fold(0, |v, (_, ans)| v | ans)
}

fn minimum(group: &Rows, lost: usize) -> Vec<usize> {
    assert_eq!(outcome(group, 0, 0), 3);
    let mut differences = 0u64;
    for &(x, a) in group {
        for &(y, b) in group {
            if a != b {
                assert_eq!((x ^ y) & !lost, 0);
                differences |= 1u64 << (x ^ y);
            }
        }
    }
    let mut best = 7;
    let mut sets = vec![];
    let mut m = lost;
    loop {
        // No opposite-result pair can agree on all additional observations.
        let mut d = differences;
        let mut separates = true;
        while d != 0 {
            if d.trailing_zeros() as usize & m == 0 {
                separates = false;
                break;
            }
            d &= d - 1;
        }
        let mut buckets = [0u8; 64];
        for &(s, a) in group {
            buckets[s & m] |= a;
        }
        assert_eq!(separates, !buckets.contains(&3));
        if separates {
            let n = m.count_ones();
            if n < best {
                best = n;
                sets.clear();
            }
            if n == best {
                sets.push(m);
            }
        }
        if m == 0 {
            break;
        }
        m = (m - 1) & lost;
    }
    assert!((1..=3).contains(&best));
    sets.sort_unstable();
    sets
}

#[test]
fn one_more_answer_need_not_settle_the_cut() {
    // All ticks tie, cuts 1 or 2. N and T share F1's group in both.
    let pass = [H, N, F1_END, T, F2_END];
    let gap = [H, F1_END, N, T, F2_END];
    assert_eq!(signature(pass, 0) & 3, signature(gap, 0) & 3);
    assert_eq!(exact(pass, 0), Check::Covered);
    assert!(matches!(exact(gap, 0), Check::Missing(_)));
    let rows: Rows = [0, 1]
        .into_iter()
        .flat_map(|cut| {
            [0, 8, 32, 40].map(|bits| (side(cut) | bits, if bits == 40 { 1 } else { 2 }))
        })
        .collect();
    assert_eq!(minimum(&rows, 41), vec![40]); // missing F2 membership, H1, N1
    assert_eq!(outcome(&rows, 0, 0), 3);
    assert_eq!(outcome(&rows, 8, 0), 2);
    assert_eq!(outcome(&rows, 8, 8), 3);
    assert_eq!(outcome(&rows, 40, 40), 1);
    let one: Rows = rows.iter().copied().filter(|&(s, _)| s & 32 != 0).collect();
    assert_eq!(minimum(&one, 9), vec![8]);
    assert_eq!(outcome(&one, 1, 0), 3); // membership only still insufficient
    assert_eq!(outcome(&one, 8, 0), 2);
    assert_eq!(outcome(&one, 8, 8), 1);
    assert_eq!(outcome(&one, 0, 0), 3); // unavailable never defaults to zero
}

#[derive(Default)]
pub(super) struct Catalog {
    entries: BTreeMap<(usize, Rows), (usize, usize)>,
}
impl Catalog {
    pub(super) fn add(&mut self, target: usize, worlds: &[Vec<World>; 4], mask: u8) -> usize {
        let mut all = BTreeMap::new();
        for (k, ws) in worlds.iter().enumerate() {
            if mask & (1 << k) == 0 {
                continue;
            }
            for w in ws {
                let v = if w.ok { 1 } else { 2 };
                if let Some(old) = all.insert(w.sig, v) {
                    assert_eq!(old, v);
                }
            }
        }
        let n = self.entries.len();
        let entry = self
            .entries
            .entry((target, all.into_iter().collect()))
            .or_insert((n, 0));
        entry.1 += 1;
        entry.0
    }
    pub(super) fn report(self) {
        let mut budget_stats = bounded::Stats::default();
        let mut totals = [[0usize; 4]; 2];
        let mut direction = [0usize; 2];
        let mut cover = [[0usize; 64]; 2];
        for ((target, rows), (id, weight)) in self.entries {
            for (lost, covered) in cover[target].iter_mut().enumerate().take(63).skip(1) {
                if lost & 7 == 0 || lost & 56 == 0 {
                    continue;
                }
                let mut groups: BTreeMap<usize, Rows> = BTreeMap::new();
                for &(s, a) in &rows {
                    groups.entry(s & !lost).or_default().push((s, a));
                }
                for (visible, group) in groups {
                    if outcome(&group, 0, 0) != 3 {
                        continue;
                    }
                    // Keep a witness for each result if no new evidence is obtainable.
                    let p = group.iter().find(|v| v.1 == 1).unwrap().0;
                    let g = group.iter().find(|v| v.1 == 2).unwrap().0;
                    assert_eq!(p & !lost, g & !lost);
                    let sets = minimum(&group, lost);
                    let n = sets[0].count_ones() as usize;
                    budget_stats.verify(&group, lost, n, target, weight);
                    totals[target][n] += weight;
                    *covered += weight;
                    let mut single = vec![];
                    for k in 0..6 {
                        let bit = 1 << k;
                        if lost & bit == 0 {
                            continue;
                        }
                        for answer in [0, bit] {
                            let result = outcome(&group, bit, answer);
                            if matches!(result, 1 | 2) {
                                single.push(format!(
                                    "{}={}:{}",
                                    tags(bit, target),
                                    usize::from(answer != 0),
                                    if result == 1 { "pass" } else { "gap" }
                                ));
                            }
                        }
                    }
                    if n > 1 && !single.is_empty() {
                        direction[target] += weight;
                    }
                    let labels = sets
                        .into_iter()
                        .map(|s| tags(s, target))
                        .collect::<Vec<_>>()
                        .join("|");
                    println!(
                        "REC63,{id},F{},{weight},{lost},{visible},{n},{labels},{},{p},{g}",
                        target + 1,
                        single.join("|")
                    );
                }
            }
        }
        budget_stats.report();
        for line in include_str!("../../fixtures/availability.csv")
            .lines()
            .skip(1)
        {
            let v: Vec<_> = line.split(',').collect();
            let mask = v[1].parse::<usize>().unwrap();
            if mask & 7 != 0 && mask & 56 != 0 && mask != 63 {
                let i = usize::from(v[0] == "F2");
                assert_eq!(cover[i][mask], v[8].parse::<usize>().unwrap());
            }
        }
        println!("SUM63 counts={totals:?} directional={direction:?}");
    }
}

#[path = "bounded.rs"]
mod bounded;
