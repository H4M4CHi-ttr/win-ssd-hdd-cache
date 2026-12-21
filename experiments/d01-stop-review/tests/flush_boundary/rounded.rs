//! All five source timestamps are monotone bucket indices on one clock.
//! Equal buckets impose no edge. Delivery order is not application order.
use super::*;
use std::collections::BTreeMap;
type Ticks = [u8; 5];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome54 {
    Pass,
    Mixed,
    GapOnly,
    Conflict,
    Insufficient,
}
use Outcome54::*;

#[derive(Clone, Copy)]
enum Source {
    Verified,
    Delivery,
    OtherSession,
}
fn build(t: Ticks, extra: &[(usize, usize, Source)]) -> Evidence47 {
    let mut edges = [0; 5];
    for i in 0..5 {
        for j in 0..5 {
            if t[i] < t[j] {
                edges[i] |= 1 << j;
            }
        }
    }
    for &(a, b, source) in extra {
        if matches!(source, Source::Verified) {
            edges[a] |= 1 << b;
        }
    }
    fixture(edges)
}

// A satisfying order needs H and (T or N) before F1, H and N before F2.
// Use all original edges for each possibility. No mixing of worlds.
fn verdict(e: Evidence47, i: usize) -> Outcome54 {
    match assess47(e, i) {
        All => Pass,
        Cycle => Conflict,
        Unknown => Insufficient,
        Gap(..) => {
            let cut = F1_END + i;
            for tail in [T, N] {
                if i == 1 && tail == T {
                    continue;
                }
                let mut yes = e.before;
                yes[H] |= 1 << cut;
                yes[tail] |= 1 << cut;
                if extend(yes).is_some() {
                    return Mixed;
                }
            }
            GapOnly
        }
    }
}

#[test]
fn equal_tick_is_not_coverage() {
    let early = [H, T, F1_END, N, F2_END];
    let late = [H, T, F1_END, F2_END, N];
    let stamp = |o: Order| {
        let mut ticks = [0; 5];
        for (i, event) in o.into_iter().enumerate() {
            ticks[event] = [0, 1, 2, 3, 3][i];
        }
        ticks
    };
    assert_eq!(stamp(early), stamp(late));
    assert_eq!(exact(early, 1), Check::Covered);
    assert_eq!(exact(late, 1), Check::Missing(vec![versions(1)[N]]));
    let t = stamp(early);
    let e = build(t, &[]);
    assert_eq!(e.before[N] & (1 << F2_END), 0);
    assert_eq!(e.before[F2_END] & (1 << N), 0);
    assert_eq!(verdict(e, 0), Pass);
    assert_eq!(verdict(e, 1), Mixed);
    assert_eq!(verdict(build(t, &[(N, F2_END, Source::Verified)]), 1), Pass);
    assert_eq!(
        verdict(build(t, &[(F2_END, N, Source::Verified)]), 1),
        GapOnly
    );
    for source in [Source::Delivery, Source::OtherSession] {
        assert_eq!(verdict(build(t, &[(N, F2_END, source)]), 1), Mixed);
    }
    assert_eq!(
        verdict(build(t, &[(F2_END, H, Source::Verified)]), 1),
        Conflict
    );
    let mut incomplete = e;
    incomplete.inventory = None;
    assert_eq!(verdict(incomplete, 1), Insufficient);
}

#[test]
fn independent_chain_or_redundant_coverage_can_settle_a_tie() {
    use Source::Verified as V;
    let tied = [0, 1, 1, 1, 1];
    assert_eq!(verdict(build(tied, &[(N, T, V)]), 1), Mixed);
    assert_eq!(verdict(build(tied, &[(N, T, V), (T, F2_END, V)]), 1), Pass);
    assert_eq!(
        verdict(build(tied, &[(F2_END, T, V), (T, N, V)]), 1),
        GapOnly
    );
    // H and T already cover F1. N may be on either side of F1.
    assert_eq!(verdict(build([0, 0, 1, 1, 2], &[]), 0), Pass);
    // A late head defeats F1 independently of T's ambiguous timing.
    assert_eq!(verdict(build([2, 1, 0, 1, 3], &[]), 0), GapOnly);
    assert_eq!(
        verdict(build(tied, &[(N, T, V), (T, F2_END, V), (F2_END, N, V)]), 1),
        Conflict
    );
}

