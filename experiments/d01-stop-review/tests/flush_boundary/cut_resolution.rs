//! Each observed group is counted once. Empty cuts are incompatible.
use super::*;
use std::collections::BTreeSet;

fn class(v: [u8; 4]) -> Option<usize> {
    if join(v, 15) != 3 {
        return None;
    }
    let resolves = v.iter().any(|&r| matches!(r, 1 | 2));
    match (resolves, v.contains(&3)) {
        (true, false) => Some(0),
        (true, true) => Some(1),
        (false, true) => Some(2),
        _ => unreachable!(),
    }
}

#[derive(Default)]
pub(super) struct Audit {
    one: one_order::Audit75,
    keys: BTreeSet<([i32; 5], usize, usize, usize)>,
    totals: [[usize; 6]; 2],
    examples: [Option<(usize, String)>; 3],
}
impl Audit {
    pub(super) fn add(&mut self, input: Input, v: [u8; 4]) {
        let Some(c) = class(v) else { return };
        let Input {
            ticks,
            target,
            lost,
            visible,
            ..
        } = input;
        assert!(self.keys.insert((ticks, target, lost, visible)));
        let a = &mut self.totals[target];
        a[c] += 1;
        if c == 2 {
            self.one.add(input);
        }
        let mut n = 0;
        let mut detail = String::new();
        for (k, &recorded) in v.iter().enumerate() {
            let Some(rows) = (Input {
                cuts: 1 << k,
                ..input
            })
            .derive() else {
                assert_eq!(recorded, 0);
                continue;
            };
            n += rows.len();
            let pass = rows.iter().find(|r| r.1 == 1);
            let gap = rows.iter().find(|r| r.1 == 2);
            let answer = match (pass, gap) {
                (Some(p), Some(g)) => {
                    assert_eq!(p.0 & 7, g.0 & 7);
                    assert_ne!((p.0 ^ g.0) & 56, 0);
                    3
                }
                (Some(_), None) => 1,
                (None, Some(_)) => 2,
                _ => unreachable!(),
            };
            assert_eq!(answer, recorded);
            a[2 + usize::from(answer)] += 1;
            detail.push_str(&format!(" cut{}={rows:?}", k + 1));
        }
        let score = n * 10 + lost.count_ones() as usize;
        if self.examples[c].as_ref().is_none_or(|t| score < t.0) {
            self.examples[c] = Some((
                score,
                format!(
                    "CASE74 {c} F{} ticks={ticks:?} lost={lost} visible={visible}{detail}",
                    target + 1
                ),
            ));
        }
    }
    pub(super) fn report(self, stats: &[[usize; 10]; 2]) {
        assert_eq!(self.keys.len(), 62267);
        self.one.report();
        for (i, a) in self.totals.iter().enumerate() {
            assert_eq!(a[..3].iter().sum::<usize>(), stats[i][2]);
            assert_eq!(a[3..], [stats[i][6], stats[i][7], stats[i][5]]);
            println!(
                "CUT74,F{},{}",
                i + 1,
                a.iter()
                    .map(|v| v.to_string())
                    .collect::<Vec<_>>()
                    .join(",")
            );
        }
        for e in self.examples {
            println!("{}", e.unwrap().1);
        }
    }
}
#[test]
fn impossible_cuts_are_not_open_questions() {
    assert_eq!(class([0, 1, 0, 2]), Some(0));
    assert_eq!(class([0, 3, 0, 2]), Some(1));
    assert_eq!(class([0, 0, 3, 0]), Some(2));
    assert_eq!(class([0, 0, 0, 0]), None);
    assert_eq!(class([0, 1, 0, 1]), None);
}

#[path = "one_order.rs"]
mod one_order;
