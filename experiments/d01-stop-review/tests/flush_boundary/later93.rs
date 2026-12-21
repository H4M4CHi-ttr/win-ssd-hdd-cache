//! Project only event ordering. Never use the second FLUSH's outcome.
use super::*;
type Id = ([i32; 5], usize, usize, usize, usize, String);
type Bucket = BTreeMap<usize, (u8, [Option<Order>; 2])>;

pub(super) fn verify(oracle: &[(Order, [bool; 2])]) {
    let mut held = BTreeSet::<Id>::new();
    for line in include_str!("../../fixtures/order92.csv").lines().skip(1) {
        let f: Vec<_> = line.split(',').collect();
        let t = std::array::from_fn(|j| f[j].parse().unwrap());
        let num = |j: usize| f[j].parse::<usize>().unwrap();
        for branch in f[16].split('|') {
            let (order, status) = branch.split_once('=').unwrap();
            if status == "3" {
                held.insert((t, num(5), num(6), num(7), num(8), order.to_owned()));
            }
        }
    }
    assert_eq!(held.len(), 814);
    adjacent94::verify(oracle);
    let mut stats = [[[0usize; 6]; 3]; 4];
    for (ticks, lost, visible, m, answers, prior) in held {
        let j = [8, 16, 32].iter().position(|&v| v == m).unwrap();
        let mut buckets: [Bucket; 4] = std::array::from_fn(|_| Bucket::new());
        for &(o, [first, _]) in oracle {
            if key92(o) != prior {
                continue;
            }
            let pos = |e| o.iter().position(|&v| v == e).unwrap();
            let earlier = |a, b| pos(a) < pos(b);
            let projection = |end| {
                [H, T, N]
                    .iter()
                    .fold(0usize, |v, &x| v | if earlier(x, end) { 8 << x } else { 0 })
            };
            let before = projection(F1_END);
            if before & (56 ^ m) != answers {
                continue;
            }
            let feasible = (1..=4).any(|cut| {
                let member = (1usize << (cut - 1)) - 1;
                (before | member) & !lost == visible
                    && INDEX.iter().enumerate().all(|(a, &x)| {
                        INDEX.iter().enumerate().all(|(b, &y)| {
                            (a < cut) != (b < cut) || ticks[x] >= ticks[y] || earlier(x, y)
                        })
                    })
            });
            if !feasible {
                continue;
            }
            assert_eq!(
                first,
                earlier(H, F1_END) && (earlier(T, F1_END) || earlier(N, F1_END))
            );
            let f2 = projection(F2_END);
            let ends = usize::from(earlier(F1_END, F2_END));
            for (mode, k) in [ends, f2 & m, f2, f2 | ends].into_iter().enumerate() {
                let b = buckets[mode].entry(k).or_default();
                let v = usize::from(!first);
                b.0 |= 1 << v;
                b.1[v] = Some(o);
            }
        }
        for (mode, map) in buckets.iter().enumerate() {
            assert_eq!(map.values().fold(0, |a, b| a | b.0), 3);
            let a = &mut stats[mode][j];
            a[class92(map.values().map(|b| b.0))] += 1;
            for (&answer, &(v, witness)) in map {
                a[2 + v as usize] += 1;
                if mode == 3 {
                    for (mode2, key) in [(0, answer & 1), (1, answer & m), (2, answer & 56)] {
                        assert_eq!(buckets[mode2][&key].0 & v, v);
                    }
                    let [h, t, n, x, y] = ticks;
                    let pass = witness[0].map(name92).unwrap_or_default();
                    let gap = witness[1].map(name92).unwrap_or_default();
                    println!(
                        "F2R93,{h},{t},{n},{x},{y},{lost},{visible},{m},{answers},{prior},{},{},{v},{pass},{gap}",
                        answer & 56,
                        answer & 1
                    );
                }
            }
        }
    }
    for (mode, table) in stats.iter().enumerate() {
        let mut sums = [0usize; 6];
        for (j, a) in table.iter().enumerate() {
            assert_eq!(a[..3].iter().sum::<usize>(), [559, 110, 145][j]);
            for (s, v) in sums.iter_mut().zip(a) {
                *s += v;
            }
            if mode == 3 {
                println!("ITEM93 {} {a:?}", 8 << j);
            }
        }
        println!("SUM93 {mode} {sums:?}");
    }
}

#[path = "adjacent94.rs"]
mod adjacent94;
