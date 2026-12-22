//! H = first byte of 7, B = both bytes of 2, T = second byte of 7.
//! Use only actual application comparisons, not issue/return times.
use super::*;
const PAIRS: [(usize, usize); 3] = [(0, 1), (1, 2), (0, 2)];
const ARCS: [(usize, usize); 6] = [(0, 1), (0, 2), (1, 0), (1, 2), (2, 0), (2, 1)];
fn signature(o: [usize; 3]) -> u8 {
    let mut rank = [0; 3];
    for (i, x) in o.into_iter().enumerate() {
        rank[x] = i;
    }
    PAIRS
        .iter()
        .enumerate()
        .fold(0, |v, (i, &(a, b))| v | (u8::from(rank[a] < rank[b]) << i))
}
fn minimal(cases: &[(u8, bool)]) -> Vec<u8> {
    // Every good/bad pair must differ on at least one observed comparison.
    let diffs: Vec<u8> = cases
        .iter()
        .filter(|v| v.1)
        .flat_map(|&(a, _)| cases.iter().filter(|v| !v.1).map(move |&(b, _)| a ^ b))
        .collect();
    if diffs.is_empty() {
        return vec![];
    }
    for n in 1..=3 {
        let sets: Vec<_> = (1u8..8)
            .filter(|s| s.count_ones() == n && diffs.iter().all(|d| s & d != 0))
            .collect();
        if !sets.is_empty() {
            return sets;
        }
    }
    panic!("same application order has incompatible results")
}

fn label(mask: u8) -> String {
    ["HB", "BT", "HT"]
        .iter()
        .enumerate()
        .filter_map(|(i, &s)| (mask & (1 << i) != 0).then_some(s))
        .collect::<Vec<_>>()
        .join("+")
}

#[test]
fn one_pair_does_not_always_resolve_the_result() {
    let e = interleaved();
    assert!(replay_fragments(&e, &[0, 2, 1], true));
    assert!(!replay_fragments(&e, &[0, 1, 2], true));
    let candidates = PERM25.map(|o| (signature(o), e.fragment_gaps(&o).unwrap().is_empty()));
    assert_eq!(minimal(&candidates), vec![3]);
    let filtered: Vec<_> = candidates.into_iter().filter(|v| v.0 & 5 == 5).collect();
    assert_eq!(minimal(&filtered), vec![2]);
}

#[test]
fn distinguish_all_mixed_inputs() {
    let mut counts = [0; 8];
    let mut mixed = 0;
    let mut decisions = std::collections::BTreeMap::new();
    let mut cases_seen = BTreeSet::new();
    for front in 1..=3 {
        for mask in 0..16 {
            let mut e = interleaved();
            e.front = front;
            e.durable = [(7, 0, 1), (7, 1, 2), (2, 0, 1), (2, 1, 2)]
                .into_iter()
                .enumerate()
                .filter_map(|(i, s)| (mask & (1 << i) != 0).then_some(s))
                .collect();
            let outcomes = PERM25.map(|o| e.fragment_gaps(&o).unwrap().is_empty());
            for bits in 0..64 {
                let mut edges = [0u8; 3];
                for (k, &(a, b)) in ARCS.iter().enumerate() {
                    if bits & (1 << k) != 0 {
                        edges[a] |= 1 << b;
                    }
                }
                let mut cases = vec![];
                for (i, o) in PERM25.iter().enumerate() {
                    if (0..3).all(|k| o[..k].iter().all(|&prev| edges[o[k]] & (1 << prev) == 0)) {
                        cases.push((signature(*o), outcomes[i]));
                    }
                }
                let sets = minimal(&cases);
                if sets.is_empty() {
                    continue;
                }
                mixed += 1;
                cases_seen.insert((front, mask, cases.clone()));
                let mut singles = Vec::new();
                let mut good = 0;
                // Group each possible observed direction by compatible world.
                // Cross-check all subsets independently of the difference test.
                let mut shortest = 4;
                let mut reference = Vec::new();
                for subset in 0u8..8 {
                    let mut buckets = [0u8; 8];
                    for &(sig, ok) in &cases {
                        buckets[(sig & subset) as usize] |= if ok { 1 } else { 2 };
                    }
                    if !buckets.contains(&3) {
                        let n = subset.count_ones();
                        if n < shortest {
                            shortest = n;
                            reference.clear();
                        }
                        if n == shortest {
                            reference.push(subset);
                        }
                    }
                }
                assert_eq!(sets, reference);
                for &(sig, ok) in &cases {
                    let idx = PERM25.iter().position(|&o| signature(o) == sig).unwrap();
                    let concrete = *decisions
                        .entry((front, mask, idx))
                        .or_insert_with(|| replay_fragments(&e, &PERM25[idx], true));
                    assert_eq!(concrete, ok);
                    good += usize::from(ok);
                }
                for (p, &(a, b)) in PAIRS.iter().enumerate() {
                    for (x, y, yes) in [(a, b, true), (b, a, false)] {
                        let mut more = edges;
                        more[x] |= 1 << y;
                        let bucket = cases
                            .iter()
                            .filter(|(s, _)| (s & (1 << p) != 0) == yes)
                            .fold(0u8, |v, &(_, ok)| v | if ok { 1 } else { 2 });
                        match (bucket, assess(&e, more)) {
                            (0, Contradiction)
                            | (1, Established)
                            | (2 | 3, Counterexample { .. }) => {}
                            _ => panic!("branch disagrees with replay"),
                        }
                        singles.push(["impossible", "pass", "gap", "mixed"][bucket as usize]);
                    }
                }
                let names = sets.iter().map(|&s| label(s)).collect::<Vec<_>>().join("|");
                for s in sets {
                    counts[s as usize] += 1;
                }
                println!(
                    "CASE36,{front},{mask},{bits},{good},{},{shortest},{names},{}",
                    cases.len() - good,
                    singles.join(",")
                );
            }
        }
    }
    assert_eq!(mixed, 124);
    println!(
        "SUMMARY36 mixed={mixed} unique={} masks={counts:?} cached_replays={}",
        cases_seen.len(),
        decisions.len()
    );
}
