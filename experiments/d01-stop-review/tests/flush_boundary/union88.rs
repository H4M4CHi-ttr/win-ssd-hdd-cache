//! Keep the full rounded domain, including possibilities absent from
//! the source tables. Do not select an original rule or an original clock.
use super::*;

fn decide(mut pool: Rows, budget: usize, mut ask: impl FnMut(usize) -> Option<bool>) -> Option<u8> {
    let mut used = 0;
    for bit in [8, 32, 16] {
        match outcome(&pool, 0, 0) {
            1 => return Some(1),
            2 => return Some(2),
            3 => {}
            _ => return None,
        }
        if pool.iter().all(|r| r.0 & bit == pool[0].0 & bit) {
            continue;
        }
        if used >= budget {
            return None;
        }
        let answer = ask(bit)?;
        used += 1;
        pool.retain(|r| (r.0 & bit != 0) == answer);
    }
    match outcome(&pool, 0, 0) {
        v @ (1 | 2) => Some(v),
        _ => None,
    }
}

fn replay_key(key: Observed, budget: usize, ask: impl FnMut(usize) -> Option<bool>) -> Option<u8> {
    let (ticks, target, lost, visible) = key;
    if target != 0 || lost & 56 != 56 || budget > 3 {
        return None;
    }
    let domain = Input {
        ticks,
        target,
        lost,
        visible,
        cuts: 15,
    }
    .derive()?;
    decide(domain, budget, ask)
}

pub(super) fn check(obj: usize, exact: &Table, merged: &BTreeMap<Observed, Vec<([i32; 5], Rule)>>) {
    let mut totals = [0usize; 10];
    let mut witness = false;
    let mut depth = depth89::Audit::default();
    for (&key, origins) in merged {
        let (ticks, target, lost, visible) = key;
        let template = Input {
            ticks,
            target,
            lost,
            visible,
            cuts: 15,
        };
        let domain = template.derive().unwrap();
        let mut originals = BTreeSet::new();
        let mut sources: BTreeSet<_> = origins.iter().map(|v| v.0).collect();
        if exact.contains_key(&key) {
            sources.insert(ticks);
            totals[0] += 1;
        }
        totals[1] += usize::from(sources.len() > 1);
        for &t in &sources {
            for row in (Input {
                ticks: t,
                ..template
            })
            .derive()
            .unwrap()
            {
                assert!(domain.contains(&row));
                originals.insert(row);
            }
        }
        totals[2] += originals.len();
        totals[3] += domain.len();
        if obj == 0 {
            depth.add(key, &domain);
        }
        // Compare identical visible prefixes even across different sources.
        let mut next = BTreeMap::new();
        let mut worst = 0;
        for &(s, label) in &domain {
            let mut known = 0;
            let mut path = Vec::new();
            let result = replay_key(key, 3, |bit| {
                assert_eq!(known & bit, 0);
                let prefix = (known, s & known);
                assert_eq!(outcome(&domain, known, s & known), 3);
                if let Some(prev) = next.insert(prefix, bit) {
                    assert_eq!(prev, bit);
                }
                known |= bit;
                path.push(bit);
                Some(s & bit != 0)
            });
            assert_eq!(result, Some(label));
            assert_eq!(outcome(&domain, known, s & known), label);
            let n = path.len();
            assert!((1..=3).contains(&n));
            worst = worst.max(n);
            totals[3 + n] += 1;
            let mut reverse = domain.clone();
            reverse.reverse();
            let mut check = vec![];
            assert_eq!(
                decide(reverse, 3, |b| {
                    check.push(b);
                    Some(s & b != 0)
                }),
                result
            );
            assert_eq!(check, path);
            for stop in 0..n {
                let mut calls = 0;
                assert_eq!(
                    replay_key(key, stop, |b| {
                        calls += 1;
                        Some(s & b != 0)
                    }),
                    None
                );
                assert_eq!(calls, stop);
                calls = 0;
                assert_eq!(
                    replay_key(key, 3, |b| {
                        calls += 1;
                        (calls <= stop).then_some(s & b != 0)
                    }),
                    None
                );
                assert_eq!(calls, stop + 1);
                totals[7] += 1;
            }
            if !witness && key == ([0; 5], 0, 60, 3) && n == 3 && originals.contains(&(s, label)) {
                let prefix = path[0] | path[1];
                if let Some(other) = originals
                    .iter()
                    .find(|&&(t, v)| v != label && (s ^ t) & prefix == 0)
                {
                    println!("EX88 {key:?} path={path:?} first=({s},{label}) other={other:?}");
                    witness = true;
                }
            }
        }
        totals[8] += usize::from(worst == 3);
        totals[9] += usize::from(origins.iter().map(|v| v.1).collect::<BTreeSet<_>>().len() > 1);
    }
    assert_eq!(
        (merged.len(), totals[0], totals[9]),
        (382, 199, [54, 62][obj])
    );
    assert_eq!(totals[3], totals[4..7].iter().sum::<usize>());
    assert!(witness);
    if obj == 0 {
        depth.report();
    }
    println!(
        "UNI88,{obj},382,{}",
        totals
            .iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>()
            .join(",")
    );
}
#[test]
fn no_guess_on_conflict_or_empty_domain() {
    for pool in [vec![], vec![(0, 1), (0, 2)]] {
        assert_eq!(decide(pool, 3, |_| panic!("no separating bit")), None);
    }
    assert_eq!(decide(vec![(0, 2), (24, 1)], 3, |b| Some(b == 8)), Some(1));
    assert_eq!(decide(vec![(0, 2), (8, 1), (24, 2)], 3, |_| None), None);
}

#[path = "depth89.rs"]
mod depth89;
