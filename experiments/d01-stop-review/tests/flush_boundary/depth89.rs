//! One adaptive policy per observed rounded key, with no original-rule selector.
use super::*;

fn decide89(
    rows: &Rows,
    [first, no, yes]: Rule,
    limit: usize,
    mut ask: impl FnMut(usize) -> Option<bool>,
) -> Option<u8> {
    let (mut known, mut value, mut q) = (0, 0, first);
    for step in 0..=3 {
        match outcome(rows, known, value) {
            a @ (1 | 2) => return Some(a),
            3 if step < limit && step < 3 => {}
            _ => return None,
        }
        if ![8, 16, 32].contains(&q) || known & q != 0 {
            return None;
        }
        let answer = ask(q)?;
        known |= q;
        if answer {
            value |= q;
        }
        q = if step == 0 {
            if answer { yes } else { no }
        } else {
            56 ^ known
        };
    }
    None
}

// One shared first answer blocking BOTH possible second questions
// certifies that this root cannot guarantee depth two.
fn obstruction(rows: &Rows, root: usize) -> Option<String> {
    for answer in [0, root] {
        let mut pairs = vec![];
        for second in [8, 16, 32].into_iter().filter(|&q| q != root) {
            let mask = root | second;
            let pair = rows.iter().find_map(|&(s, v)| {
                if s & root != answer || v != 1 {
                    return None;
                }
                rows.iter()
                    .find(|&&(t, w)| w == 2 && (s ^ t) & mask == 0)
                    .map(|r| (s, r.0))
            });
            if let Some((a, b)) = pair {
                pairs.push(format!("{second}:{a}/{b}"));
            }
        }
        if pairs.len() == 2 {
            return Some(format!("{}|{}", answer, pairs.join("|")));
        }
    }
    None
}

#[derive(Default)]
pub(super) struct Audit {
    depth: [usize; 4],
    steps: [usize; 4],
    calls: usize,
    shown: [bool; 4],
}
impl Audit {
    pub(super) fn add(&mut self, key: Observed, rows: &Rows) {
        let bits = [8, 16, 32];
        let mut trials = 0;
        let mut best = None;
        let certs = bits.map(|q| obstruction(rows, q));
        for (j, root) in bits.into_iter().enumerate() {
            let mut root_depth = 4;
            for no in bits.into_iter().filter(|&b| b != root) {
                for yes in bits.into_iter().filter(|&b| b != root) {
                    let tree = [root, no, yes];
                    let mut worst = 0;
                    let mut cost = 0;
                    trials += 1;
                    for &(s, label) in rows {
                        let mut n = 0;
                        let result = decide89(rows, tree, 3, |q| {
                            n += 1;
                            Some(s & q != 0)
                        });
                        assert_eq!(result, Some(label));
                        worst = worst.max(n);
                        cost += n;
                    }
                    root_depth = root_depth.min(worst);
                    best = Some(best.map_or((worst, cost, tree), |prior| {
                        std::cmp::min(prior, (worst, cost, tree))
                    }));
                }
            }
            assert_eq!(root_depth == 3, certs[j].is_some());
        }
        assert_eq!(trials, 12);
        let (depth, cost, tree) = best.unwrap();
        let mut total = 0;
        let mut longest = 0;
        let mut next = BTreeMap::new();
        for &(s, label) in rows {
            let mut pool = rows.clone();
            let mut path = Vec::new();
            let result = decide89(rows, tree, 3, |q| {
                assert!(pool.iter().any(|r| r.1 == 1) && pool.iter().any(|r| r.1 == 2));
                if let Some(prev) = next.insert(path.clone(), q) {
                    assert_eq!(prev, q);
                }
                let bit = s & q;
                pool.retain(|r| r.0 & q == bit);
                path.push((q, bit));
                Some(bit != 0)
            });
            assert_eq!(result, Some(label));
            assert!(!pool.is_empty() && pool.iter().all(|r| r.1 == label));
            for stop in 0..path.len() {
                let mut n = 0;
                assert_eq!(
                    decide89(rows, tree, stop, |q| {
                        n += 1;
                        Some(s & q != 0)
                    }),
                    None
                );
                assert_eq!(n, stop);
                n = 0;
                assert_eq!(
                    decide89(rows, tree, 3, |q| {
                        n += 1;
                        (n <= stop).then_some(s & q != 0)
                    }),
                    None
                );
                assert_eq!(n, stop + 1);
                self.calls += 1;
            }
            self.steps[path.len()] += 1;
            longest = longest.max(path.len());
            total += path.len();
        }
        assert_eq!((longest, total), (depth, cost));
        self.depth[depth] += 1;
        let ([h, t, n, a, b], _, lost, visible) = key;
        let [first, no, yes] = tree;
        let [x, y, z] = certs.map(|v| v.unwrap_or_default());
        if !self.shown[depth] || key == ([0; 5], 0, 60, 3) {
            println!("EX89 {key:?} depth={depth} tree={tree:?} H={x} T={y} N={z}");
            self.shown[depth] = true;
        }
        println!(
            "DPT89,{h},{t},{n},{a},{b},{lost},{visible},{},{first},{no},{yes},{depth},{cost},{x},{y},{z}",
            rows.len()
        );
    }
    pub(super) fn report(self) {
        assert_eq!(self.depth.iter().sum::<usize>(), 382);
        assert_eq!(self.steps.iter().sum::<usize>(), 4022);
        println!(
            "SUM89 keys={:?} candidates={:?} failure_positions={}",
            self.depth, self.steps, self.calls
        );
    }
}
#[test]
fn impossible_or_inseparable_never_passes() {
    assert_eq!(decide89(&vec![], [8, 16, 32], 3, |_| panic!()), None);
    assert_eq!(
        decide89(&vec![(0, 1), (0, 2)], [8, 16, 32], 3, |_| Some(false)),
        None
    );
    assert_eq!(
        decide89(&vec![(0, 2), (8, 1)], [16, 8, 8], 3, |_| Some(true)),
        None
    );
}

#[path = "missing90.rs"]
mod missing90;
