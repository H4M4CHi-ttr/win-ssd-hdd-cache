//! Count the first comparison in the depth. No membership query.
use super::*;
const BITS: [usize; 3] = [8, 16, 32];
const OPEN: usize = 4;

fn after(i: Input, b: usize, yes: bool) -> Input {
    assert!(BITS.contains(&b) && i.lost & b != 0);
    Input {
        lost: i.lost ^ b,
        visible: i.visible | if yes { b } else { 0 },
        ..i
    }
}

// A single policy for all signatures at this node. Ties use H,T,N order.
fn plan(i: Input, first: Option<usize>) -> (usize, usize) {
    let rows = i.derive().unwrap();
    if outcome(&rows, 0, 0) != 3 {
        return (0, 0);
    }
    let mut best = (OPEN, 0);
    for b in BITS {
        if i.lost & b == 0 || first.is_some_and(|k| k != b) {
            continue;
        }
        let mut worst = 0;
        for y in [false, true] {
            let child = after(i, b, y);
            if child.derive().is_some() {
                worst = worst.max(plan(child, None).0);
            }
        }
        if worst + 1 < best.0 {
            best = (worst + 1, b);
        }
    }
    best
}

// Independent certificate: after each answer to the first question,
// one common second bit must separate every opposite pair on that branch.
fn two(rows: &Rows, mask: usize, b: usize) -> bool {
    [0, b].into_iter().all(|v| {
        let mut options = mask & !b;
        let mut mixed = false;
        for &(s, a) in rows.iter().filter(|r| r.0 & b == v) {
            for &(t, c) in rows.iter().filter(|r| r.0 & b == v) {
                if a != c {
                    mixed = true;
                    options &= s ^ t;
                }
            }
        }
        !mixed || options != 0
    })
}
fn check_depth(rows: &Rows, mask: usize, b: usize) -> usize {
    if two(rows, mask, b) {
        2
    } else if rows
        .iter()
        .all(|&(s, a)| rows.iter().all(|&(t, c)| a == c || (s ^ t) & mask != 0))
    {
        3
    } else {
        OPEN
    }
}

#[derive(Default)]
pub(super) struct Audit {
    budget: budget78::Audit78,
    counts: [[usize; 10]; 2],
    examples: [Option<(usize, String)>; 3],
}
impl Audit {
    pub(super) fn add(&mut self, input: Input, first: usize) {
        assert_eq!(input.cuts, 15);
        let rows = input.derive().unwrap();
        let mask = input.lost & 56;
        let (fixed, root) = plan(input, Some(first));
        let (free, alt) = plan(input, None);
        assert_eq!(fixed, check_depth(&rows, mask, first));
        assert_eq!(
            free,
            BITS.into_iter()
                .filter(|b| b & mask != 0)
                .map(|b| check_depth(&rows, mask, b))
                .min()
                .unwrap()
        );
        assert!(free <= fixed);
        let a = &mut self.counts[input.target];
        a[fixed - 2] += 1;
        a[3 + free - 2] += 1;
        a[6] += usize::from(free < fixed);
        let mut costs = [[0usize; 64]; 2];
        for (index, (depth, bit)) in [(fixed, root), (free, alt)].into_iter().enumerate() {
            if depth == OPEN {
                continue;
            }
            let mut worst = 0;
            for &(s, label) in &rows {
                let mut state = input;
                let mut b = bit;
                let mut used = 0;
                while b != 0 {
                    assert!(used < 3);
                    let result = observe(state, b, Some(s & b != 0));
                    state = after(state, b, s & b != 0);
                    used += 1;
                    if result != 3 {
                        assert_eq!(result, label);
                        break;
                    }
                    b = plan(state, None).1;
                    assert_ne!(b, 0);
                }
                costs[index][s] = used;
                worst = worst.max(used);
                if index == 0 {
                    a[6 + used] += 1;
                }
            }
            assert_eq!(depth, worst);
        }
        if fixed > free {
            cost77::pair(input, &rows, [root, alt], &costs);
            self.budget.add(input, &rows, &costs[0]);
        }
        let case = if fixed > free { 2 } else { fixed - 2 };
        if case < 3
            && self.examples[case]
                .as_ref()
                .is_none_or(|r| rows.len() < r.0)
        {
            self.examples[case] = Some((
                rows.len(),
                format!(
                    "EX76 {input:?} rows={rows:?} first={first} fixed={fixed} alt={alt} free={free}"
                ),
            ));
        }
    }
    pub(super) fn report(self) {
        self.budget.report();
        for (i, a) in self.counts.iter().enumerate() {
            assert_eq!(a[..3].iter().sum::<usize>(), [3868, 2167][i]);
            assert_eq!(a[3..6].iter().sum::<usize>(), [3868, 2167][i]);
            assert_eq!(a[8] + a[9], [14162, 7387][i]);
            println!(
                "DEP76,F{},{}",
                i + 1,
                a.iter()
                    .map(|v| v.to_string())
                    .collect::<Vec<_>>()
                    .join(",")
            );
        }
        for (_, s) in self.examples.into_iter().flatten() {
            println!("{s}");
        }
    }
}
#[test]
fn same_order_opposite_labels_stay_open_in_reference() {
    assert_eq!(check_depth(&vec![(0, 1), (1, 2)], 56, 8), OPEN);
    // Synthetic multiplexer: first H selects T or N. Reversing the
    // first two questions can cost a third, even with adaptive answers.
    let rows: Rows = (0..8)
        .map(|x| {
            (
                x * 8,
                if x & (if x & 1 == 0 { 2 } else { 4 }) != 0 {
                    1
                } else {
                    2
                },
            )
        })
        .collect();
    assert_eq!(check_depth(&rows, 56, 8), 2);
    assert_eq!(check_depth(&rows, 56, 16), 3);
}

#[path = "cost77.rs"]
mod cost77;

#[path = "budget78.rs"]
mod budget78;
