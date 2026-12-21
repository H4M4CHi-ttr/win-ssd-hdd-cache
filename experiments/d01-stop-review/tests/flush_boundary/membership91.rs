//! The saved witness is not necessarily the only opposite-result pair.
use super::*;

#[test]
fn held_pairs_by_observed_and_hypothetical_membership() {
    let mut keys = BTreeSet::new();
    let mut totals = [[0usize; 12]; 3];
    for line in include_str!("../../fixtures/missing90.csv").lines().skip(1) {
        let f: Vec<_> = line.split(',').collect();
        if f[10] != "hold" {
            continue;
        }
        let ticks = std::array::from_fn(|i| f[i].parse().unwrap());
        let val = |i: usize| f[i].parse::<usize>().unwrap();
        let (lost, visible, missing, answer) = (val(5), val(6), val(7), val(8));
        assert!(keys.insert((ticks, lost, visible, missing, answer)));
        let j = [8, 16, 32].iter().position(|&b| b == missing).unwrap();
        let a = &mut totals[j];
        let observed = 7 & !lost;
        let i = Input {
            ticks,
            target: 0,
            cuts: 15,
            lost,
            visible,
        };
        let rows: Rows = i
            .derive()
            .unwrap()
            .into_iter()
            .filter(|(s, _)| s & (56 ^ missing) == answer)
            .collect();
        assert_eq!(rows.len(), val(9));
        assert!(rows.contains(&(val(11), 1)) && rows.contains(&(val(12), 2)));
        assert_eq!(outcome(&rows, observed, visible & observed), 3);
        let mut by_label = [0u8; 8];
        let mut same = vec![];
        let mut different = vec![];
        for &(s, v) in &rows {
            assert_eq!(s & observed, visible & observed);
            by_label[s & 7] |= v;
            if v != 1 {
                continue;
            }
            for &(t, w) in &rows {
                if w != 2 {
                    continue;
                }
                assert_eq!((s ^ t) & 56, missing);
                assert_eq!((s ^ t) & observed, 0);
                let dest = if s & 7 == t & 7 {
                    &mut same
                } else {
                    &mut different
                };
                dest.push(format!("{s}/{t}"));
            }
        }
        let mut branch = [0usize; 3];
        for (membership, &v) in by_label.iter().enumerate() {
            if v == 0 {
                continue;
            }
            let conditional = Input {
                lost: missing,
                visible: membership | answer,
                ..i
            }
            .derive()
            .unwrap();
            let direct: Rows = rows
                .iter()
                .copied()
                .filter(|(s, _)| s & 7 == membership)
                .collect();
            assert_eq!(direct, conditional);
            assert_eq!(outcome(&conditional, 0, 0), v);
            branch[v as usize - 1] += 1;
        }
        assert_eq!(same.len(), branch[2]);
        let kind = if branch[2] == 0 {
            0
        } else if branch[0] + branch[1] > 0 {
            1
        } else {
            2
        };
        let previous_same = (val(11) ^ val(12)) & 7 == 0;
        a[kind] += 1;
        a[3] += usize::from(previous_same);
        a[4] += usize::from(!previous_same);
        a[5] += same.len();
        a[6] += different.len();
        for k in 0..3 {
            a[7 + k] += branch[k];
        }
        a[10] += rows.len();
        a[11] += usize::from(lost & 7 == 0);
        let [h, t, n, x, y] = ticks;
        println!(
            "MEM91,{h},{t},{n},{x},{y},{lost},{visible},{missing},{answer},{observed},{},{},{},{},{},{},{},{}",
            val(11),
            val(12),
            same.join("|"),
            different.join("|"),
            branch[0],
            branch[1],
            branch[2],
            ["all", "some", "none"][kind]
        );
    }
    assert_eq!(keys.len(), 725);
    for (j, a) in totals.iter().enumerate() {
        assert_eq!(a[0] + a[1] + a[2], [435, 145, 145][j]);
        assert_eq!(a[3] + a[4], a[0] + a[1] + a[2]);
        assert_eq!(a[10], [1384, 479, 463][j]);
        println!("SUM91 missing={} {a:?}", 8 << j);
    }
}
