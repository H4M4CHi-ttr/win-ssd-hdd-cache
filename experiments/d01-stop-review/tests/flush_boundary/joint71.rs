//! Joint feasibility audit. One tree per public candidate group, never per
//! realised signature. Fall back to 69 for every group with no rescue.
use super::*;

#[derive(Default)]
pub(super) struct Joint {
    audit: reconstruct::Audit,
    totals: [[usize; 8]; 2],
}
fn simulate(
    nodes: &[u8; 13],
    rows: &Rows,
    available: usize,
    s: usize,
    missing: usize,
) -> (u8, usize) {
    let mut candidates = rows.clone();
    let mut used = 0;
    let mut index = 0;
    for _ in 0..3 {
        let k = nodes[index] as usize;
        if k == 6 {
            break;
        }
        let bit = 1 << k;
        assert_ne!(available & !used & bit, 0);
        used |= bit;
        let edge = if k == missing {
            2
        } else {
            let answer = s & bit;
            candidates.retain(|(x, _)| x & bit == answer);
            usize::from(answer != 0)
        };
        index = index * 3 + 1 + edge;
    }
    let answer = candidates.iter().fold(0, |out, (_, v)| out | v);
    assert_ne!(answer, 0);
    (answer, used.count_ones() as usize)
}

// Test subsets in decreasing size. Each feasibility query enforces the
// requested per-item obligations before pruning. Stopping on the first
// feasible subset at a size cannot discard a larger solution.
fn select(m: &Planner, lost: usize, cost: usize, base: [u64; 6], wanted: u64) -> Tree {
    for size in (0..=wanted.count_ones()).rev() {
        let mut subset = wanted;
        loop {
            if subset.count_ones() == size {
                let mut required = base;
                required[5] |= subset;
                let trees = constrained(m, m.pass | m.gap, lost, 3, true, 0, &required);
                if let Some(tree) = trees.iter().find(|t| t.normal as usize == cost) {
                    return *tree;
                }
            }
            if subset == 0 {
                break;
            }
            subset = (subset - 1) & wanted;
        }
    }
    unreachable!("69 itself satisfies the empty extension")
}

impl Joint {
    pub(super) fn check(
        &mut self,
        m: &Planner,
        rows: &Rows,
        lost: usize,
        target: usize,
        w: usize,
        cost: usize,
        base: [u64; 6],
        wanted: u64,
        original: &Tree,
    ) {
        if wanted == 0 {
            self.audit
                .record(target, lost, rows, original.nodes, w, false);
            return;
        }
        let tree = select(m, lost, cost, base, wanted);
        self.audit.record(target, lost, rows, tree.nodes, w, true);
        let mut gained = 0u64;
        let mut spent = 0;
        let mut guaranteed = 0u64;
        for &(s, label) in rows {
            let (ordinary, n) = simulate(&tree.nodes, rows, lost, s, 6);
            assert_eq!(ordinary, label);
            spent += n;
            let mut all = true;
            for (k, &guarantee) in base.iter().enumerate() {
                let (answer, _) = simulate(&tree.nodes, rows, lost, s, k);
                assert!(answer == label || answer == 3);
                all &= answer == label;
                if guarantee & (1 << s) != 0 {
                    assert_eq!(answer, label);
                } else if answer == label {
                    assert_eq!(k, 5);
                    gained |= 1 << s;
                }
            }
            if all {
                guaranteed |= 1 << s;
            }
        }
        assert_eq!(spent, cost);
        assert_eq!(gained & !wanted, 0);
        assert_eq!(guaranteed, base.iter().fold(!0, |a, b| a & b));
        let total = wanted.count_ones() as usize;
        let gain = gained.count_ones() as usize;
        assert!(gain > 0);
        let a = &mut self.totals[target];
        if a[0] == 0 || (gain < total && a[3] == 0) {
            println!(
                "EX71 F{} rows={rows:?} lost={lost} wanted={wanted:x} gained={gained:x} tree={:?} cost={cost}",
                target + 1,
                tree.nodes
            );
        }
        for (dst, n) in a.iter_mut().zip([
            total,
            gain,
            1,
            usize::from(gain < total),
            usize::from(total > 1),
            (gained & m.pass).count_ones() as usize,
            (gained & m.gap).count_ones() as usize,
            cost,
        ]) {
            *dst += w * n;
        }
    }
    pub(super) fn report(self) {
        self.audit.verify();
        for (i, a) in self.totals.iter().enumerate() {
            assert_eq!(a[0], [210, 154][i]);
            assert_eq!(a[1], a[5] + a[6]);
            println!(
                "JNT71,F{},{}",
                i + 1,
                a.iter()
                    .map(|x| x.to_string())
                    .collect::<Vec<_>>()
                    .join(",")
            );
        }
    }
}

#[test]
fn two_individual_certificates_need_not_be_joint() {
    // With one fallback query, either false bit proves AND false,
    // but no single question resolves both signatures 1 and 2.
    let rows = vec![(0, 2), (1, 2), (2, 2), (3, 1)];
    let m = Planner::new(&rows);
    let masks = frontier(&m, 15, 3, 1, false, 0);
    assert!(masks.iter().any(|t| t.safe & 2 != 0));
    assert!(masks.iter().any(|t| t.safe & 4 != 0));
    assert!(!masks.iter().any(|t| t.safe & 6 == 6));
}

#[path = "reconstruct.rs"]
mod reconstruct;
