//! A set bit identifies a signature resolved by a single observable policy.
use super::*;
use std::collections::BTreeSet;

fn trees(m: &Planner, pool: u64, available: usize, depth: usize) -> BTreeSet<u64> {
    if m.classify(pool) != Answer::Hold {
        return BTreeSet::from([pool]);
    }
    let mut sets = BTreeSet::from([0]);
    if depth == 0 {
        return sets;
    }
    for k in 0..6 {
        let bit = 1 << k;
        let left = pool & !m.yes[k];
        let right = pool & m.yes[k];
        if available & bit == 0 || left == 0 || right == 0 {
            continue;
        }
        let l = trees(m, left, available ^ bit, depth - 1);
        let r = trees(m, right, available ^ bit, depth - 1);
        for a in &l {
            for b in &r {
                sets.insert(a | b);
            }
        }
    }
    sets
}

#[derive(Default)]
pub(super) struct Audit([[[usize; 6]; 3]; 2]);
impl Audit {
    pub(super) fn check(
        &mut self,
        m: &Planner,
        rows: &Rows,
        lost: usize,
        prefix: &[usize],
        missing: usize,
        s: usize,
        target: usize,
        weight: usize,
    ) {
        let fixed = prefix.iter().fold(0, |mask, k| mask | (1usize << k));
        let avail = lost & !fixed & !(1 << missing);
        let remaining = 2 - prefix.len();
        let mut pool = 0u64;
        let mut baseline = 0u64;
        let mut possible = 0u64;
        for &(x, _) in rows {
            if (x ^ s) & fixed != 0 {
                continue;
            }
            let id = 1u64 << x;
            pool |= id;
            if outcome(rows, fixed | avail, x & (fixed | avail)) != 3 {
                possible |= id;
            }
            let mut step = 0;
            let (answer, _, _, _) = m.run(lost, 3, |k| {
                if step < prefix.len() {
                    assert_eq!(k, prefix[step]);
                }
                if step == prefix.len() {
                    assert_eq!(k, missing);
                }
                step += 1;
                (k != missing).then_some(x & (1 << k) != 0)
            });
            assert!(step > prefix.len());
            if answer != Answer::Hold {
                baseline |= id;
            }
        }
        // Selection uses all worlds with this prefix, never the actual remaining answers.
        let policies = trees(m, pool, avail, remaining);
        assert!(policies.contains(&baseline));
        assert_eq!(
            policies.iter().map(|v| v.count_ones()).max(),
            Some(baseline.count_ones())
        );
        let wanted = possible & !baseline;
        let alternative = *policies
            .iter()
            .max_by_key(|&&v| ((v & wanted).count_ones(), v.count_ones()))
            .unwrap();
        let no_loss = policies
            .iter()
            .any(|&v| v != baseline && v & baseline == baseline);
        assert!(!no_loss);
        let guarantee = (remaining..=avail.count_ones() as usize)
            .find(|&d| trees(m, pool, avail, d).contains(&possible))
            .unwrap();
        assert!(guarantee > remaining);
        // Hindsight only. Test every subset against the independent row oracle.
        let min = (0usize..64)
            .filter(|q| q & !avail == 0 && outcome(rows, fixed | q, s & (fixed | q)) != 3)
            .map(|q| q.count_ones() as usize)
            .min()
            .unwrap();
        let actual = 1u64 << s;
        assert_ne!(actual & wanted, 0);
        assert_eq!(min <= remaining, policies.iter().any(|v| v & actual != 0));
        let a = &mut self.0[target][prefix.len()];
        a[0] += weight;
        if min <= remaining {
            a[1] += weight;
        }
        if alternative & actual != 0 {
            a[2] += weight;
        }
        if min == remaining + 1 {
            a[3] += weight;
        }
        if guarantee == remaining + 1 {
            a[4] += weight;
        }
        if wanted.trailing_zeros() as usize == s {
            a[5] += weight * (baseline & !alternative).count_ones() as usize;
        }
    }
    pub(super) fn report(self) {
        let mut total = 0;
        for (i, t) in self.0.iter().enumerate() {
            for (j, a) in t.iter().enumerate() {
                total += a[0];
                println!(
                    "ALT66,F{},{},{}",
                    i + 1,
                    j + 1,
                    a.iter()
                        .map(|v| v.to_string())
                        .collect::<Vec<_>>()
                        .join(",")
                );
            }
        }
        assert_eq!(total, 9300);
    }
}

#[test]
fn hindsight_cannot_choose_both_first_questions() {
    // Either false answer suffices, but they cannot both be queried at depth one.
    let m = Planner::new(&vec![(0, 2), (1, 2), (2, 2), (3, 1)]);
    let sets = trees(&m, 15, 3, 1);
    assert!(sets.contains(&3) && sets.contains(&5));
    assert!(!sets.iter().any(|v| v & 7 == 7));
    assert!(trees(&m, 15, 3, 2).contains(&15));
}
