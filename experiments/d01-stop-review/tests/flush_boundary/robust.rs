//! A fixed ternary tree per retained group. Edges: false, true, missing.
//! Maximise the set resolved for every single failure position.
use super::*;

#[derive(Clone, Copy)]
struct Tree {
    safe: u64,
    normal: u32,
    nodes: [u8; 13],
}
fn frontier(
    m: &Planner,
    p: u64,
    available: usize,
    b: usize,
    can_fail: bool,
    i: usize,
) -> Vec<Tree> {
    constrained(m, p, available, b, can_fail, i, &[0; 6])
}
fn constrained(
    m: &Planner,
    p: u64,
    available: usize,
    b: usize,
    can_fail: bool,
    i: usize,
    must: &[u64; 6],
) -> Vec<Tree> {
    let terminal = Tree {
        safe: p,
        normal: 0,
        nodes: [6; 13],
    };
    if m.classify(p) != Answer::Hold {
        return vec![terminal];
    }
    let mut plans = vec![];
    // Before the failure, every ordinary path must resolve.
    if !can_fail {
        plans.push(Tree {
            safe: 0,
            ..terminal
        });
    }
    if b == 0 {
        return plans;
    }
    for k in 0..6 {
        let bit = 1 << k;
        if available & bit == 0 {
            continue;
        }
        let a = p & !m.yes[k];
        let z = p & m.yes[k];
        if a == 0 || z == 0 {
            continue;
        }
        let rest = available ^ bit;
        let no = constrained(m, a, rest, b - 1, can_fail, 3 * i + 1, must);
        if no.is_empty() {
            continue;
        }
        let yes = constrained(m, z, rest, b - 1, can_fail, 3 * i + 2, must);
        if yes.is_empty() {
            continue;
        }
        let fail = if can_fail {
            frontier(m, p, rest, b - 1, false, 3 * i + 3)
        } else {
            vec![terminal]
        };
        for x in &no {
            for y in &yes {
                for f in &fail {
                    if can_fail && p & must[k] & !f.safe != 0 {
                        continue;
                    }
                    let safe = (x.safe | y.safe) & f.safe;
                    let normal = if can_fail {
                        p.count_ones() + x.normal + y.normal
                    } else {
                        0
                    };
                    // Only discard a subset when ordinary cost cannot improve.
                    if plans
                        .iter()
                        .any(|t| safe & !t.safe == 0 && t.normal <= normal)
                    {
                        continue;
                    }
                    plans.retain(|t| t.safe & !safe != 0 || t.normal < normal);
                    let mut nodes = [6; 13];
                    for (j, node) in nodes.iter_mut().enumerate() {
                        *node = x.nodes[j].min(y.nodes[j]).min(f.nodes[j]);
                    }
                    nodes[i] = k as u8;
                    plans.push(Tree {
                        safe,
                        normal,
                        nodes,
                    });
                }
            }
        }
    }
    plans
}
fn replay(tree: &Tree, rows: &Rows, lost: usize, s: usize, failure: usize) -> (u8, usize) {
    let (mut node, mut tried, mut known) = (0, 0, 0);
    for step in 0..3 {
        let k = tree.nodes[node];
        if k == 6 {
            break;
        }
        let bit = 1usize << k;
        assert_eq!(bit & lost & !tried, bit);
        tried |= bit;
        let edge = if step == failure {
            2
        } else {
            known |= bit;
            usize::from(s & bit != 0)
        };
        node = 3 * node + 1 + edge;
    }
    (outcome(rows, known, s & known), tried.count_ones() as usize)
}
#[derive(Default)]
pub(super) struct Stats67([[usize; 9]; 2], biased::ByItem);
impl Stats67 {
    pub(super) fn check(&mut self, m: &Planner, rows: &Rows, lost: usize, target: usize, w: usize) {
        let p = m.pass | m.gap;
        let mut prior = 0u64;
        let mut prior_cost = 0;
        for &(s, label) in rows {
            let mut ok = true;
            for failure in 0..=3 {
                let mut i = 0;
                let (_, _, known, v) = m.run(lost, 3, |k| {
                    i += 1;
                    (i != failure + 1).then_some(s & (1 << k) != 0)
                });
                let result = outcome(rows, known, v);
                if failure == 3 {
                    assert_eq!(result, label);
                    prior_cost += i;
                }
                assert!(result == label || result == 3);
                ok &= result == label;
            }
            if ok {
                prior |= 1 << s;
            }
        }
        let plans = frontier(m, p, lost, 3, true, 0);
        assert!(w > 0);
        assert_eq!(normal_floor(rows, lost, 3), Some(prior_cost));
        assert_eq!(
            plans.iter().map(|t| t.normal as usize).min(),
            Some(prior_cost)
        );
        let upper = plans
            .iter()
            .filter(|t| prior & !t.safe == 0)
            .map(|t| t.safe.count_ones())
            .max()
            .unwrap();
        let best = plans
            .iter()
            .filter(|t| prior & !t.safe == 0 && t.normal as usize <= prior_cost)
            .max_by_key(|t| (t.safe.count_ones(), std::cmp::Reverse(t.normal)))
            .unwrap();
        self.1.check(m, rows, lost, target, w, prior_cost, best);
        let mut actual = 0u64;
        let mut cost = 0;
        for &(s, label) in rows {
            let (normal, n) = replay(best, rows, lost, s, 3);
            assert_eq!(normal, label);
            cost += n;
            let mut safe = true;
            for failure in 0..n {
                let (result, spent) = replay(best, rows, lost, s, failure);
                assert!(spent > failure && spent <= 3);
                assert!(result == label || result == 3);
                safe &= result == label;
            }
            if safe {
                actual |= 1 << s;
            }
        }
        assert_eq!((actual, cost), (best.safe, best.normal as usize));
        assert_eq!(prior & !actual, 0);
        let gain = (actual & !prior).count_ones() as usize;
        let a = &mut self.0[target];
        for (dst, v) in a.iter_mut().zip([
            rows.len(),
            (p & !prior).count_ones() as usize,
            (p & !actual).count_ones() as usize,
            rows.len() - upper as usize,
            prior_cost,
            cost,
            usize::from(gain > 0),
            (actual & !prior & m.pass).count_ones() as usize,
            (actual & !prior & m.gap).count_ones() as usize,
        ]) {
            *dst += w * v;
        }
    }
    pub(super) fn report(self) {
        self.1.report();
        for (i, a) in self.0.iter().enumerate() {
            assert_eq!(a[0], [1183266, 556138][i]);
            assert_eq!(a[4], [1301558, 615116][i]);
            assert_eq!(a[1] - a[2], a[7] + a[8]);
            assert_eq!(a[4], a[5]);
            assert_eq!(a[3], [956544, 431862][i]);
            assert!(a[3] <= a[2]);
            println!(
                "CAP68,F{},{}",
                i + 1,
                a.iter()
                    .map(|v| v.to_string())
                    .collect::<Vec<_>>()
                    .join(",")
            );
        }
    }
}

