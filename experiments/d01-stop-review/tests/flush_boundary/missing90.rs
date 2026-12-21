//! Project the unchanged rounded-key domain onto the two obtainable answers.
use super::*;

fn remaining(i: Input, missing: usize, mut ask: impl FnMut(usize) -> Option<bool>) -> Option<u8> {
    if ![8, 16, 32].contains(&missing) || i.lost & 56 != 56 || i.target != 0 || i.cuts != 15 {
        return None;
    }
    let mut state = i;
    for bit in [8, 16, 32] {
        if bit == missing {
            continue;
        }
        let answer = ask(bit)?;
        state.lost ^= bit;
        if answer {
            state.visible |= bit;
        }
    }
    let rows = state.derive()?;
    match outcome(&rows, 0, 0) {
        v @ (1 | 2) => Some(v),
        _ => None,
    }
}
#[test]
fn one_known_unavailable_item() {
    let mut seen = BTreeSet::new();
    let mut stats = [[0usize; 9]; 3];
    for line in include_str!("../../fixtures/depth89.csv").lines().skip(1) {
        let f: Vec<_> = line.split(',').collect();
        if f[11] != "3" {
            continue;
        }
        let ticks = std::array::from_fn(|j| f[j].parse().unwrap());
        let lost = f[5].parse().unwrap();
        let visible = f[6].parse().unwrap();
        assert!(seen.insert((ticks, lost, visible)));
        let input = Input {
            ticks,
            target: 0,
            cuts: 15,
            lost,
            visible,
        };
        let pool = input.derive().unwrap();
        assert_eq!(pool.len(), f[7].parse::<usize>().unwrap());
        for (j, missing) in [8usize, 16, 32].into_iter().enumerate() {
            let mask = 56 ^ missing;
            let mut buckets = BTreeMap::<usize, Rows>::new();
            for &(s, v) in &pool {
                buckets.entry(s & mask).or_default().push((s, v));
            }
            let a = &mut stats[j];
            let mut hold = 0;
            for (answer, rows) in &buckets {
                let mut queried = 0;
                let result = remaining(input, missing, |bit| {
                    assert_eq!(bit & (missing | queried), 0);
                    queried |= bit;
                    Some(answer & bit != 0)
                });
                assert_eq!(queried, mask);
                let expected = if rows.iter().all(|x| x.1 == rows[0].1) {
                    Some(rows[0].1)
                } else {
                    None
                };
                assert_eq!(result, expected);
                let slot = usize::from(result.unwrap_or(3)) - 1;
                a[3 + slot] += 1;
                a[6 + slot] += rows.len();
                let witness = |label| {
                    rows.iter()
                        .find(|r| r.1 == label)
                        .map(|r| r.0.to_string())
                        .unwrap_or_default()
                };
                if result.is_none() {
                    hold += 1;
                    let pass = rows.iter().find(|r| r.1 == 1).unwrap().0;
                    let gap = rows.iter().find(|r| r.1 == 2).unwrap().0;
                    assert_eq!((pass ^ gap) & 56, missing);
                }
                let [h, t, n, f1, f2] = ticks;
                println!(
                    "MSS90,{h},{t},{n},{f1},{f2},{lost},{visible},{missing},{answer},{},{},{},{}",
                    rows.len(),
                    ["pass", "gap", "hold"][slot],
                    witness(1),
                    witness(2)
                );
            }
            a[if hold == 0 {
                0
            } else if hold == buckets.len() {
                2
            } else {
                1
            }] += 1;
            assert!(hold > 0); // Otherwise this key admits a depth-two tree.
            assert!(remaining(input, missing, |_| None).is_none());
        }
    }
    assert_eq!(seen.len(), 145);
    for (j, a) in stats.iter().enumerate() {
        assert_eq!(a[..3].iter().sum::<usize>(), 145);
        assert_eq!(a[6..].iter().sum::<usize>(), 1889);
        println!("SUM90 missing={} keys/answers/signatures={a:?}", 8 << j);
    }
}

#[path = "membership91.rs"]
mod membership91;
