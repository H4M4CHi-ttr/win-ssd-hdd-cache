//! Conditional minimum membership certificates. Group 0 contains H;
//! group 1 contains F1. The three unknown labels are F2, N and T.
//! These labels are not timestamps or ordering relations.
use super::*;

fn side(k: usize) -> usize {
    (1 << k) - 1
} // zero-based cut
fn describe(mask: usize, known: usize) -> String {
    ["F2", "N", "T"]
        .iter()
        .enumerate()
        .filter_map(|(i, tag)| {
            if mask & (1 << i) == 0 {
                None
            } else {
                Some(format!(
                    "{tag}={}",
                    if known & (1 << i) != 0 { "H" } else { "F1" }
                ))
            }
        })
        .collect::<Vec<_>>()
        .join("+")
}
fn minimal(
    mut valid: impl FnMut(usize) -> bool,
    labels: impl Fn(usize) -> String,
) -> (u32, String) {
    for n in 0..=3 {
        let sets: Vec<_> = (0usize..8)
            .filter(|mask| mask.count_ones() == n && valid(*mask))
            .map(&labels)
            .collect();
        if !sets.is_empty() {
            return (n, sets.join("|"));
        }
    }
    panic!("no distinguishing set")
}
fn name(order: Order) -> String {
    order
        .iter()
        .map(|&i| ['H', 'T', 'N', '1', '2'][i])
        .collect()
}
fn signature(o: Order, target: usize) -> usize {
    let mut s = 0;
    for x in o {
        if x == F1_END + target {
            break;
        }
        if x <= N {
            s |= 1 << x;
        }
    }
    s
}

// For one fixed assignment, minimize direct comparisons to the chosen
// terminal that distinguish both outcomes regardless of observed direction.
fn timing(
    truth: &[(Order, [bool; 2])],
    pool: u128,
    target: usize,
) -> (u32, String, String, String) {
    let mut observations = [0u8; 8];
    let mut example = [None; 2];
    for (i, &(o, answers)) in truth.iter().enumerate() {
        if pool & (1 << i) == 0 {
            continue;
        }
        let v = usize::from(answers[target]);
        observations[signature(o, target)] |= 1 << v;
        example[v].get_or_insert(o);
    }
    let (min, sets) = minimal(
        |m| {
            let mut by_value = [0u8; 8];
            for (s, &out) in observations.iter().enumerate() {
                by_value[s & m] |= out;
            }
            !by_value.contains(&3)
        },
        |m| {
            ["H", "T", "N"]
                .iter()
                .enumerate()
                .filter(|&(j, _)| m & (1 << j) != 0)
                .map(|(_, x)| format!("{x}{}", target + 1))
                .collect::<Vec<_>>()
                .join("+")
        },
    );
    assert!(min > 0);
    (
        min,
        sets,
        name(example[1].unwrap()),
        name(example[0].unwrap()),
    )
}

#[test]
fn exact_membership_is_not_always_enough() {
    let t = [0, 1, 2, 3, 4];
    let e = candidate(2, t);
    let f = candidate(3, t);
    assert_eq!(consensus(&[e, f], true)[1], Mixed);
    assert_eq!(verdict(f, 1), Pass);
    assert_eq!(verdict(e, 1), Mixed);
    let mut yes = e;
    yes.before[N] |= 1 << F2_END;
    let mut no = e;
    no.before[F2_END] |= 1 << N;
    assert_eq!(verdict(yes, 1), Pass);
    assert_eq!(verdict(no, 1), GapOnly);
    // Membership of N alone distinguishes these two cuts.
    assert_eq!(side(1) ^ side(2), 2);
}

pub(super) fn inspect(
    ticks: [i32; 5],
    mask: u8,
    candidates: &[Evidence47; 4],
    feasible: &[u128; 4],
    truth: &[(Order, [bool; 2])],
    got: [Outcome54; 2],
) {
    for i in 0..2 {
        if got[i] != Mixed {
            continue;
        }
        combined::inspect(ticks, mask, i, feasible, truth);
        let selected: Vec<_> = (0..4).filter(|&k| mask & (1 << k) != 0).collect();
        for &cut in &selected {
            let outcome = verdict(candidates[cut], i);
            let (stage, n, sets, pass, gap) = match outcome {
                Mixed => {
                    let (size, sets, p, g) = timing(truth, feasible[cut], i);
                    ("order", size, sets, p, g)
                }
                Pass | GapOnly => {
                    let (size, sets) = minimal(
                        |m| {
                            let mut pool = 0u128;
                            let mut subset = vec![];
                            for &k in &selected {
                                if (side(k) ^ side(cut)) & m == 0 {
                                    subset.push(candidates[k]);
                                    pool |= feasible[k];
                                }
                            }
                            let ok = consensus(&subset, true)[i] == outcome;
                            let all = truth.iter().enumerate().all(|(j, (_, results))| {
                                pool & (1 << j) == 0 || results[i] == (outcome == Pass)
                            });
                            assert_eq!(ok, all);
                            ok
                        },
                        |m| describe(m, side(cut)),
                    );
                    assert!(size > 0);
                    ("membership", size, sets, String::new(), String::new())
                }
                _ => unreachable!(),
            };
            println!(
                "MEM60,{},{},{},{},{},{mask},F{},{},{outcome:?},{stage},{n},{sets},{pass},{gap}",
                ticks[H],
                ticks[T],
                ticks[N],
                ticks[F1_END],
                ticks[F2_END],
                i + 1,
                cut + 1
            );
        }
    }
}

#[path = "combined.rs"]
mod combined;
