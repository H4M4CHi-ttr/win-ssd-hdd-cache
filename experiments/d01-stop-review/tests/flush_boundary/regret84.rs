//! Freeze a comparison policy before learning the price or frequency.
use super::*;
type Point = ([i64; 3], i64);
fn value(c: Counts, (p, r): Point) -> i64 {
    (0..3).map(|i| p[i] * (c[i] + r * c[i + 3])).sum()
}
fn policies(g: &[Group], mode: usize, design: Point) -> Vec<Counts> {
    let mut base = [0; 6];
    let mut changes = vec![];
    for (i, group) in g.iter().enumerate() {
        let pick = |v: &Vec<Counts>| match mode {
            0 | 1 => v[0],
            2 | 3 => *v.last().unwrap(),
            _ => *v.iter().min_by_key(|&&c| value(c, design)).unwrap(),
        };
        let a = pick(&group.opts[0]);
        let b = pick(&group.opts[1]);
        let delta: Counts = std::array::from_fn(|j| b[j] - a[j]);
        for j in 0..6 {
            base[j] += a[j];
        }
        let rank = match mode {
            0 | 2 => i as i64,
            1 | 3 => -(i as i64),
            _ => value(delta, design),
        };
        changes.push((group.key, rank, delta));
    }
    changes.sort_unstable();
    let mut result = vec![base];
    for (_, _, delta) in changes.into_iter().take(259) {
        for j in 0..6 {
            base[j] += delta[j];
        }
        result.push(base);
    }
    result
}
fn fraction(x: i64, den: i64) -> Line {
    assert!(x >= 0 && den > 0);
    ratio(x, den)
}
fn update(prev: &mut (Line, usize), v: Line, idx: usize) {
    if lt(prev.0, v) {
        *prev = (v, idx);
    }
}
fn write_row(kind: &str, mode: usize, k: usize, scores: [(Line, usize); 2]) {
    let [((a, b), u), ((c, d), v)] = scores;
    println!("RGT84,{kind},{mode},{k},{a},{b},{u},{c},{d},{v}");
}
pub(super) fn verify(groups: &[Group]) {
    let mut pts = vec![];
    for h in [5, 10, 20] {
        for t in [5, 10, 20] {
            for n in [5, 10, 20] {
                for r in [0, 10] {
                    pts.push(([h, t, n], r));
                }
            }
        }
    }
    for k in 0..3 {
        for price in [9, 11] {
            let mut p = [10; 3];
            p[k] = price;
            for r in [0, 10] {
                pts.push((p, r));
            }
        }
    }
    assert_eq!(pts.len(), 66);
    let mut oracle = Vec::new();
    for (j, &pt) in pts.iter().enumerate() {
        let best = policies(groups, 4, pt);
        let costs: Vec<_> = best.iter().map(|&c| value(c, pt)).collect();
        let optimum = *costs.iter().min().unwrap();
        let ([h, t, n], r) = pt;
        // Check against the independently saved lower envelope from 83.
        let scale = if j < 54 { 5 } else { 1 };
        let saved = include_str!("../../fixtures/envelope83.csv")
            .lines()
            .skip(1)
            .filter(|s| s.starts_with("4,"))
            .filter_map(|s| {
                let v: Vec<i64> = s.split(',').map(|x| x.parse().unwrap()).collect();
                ([v[1] * scale, v[2] * scale, v[3] * scale] == [h, t, n]
                    && v[7] <= r * v[8]
                    && r * v[10] <= v[9])
                    .then_some(scale * (v[5] + r * v[6]))
            })
            .min()
            .unwrap();
        assert_eq!(optimum, saved);
        println!("PT84,{j},{h},{t},{n},{r},{optimum}");
        oracle.push((costs, optimum));
    }
    exact85::verify(groups, &pts, &oracle);
    let evaluate = |candidate: Option<Counts>, k: usize| {
        let mut scores = [((0, 1), 0); 2];
        for (j, &pt) in pts.iter().enumerate() {
            let (ref costs, opt) = oracle[j];
            let expense = candidate.map_or(costs[k], |c| value(c, pt));
            assert!(expense >= costs[k]);
            let delta = expense - opt;
            update(&mut scores[0], fraction(delta, 10 * (1597 + 933 * pt.1)), j);
            update(&mut scores[1], fraction(delta, opt), j);
        }
        scores
    };
    // A relaxation: k stays fixed but the ties may adapt per scenario.
    for k in 0..260 {
        write_row("bound", 0, k, evaluate(None, k));
    }
    for mode in 0usize..70 {
        let design = pts[mode.saturating_sub(4)];
        for (k, c) in policies(groups, mode, design).into_iter().enumerate() {
            write_row("fixed", mode, k, evaluate(Some(c), k));
        }
    }
}

#[path = "exact85.rs"]
mod exact85;
