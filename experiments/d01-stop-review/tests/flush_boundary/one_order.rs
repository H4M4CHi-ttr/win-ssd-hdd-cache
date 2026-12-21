//! Select once from visible evidence; evaluate realized answers afterwards.
use super::*;

fn select_order(input: Input) -> Option<(usize, usize)> {
    assert_eq!(input.cuts, 15);
    let domain = input.derive()?;
    let mut best = None;
    for bit in [8, 16, 32] {
        if input.lost & bit == 0 {
            continue;
        }
        let mut labels = [0u8; 2];
        let mut counts = [0usize; 2];
        for &(s, v) in &domain {
            let i = usize::from(s & bit != 0);
            counts[i] += 1;
            labels[i] |= v;
        }
        let score: usize = (0..2)
            .filter(|&i| matches!(labels[i], 1 | 2))
            .map(|i| counts[i])
            .sum();
        if score > 0 && best.is_none_or(|(_, old)| score > old) {
            best = Some((bit, score));
        }
    }
    best
}

fn observe(input: Input, bit: usize, answer: Option<bool>) -> u8 {
    assert!(matches!(bit, 8 | 16 | 32) && input.lost & bit != 0);
    let Some(before) = answer else { return 3 };
    let evidence = Input {
        lost: input.lost ^ bit,
        visible: input.visible | if before { bit } else { 0 },
        ..input
    };
    evidence.derive().map_or(0, |r| outcome(&r, 0, 0))
}
#[derive(Default)]
pub(super) struct Audit75 {
    depth: depth76::Audit,
    totals: [[usize; 11]; 2],
    examples: [Option<(usize, String)>; 3],
}
impl Audit75 {
    pub(super) fn add(&mut self, input: Input) {
        let choice = select_order(input);
        let rows = input.derive().unwrap();
        assert_eq!(outcome(&rows, 0, 0), 3);
        let a = &mut self.totals[input.target];
        let mut fixed = [0usize; 3];
        let (mut hits, mut upper) = (0, 0);
        if let Some((bit, _)) = choice {
            assert_eq!(observe(input, bit, None), 3);
        }
        for &(s, label) in &rows {
            let answer = choice.map_or(3, |(bit, _)| observe(input, bit, Some(s & bit != 0)));
            assert!(answer == 3 || answer == label);
            a[2 + usize::from(answer)] += 1;
            hits += usize::from(answer != 3);
            // A certificate must separate this signature from all opposite
            // outcomes without using any other newly acquired evidence.
            let mut certs = vec![];
            for (i, bit) in [8, 16, 32].into_iter().enumerate() {
                if input.lost & bit == 0 {
                    continue;
                }
                if rows.iter().all(|&(t, v)| v == label || (s ^ t) & bit != 0) {
                    certs.push(bit);
                    fixed[i] += 1;
                }
            }
            upper += usize::from(!certs.is_empty());
            assert_eq!(answer != 3, choice.is_some_and(|(b, _)| certs.contains(&b)));
            let kind = if answer != 3 {
                0
            } else if certs.is_empty() {
                1
            } else {
                2
            };
            let score = rows.len() * 10 + input.lost.count_ones() as usize;
            if self.examples[kind].as_ref().is_none_or(|e| score < e.0) {
                self.examples[kind] = Some((
                    score,
                    format!(
                        "WIT75 {kind} {input:?} rows={rows:?} choice={choice:?} s={s} certs={certs:?}"
                    ),
                ));
            }
        }
        assert_eq!(hits, choice.map_or(0, |c| c.1));
        assert_eq!(hits, *fixed.iter().max().unwrap());
        assert!(hits <= upper && upper <= rows.len());
        let class = |n| {
            if n == rows.len() {
                0
            } else if n == 0 {
                2
            } else {
                1
            }
        };
        a[class(hits)] += 1;
        if class(hits) == 1 {
            self.depth.add(input, choice.unwrap().0);
        }
        a[6] += upper;
        a[7 + class(upper)] += 1;
        a[10] += usize::from(upper > hits);
    }
    pub(super) fn report(self) {
        self.depth.report();
        for (i, a) in self.totals.iter().enumerate() {
            assert_eq!(a[..3].iter().sum::<usize>(), [34044, 12517][i]);
            assert_eq!(a[..3].iter().sum::<usize>(), a[7..10].iter().sum::<usize>());
            println!(
                "ONE75,F{},{}",
                i + 1,
                a.iter()
                    .map(|v| v.to_string())
                    .collect::<Vec<_>>()
                    .join(",")
            );
        }
        for (_, example) in self.examples.into_iter().flatten() {
            println!("{example}");
        }
    }
}
#[test]
fn missing_answer_cannot_resolve_an_and() {
    let input = Input {
        ticks: [0; 5],
        cuts: 15,
        target: 1,
        lost: 41,
        visible: 0,
    };
    let (bit, _) = select_order(input).unwrap();
    assert_eq!(bit, 8);
    assert_eq!(observe(input, bit, None), 3);
    assert_eq!(observe(input, bit, Some(true)), 3);
    assert_eq!(observe(input, bit, Some(false)), 2);
}

#[path = "depth76.rs"]
mod depth76;
