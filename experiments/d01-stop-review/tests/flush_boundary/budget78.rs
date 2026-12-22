//! Exact cost per group at each worst depth, then exact allocation across groups.
use super::*;
const INF: usize = 1_000_000;
#[derive(Default)]
pub(super) struct Audit78(
    Vec<(Input, usize, usize, [[usize; 2]; 2])>,
    protect79::Protect,
);

impl Audit78 {
    pub(super) fn add(&mut self, i: Input, rows: &Rows, old: &[usize; 64]) {
        assert_eq!(i.lost & 56, 56);
        let mut minima = [[INF; 2]; 2];
        let mut trees = 0;
        for root in BITS {
            for no in BITS.into_iter().filter(|&b| b != root) {
                for yes in BITS.into_iter().filter(|&b| b != root) {
                    // Third question is forced. Stop immediately on consensus.
                    trees += 1;
                    let (mut total, mut worst, mut keeps) = (0, 0, true);
                    for &(s, label) in rows {
                        let second = if s & root == 0 { no } else { yes };
                        let mut known = 0;
                        let mut n = 0;
                        for bit in [root, second, 56 ^ root ^ second] {
                            known |= bit;
                            n += 1;
                            let verdict = outcome(rows, known, s & known);
                            if verdict != 3 {
                                assert_eq!(verdict, label);
                                break;
                            }
                        }
                        assert_eq!(outcome(rows, known, s & known), label);
                        total += n;
                        worst = worst.max(n);
                        keeps &= old[s] != 1 || n == 1;
                    }
                    assert!((2..=3).contains(&worst));
                    for table in minima.iter_mut().take(1 + usize::from(keeps)) {
                        table[3 - worst] = table[3 - worst].min(total);
                    }
                }
            }
        }
        assert_eq!(trees, 12);
        let base = old.iter().sum();
        let ones = old.iter().filter(|&&n| n == 1).count();
        assert!(minima[1][0] <= base && minima[0][1] < INF);
        self.1.add(i, rows, old, minima[0]);
        self.0.push((i, base, ones, minima));
    }
    pub(super) fn report(self) {
        self.1.report();
        assert_eq!(self.0.len(), 280);
        assert_eq!(self.0.iter().map(|r| r.1).sum::<usize>(), 4911);
        assert_eq!(self.0.iter().map(|r| r.2).sum::<usize>(), 933);
        for mode in 0..2 {
            let mut dp = vec![0usize];
            let mut base = 0;
            let mut diffs = vec![];
            for (j, (_, _, _, choices)) in self.0.iter().enumerate() {
                let [slow, fast] = choices[mode];
                base += slow;
                if fast < INF {
                    diffs.push((fast as isize - slow as isize, j));
                }
                let mut next = vec![INF; dp.len() + 1];
                for (k, &v) in dp.iter().enumerate() {
                    next[k] = next[k].min(v + slow);
                    next[k + 1] = next[k + 1].min(v + fast);
                }
                dp = next;
            }
            diffs.sort_unstable();
            let mut cost = base as isize;
            assert_eq!(dp[0], base);
            for (k, (delta, _)) in diffs.iter().enumerate() {
                cost += delta;
                assert_eq!(dp[k + 1], cost as usize);
            }
            assert!(dp[diffs.len() + 1..].iter().all(|&v| v == INF));
            let best = dp.iter().rposition(|&v| v <= 4911).unwrap();
            let mut selected = [false; 280];
            for &(_, j) in &diffs[..best] {
                selected[j] = true;
            }
            let mut check = 0;
            for (j, (i, old, ones, c)) in self.0.iter().enumerate() {
                let [h, t, n, a, b] = i.ticks;
                let [slow, fast] = c[mode];
                let value = c[mode][usize::from(selected[j])];
                check += value;
                let option = if fast == INF {
                    "NA".into()
                } else {
                    fast.to_string()
                };
                println!(
                    "BGT78,{mode},{h},{t},{n},{a},{b},{},{},{old},{ones},{slow},{option},{},{value}",
                    i.lost,
                    i.visible,
                    if selected[j] { 2 } else { 3 }
                );
            }
            assert_eq!(check, dp[best]);
            println!(
                "OPT78 mode={mode} feasible={} best={best} cost={check} next={:?} all={} base={base}",
                diffs.len(),
                dp.get(best + 1),
                dp[280]
            );
        }
    }
}

#[path = "protect79.rs"]
mod protect79;
