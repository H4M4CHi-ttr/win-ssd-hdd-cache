//! Bounded comparisons over distinct observation signatures in a single
//! retained-answer group. No hidden answer enters the planner.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    Pass,
    Gap,
    Hold,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Plan {
    holds: u32,
    cost: u32,
    next: usize,
}

struct Planner {
    pass: u64,
    gap: u64,
    yes: [u64; 6],
}
impl Planner {
    fn new(rows: &Rows) -> Self {
        let mut model = Self {
            pass: 0,
            gap: 0,
            yes: [0; 6],
        };
        for &(s, v) in rows {
            let world = 1u64 << s;
            match v {
                1 => model.pass |= world,
                2 => model.gap |= world,
                _ => panic!("invalid outcome"),
            }
            for k in 0..6 {
                if s & (1 << k) != 0 {
                    model.yes[k] |= world;
                }
            }
        }
        assert_eq!(model.pass & model.gap, 0);
        model
    }
    fn classify(&self, p: u64) -> Answer {
        match (p & self.pass != 0, p & self.gap != 0) {
            (true, false) => Answer::Pass,
            (false, true) => Answer::Gap,
            _ => Answer::Hold,
        }
    }
    // Exhaust the six possible first questions and both branches. First
    // minimize unresolved signatures, then minimize total questions asked.
    // A useless question cannot win the cost tie against stopping.
    fn plan(&self, p: u64, available: usize, budget: usize) -> Plan {
        let mut best = Plan {
            holds: if self.classify(p) == Answer::Hold {
                p.count_ones()
            } else {
                0
            },
            cost: 0,
            next: 6,
        };
        if budget == 0 || best.holds == 0 {
            return best;
        }
        for k in 0..6 {
            let bit = 1 << k;
            if available & bit == 0 {
                continue;
            }
            let left = p & !self.yes[k];
            let right = p & self.yes[k];
            if left == 0 || right == 0 {
                continue;
            }
            let a = self.plan(left, available ^ bit, budget - 1);
            let b = self.plan(right, available ^ bit, budget - 1);
            let score = (a.holds + b.holds, p.count_ones() + a.cost + b.cost);
            if score < (best.holds, best.cost) {
                best = Plan {
                    holds: score.0,
                    cost: score.1,
                    next: k,
                };
            }
        }
        best
    }
    fn run(
        &self,
        lost: usize,
        budget: usize,
        mut observe: impl FnMut(usize) -> Option<bool>,
    ) -> (Answer, usize, usize, usize) {
        let mut pool = self.pass | self.gap;
        let (mut attempted, mut known, mut value) = (0usize, 0usize, 0usize);
        for remaining in (1..=budget).rev() {
            let k = self.plan(pool, lost & !attempted, remaining).next;
            if k == 6 {
                break;
            }
            let bit = 1 << k;
            assert_eq!(attempted & bit, 0);
            attempted |= bit;
            // A failed observation spends one attempt, but filters no worlds.
            if let Some(before) = observe(k) {
                known |= bit;
                if before {
                    value |= bit;
                    pool &= self.yes[k];
                } else {
                    pool &= !self.yes[k];
                }
            }
        }
        (self.classify(pool), attempted, known, value)
    }
}

#[test]
fn an_exhausted_budget_is_not_pass() {
    // H1 and N1 are required. The optional F2 membership bit is irrelevant.
    let rows: Rows = (0..2)
        .flat_map(|g| [0, 8, 32, 40].map(|s| (s | g, if s == 40 { 1 } else { 2 })))
        .collect();
    let m = Planner::new(&rows);
    assert_eq!(m.run(41, 0, |_| unreachable!()).0, Answer::Hold);
    assert_eq!(m.run(41, 1, |_| Some(true)).0, Answer::Hold);
    assert_eq!(m.run(41, 1, |_| Some(false)).0, Answer::Gap);
    assert_eq!(m.run(41, 2, |_| None).0, Answer::Hold);
    assert_eq!(
        m.run(41, 2, |k| if k == 3 { None } else { Some(false) }).0,
        Answer::Gap
    );
    let (pass, asked, _, _) = m.run(41, 3, |_| Some(true));
    assert_eq!((pass, asked), (Answer::Pass, 40));
    let (gap, asked, _, _) = m.run(41, 3, |_| Some(false));
    assert_eq!((gap, asked.count_ones()), (Answer::Gap, 1));
    assert_eq!(
        m.run(1, 3, |_| panic!("unnecessary membership query")).0,
        Answer::Hold
    );
    assert_eq!(m.classify(0), Answer::Hold);
}

#[derive(Default)]
pub(super) struct Stats {
    // all resolved / some resolved / none resolved, then signature counts
    // for pass / gap / held, actual and fixed-set asks, additional full groups.
    totals: [[[usize; 9]; 4]; 2],
    losses: one_loss::Losses,
    robust: robust::Stats67,
}
impl Stats {
    pub(super) fn verify(
        &mut self,
        rows: &Rows,
        lost: usize,
        n: usize,
        target: usize,
        weight: usize,
    ) {
        let m = Planner::new(rows);
        self.losses.check(&m, rows, lost, target, weight);
        self.robust.check(&m, rows, lost, target, weight);
        let mut prev = rows.len();
        for budget in 0..=3 {
            let best = m.plan(m.pass | m.gap, lost, budget);
            let mut count = [0usize; 3];
            let mut total = 0usize;
            for &(s, actual) in rows {
                let (answer, asked, known, value) =
                    m.run(lost, budget, |k| Some(s & (1 << k) != 0));
                assert_eq!(asked & !lost, 0);
                assert_eq!(known, asked);
                assert!(asked.count_ones() as usize <= budget);
                total += asked.count_ones() as usize;
                // Direct independent grouping of all rows with these answers.
                let reference = outcome(rows, known, value);
                match answer {
                    Answer::Pass => {
                        assert_eq!((actual, reference), (1, 1));
                        count[0] += 1;
                    }
                    Answer::Gap => {
                        assert_eq!((actual, reference), (2, 2));
                        count[1] += 1;
                    }
                    Answer::Hold => {
                        assert_eq!(reference, 3);
                        count[2] += 1;
                    }
                }
            }
            assert_eq!((best.holds, best.cost), (count[2] as u32, total as u32));
            assert!(count[2] <= prev);
            prev = count[2];
            if budget >= n {
                assert_eq!(count[2], 0);
            }
            let a = &mut self.totals[target][budget];
            a[if count[2] == 0 {
                0
            } else if count[2] == rows.len() {
                2
            } else {
                1
            }] += weight;
            for j in 0..3 {
                a[3 + j] += count[j] * weight;
            }
            a[6] += total * weight;
            a[7] += rows.len() * budget.min(n) * weight;
            if count[2] == 0 && budget < n {
                a[8] += weight;
            }
        }
    }
    pub(super) fn report(self) {
        self.losses.report();
        self.robust.report();
        for (i, table) in self.totals.iter().enumerate() {
            for (budget, a) in table.iter().enumerate() {
                assert_eq!(a[..3].iter().sum::<usize>(), [334471, 163058][i]);
                println!(
                    "BUD64,F{},{budget},{}",
                    i + 1,
                    a.iter()
                        .map(|n| n.to_string())
                        .collect::<Vec<_>>()
                        .join(",")
                );
            }
        }
    }
}

#[path = "one_loss.rs"]
mod one_loss;

#[path = "robust.rs"]
mod robust;
