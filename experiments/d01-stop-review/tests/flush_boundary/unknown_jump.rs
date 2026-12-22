//! Uncertain assignment to two locally calibrated epochs. Labels carry
//! no verified cross-epoch time order. Evaluate each graph separately.
use super::*;

fn consensus(worlds: &[Evidence47], closed: bool) -> [Outcome54; 2] {
    if !closed || worlds.is_empty() {
        return [Insufficient; 2];
    }
    let mut seen = [0; 2];
    for &world in worlds {
        // Only impossible assignments can be excluded. An absent inventory
        // or a missing success receipt is not an impossible assignment.
        if extend(world.before).is_none() {
            continue;
        }
        for (i, bits) in seen.iter_mut().enumerate() {
            *bits |= match verdict(world, i) {
                Pass => 1,
                GapOnly => 2,
                Mixed => 3,
                Insufficient => 4,
                Conflict => unreachable!(),
            };
        }
    }
    seen.map(|bits| match bits {
        0 => Conflict,
        1 => Pass,
        2 => GapOnly,
        3 => Mixed,
        _ => Insufficient,
    })
}

// A synthetic index of calibration membership, never an ordering of the
// actual effects. The boundary is after positions 1, 2, 3 or 4.
const INDEX: Order = [H, F2_END, N, T, F1_END];
fn candidate(cut: usize, ticks: [i32; 5]) -> Evidence47 {
    let second = INDEX[cut..]
        .iter()
        .fold(0u8, |mask, &event| mask | (1 << event));
    local_edges(fixture58(second, ticks, 100))
}
fn combined_fault(worlds: &[Evidence47]) -> Evidence47 {
    let mut invalid = fixture([0; 5]);
    for w in worlds {
        for i in 0..5 {
            invalid.before[i] |= w.before[i];
        }
    }
    invalid
}

#[test]
fn mixing_edges_makes_a_false_pass() {
    let ticks = [0, 1, 2, 3, 4];
    let a = candidate(1, ticks); // H | F2 N T F1
    let b = candidate(2, ticks); // H F2 | N T F1
    assert_eq!(verdict(a, 1), Mixed);
    assert_eq!(verdict(b, 1), Mixed);
    assert_eq!(verdict(combined_fault(&[a, b]), 1), Pass);
    assert_eq!(consensus(&[a, b], true)[1], Mixed);
    assert_eq!(consensus(&[b, a], true)[1], Mixed);
    // Each gap is witnessed by a complete history for one assignment.
    for (w, o) in [
        (a, [T, N, F1_END, F2_END, H]),
        (b, [H, F2_END, T, N, F1_END]),
    ] {
        for (k, &x) in o.iter().enumerate() {
            assert!(o[..k].iter().all(|&y| w.before[x] & (1 << y) == 0));
        }
        assert!(matches!(exact(o, 1), Check::Missing(_)));
    }
}

#[test]
fn incomplete_is_not_contradictory() {
    let t = [0, 1, 2, 3, 4];
    let pass = candidate(3, t);
    let mut bad = candidate(2, t);
    bad.before[F2_END] |= 1 << H; // conflicts with H before F2 in this candidate
    assert_eq!(consensus(&[bad], true), [Conflict; 2]);
    assert_eq!(consensus(&[pass, bad], true)[1], Pass);
    assert_eq!(consensus(&[pass], false), [Insufficient; 2]);
    assert_eq!(consensus(&[], true), [Insufficient; 2]);
    let mut missing = pass;
    missing.inventory = None;
    assert_eq!(consensus(&[missing, pass], true), [Insufficient; 2]);
    let mut no_receipt = pass;
    no_receipt.success[1] = None;
    assert_eq!(consensus(&[no_receipt, pass], true)[1], Insufficient);
    let gap = candidate(3, [5, 1, 2, 3, 4]);
    assert_eq!(consensus(&[gap, pass], true)[1], Mixed);
}

#[test]
fn all_two_epoch_assignments_without_anchors() {
    // Without even the membership index, all nonempty bipartitions can
    // be consistent. A cut isolating either terminal leaves its order open.
    let worlds: Vec<_> = (2..32)
        .step_by(2)
        .map(|mask| local_edges(fixture58(mask, [0, 1, 2, 3, 4], -100)))
        .collect();
    assert_eq!(worlds.len(), 15);
    assert_eq!(consensus(&worlds, true), [Mixed; 2]);
}

