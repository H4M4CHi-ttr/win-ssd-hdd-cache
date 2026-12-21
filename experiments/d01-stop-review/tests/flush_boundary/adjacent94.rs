//! Test both sides of the missing comparison at every allowed cut.
use super::*;

fn before(o: Order, a: usize, b: usize) -> bool {
    o.iter().position(|&v| v == a).unwrap() < o.iter().position(|&v| v == b).unwrap()
}
fn matches_projection(
    o: Order,
    missing: usize,
    answers: usize,
    order: &str,
    second: usize,
    ends: usize,
) -> bool {
    let project = |end| {
        [H, T, N]
            .iter()
            .filter(|&&x| before(o, x, end))
            .map(|&x| 8usize << x)
            .sum::<usize>()
    };
    key92(o) == order
        && project(F1_END) & (56 ^ missing) == answers
        && project(F2_END) == second
        && usize::from(before(o, F1_END, F2_END)) == ends
}
fn member(cut: usize) -> usize {
    (1usize << (cut - 1)) - 1
}

pub(super) fn verify(oracle: &[(Order, [bool; 2])]) {
    let mut keys = BTreeSet::new();
    let mut counts = [[0usize; 6]; 3];
    for line in include_str!("../../fixtures/later93.csv").lines().skip(1) {
        let f: Vec<_> = line.split(',').collect();
        if f[12] != "3" {
            continue;
        }
        assert!(keys.insert(f[..12].join(",")));
        let ticks: [i32; 5] = std::array::from_fn(|j| f[j].parse().unwrap());
        let num = |j: usize| f[j].parse::<usize>().unwrap();
        let (lost, visible, m, answers) = (num(5), num(6), num(7), num(8));
        let event = [8, 16, 32].iter().position(|&b| b == m).unwrap();
        let mut cuts = [BTreeSet::new(), BTreeSet::new()];
        let mut orders = [None, None];
        for &(o, [pass, _]) in oracle {
            if !matches_projection(o, m, answers, f[9], num(10), num(11)) {
                continue;
            }
            let side = usize::from(!pass);
            for cut in 1..=4 {
                if world(cut - 1, o, 0, pass).sig & !lost != visible {
                    continue;
                }
                if ![&INDEX[..cut], &INDEX[cut..]].iter().all(|epoch| {
                    o.iter()
                        .filter(|v| epoch.contains(v))
                        .map(|&v| ticks[v])
                        .is_sorted()
                }) {
                    continue;
                }
                assert!(cuts[side].insert(cut));
                if let Some(prev) = orders[side] {
                    assert_eq!(prev, o);
                }
                orders[side] = Some(o);
            }
        }
        let [Some(p), Some(g)] = orders else {
            panic!("missing witness")
        };
        assert_eq!(
            (name92(p), name92(g)),
            (f[13].to_string(), f[14].to_string())
        );
        let idx = p.iter().position(|&x| x == event).unwrap();
        assert_eq!(p[idx + 1], F1_END);
        let mut swapped = p;
        swapped.swap(idx, idx + 1);
        assert_eq!(swapped, g);
        let mut changes = 0;
        for x in 0..5 {
            for y in x + 1..5 {
                if before(p, x, y) != before(g, x, y) {
                    assert_eq!((x, y), (event, F1_END));
                    changes += 1;
                }
            }
        }
        assert_eq!(changes, 1);
        let shared = cuts[0].intersection(&cuts[1]).count();
        let kind = if shared == 0 {
            2
        } else if cuts[0] == cuts[1] {
            0
        } else {
            1
        };
        let a = &mut counts[event];
        a[kind] += 1;
        a[3] += shared;
        a[4] += cuts[0].len() - shared;
        a[5] += cuts[1].len() - shared;
        let (bits, u, v) = cuts[0]
            .iter()
            .flat_map(|&x| cuts[1].iter().map(move |&y| (member(x) ^ member(y), x, y)))
            .min_by_key(|&(bits, x, y)| (bits.count_ones(), x, y))
            .unwrap();
        assert_eq!(bits & !lost, 0);
        assert_eq!(bits == 0, shared != 0);
        let list = |s: &BTreeSet<usize>| {
            s.iter()
                .map(|v| v.to_string())
                .collect::<Vec<_>>()
                .join("|")
        };
        let category = ["all", "some", "none"][kind];
        println!(
            "ADJ94,{},{},{},{},{},{},{},{}",
            f[..12].join(","),
            f[13],
            f[14],
            list(&cuts[0]),
            list(&cuts[1]),
            category,
            format_args!("{u}/{v}"),
            bits
        );
    }
    assert_eq!(keys.len(), 1580);
    for (j, a) in counts.iter().enumerate() {
        assert_eq!(a[..3].iter().sum::<usize>(), [1073, 222, 285][j]);
        println!("SUM94 missing={} {a:?}", 8 << j);
    }
}

#[path = "direct95.rs"]
mod direct95;
