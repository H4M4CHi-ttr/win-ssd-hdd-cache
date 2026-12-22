//! H1,H2,T1,T2,N1,N2 missing in all subsets. This removes only new
//! observations, never any of the input's previously established facts.
use super::*;

fn state(v: Option<bool>) -> usize {
    match v {
        Some(true) => 0,
        Some(false) => 1,
        None => 2,
    }
}

#[test]
fn absent_head_and_new_tail_are_not_positive_answers() {
    // F1 precedes F2. T precedes both; H2 is true and N1 false.
    // All four assignments of H1 and N2 are possible.
    let m = Model {
        yes: [3, 15, 15, 15, 0, 5],
        pass: [3, 5],
    };
    let p = recover(&m, 15, ALL ^ 33, |_| unreachable!());
    assert_eq!(p, 15);
    assert_eq!(m.outcome(p), Some([None, None]));
    let optimistic = m.outcome(p).unwrap().map(|x| x.unwrap_or(true));
    assert_eq!(optimistic, [true, true]);
    assert_eq!(
        m.outcome(m.observe(p, 0, Some(false))),
        Some([Some(false), None])
    );
    assert_eq!(
        m.outcome(m.observe(p, 5, Some(true))),
        Some([None, Some(true)])
    );
}

pub(in super::super) fn compare_loss(
    key: (usize, usize),
    cases: &[(usize, u8)],
    m: &Model,
    root: Pool,
    first: usize,
) {
    let variable = (0..6)
        .filter(|&k| !m.split(root, k).contains(&0))
        .fold(0usize, |mask, k| mask | (1 << k));
    let mut seen = [[None; 64]; 2];
    let mut distributions = [[0usize; 9]; 64];
    let mut cache = BTreeMap::new();
    for &(sig, _) in cases {
        for lost in 0usize..64 {
            let available = ALL ^ lost;
            let projected = sig & available;
            let outcomes = *cache.entry((lost, projected)).or_insert_with(|| {
                let mut p = root;
                for k in 0..6 {
                    if lost & (1 << k) != 0 {
                        p = m.observe(p, k, None);
                    }
                }
                assert_eq!(p, root);
                let mut asked = 0;
                let final_pool = recover(m, p, available, |k| {
                    assert_eq!((lost | asked) & (1 << k), 0);
                    asked |= 1 << k;
                    projected & (1 << k) != 0
                });
                // Independently group on ALL obtainable comparisons only.
                let mut compatible = 0u128;
                let mut possible = [0u8; 2];
                for (i, &(other, answer)) in cases.iter().enumerate() {
                    if other & available != projected {
                        continue;
                    }
                    compatible |= 1 << i;
                    for (f, mask) in possible.iter_mut().enumerate() {
                        *mask |= 1 << ((answer >> f) & 1);
                    }
                }
                assert_ne!(compatible, 0);
                assert_eq!(compatible & !final_pool, 0);
                let reference = possible.map(|mask| match mask {
                    1 => Some(false),
                    2 => Some(true),
                    3 => None,
                    _ => unreachable!(),
                });
                assert_eq!(m.outcome(final_pool), Some(reference));
                reference
            });
            // More missing evidence cannot produce a new definite outcome.
            for f in 0..2 {
                for k in 0..6 {
                    if lost & (1 << k) != 0 && outcomes[f].is_some() {
                        assert_eq!(seen[f][lost ^ (1 << k)], outcomes[f]);
                    }
                }
                seen[f][lost] = outcomes[f];
            }
            distributions[lost][3 * state(outcomes[0]) + state(outcomes[1])] += 1;
        }
    }
    assert_eq!(distributions[ALL][8], cases.len());
    for (mask, counts) in distributions.iter().enumerate() {
        assert_eq!(counts.iter().sum::<usize>(), cases.len());
        let both = counts[0] + counts[1] + counts[3] + counts[4];
        let first_only = counts[2] + counts[5];
        let second_only = counts[6] + counts[7];
        assert_eq!(both + first_only + second_only + counts[8], cases.len());
        let list = counts
            .iter()
            .map(|x| x.to_string())
            .collect::<Vec<_>>()
            .join(",");
        println!(
            "LOSS52,{},{},{},{},{},{},{},{},{},{},{},{},{}",
            key.0,
            key.1,
            KEYS[first],
            variable,
            mask,
            label(mask),
            mask.count_ones(),
            (0..3).filter(|i| mask & (3 << (2 * i)) != 0).count(),
            cases.len(),
            both,
            first_only,
            second_only,
            list
        );
    }
}