fn reference(worlds: &[(Order, [bool; 2])], i: usize) -> Outcome54 {
    let success = worlds.iter().filter(|(_, v)| v[i]).count();
    if worlds.is_empty() {
        Conflict
    } else if success == 0 {
        GapOnly
    } else if success == worlds.len() {
        Pass
    } else {
        Mixed
    }
}

#[test]
fn check_every_bucket_partition_and_one_independent_relation() {
    fn enumerate(o: &mut Order, n: usize, orders: &mut Vec<Order>) {
        if n == 5 {
            orders.push(*o);
            return;
        }
        for j in n..5 {
            o.swap(n, j);
            enumerate(o, n + 1, orders);
            o.swap(n, j);
        }
    }
    trial(|log| {
        let p = partial(log, 1, false);
        let mut orders = vec![];
        enumerate(&mut [H, T, N, F1_END, F2_END], 0, &mut orders);
        assert_eq!(orders.len(), 120);
        // Independent reference: combine adjacent events in each concrete
        // order into all possible contiguous buckets, then group by timestamps.
        let mut groups = BTreeMap::new();
        for o in orders {
            let ok = [replay47(&p, o, 0), replay47(&p, o, 1)];
            for cuts in 0u8..16 {
                let mut ticks = [0; 5];
                let mut time = 0;
                for (rank, event) in o.into_iter().enumerate() {
                    ticks[event] = time;
                    time += u8::from(cuts & (1 << rank) != 0);
                }
                groups.entry(ticks).or_insert_with(Vec::new).push((o, ok));
            }
        }
        assert_eq!(groups.len(), 541);
        let mut cases = 0;
        for (t, worlds) in groups {
            let mut any = false;
            let mut stats = vec![];
            for i in 0..2 {
                let cut = F1_END + i;
                let ties: Vec<_> = (0..3).filter(|&x| t[x] == t[cut]).collect();
                let status = verdict(build(t, &[]), i);
                assert_eq!(status, reference(&worlds, i));
                if ties.is_empty() {
                    assert_ne!(status, Mixed);
                }
                let mut fixes = vec![];
                for a in 0..5 {
                    for b in 0..5 {
                        if a == b || t[a] != t[b] {
                            continue;
                        }
                        let possible: Vec<_> = worlds
                            .iter()
                            .copied()
                            .filter(|(o, _)| {
                                let pos = |x| o.iter().position(|&k| k == x).unwrap();
                                pos(a) < pos(b)
                            })
                            .collect();
                        let alternate = verdict(build(t, &[(a, b, Source::Verified)]), i);
                        assert_eq!(alternate, reference(&possible, i));
                        if status == Mixed && alternate != Mixed {
                            let tags = ['H', 'T', 'N', '1', '2'];
                            fixes.push(format!("{}<{}={alternate:?}", tags[a], tags[b]));
                        }
                    }
                }
                if !ties.is_empty() {
                    any = true;
                }
                let good = worlds.iter().filter(|(_, ok)| ok[i]).count();
                stats.push(format!(
                    "{},{status:?},{good},{}",
                    ties.len(),
                    fixes.join("|")
                ));
            }
            if any {
                println!(
                    "TICK54,{},{},{},{},{},{},{},{}",
                    t[H],
                    t[T],
                    t[N],
                    t[F1_END],
                    t[F2_END],
                    worlds.len(),
                    stats[0],
                    stats[1]
                );
                cases += 1;
            }
        }
        println!("GROUP54={cases}");
        off(p.window)
    });
}

#[path = "multiple_clocks.rs"]
mod multiple_clocks;
