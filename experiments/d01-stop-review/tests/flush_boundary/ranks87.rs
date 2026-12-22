//! Exact ordering with ties, versus one adjacent pair merged.
use super::*;
use std::collections::BTreeSet;
fn rank(t: [i32; 5]) -> [i32; 5] {
    let mut levels = t.to_vec();
    levels.sort_unstable();
    levels.dedup();
    t.map(|x| levels.binary_search(&x).unwrap() as i32)
}
fn lookup(
    table: &Table,
    i: Input,
    order_preserved: bool,
    ask: impl FnMut(usize) -> Option<bool>,
) -> Option<(u8, Vec<usize>)> {
    if !order_preserved {
        return None;
    }
    run(
        table,
        Input {
            ticks: rank(i.ticks),
            ..i
        },
        ask,
    )
}
#[test]
fn exact_ranks_replay_and_coarsened_keys_hold() {
    let sources = [
        include_str!("../../fixtures/absolute86.csv"),
        include_str!("../../fixtures/relative86.csv"),
    ];
    for (obj, source) in sources.into_iter().enumerate() {
        let raw = parse(&source.lines().skip(1).map(String::from).collect::<Vec<_>>()).unwrap();
        assert_eq!(raw.len(), 280);
        let mut exact = Table::new();
        let mut merged = BTreeMap::<Observed, Vec<([i32; 5], Rule)>>::new();
        for (&(t, target, lost, visible), &rule) in &raw {
            let r = rank(t);
            assert!(exact.insert((r, target, lost, visible), rule).is_none());
            for cut in 1..=*r.iter().max().unwrap() {
                let coarser = r.map(|x| x - i32::from(x >= cut));
                merged
                    .entry((coarser, target, lost, visible))
                    .or_default()
                    .push((r, rule));
            }
        }
        union88::check(obj, &exact, &merged);
        let mut visits = 0;
        let mut cost = 0;
        for &(ticks, target, lost, visible) in raw.keys() {
            let i = Input {
                ticks,
                target,
                lost,
                visible,
                cuts: 15,
            };
            let rows = i.derive().unwrap();
            let r = rank(ticks);
            for t in [
                r,
                r.map(|x| x * 71 - 137),
                r.map(|x| [i32::MIN, -90, 2, 5, i32::MAX][x as usize]),
            ] {
                let shifted = Input { ticks: t, ..i };
                assert_eq!(rank(t), r);
                for x in 0..5 {
                    for y in 0..5 {
                        assert_eq!(ticks[x].cmp(&ticks[y]), t[x].cmp(&t[y]));
                    }
                }
                assert_eq!(shifted.derive().unwrap(), rows);
                assert!(lookup(&exact, shifted, true, |_| None).is_none());
                for &(s, label) in &rows {
                    let expected = run(&raw, i, |b| Some(s & b != 0)).unwrap();
                    let actual = lookup(&exact, shifted, true, |b| Some(s & b != 0)).unwrap();
                    assert_eq!(actual, expected);
                    assert_eq!(actual.0, label);
                    visits += 1;
                    cost += actual.1.len();
                }
            }
        }
        assert_eq!((visits, cost), (3 * 2530, 3 * 4737));
        let (mut multi, mut conflict, mut alias, mut divergent) = (0, 0, 0, 0);
        let mut witness = None;
        for (&key, origins) in &merged {
            let (ticks, target, lost, visible) = key;
            let i = Input {
                ticks,
                target,
                lost,
                visible,
                cuts: 15,
            };
            assert!(lookup(&exact, i, false, |_| panic!("unverified order queried")).is_none());
            if exact.contains_key(&key) {
                alias += 1;
            }
            let different = origins.iter().map(|x| x.0).collect::<BTreeSet<_>>();
            if different.len() < 2 {
                continue;
            }
            multi += 1;
            if origins.iter().map(|x| x.1).collect::<BTreeSet<_>>().len() < 2 {
                continue;
            }
            conflict += 1;
            if origins
                .iter()
                .map(|x| x.1[0])
                .collect::<BTreeSet<_>>()
                .len()
                > 1
            {
                divergent += 1;
                if witness.is_none() {
                    let a = origins[0];
                    let b = origins.iter().find(|x| x.1[0] != a.1[0]).unwrap();
                    witness = Some(format!("EX87 {obj} key={key:?} origins={a:?} vs {b:?}"));
                }
            }
        }
        println!("{}", witness.unwrap());
        println!(
            "RNK87,{obj},{},{},{},{multi},{conflict},{divergent},{alias}",
            exact.len(),
            visits / 3,
            merged.len()
        );
    }
}

#[path = "union88.rs"]
mod union88;
