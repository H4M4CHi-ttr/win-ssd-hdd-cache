//! Reweight the original one-comparison signatures. Freeze the 260
//! protection-first policies before varying the frequency multiplier.
use super::*;
use std::collections::BTreeSet;
type Line = (i64, i64); // other comparisons, old-singleton comparisons

fn gcd(a: i64, b: i64) -> i64 {
    if b == 0 { a.abs() } else { gcd(b, a % b) }
}
fn cost((a, b): Line, (n, d): Line) -> i64 {
    a * d + b * n
}
fn winners(lines: &[Line], r: Line) -> Vec<usize> {
    let min = lines.iter().map(|&x| cost(x, r)).min().unwrap();
    lines
        .iter()
        .enumerate()
        .filter_map(|(k, &x)| (cost(x, r) == min).then_some(k))
        .collect()
}
fn replay(i: Input, old: u64, c: Choice) -> Line {
    let [root, no, yes] = c.tree;
    let mut result = (0, 0);
    for (s, label) in i.derive().unwrap() {
        let second = if s & root == 0 { no } else { yes };
        let mut state = i;
        for (step, bit) in [root, second, 56 ^ root ^ second].into_iter().enumerate() {
            if old & (1 << s) != 0 {
                result.1 += 1;
            } else {
                result.0 += 1;
            }
            let answer = observe(state, bit, Some(s & bit != 0));
            if answer != 3 {
                assert_eq!(answer, label);
                break;
            }
            assert!(step < 2);
            state = after(state, bit, s & bit != 0);
        }
    }
    assert_eq!(result.0 + result.1, c.cost as i64);
    result
}
pub(super) fn verify(groups: &Protect) {
    let mut ordered = vec![];
    let mut line = (0, 0);
    for &(i, old, [slow, fast]) in &groups.0 {
        let x = replay(i, old, slow);
        let y = replay(i, old, fast);
        line.0 += x.0;
        line.1 += x.1;
        ordered.push((
            slow.kept,
            fast.cost as i64 - slow.cost as i64,
            (y.0 - x.0, y.1 - x.1),
        ));
    }
    ordered.sort_unstable();
    let mut lines = vec![];
    for (k, row) in include_str!("../../fixtures/tradeoff80.csv")
        .lines()
        .skip(1)
        .enumerate()
    {
        if k > 0 {
            let delta = ordered[k - 1].2;
            line.0 += delta.0;
            line.1 += delta.1;
        }
        let v: Vec<i64> = row.split(',').map(|x| x.parse().unwrap()).collect();
        assert_eq!(
            (k as i64, line.0 + line.1, line.1),
            (v[0], v[2], 1866 - v[1])
        );
        lines.push(line);
    }
    assert_eq!(lines.len(), 260);
    prices82::verify(groups, &lines);
    let major = [0, 50, 81, 123, 175, 214, 242, 249, 259];
    let mut points = BTreeSet::from([(0, 1)]);
    for j in 1..lines.len() {
        for i in 0..j {
            let n = lines[i].0 - lines[j].0;
            let d = lines[j].1 - lines[i].1;
            assert!(d > 0);
            let g = gcd(n, d);
            let r = (n / g, d / g);
            assert_eq!(cost(lines[i], r), cost(lines[j], r));
            // Exact probes on either side, including negative roots for algebra only.
            for sign in [-1, 1] {
                let probe = (2 * r.0 + sign, 2 * r.1);
                assert_eq!(
                    (cost(lines[j], probe) - cost(lines[i], probe)).signum(),
                    sign
                );
            }
            if n >= 0 {
                points.insert(r);
            }
            if major.contains(&i) && major.contains(&j) {
                println!(
                    "FRQ81,{i},{j},{},{},{},{},{},{},{}",
                    lines[i].0,
                    lines[i].1,
                    lines[j].0,
                    lines[j].1,
                    r.0,
                    r.1,
                    n >= 0 && winners(&lines, r).contains(&i)
                );
            }
        }
    }
    let mut sorted: Vec<_> = points.into_iter().collect();
    sorted.sort_by(|a, b| (a.0 * b.1).cmp(&(b.0 * a.1)));
    let mut prior = None;
    for (idx, &(n, d)) in sorted.iter().enumerate() {
        let tie = winners(&lines, (n, d));
        let (x, y) = sorted.get(idx + 1).copied().unwrap_or((n + d, d));
        let right = winners(&lines, (n + x, d + y));
        assert_eq!(right.len(), 1);
        if tie.len() > 1 || idx == 0 {
            assert!(tie.contains(&right[0]));
            if let Some(k) = prior {
                assert!(tie.contains(&k));
            }
            println!(
                "SW81 {n}/{d} tie={}..{} count={} next={}",
                tie[0],
                tie.last().unwrap(),
                tie.len(),
                right[0]
            );
        } else {
            assert_eq!(tie, right);
        }
        prior = Some(right[0]);
    }
    assert_eq!(prior, Some(0));
}

#[path = "prices82.rs"]
mod prices82;
