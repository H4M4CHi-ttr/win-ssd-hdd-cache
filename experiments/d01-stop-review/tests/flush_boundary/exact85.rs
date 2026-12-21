//! Exact search over ties admitted by 83. Keep one witness for each
//! (number selected at the boundary, six query counts) at a fixed prefix.
use super::*;
use std::collections::BTreeMap;
type State = (usize, Counts);
const INF: i64 = i64::MAX / 8;
fn add(a: Counts, b: Counts) -> Counts {
    std::array::from_fn(|j| a[j] + b[j])
}

fn solve(
    groups: &[Group],
    pts: &[Point],
    oracle: &[(Vec<i64>, i64)],
    obj: usize,
    k: usize,
    limit: Line,
) -> (Line, Counts, Vec<u8>) {
    let mut keys: Vec<_> = groups.iter().map(|g| g.key).collect();
    keys.sort_unstable();
    let boundary = keys[k - 1];
    let need = k - keys.iter().filter(|&&v| v < boundary).count();
    let mut start = [0; 6];
    let mut witness = vec![0; groups.len()];
    let mut variable = vec![];
    for (idx, g) in groups.iter().enumerate() {
        let mut choices = BTreeMap::new();
        for side in 0..2 {
            if (side == 0 && g.key < boundary) || (side == 1 && g.key > boundary) {
                continue;
            }
            for (j, &c) in g.opts[side].iter().enumerate() {
                let extra = usize::from(g.key == boundary && side == 1);
                assert!(j < 16);
                choices.insert((extra, c), (16 * side + j) as u8);
            }
        }
        if choices.len() == 1 {
            let ((extra, c), token) = choices.into_iter().next().unwrap();
            assert_eq!(extra, 0);
            start = add(start, c);
            witness[idx] = token;
        } else {
            variable.push((idx, choices));
        }
    }
    variable.sort_by_key(|(idx, _)| groups[*idx].key != boundary);
    let n = variable.len();
    let mut restrictive = vec![];
    for (j, &p) in pts.iter().enumerate() {
        let (ref min, opt) = oracle[j];
        let den = if obj == 0 {
            10 * (1597 + 933 * p.1)
        } else {
            opt
        };
        let ceiling = opt + limit.0 * den / limit.1;
        let mut suffix = vec![vec![INF; need + 1]; n + 1];
        suffix[n][0] = 0;
        for t in (0..n).rev() {
            for &(extra, c) in variable[t].1.keys() {
                let v = value(c, p);
                for remaining in extra..=need {
                    suffix[t][remaining] =
                        suffix[t][remaining].min(v + suffix[t + 1][remaining - extra]);
                }
            }
        }
        assert_eq!(value(start, p) + suffix[0][need], min[k]);
        restrictive.push((ceiling - min[k], p, ceiling, suffix));
    }
    restrictive.sort_by_key(|x| x.0);
    let mut states = BTreeMap::<State, Vec<u8>>::from([((0, start), witness)]);
    let mut peak = 0;
    for (t, (idx, choices)) in variable.iter().enumerate() {
        let mut next = BTreeMap::new();
        for ((picked, base), path) in states {
            for (&(extra, delta), &token) in choices {
                let count = picked + extra;
                if count > need {
                    continue;
                }
                let c = add(base, delta);
                if next.contains_key(&(count, c)) {
                    continue;
                }
                if restrictive.iter().any(|(_, p, ceiling, suffix)| {
                    value(c, *p) + suffix[t + 1][need - count] > *ceiling
                }) {
                    continue;
                }
                let mut copy = path.clone();
                copy[*idx] = token;
                next.insert((count, c), copy);
            }
        }
        peak = peak.max(next.len());
        states = next;
        if states.is_empty() {
            break;
        }
    }
    println!("TRY85 obj={obj} k={k} peak={peak} final={}", states.len());
    let mut result = ((1, 0), [0; 6], vec![]);
    for ((count, c), path) in states {
        assert_eq!(count, need);
        let mut worst = ((0, 1), 0);
        for (j, &p) in pts.iter().enumerate() {
            let opt = oracle[j].1;
            let den = if obj == 0 {
                10 * (1597 + 933 * p.1)
            } else {
                opt
            };
            update(&mut worst, fraction(value(c, p) - opt, den), j);
        }
        if lt(worst.0, result.0) {
            result = (worst.0, c, path);
        }
    }
    result
}

pub(super) fn verify(groups: &[Group], pts: &[Point], oracle: &[(Vec<i64>, i64)]) {
    for (obj, (lower, upper)) in [((840, 1597), (849, 1597)), ((548, 1847), (1732, 5699))]
        .into_iter()
        .enumerate()
    {
        let mut best = (1, 0);
        let mut relaxed = (1, 0);
        let mut picked = None;
        for k in 0..260 {
            let mut bound = ((0, 1), 0);
            for (j, &p) in pts.iter().enumerate() {
                let (ref min, opt) = oracle[j];
                let den = if obj == 0 {
                    10 * (1597 + 933 * p.1)
                } else {
                    opt
                };
                update(&mut bound, fraction(min[k] - opt, den), j);
            }
            if lt(bound.0, relaxed) {
                relaxed = bound.0;
            }
            if lt(upper, bound.0) {
                continue;
            }
            let (score, c, path) = solve(groups, pts, oracle, obj, k, upper);
            if lt(score, best) {
                best = score;
                picked = Some((k, c, path));
            }
        }
        assert_eq!(relaxed, lower);
        assert!(!lt(best, lower) && !lt(upper, best));
        let (k, c, path) = picked.unwrap();
        let mut actual = [0; 6];
        let mut fast = 0;
        for (idx, (&token, g)) in path.iter().zip(groups).enumerate() {
            let side = usize::from(token / 16);
            let j = usize::from(token % 16);
            fast += side;
            let counts = g.opts[side][j];
            actual = add(actual, counts);
            println!(
                "FIX85,{obj},{k},{idx},{side},{j},{},{},{},{},{},{}",
                counts[0], counts[1], counts[2], counts[3], counts[4], counts[5]
            );
        }
        assert_eq!((fast, actual), (k, c));
        let mut worst = ((0, 1), 0);
        for (j, &p) in pts.iter().enumerate() {
            let opt = oracle[j].1;
            let den = if obj == 0 {
                10 * (1597 + 933 * p.1)
            } else {
                opt
            };
            update(&mut worst, fraction(value(actual, p) - opt, den), j);
        }
        assert_eq!(worst.0, best);
        println!(
            "END85 obj={obj} k={k} result={best:?} worst={} counts={c:?}",
            worst.1
        );
    }
}
