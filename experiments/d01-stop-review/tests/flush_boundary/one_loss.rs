//! Inject one failure at each reachable request of the original policy.
use super::*;

#[derive(Default)]
pub(super) struct Losses([[[[usize; 4]; 3]; 3]; 2], reselect::Audit);

impl Losses {
    pub(super) fn check(
        &mut self,
        m: &Planner,
        rows: &Rows,
        lost: usize,
        target: usize,
        weight: usize,
    ) {
        for budget in 1..=3 {
            for &(s, label) in rows {
                let mut path = Vec::new();
                m.run(lost, budget, |k| {
                    path.push(k);
                    Some(s & (1 << k) != 0)
                });
                for (pos, &missing) in path.iter().enumerate() {
                    let (mut seen, mut received, mut step) = (0usize, 0usize, 0usize);
                    let (result, tried, known, value) = m.run(lost, budget, |k| {
                        let bit = 1 << k;
                        assert_ne!(lost & bit, 0);
                        assert_eq!(seen & bit, 0);
                        if step <= pos {
                            assert_eq!(k, path[step]);
                        }
                        seen |= bit;
                        step += 1;
                        if k == missing {
                            assert_eq!(outcome(rows, received, s & received), 3);
                            None
                        } else {
                            received |= bit;
                            Some(s & bit != 0)
                        }
                    });
                    assert!(step <= budget);
                    assert_eq!((tried, known, value), (seen, received, s & received));
                    assert_eq!(seen ^ received, 1 << missing);
                    // Compare only actually returned answers. The ceiling uses
                    // every remaining bit and is never passed to the policy.
                    let visible = outcome(rows, received, s & received);
                    let rest = lost & !(1 << missing);
                    let ceiling = outcome(rows, rest, s & rest);
                    let bucket =
                        match result {
                            Answer::Pass => {
                                assert_eq!((visible, ceiling, label), (1, 1, 1));
                                0
                            }
                            Answer::Gap => {
                                assert_eq!((visible, ceiling, label), (2, 2, 2));
                                1
                            }
                            Answer::Hold => {
                                assert_eq!(visible, 3);
                                if ceiling == 3 {
                                    assert!(rows.iter().any(
                                        |&(other, v)| v != label && (s ^ other) == 1 << missing
                                    ));
                                    3
                                } else {
                                    assert_eq!(ceiling, label);
                                    if budget == 3 {
                                        self.1.check(
                                            m,
                                            rows,
                                            lost,
                                            &path[..pos],
                                            missing,
                                            s,
                                            target,
                                            weight,
                                        );
                                    }
                                    2
                                }
                            }
                        };
                    self.0[target][budget - 1][pos][bucket] += weight;
                }
            }
        }
    }

    pub(super) fn report(self) {
        self.1.report();
        for (target, budgets) in self.0.iter().enumerate() {
            for (b, positions) in budgets.iter().enumerate() {
                for (p, &[pass, gap, limited, ambiguous]) in
                    positions.iter().enumerate().take(b + 1)
                {
                    if p == b {
                        assert_eq!(pass + gap, 0);
                    }
                    println!(
                        "LOSS65,F{},{},{},{pass},{gap},{limited},{ambiguous}",
                        target + 1,
                        b + 1,
                        p + 1
                    );
                }
            }
        }
    }
}

#[test]
fn failed_second_query_does_not_choose_a_world() {
    // Two independent bits needed. The third can duplicate the second.
    for duplicate in [true, false] {
        let rows: Rows = vec![
            (0, 2),
            (8, 2),
            (if duplicate { 48 } else { 16 }, 2),
            (if duplicate { 56 } else { 24 }, 1),
        ];
        let m = Planner::new(&rows);
        let mut ask = Vec::new();
        let (answer, _, known, _) = m.run(56, 3, |k| {
            ask.push(k);
            (k != 4).then_some(true)
        });
        if duplicate {
            assert_eq!((answer, known, ask), (Answer::Pass, 40, vec![3, 4, 5]));
        } else {
            assert_eq!((answer, known, ask), (Answer::Hold, 8, vec![3, 4]));
        }
    }
}

#[path = "reselect.rs"]
mod reselect;
