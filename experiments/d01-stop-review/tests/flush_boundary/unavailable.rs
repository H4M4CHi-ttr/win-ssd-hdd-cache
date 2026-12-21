//! Projection of complete synthetic worlds onto available evidence only.
//! A world includes BOTH its boundary and one concrete order. The recording
//! index has no causal meaning. No event or receipt is fabricated here.
use super::*;

#[derive(Clone, Copy)]
struct World {
    cut: usize,
    o: Order,
    sig: usize,
    ok: bool,
}
fn world(cut: usize, o: Order, i: usize, ok: bool) -> World {
    World {
        cut,
        o,
        sig: side(cut) | (signature(o, i) << 3),
        ok,
    }
}

#[test]
fn hidden_membership_and_hidden_order_are_not_negative_answers() {
    let early = world(1, [H, T, N, F1_END, F2_END], 1, true);
    let late = world(0, [T, N, F1_END, F2_END, H], 1, false);
    let ticks = [0, 1, 2, 3, 4];
    for w in [early, late] {
        let edges = candidate(w.cut + 1, ticks).before;
        for (i, &x) in w.o.iter().enumerate() {
            assert!(w.o[..i].iter().all(|&y| edges[x] & (1 << y) == 0));
        }
        assert_eq!(exact(w.o, 1) == Check::Covered, w.ok);
    }
    let visible = 63 ^ 1 ^ 8;
    assert_eq!(early.sig & visible, late.sig & visible);
    assert_ne!(early.ok, late.ok);
    assert_eq!(early.sig ^ late.sig, 9);
}

#[derive(Default)]
struct Totals {
    cases: [usize; 3],  // all observation branches resolved, some, none
    groups: [usize; 3], // pass, gap, mixed
    example: Option<String>,
}

fn analyze(
    t: [i32; 5],
    mask: u8,
    i: usize,
    pools: &[Vec<World>; 4],
    stats: &mut [Totals; 64],
) -> String {
    let mut states = [0u8; 64];
    let mut representatives = [None; 64];
    for (k, worlds) in pools.iter().enumerate() {
        if mask & (1 << k) == 0 {
            continue;
        }
        for &w in worlds {
            states[w.sig] |= if w.ok { 1 } else { 2 };
            representatives[w.sig] = Some(w);
        }
    }
    assert!(states.contains(&1) && states.contains(&2) && !states.contains(&3));
    let keys: Vec<_> = (0..64).filter(|&s| states[s] != 0).collect();
    // Independent ambiguity criterion: does a pair disagree while differing
    // exclusively on unavailable bits?
    let mut pairs = [None; 64];
    for &a in &keys {
        for &b in &keys {
            if states[a] == 1 && states[b] == 2 {
                pairs[a ^ b] = Some((a, b));
            }
        }
    }
    let mut prior = [[0u8; 64]; 64];
    let mut codes = String::new();
    for lost in 0usize..64 {
        let visible = 63 ^ lost;
        let mut groups = [0u8; 64];
        for &s in &keys {
            groups[s & visible] |= states[s];
        }
        let mut counts = [0usize; 3];
        for &v in &groups {
            if v != 0 {
                counts[v as usize - 1] += 1;
            }
        }
        let mut sample = None;
        for &s in &keys {
            let v = groups[s & visible];
            prior[lost][s] = v;
            // Loss cannot turn a hold into a pass, nor reverse an answer.
            for bit in 0..6 {
                if lost & (1 << bit) != 0 {
                    let known = prior[lost ^ (1 << bit)][s];
                    assert_eq!(v & known, known);
                }
            }
            let indistinguishable = keys
                .iter()
                .any(|&other| states[other] != states[s] && (other ^ s) & visible == 0);
            assert_eq!(v == 3, indistinguishable);
        }
        for (d, &pair) in pairs.iter().enumerate() {
            if d & visible == 0 && pair.is_some() {
                sample = pair;
                break;
            }
        }
        assert_eq!(sample.is_some(), counts[2] > 0);
        let status = if counts[2] == 0 {
            0
        } else if counts[0] + counts[1] > 0 {
            1
        } else {
            2
        };
        if lost == 0 {
            assert_eq!(status, 0);
        }
        if lost == 63 {
            assert_eq!(status, 2);
        }
        let row = &mut stats[lost];
        row.cases[status] += 1;
        for j in 0..3 {
            row.groups[j] += counts[j];
        }
        codes.push(['A', 'S', 'N'][status]);
        if row.example.is_none() {
            if let Some((a, b)) = sample {
                let p = representatives[a].unwrap();
                let g = representatives[b].unwrap();
                assert_eq!(p.sig & visible, g.sig & visible);
                assert!(p.ok && !g.ok);
                assert_eq!(exact(p.o, i), Check::Covered);
                assert!(matches!(exact(g.o, i), Check::Missing(_)));
                row.example = Some(format!(
                    "{}-{}-{}-{}-{};{};{};{};{};{};{}",
                    t[0],
                    t[1],
                    t[2],
                    t[3],
                    t[4],
                    mask,
                    a & visible,
                    p.cut + 1,
                    name(p.o),
                    g.cut + 1,
                    name(g.o)
                ));
            }
        }
    }
    codes
}

