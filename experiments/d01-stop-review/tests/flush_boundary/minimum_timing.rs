//! Minimum additional comparisons of persistence events against actual
//! FLUSH terminals. Do not infer an observation from delivery order.
use super::*;
const LABELS: [&str; 6] = ["H1", "H2", "T1", "T2", "N1", "N2"];

fn signature(order: Order) -> usize {
    let mut pos = [0; 5];
    for (k, event) in order.into_iter().enumerate() {
        pos[event] = k;
    }
    (0..6).fold(0, |v, k| {
        v | ((pos[k / 2] < pos[F1_END + k % 2]) as usize) << k
    })
}
fn names(mask: usize) -> String {
    (0..6)
        .filter(|&k| mask & (1 << k) != 0)
        .map(|k| LABELS[k])
        .collect::<Vec<_>>()
        .join("+")
}

#[test]
fn knowing_head_is_early_does_not_always_settle_f1() {
    let a = [H, T, F1_END, N, F2_END];
    let b = [H, F1_END, T, N, F2_END];
    assert_eq!(signature(a) & 1, signature(b) & 1);
    assert_eq!(exact(a, 0), Check::Covered);
    assert!(matches!(exact(b, 0), Check::Missing(_)));
    // Conversely, a late head proves a gap regardless of either tail.
    let mut late = fixture([0; 5]);
    late.before[F1_END] = 1 << H;
    assert!(matches!(assess47(late, 0), Gap(..)));
}

pub(super) fn analyze(
    i: usize,
    terminal_order: usize,
    bits: usize,
    orders: &[Order],
    possible: u128,
    good: u128,
) {
    let mut table = [0u8; 64];
    for (n, &order) in orders.iter().enumerate() {
        if possible & (1u128 << n) == 0 {
            continue;
        }
        let sig = signature(order);
        let pass = good & (1u128 << n) != 0;
        let early = |event: usize| sig & (1 << (2 * event + i)) != 0;
        // Independent reduction using only the target's version coverage.
        assert_eq!(pass, early(H) && (early(N) || (i == 0 && early(T))));
        table[sig] |= if pass { 1 } else { 2 };
    }
    assert!(table.contains(&1) && table.contains(&2) && !table.contains(&3));
    // Any fixed set of questions must distinguish every pass/fail pair.
    let mut differences = [false; 64];
    for a in 0..64 {
        if table[a] == 1 {
            for b in 0..64 {
                if table[b] == 2 {
                    differences[a ^ b] = true;
                }
            }
        }
    }
    let mut min = 7;
    let mut best = vec![];
    let mut single = vec![];
    for subset in 0usize..64 {
        let separates = (0..64).all(|d| !differences[d] || (d & subset) != 0);
        // Independently check both directions and every observation bucket.
        let mut buckets = [0u8; 64];
        for (sig, &outcome) in table.iter().enumerate() {
            buckets[sig & subset] |= outcome;
        }
        assert_eq!(separates, !buckets.contains(&3));
        let size = subset.count_ones();
        if size == 1 {
            for direction in [subset, 0] {
                single.push(["impossible", "pass", "gap", "mixed"][buckets[direction] as usize]);
            }
        }
        if separates && size <= min {
            if size < min {
                min = size;
                best.clear();
            }
            best.push(names(subset));
        }
    }
    assert!((1..=if i == 0 { 3 } else { 2 }).contains(&min));
    let total_pass = (possible & good).count_ones();
    let total_gap = (possible & !good).count_ones();
    println!(
        "ROW48,F{},{terminal_order},{bits},{total_pass},{total_gap},{min},{},{}",
        i + 1,
        best.join("|"),
        single.join(",")
    );
}