#[test]
fn enumerate_boundary_candidates_without_splicing_histories() {
    fn generate(o: &mut Order, i: usize, out: &mut Vec<Order>) {
        if i == 5 {
            out.push(*o);
            return;
        }
        for j in i..5 {
            o.swap(i, j);
            generate(o, i + 1, out);
            o.swap(i, j);
        }
    }
    let mut orders = vec![];
    generate(&mut [H, T, N, F1_END, F2_END], 0, &mut orders);
    let mut patterns = BTreeSet::new();
    for o in &orders {
        for gaps in 0u8..16 {
            let mut t = [0; 5];
            let mut tick = 0;
            for (rank, &event) in o.iter().enumerate() {
                t[event] = tick;
                tick += i32::from(gaps & (1 << rank) != 0);
            }
            patterns.insert(t);
        }
    }
    assert_eq!(patterns.len(), 541);
    trial(|log| {
        let p = partial(log, 1, false);
        let truth: Vec<_> = orders
            .iter()
            .map(|&o| (o, [replay47(&p, o, 0), replay47(&p, o, 1)]))
            .collect();
        let mut counts = [[0usize; 3]; 2];
        let mut false_pass = [0; 2];
        let mut false_gap = [0; 2];
        let mut total = 0;
        for ticks in patterns {
            let mut feasible = [0u128; 4];
            let candidates = [1, 2, 3, 4].map(|c| candidate(c, ticks));
            for cut in 1..=4 {
                // Reference checks two subsequences of a whole permutation
                // directly. No graph edges shared with the candidate code.
                for (i, (o, _)) in truth.iter().enumerate() {
                    if [&INDEX[..cut], &INDEX[cut..]].iter().all(|group| {
                        o.iter()
                            .filter(|x| group.contains(x))
                            .map(|&x| ticks[x])
                            .is_sorted()
                    }) {
                        feasible[cut - 1] |= 1u128 << i;
                    }
                }
            }
            for mask in 1u8..16 {
                if mask.count_ones() < 2 {
                    continue;
                }
                let mut selected = vec![];
                let mut union = 0u128;
                for k in 0..4 {
                    if mask & (1 << k) != 0 {
                        selected.push(candidates[k]);
                        union |= feasible[k];
                    }
                }
                let all: Vec<_> = truth
                    .iter()
                    .enumerate()
                    .filter_map(|(i, &row)| (union & (1u128 << i) != 0).then_some(row))
                    .collect();
                let got = consensus(&selected, true);
                membership::inspect(ticks, mask, &candidates, &feasible, &truth, got);
                let faulty = combined_fault(&selected);
                for i in 0..2 {
                    assert_eq!(got[i], reference(&all, i));
                    counts[i][match got[i] {
                        Pass => 0,
                        Mixed => 1,
                        GapOnly => 2,
                        _ => unreachable!(),
                    }] += 1;
                    let wrong = verdict(faulty, i);
                    if wrong == Pass && got[i] != Pass {
                        false_pass[i] += 1;
                    }
                    if wrong == GapOnly && got[i] != GapOnly {
                        false_gap[i] += 1;
                    }
                }
                println!(
                    "CUT59,{},{},{},{},{},{mask},{},{:?},{:?},{:?},{:?}",
                    ticks[0],
                    ticks[1],
                    ticks[2],
                    ticks[3],
                    ticks[4],
                    all.len(),
                    got[0],
                    got[1],
                    verdict(faulty, 0),
                    verdict(faulty, 1)
                );
                total += 1;
            }
        }
        assert_eq!(total, 5951);
        println!(
            "SUM59 pass/mixed/gap={counts:?} false_pass={false_pass:?} false_gap={false_gap:?}"
        );
        off(p.window)
    });
}

// Check dependence on the assumed candidate family. H and T are known to
// share F1's calibration in both alternatives, but N and F2 need not.
#[test]
fn earlier_flush_can_be_proven_with_other_membership_evidence() {
    let ticks = [0, 1, 2, 3, 4];
    let a = local_edges(fixture58(1 << N, ticks, 50));
    let b = local_edges(fixture58(1 << F2_END, ticks, -50));
    assert_eq!(consensus(&[a, b], true), [Pass, Mixed]);
    assert_eq!(consensus(&[a, b], false), [Insufficient; 2]);
}

// Independently calibrating the groups can also reverse conclusions.
// No outside inference about the jump permits selecting just one.
#[test]
fn assignment_dependent_calibration_can_flip_a_definite_result() {
    let mut x = fixture58(1 << T, [0, 1, 2, 3, 4], 0);
    let mut y = fixture58(1 << F1_END, [0, 1, 2, 3, 4], 0);
    x[N].correction = 1;
    y[N].correction = 3;
    let a = local_edges(x);
    let b = local_edges(y);
    assert_eq!(verdict(a, 1), Pass);
    assert_eq!(verdict(b, 1), GapOnly);
    assert_eq!(consensus(&[a, b], true)[1], Mixed);
}

#[path = "membership.rs"]
mod membership;
