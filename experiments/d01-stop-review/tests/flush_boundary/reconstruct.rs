//! No recorded histories, replay outcomes or missing answers at the input.
use super::*;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug)]
struct Input {
    ticks: [i32; 5],
    cuts: u8,
    target: usize,
    lost: usize,
    visible: usize,
}
impl Input {
    fn derive(self) -> Option<Rows> {
        if self.cuts == 0
            || self.cuts > 15
            || self.target > 1
            || self.lost >= 64
            || self.visible >= 64
            || self.visible & self.lost != 0
        {
            return None;
        }
        // For each feasible epoch assignment, project the five events
        // onto the two sides of the target terminal. Simultaneous ticks
        // leave both directions possible. No order between epochs.
        let mut rows = Rows::new();
        for sig in 0usize..64 {
            let membership = sig & 7;
            if !matches!(membership, 0 | 1 | 3 | 7) || (sig & !self.lost) != self.visible {
                continue;
            }
            let cut = membership.count_ones();
            if self.cuts & (1 << cut) == 0 {
                continue;
            }
            let epoch = [
                true,
                membership & 4 != 0,
                membership & 2 != 0,
                false,
                membership & 1 != 0,
            ];
            let end = 3 + self.target;
            let side = |i: usize| {
                if i == end {
                    1
                } else if sig & (8 << i) != 0 {
                    0
                } else {
                    2
                }
            };
            // Other completion is unconstrained and can be inserted in
            // the sorted order in its epoch without changing the cut.
            let ids = [0, 1, 2, end];
            if ids.iter().any(|&i| {
                ids.iter().any(|&j| {
                    epoch[i] == epoch[j] && self.ticks[i] < self.ticks[j] && side(i) > side(j)
                })
            }) {
                continue;
            }
            let durable = sig & 8 != 0 && (sig & 32 != 0 || (self.target == 0 && sig & 16 != 0));
            rows.push((sig, if durable { 1 } else { 2 }));
        }
        (!rows.is_empty()).then_some(rows)
    }
}
// Same policy and tie order as 69/71, recomputed from compatible bit
// patterns only. No evidence oracle or candidate identifiers are read.
fn compile(input: Input) -> Option<(Rows, [u8; 13])> {
    let rows = input.derive()?;
    if outcome(&rows, 0, 0) != 3 {
        return None;
    }
    let m = Planner::new(&rows);
    let p = m.pass | m.gap;
    let lost = input.lost;
    let cost = normal_floor(&rows, lost, 3)? as u32;
    let mut must = [0u64; 6];
    for (k, mask) in must.iter_mut().enumerate() {
        for &(s, _) in &rows {
            let (result, _, _, _) = m.run(lost, 3, |q| (q != k).then_some(s & (1 << q) != 0));
            if result != Answer::Hold {
                *mask |= 1 << s;
            }
        }
    }
    let plans = constrained(&m, p, lost, 3, true, 0, &must);
    let first = plans
        .iter()
        .filter(|t| t.normal == cost)
        .max_by_key(|t| t.safe.count_ones())?;
    let base = failures(first, &rows, lost);
    let mut wanted = 0;
    for &(s, _) in &rows {
        if base[5] & (1 << s) != 0 {
            continue;
        }
        let mut need = base;
        need[5] |= 1 << s;
        if constrained(&m, p, lost, 3, true, 0, &need)
            .iter()
            .any(|t| t.normal == cost)
        {
            wanted |= 1 << s;
        }
    }
    let nodes = if wanted == 0 {
        first.nodes
    } else {
        select(&m, lost, cost as usize, base, wanted).nodes
    };
    Some((rows, nodes))
}

