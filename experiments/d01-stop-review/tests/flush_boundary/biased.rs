//! One named comparison unavailable if requested. No loss if never asked.
use super::*;

fn failures(tree: &Tree, rows: &Rows, lost: usize) -> [u64; 6] {
    let mut masks = [0; 6];
    for &(s, label) in rows {
        let (answer, n) = replay(tree, rows, lost, s, 3);
        assert_eq!(answer, label);
        let mut by_item = [true; 6];
        let mut node = 0;
        for pos in 0..n {
            let k = tree.nodes[node] as usize;
            let (r, used) = replay(tree, rows, lost, s, pos);
            assert!(used > pos && used <= 3);
            assert!(r == label || r == 3);
            by_item[k] = r == label;
            node = node * 3 + 1 + ((s >> k) & 1);
        }
        for k in 0..6 {
            if by_item[k] {
                masks[k] |= 1 << s;
            }
        }
    }
    assert_eq!(masks.iter().fold(!0, |a, b| a & b), tree.safe);
    masks
}

#[derive(Default)]
pub(super) struct ByItem {
    limits: limits::Limits,
    counts: [[[usize; 4]; 6]; 2],
    total: [[usize; 5]; 2],
}
impl ByItem {
    pub(super) fn check(
        &mut self,
        m: &Planner,
        rows: &Rows,
        lost: usize,
        target: usize,
        w: usize,
        cost: usize,
        previous: &Tree,
    ) {
        let p = m.pass | m.gap;
        let mut must = [0u64; 6];
        for (k, mask) in must.iter_mut().enumerate() {
            for &(s, label) in rows {
                let (_, _, known, value) =
                    m.run(lost, 3, |q| (q != k).then_some(s & (1 << q) != 0));
                let result = outcome(rows, known, value);
                assert!(result == 3 || result == label);
                if result == label {
                    *mask |= 1 << s;
                }
            }
        }
        let old = must.iter().fold(!0, |a, b| a & b);
        let prev = failures(previous, rows, lost);
        let plans = constrained(m, p, lost, 3, true, 0, &must);
        let chosen = plans
            .iter()
            .filter(|t| t.normal as usize == cost)
            .max_by_key(|t| t.safe.count_ones())
            .unwrap();
        let new = failures(chosen, rows, lost);
        self.limits
            .check(m, rows, lost, target, w, cost, chosen, new);
        let spent: usize = rows
            .iter()
            .map(|&(s, _)| replay(chosen, rows, lost, s, 3).1)
            .sum();
        assert_eq!(spent, cost);
        assert_eq!(old & !chosen.safe, 0);
        assert!(chosen.safe.count_ones() <= previous.safe.count_ones());
        for k in 0..6 {
            assert_eq!(must[k] & !new[k], 0);
            for (a, mask) in self.counts[target][k].iter_mut().zip([
                p & !must[k],
                prev[k] & !must[k],
                must[k] & !prev[k],
                new[k] & !must[k],
            ]) {
                *a += w * mask.count_ones() as usize;
            }
        }
        for (a, v) in self.total[target].iter_mut().zip([
            (p & !old).count_ones() as usize,
            (p & !chosen.safe).count_ones() as usize,
            spent,
            (chosen.safe & !old & m.pass).count_ones() as usize,
            (chosen.safe & !old & m.gap).count_ones() as usize,
        ]) {
            *a += w * v;
        }
    }
    pub(super) fn report(self) {
        self.limits.report(&self.counts);
        for (i, a) in self.total.iter().enumerate() {
            assert_eq!(a[0], [957804, 433138][i]);
            assert_eq!(a[0] - a[1], a[3] + a[4]);
            println!("SUM69 F{} {a:?}", i + 1);
            for (k, c) in self.counts[i].iter().enumerate() {
                println!("ITM69,F{},{},{},{},{},{}", i + 1, k, c[0], c[1], c[2], c[3]);
            }
        }
    }
}

#[test]
fn same_worst_case_can_hide_item_regression() {
    // XOR. Items 0 and 2 are redundant here. Each tree uses only one.
    let rows = vec![(0, 2), (5, 1), (2, 1), (7, 2)];
    let mut x = Tree {
        safe: 0,
        normal: 8,
        nodes: [6; 13],
    };
    x.nodes[0] = 0;
    x.nodes[1] = 1;
    x.nodes[2] = 1;
    let mut y = x;
    y.nodes[0] = 2;
    let a = failures(&x, &rows, 7);
    let b = failures(&y, &rows, 7);
    assert_ne!(a[2] & !b[2], 0);
    assert_ne!(b[0] & !a[0], 0);
}

#[path = "limits.rs"]
mod limits;