#[test]
fn all_observability_masks() {
    fn permute(order: &mut Order, k: usize, out: &mut Vec<Order>) {
        if k == 5 {
            out.push(*order);
            return;
        }
        for j in k..5 {
            order.swap(k, j);
            permute(order, k + 1, out);
            order.swap(k, j);
        }
    }
    trial(|log| {
        let p = partial(log, 1, false);
        let mut orders = vec![];
        permute(&mut [H, T, N, F1_END, F2_END], 0, &mut orders);
        let truth: Vec<_> = orders
            .iter()
            .map(|&o| (o, [replay47(&p, o, 0), replay47(&p, o, 1)]))
            .collect();
        let mut stats: [[Totals; 64]; 2] =
            std::array::from_fn(|_| std::array::from_fn(|_| Totals::default()));
        let mut seen = BTreeSet::new();
        let mut catalog = restore_missing::Catalog::default();
        for line in include_str!("../../fixtures/minimum-partial.csv")
            .lines()
            .skip(1)
        {
            let columns: Vec<_> = line.split(',').collect();
            let t: [i32; 5] = std::array::from_fn(|i| columns[i].parse().unwrap());
            let mask = columns[5].parse::<u8>().unwrap();
            let i = match columns[6] {
                "F1" => 0,
                "F2" => 1,
                _ => unreachable!(),
            };
            assert!(seen.insert((t, mask, i)));
            let pools = std::array::from_fn(|k| {
                truth
                    .iter()
                    .filter_map(|&(o, outcomes)| {
                        let cut = k + 1;
                        if ![&INDEX[..cut], &INDEX[cut..]].iter().all(|group| {
                            o.iter()
                                .filter(|x| group.contains(x))
                                .map(|&x| t[x])
                                .is_sorted()
                        }) {
                            return None;
                        }
                        Some(world(k, o, i, outcomes[i]))
                    })
                    .collect()
            });
            let id = catalog.add(i, &pools, mask);
            println!(
                "KEY63,{},{},{},{},{},{mask},F{},{id}",
                t[0],
                t[1],
                t[2],
                t[3],
                t[4],
                i + 1
            );
            let codes = analyze(t, mask, i, &pools, &mut stats[i]);
            let shortest = (0usize..64)
                .filter(|&lost| codes.as_bytes()[lost] == b'A')
                .map(|lost| 6 - lost.count_ones())
                .min()
                .unwrap();
            assert_eq!(shortest, columns[7].parse::<u32>().unwrap());
            println!(
                "DATA62,{},{},{},{},{},{mask},F{},{codes}",
                t[0],
                t[1],
                t[2],
                t[3],
                t[4],
                i + 1
            );
        }
        assert_eq!(seen.len(), 9313);
        catalog.report();
        for (i, rows) in stats.iter().enumerate() {
            for (lost, row) in rows.iter().enumerate() {
                let [all, some, none] = row.cases;
                let [pass, gap, hold] = row.groups;
                assert_eq!(all + some + none, [5806, 3507][i]);
                println!(
                    "MASK62,F{},{lost},{},{all},{some},{none},{pass},{gap},{hold},{}",
                    i + 1,
                    tags(lost, i),
                    row.example.as_deref().unwrap_or("")
                );
            }
        }
        off(p.window)
    });
}

#[path = "restore_missing.rs"]
mod restore_missing;