#[derive(Default)]
pub(super) struct Audit {
    expected: BTreeMap<(usize, usize, Rows), ([u8; 13], usize, bool)>,
}
impl Audit {
    pub(super) fn record(
        &mut self,
        target: usize,
        lost: usize,
        rows: &Rows,
        nodes: [u8; 13],
        weight: usize,
        changed: bool,
    ) {
        let e = self
            .expected
            .entry((target, lost, rows.clone()))
            .or_insert((nodes, 0, changed));
        assert_eq!((e.0, e.2), (nodes, changed));
        e.1 += weight;
    }
    pub(super) fn verify(mut self) {
        let mut inputs = 0;
        let mut total = [[0usize; 4]; 2];
        let mut seen = BTreeMap::new();
        let mut collision = None;
        // Fixture columns 0..6 only: five readings, allowed cut mask, target.
        for line in include_str!("../../fixtures/minimum-partial.csv")
            .lines()
            .skip(1)
        {
            let mut fields = line.split(',');
            let ticks = std::array::from_fn(|_| fields.next().unwrap().parse().unwrap());
            let cuts = fields.next().unwrap().parse().unwrap();
            let target = match fields.next().unwrap() {
                "F1" => 0,
                "F2" => 1,
                _ => panic!(),
            };
            inputs += 1;
            let initial = Input {
                ticks,
                cuts,
                target,
                lost: 63,
                visible: 0,
            };
            let domain = initial.derive().unwrap();
            for lost in 1usize..63 {
                if lost & 7 == 0 || lost & 56 == 0 {
                    continue;
                }
                let mut signatures = 0u64;
                for &(s, _) in &domain {
                    signatures |= 1u64 << (s & !lost);
                }
                while signatures != 0 {
                    let visible = signatures.trailing_zeros() as usize;
                    signatures &= signatures - 1;
                    let input = Input {
                        lost,
                        visible,
                        ..initial
                    };
                    let group = input.derive().unwrap();
                    if outcome(&group, 0, 0) != 3 {
                        continue;
                    }
                    // Memoize only the computed plan, not the reference.
                    let key = (target, lost, group);
                    let nodes = *seen.entry(key.clone()).or_insert_with(|| {
                        let (derived, plan) = compile(input).unwrap();
                        assert_eq!(derived, key.2);
                        plan
                    });
                    let (expected, remaining, changed) = self.expected.get_mut(&key).unwrap();
                    assert_eq!(nodes, *expected);
                    *remaining = remaining.checked_sub(1).unwrap();
                    let a = &mut total[target];
                    a[0] += 1;
                    a[1] += usize::from(*changed);
                    for &(s, label) in &key.2 {
                        let (answer, n) = simulate(&nodes, &key.2, lost, s, 6);
                        assert_eq!(answer, label);
                        a[2] += 1;
                        a[3] += n;
                    }
                    if collision.is_none() {
                        for other in 3u8..=15 {
                            if other == cuts || other.count_ones() < 2 {
                                continue;
                            }
                            if let Some((_, plan)) = compile(Input {
                                cuts: other,
                                ..input
                            }) {
                                if plan[0] != nodes[0] {
                                    collision = Some((input, nodes[0], other, plan[0]));
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(inputs, 9313);
        assert!(self.expected.values().all(|e| e.1 == 0));
        assert_eq!(
            total,
            [
                [334471, 210, 1183266, 1301558],
                [163058, 154, 556138, 615116]
            ]
        );
        println!(
            "RUN72 inputs={inputs} classes={} collision={:?}",
            seen.len(),
            collision.unwrap()
        );
        for (i, [groups, changed, sigs, cost]) in total.into_iter().enumerate() {
            println!("OBS72,F{},{groups},{changed},{sigs},{cost}", i + 1);
        }
    }
}

#[test]
fn absent_cut_domain_or_hidden_answer_is_invalid() {
    let input = Input {
        ticks: [0; 5],
        cuts: 3,
        target: 0,
        lost: 63,
        visible: 0,
    };
    assert!(input.derive().is_some());
    assert!(Input { cuts: 0, ..input }.derive().is_none());
    assert!(
        Input {
            visible: 8,
            ..input
        }
        .derive()
        .is_none()
    );
    assert!(
        Input {
            lost: 0,
            visible: 2,
            ..input
        }
        .derive()
        .is_none()
    );
}

#[path = "four_cuts.rs"]
mod four_cuts;
