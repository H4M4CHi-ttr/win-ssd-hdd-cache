//! Count both runs on the very same compatible signatures.
use super::*;

pub(super) fn pair(input: Input, rows: &Rows, roots: [usize; 2], costs: &[[usize; 64]; 2]) {
    assert_eq!(input.target, 0);
    let mut transitions = [0usize; 6];
    let mut totals = [0usize; 2];
    let mut worst = [0usize; 2];
    for &(s, label) in rows {
        for j in 0..2 {
            let mut state = input;
            let mut bit = roots[j];
            let mut known = 0;
            // Recheck termination by filtering the original group directly.
            for n in 1..=costs[j][s] {
                assert!(BITS.contains(&bit) && known & bit == 0);
                known |= bit;
                state = after(state, bit, s & bit != 0);
                let v = outcome(rows, known, s & known);
                if n == costs[j][s] {
                    assert_eq!(v, label);
                } else {
                    assert_eq!(v, 3);
                    bit = plan(state, None).1;
                }
            }
            totals[j] += costs[j][s];
            worst[j] = worst[j].max(costs[j][s]);
        }
        let (x, y) = (costs[0][s], costs[1][s]);
        assert!((1..=3).contains(&x) && (1..=2).contains(&y));
        transitions[2 * (x - 1) + y - 1] += 1;
    }
    assert_eq!(worst, [3, 2]);
    let [a, b, c, d, e, f] = transitions;
    assert_eq!(a + b + c + d + e + f, rows.len());
    assert_eq!(
        totals,
        [
            a + b + 2 * (c + d) + 3 * (e + f),
            a + c + e + 2 * (b + d + f)
        ]
    );
    assert_eq!(totals[0] + b, totals[1] + c + 2 * e + f);
    let [h, t, n, f1, f2] = input.ticks;
    let [old_first, new_first] = roots;
    let [old, new] = totals;
    let [old_max, new_max] = worst;
    let lost = input.lost;
    let visible = input.visible;
    let size = rows.len();
    println!(
        "CST77,F1,{h},{t},{n},{f1},{f2},{lost},{visible},{old_first},{new_first},{size},{a},{b},{c},{d},{e},{f},{old},{new},{old_max},{new_max}"
    );
}
