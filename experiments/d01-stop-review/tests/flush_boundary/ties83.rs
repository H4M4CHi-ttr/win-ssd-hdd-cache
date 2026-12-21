//! Compare equal protection / equal normal cost representatives.
use super::*;
type Key = (usize, i64);
struct Group {
    key: Key,
    opts: [Vec<Counts>; 2],
    rules: [Vec<[usize; 3]>; 2],
}
fn enumerate(i: Input, old: u64, pair: [Choice; 2]) -> Group {
    let rows = i.derive().unwrap();
    let mut opts = [vec![], vec![]];
    let mut rules = [vec![], vec![]];
    for first in BITS {
        for no in BITS.into_iter().filter(|&q| q != first) {
            for yes in BITS.into_iter().filter(|&q| q != first) {
                let mut worst = 0;
                let mut mask = 0;
                let mut count = 0;
                for &(s, v) in &rows {
                    let second = if first & s == 0 { no } else { yes };
                    let mut known = 0;
                    for (j, b) in [first, second, 56 ^ first ^ second].into_iter().enumerate() {
                        known |= b;
                        count += 1;
                        let result = outcome(&rows, known, s & known);
                        if result != 3 {
                            assert_eq!(result, v);
                            if j == 0 {
                                mask |= old & (1 << s);
                            }
                            worst = worst.max(j + 1);
                            break;
                        }
                        assert!(j < 2);
                    }
                }
                let slot = 3 - worst;
                let c = pair[slot];
                if (count, mask) == (c.cost, c.mask) {
                    rules[slot].push([first, no, yes]);
                    opts[slot].push(tally(
                        i,
                        old,
                        Choice {
                            tree: [first, no, yes],
                            ..c
                        },
                    ));
                }
            }
        }
    }
    for j in 0..2 {
        assert_eq!(opts[j][0], tally(i, old, pair[j]));
    }
    Group {
        key: (pair[0].kept, pair[1].cost as i64 - pair[0].cost as i64),
        opts,
        rules,
    }
}
fn minus(a: Line, b: Line) -> Line {
    (a.0 - b.0, a.1 - b.1)
}
fn cuts(lines: &BTreeSet<Line>, out: &mut BTreeSet<Line>) {
    for &x in lines {
        for &y in lines {
            if x.1 > y.1 && y.0 >= x.0 {
                out.insert(ratio(y.0 - x.0, x.1 - y.1));
            }
        }
    }
}
fn scan83(groups: &[Group], p: [i64; 3]) {
    let [h, t, n] = p;
    let mut points = BTreeSet::from([(0, 1)]);
    let mut deltas = std::collections::BTreeMap::<Key, BTreeSet<Line>>::new();
    let mut menu = Vec::new();
    for g in groups {
        let both: [Vec<Line>; 2] = std::array::from_fn(|j| {
            g.opts[j]
                .iter()
                .map(|&[a, b, c, d, e, f]| (a * h + b * t + c * n, d * h + e * t + f * n))
                .collect()
        });
        for side in &both {
            cuts(&side.iter().copied().collect(), &mut points);
        }
        for &a in &both[0] {
            for &b in &both[1] {
                deltas.entry(g.key).or_default().insert(minus(b, a));
            }
        }
        menu.push((g.key, both));
    }
    for set in deltas.values() {
        cuts(set, &mut points);
    }
    let mut xs: Vec<_> = points.into_iter().collect();
    xs.sort_by(|a, b| (a.0 * b.1).cmp(&(b.0 * a.1)));
    xs.push((1, 0));
    let mut global = BTreeSet::new();
    // Between these breakpoints neither a local minimum nor the ordering
    // of any two tied group deltas can switch. Include one witness per k.
    for mode in 0..5 {
        let mut possible = BTreeSet::new();
        for pair in xs.windows(2) {
            let r = (pair[0].0 + pair[1].0, pair[0].1 + pair[1].1);
            let mut base = (0, 0);
            let mut changes = vec![];
            for (j, (key, both)) in menu.iter().enumerate() {
                let pick = |v: &Vec<Line>| match mode {
                    4 => *v.iter().min_by_key(|&&l| cost(l, r)).unwrap(),
                    2 | 3 => *v.last().unwrap(),
                    _ => v[0],
                };
                let slow = pick(&both[0]);
                let delta = minus(pick(&both[1]), slow);
                base.0 += slow.0;
                base.1 += slow.1;
                let rank = match mode {
                    4 => cost(delta, r),
                    1 | 3 => -(j as i64),
                    _ => j as i64,
                };
                changes.push((*key, rank, delta));
            }
            changes.sort_unstable();
            possible.insert((0, base));
            for (i, (_, _, d)) in changes.into_iter().take(259).enumerate() {
                base.0 += d.0;
                base.1 += d.1;
                possible.insert((i + 1, base));
            }
            if mode != 4 {
                break;
            }
        }
        let lines: Vec<_> = possible.iter().map(|&(_, l)| l).collect();
        let mut active = BTreeSet::new();
        for (j, &(k, l)) in possible.iter().enumerate() {
            if let Some((lo, hi)) = interval(&lines, j) {
                for at in [lo, (lo.0 + hi.0, lo.1 + hi.1)] {
                    assert_eq!(
                        cost(l, at),
                        lines.iter().map(|&x| cost(x, at)).min().unwrap()
                    );
                }
                active.insert((k, lo, hi));
                println!(
                    "ENV83,{mode},{h},{t},{n},{k},{},{},{},{},{},{}",
                    l.0, l.1, lo.0, lo.1, hi.0, hi.1
                );
            }
        }
        if mode == 0 {
            global = active.clone();
        }
        if h == t && t == n {
            assert_eq!(active, global);
        }
        if mode == 4 {
            // A weighted minimum including every representative cannot be
            // more costly than any fixed representative.
            for r in [(0, 1), (1, 2), (1, 1), (2, 1), (10, 1)] {
                let mut dp = vec![(0i64, 0i64, 0i64)];
                for ((loss, delta), both) in &menu {
                    let cheapest = |v: &Vec<Line>| v.iter().map(|&l| cost(l, r)).min().unwrap();
                    let a = cheapest(&both[0]);
                    let b = cheapest(&both[1]);
                    let mut next = vec![(i64::MAX, 0, 0); dp.len() + 1];
                    for (j, &x) in dp.iter().enumerate() {
                        next[j] = next[j].min((x.0, x.1, x.2 + a));
                        next[j + 1] = next[j + 1].min((x.0 + *loss as i64, x.1 + delta, x.2 + b));
                    }
                    dp = next;
                }
                for (k, &value) in dp.iter().take(260).enumerate() {
                    let actual = possible
                        .iter()
                        .filter(|v| v.0 == k)
                        .map(|v| cost(v.1, r))
                        .min()
                        .unwrap();
                    assert_eq!(actual, value.2);
                }
            }
        }
    }
}
pub(super) fn verify(g: &Protect) {
    let groups: Vec<_> =
        g.0.iter()
            .map(|&(i, old, pair)| enumerate(i, old, pair))
            .collect();
    println!(
        "TIE83 variable={}",
        groups
            .iter()
            .filter(|g| g.opts.iter().any(|v| v.iter().any(|a| a != &v[0])))
            .count()
    );
    portable86::verify(g, &groups);
    regret84::verify(&groups);
    for h in [1, 2, 4] {
        for t in [1, 2, 4] {
            for n in [1, 2, 4] {
                scan83(&groups, [h, t, n]);
            }
        }
    }
    for k in 0..3 {
        for c in [9, 11] {
            let mut p = [10; 3];
            p[k] = c;
            scan83(&groups, p);
        }
    }
}

#[path = "regret84.rs"]
mod regret84;

#[path = "portable86.rs"]
mod portable86;
