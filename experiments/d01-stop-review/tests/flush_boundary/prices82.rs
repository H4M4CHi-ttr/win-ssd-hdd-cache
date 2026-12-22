//! Separate unit cost of H/T/N from frequency of previously short paths.
use super::*;
type Counts = [i64; 6];
fn tally(i: Input, old: u64, c: Choice) -> Counts {
    let [first, no, yes] = c.tree;
    let rows = i.derive().unwrap();
    let mut counts = [0; 6];
    for &(s, label) in &rows {
        let second = if s & first == 0 { no } else { yes };
        let mut known = 0;
        for bit in [first, second, 56 ^ first ^ second] {
            let j = BITS.iter().position(|&v| v == bit).unwrap();
            counts[j + 3 * usize::from(old & (1 << s) != 0)] += 1;
            known |= bit;
            let v = outcome(&rows, known, s & known);
            if v != 3 {
                assert_eq!(v, label);
                break;
            }
        }
        assert_eq!(outcome(&rows, known, s & known), label);
    }
    assert_eq!(counts.iter().sum::<i64>(), c.cost as i64);
    counts
}
fn lt(x: Line, y: Line) -> bool {
    x.0 * y.1 < y.0 * x.1
}
fn ratio(n: i64, d: i64) -> Line {
    assert!(d > 0);
    let g = gcd(n, d);
    (n / g, d / g)
}
fn interval(lines: &[Line], i: usize) -> Option<(Line, Line)> {
    let (a, b) = lines[i];
    let mut lo = (0, 1);
    let mut hi = (1, 0); // infinity
    for &(x, y) in lines {
        if b == y && a > x {
            return None;
        }
        if b > y {
            let u = ratio(x - a, b - y);
            if lt(u, hi) {
                hi = u;
            }
        }
        if b < y {
            let l = ratio(a - x, y - b);
            if lt(lo, l) {
                lo = l;
            }
        }
    }
    (!lt(hi, lo)).then_some((lo, hi))
}
fn scan(all: &[Counts], prices: [i64; 3], prior: &[Line]) {
    let [h, t, n] = prices;
    let lines: Vec<_> = all
        .iter()
        .map(|&[a, b, c, d, e, f]| (a * h + b * t + c * n, d * h + e * t + f * n))
        .collect();
    if h == t && t == n {
        for (&(a, b), &v) in prior.iter().zip(&lines) {
            assert_eq!(v, (h * a, h * b));
        }
    }
    let mut edges = BTreeSet::from([(0, 1)]);
    let mut spans = vec![];
    for i in 0..lines.len() {
        let span = interval(&lines, i);
        if let Some((lo, hi)) = span {
            edges.insert(lo);
            if hi.1 != 0 {
                edges.insert(hi);
            }
            println!("ENV82,{h},{t},{n},{i},{},{},{},{}", lo.0, lo.1, hi.0, hi.1);
        }
        spans.push(span);
    }
    let mut xs: Vec<_> = edges.into_iter().collect();
    xs.sort_by(|a, b| (a.0 * b.1).cmp(&(b.0 * a.1)));
    if h == t && t == n {
        assert_eq!(xs, [(0, 1), (124, 207), (17, 24), (1, 1), (5, 2)]);
    }
    for (idx, &x) in xs.iter().enumerate() {
        let y = xs.get(idx + 1).copied().unwrap_or((1, 0));
        for r in [x, (x.0 + y.0, x.1 + y.1)] {
            let direct = winners(&lines, r);
            let expected: Vec<_> = spans
                .iter()
                .enumerate()
                .filter_map(|(k, s)| s.and_then(|(lo, hi)| (!lt(r, lo) && !lt(hi, r)).then_some(k)))
                .collect();
            assert_eq!(direct, expected);
        }
    }
}
pub(super) fn verify(g: &Protect, prior: &[Line]) {
    ties83::verify(g);
    let mut counts = [0; 6];
    let mut changes = vec![];
    for &(i, old, [slow, fast]) in &g.0 {
        let a = tally(i, old, slow);
        let b = tally(i, old, fast);
        for j in 0..6 {
            counts[j] += a[j];
        }
        let delta: Counts = std::array::from_fn(|j| b[j] - a[j]);
        changes.push((slow.kept, fast.cost as i64 - slow.cost as i64, delta));
    }
    // Equal-cost and equal-protection groups were indistinguishable in 81.
    // Use the original group enumeration order to break exact ties.
    changes.sort_by_key(|c| (c.0, c.1));
    let heterogeneous = changes
        .windows(2)
        .any(|w| w[0].0 == w[1].0 && w[0].1 == w[1].1 && w[0].2 != w[1].2);
    println!("TIE82 heterogeneous={heterogeneous}");
    let mut all = vec![counts];
    for (_, _, delta) in changes.into_iter().take(259) {
        for j in 0..6 {
            counts[j] += delta[j];
        }
        all.push(counts);
    }
    for (i, [a, b, c, d, e, f]) in all.iter().enumerate() {
        println!("CNT82,{i},{a},{b},{c},{d},{e},{f}");
    }
    for h in [1, 2, 4] {
        for t in [1, 2, 4] {
            for n in [1, 2, 4] {
                scan(&all, [h, t, n], prior);
            }
        }
    }
    for k in 0..3 {
        for price in [9, 11] {
            let mut p = [10; 3];
            p[k] = price;
            scan(&all, p, prior);
        }
    }
}
#[test]
fn equal_slopes_and_single_point_minima() {
    let l = [(0, 2), (1, 1), (2, 0), (2, 1)];
    assert_eq!(interval(&l, 1), Some(((1, 1), (1, 1))));
    assert_eq!(interval(&l, 3), None);
    assert_eq!(interval(&l, 2), Some(((1, 1), (1, 0))));
}

#[path = "ties83.rs"]
mod ties83;
