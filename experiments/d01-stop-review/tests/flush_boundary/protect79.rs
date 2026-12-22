//! Lexicographic minima are sufficient only because 259 improvements
//! already require the entire 4911 comparisons.
use super::*;
use std::cmp::Reverse;

#[derive(Clone, Copy, Debug)]
struct Choice {
    cost: usize,
    kept: usize,
    tree: [usize; 3],
    mask: u64,
}
#[derive(Default)]
pub(super) struct Protect(Vec<(Input, u64, [Choice; 2])>);
impl Protect {
    pub(super) fn add(&mut self, i: Input, rows: &Rows, old: &[usize; 64], expected: [usize; 2]) {
        let initial = rows
            .iter()
            .filter(|&&(s, _)| old[s] == 1)
            .fold(0u64, |m, &(s, _)| m | (1 << s));
        let mut best = [Choice {
            cost: usize::MAX,
            kept: 0,
            tree: [0; 3],
            mask: 0,
        }; 2];
        for first in BITS {
            for on_false in BITS.into_iter().filter(|&b| b != first) {
                for on_true in BITS.into_iter().filter(|&b| b != first) {
                    let mut cost = 0;
                    let mut worst = 0;
                    let mut mask = 0u64;
                    for &(s, v) in rows {
                        let second = if s & first == 0 { on_false } else { on_true };
                        let mut candidates = rows.clone();
                        let mut length = 0;
                        for bit in [first, second, 56 ^ first ^ second] {
                            length += 1;
                            candidates.retain(|&(t, _)| (s ^ t) & bit == 0);
                            if candidates.iter().all(|&(_, a)| a == v) {
                                break;
                            }
                        }
                        assert!(!candidates.is_empty() && candidates.iter().all(|&(_, a)| a == v));
                        if length == 1 && old[s] == 1 {
                            mask |= 1 << s;
                        }
                        cost += length;
                        worst = worst.max(length);
                    }
                    // Check the reason for non-retention on all depth-two
                    // trees, including those outside the cheapest ties.
                    if worst == 2 {
                        assert_eq!(mask, 0);
                    }
                    let slot = &mut best[3 - worst];
                    let kept = mask.count_ones() as usize;
                    if (cost, Reverse(kept)) < (slot.cost, Reverse(slot.kept)) {
                        *slot = Choice {
                            cost,
                            kept,
                            mask,
                            tree: [first, on_false, on_true],
                        };
                    }
                }
            }
        }
        assert_eq!(best.map(|c| c.cost), expected);
        assert_eq!(best[0].mask, initial);
        self.0.push((i, initial, best));
    }
    pub(super) fn report(self) {
        tradeoff80::audit(&self);
        let mut dp = vec![(0usize, Reverse(0usize))];
        let mut rank = vec![];
        for (j, (_, _, opts)) in self.0.iter().enumerate() {
            let mut next = vec![(usize::MAX, Reverse(0)); dp.len() + 1];
            for (k, &(cost, Reverse(keep))) in dp.iter().enumerate() {
                for (fast, c) in opts.iter().enumerate() {
                    next[k + fast] = next[k + fast].min((cost + c.cost, Reverse(keep + c.kept)));
                }
            }
            dp = next;
            rank.push((
                opts[1].cost as isize - opts[0].cost as isize,
                opts[0].kept as isize - opts[1].kept as isize,
                j,
            ));
        }
        assert_eq!(dp[259].0, 4911);
        assert_eq!(dp[260].0, 4913);
        rank.sort_unstable();
        let mut fast = [false; 280];
        for &(_, _, j) in &rank[..259] {
            fast[j] = true;
        }
        let (mut spent, mut saved, mut old_total) = (0, 0, 0);
        for (j, (i, old, opts)) in self.0.into_iter().enumerate() {
            let pick = opts[fast[j] as usize];
            let [root, no, yes] = pick.tree;
            let [h, t, n, f1, f2] = i.ticks;
            let mut kept = 0;
            let mut cost = 0;
            let mut worst = 0;
            for (s, label) in i.derive().unwrap() {
                let second = if s & root == 0 { no } else { yes };
                let mut state = i;
                for (idx, b) in [root, second, 56 ^ root ^ second].into_iter().enumerate() {
                    cost += 1;
                    let verdict = observe(state, b, Some(s & b != 0));
                    if verdict != 3 {
                        assert_eq!(verdict, label);
                        worst = worst.max(idx + 1);
                        if idx == 0 {
                            kept |= old & (1 << s);
                        }
                        break;
                    }
                    assert!(idx < 2);
                    state = after(state, b, s & b != 0);
                }
            }
            assert_eq!(
                (cost, kept, worst),
                (pick.cost, pick.mask, 3 - fast[j] as usize)
            );
            spent += cost;
            saved += pick.kept;
            old_total += old.count_ones();
            println!(
                "PRT79,{h},{t},{n},{f1},{f2},{},{},{root},{no},{yes},{worst},{cost},{},{},0x{old:016x},0x{kept:016x}",
                i.lost,
                i.visible,
                old.count_ones(),
                pick.kept
            );
        }
        assert_eq!(old_total, 933);
        assert_eq!((spent, Reverse(saved)), dp[259]);
        println!(
            "MAX79 kept={saved} cost={spent} last_fast={:?} first_slow={:?}",
            rank[258], rank[259]
        );
    }
}

#[path = "tradeoff80.rs"]
mod tradeoff80;