#[test]
fn unknown_answer_preserves_both_outcomes() {
    let m = Planner::new(&vec![(0, 1), (1, 2)]);
    assert!(frontier(&m, 3, 1, 3, true, 0).iter().all(|t| t.safe == 0));
    let duplicate = Planner::new(&vec![(0, 1), (3, 2)]);
    assert!(
        frontier(&duplicate, 9, 3, 2, true, 0)
            .iter()
            .any(|t| t.safe == 9)
    );
}

// Independent ordinary binary decision tree over explicit rows.
// Every candidate pays for this node once. No failure scores enter this bound.
fn normal_floor(rows: &Rows, available: usize, depth: usize) -> Option<usize> {
    if rows.iter().all(|r| r.1 == rows[0].1) {
        return Some(0);
    }
    if depth == 0 {
        return None;
    }
    (0..6)
        .filter_map(|k| {
            let bit = 1 << k;
            if available & bit == 0 {
                return None;
            }
            let (a, b): (Rows, Rows) = rows.iter().copied().partition(|r| r.0 & bit == 0);
            if a.is_empty() || b.is_empty() {
                return None;
            }
            Some(
                rows.len()
                    + normal_floor(&a, available ^ bit, depth - 1)?
                    + normal_floor(&b, available ^ bit, depth - 1)?,
            )
        })
        .min()
}

#[test]
fn ordinary_floor_counts_early_exit_and_infeasible_depth() {
    let rows = vec![(0, 2), (1, 2), (2, 2), (3, 1)];
    assert_eq!(normal_floor(&rows, 3, 1), None);
    assert_eq!(normal_floor(&rows, 3, 2), Some(6));
    assert_eq!(normal_floor(&rows, 1, 3), None);
}

#[path = "biased.rs"]
mod biased;
